use std::ptr::NonNull;

use ffmpeg_sys_next as sys;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_FLAG,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION, ID3D11Device, ID3D11VideoDevice,
};
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIDevice};

use super::error::D3d11Error;
use super::frame::AVBufferRefGuard;
use super::vendor::GpuVendor;

/// 与 FFmpeg `AVD3D11VADeviceContext` 前缀字段对齐（device + context）。
#[repr(C)]
struct AVD3D11VADeviceContextPrefix {
    device: *mut std::ffi::c_void,
    device_context: *mut std::ffi::c_void,
}

/// 与 gfxcapture filter graph 绑定的 D3D11 设备（从 hw_frames_ctx 提取）。
pub struct D3d11Device {
    pub device: NonNull<std::ffi::c_void>,
    pub context: NonNull<std::ffi::c_void>,
    hw_device_ref: AVBufferRefGuard,
    /// 持有 hw_frames 引用，保证 capture device 生命周期（VPP 专用设备为空）。
    #[allow(dead_code)]
    hw_frames_ref: AVBufferRefGuard,
    #[allow(dead_code)]
    pub sw_format: sys::AVPixelFormat,
    #[allow(dead_code)]
    pub width: u32,
    #[allow(dead_code)]
    pub height: u32,
}

impl D3d11Device {
    pub unsafe fn from_hw_frames_ctx(hw_frames: *mut sys::AVBufferRef) -> Result<Self, D3d11Error> {
        unsafe {
            if hw_frames.is_null() {
                return Err(D3d11Error::NullHwFramesCtx);
            }

            let frames_ctx = (*hw_frames).data as *mut sys::AVHWFramesContext;
            let device_ctx = (*frames_ctx).device_ctx;
            if device_ctx.is_null() {
                return Err(D3d11Error::NullDevice);
            }

            let d3d11_device = (*device_ctx).hwctx as *mut AVD3D11VADeviceContextPrefix;
            let device_ptr = (*d3d11_device).device;
            let context_ptr = (*d3d11_device).device_context;

            if device_ptr.is_null() || context_ptr.is_null() {
                return Err(D3d11Error::NullDevice);
            }

            let hw_device_ref = sys::av_buffer_ref((*frames_ctx).device_ref);
            let hw_frames_ref = sys::av_buffer_ref(hw_frames);

            Ok(Self {
                device: NonNull::new_unchecked(device_ptr),
                context: NonNull::new_unchecked(context_ptr),
                hw_device_ref: AVBufferRefGuard {
                    ptr: hw_device_ref,
                },
                hw_frames_ref: AVBufferRefGuard {
                    ptr: hw_frames_ref,
                },
                sw_format: (*frames_ctx).sw_format,
                width: (*frames_ctx).width as u32,
                height: (*frames_ctx).height as u32,
            })
        }
    }

    /// 在与 capture 相同 adapter 上创建带 VIDEO_SUPPORT 的 D3D11 设备，并注册到 FFmpeg hwdevice。
    pub fn create_video_on_adapter(capture: &Self) -> Result<Self, D3d11Error> {
        unsafe {
            let cap_device = ID3D11Device::from_raw(capture.device.as_ptr() as *mut _);
            let dxgi: IDXGIDevice = cap_device
                .cast()
                .map_err(|e| D3d11Error::Hresult(format!("IDXGIDevice: {e}")))?;
            let adapter: IDXGIAdapter = dxgi
                .GetAdapter()
                .map_err(|e| D3d11Error::Hresult(format!("GetAdapter: {e}")))?;
            std::mem::forget(cap_device);

            let flags = D3D11_CREATE_DEVICE_FLAG(
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT.0 | D3D11_CREATE_DEVICE_BGRA_SUPPORT.0,
            );
            let levels = [D3D_FEATURE_LEVEL_11_0];

            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                None,
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .map_err(|e| D3d11Error::Hresult(format!("D3D11CreateDevice VIDEO_SUPPORT: {e}")))?;

            let device = device.ok_or(D3d11Error::NullDevice)?;
            let context = context.ok_or(D3d11Error::NullDevice)?;

            let video_device: ID3D11VideoDevice = device
                .cast()
                .map_err(|e| D3d11Error::Hresult(format!("ID3D11VideoDevice: {e}")))?;
            std::mem::forget(video_device);

            let device_ref = sys::av_hwdevice_ctx_alloc(sys::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA);
            if device_ref.is_null() {
                return Err(D3d11Error::Hresult("av_hwdevice_ctx_alloc failed".into()));
            }

            let hw_dev = (*device_ref).data as *mut sys::AVHWDeviceContext;
            let d3d11_hw = (*hw_dev).hwctx as *mut AVD3D11VADeviceContextPrefix;
            (*d3d11_hw).device = device.as_raw() as *mut _;
            (*d3d11_hw).device_context = context.as_raw() as *mut _;

            let ret = sys::av_hwdevice_ctx_init(device_ref);
            if ret < 0 {
                sys::av_buffer_unref(&mut (device_ref as *mut _));
                return Err(D3d11Error::Hresult(format!("av_hwdevice_ctx_init: {ret}")));
            }

            std::mem::forget(device);
            std::mem::forget(context);

            eprintln!("[d3d11] VIDEO_SUPPORT device created on capture adapter");

            Ok(Self {
                device: NonNull::new_unchecked((*d3d11_hw).device),
                context: NonNull::new_unchecked((*d3d11_hw).device_context),
                hw_device_ref: AVBufferRefGuard { ptr: device_ref },
                hw_frames_ref: AVBufferRefGuard {
                    ptr: std::ptr::null_mut(),
                },
                sw_format: sys::AVPixelFormat::AV_PIX_FMT_NV12,
                width: capture.width,
                height: capture.height,
            })
        }
    }

    pub fn device_ref_ptr(&self) -> *mut sys::AVBufferRef {
        self.hw_device_ref.ptr
    }

    /// 采集 / VPP 设备所在 GPU 厂商与适配器描述。
    pub fn adapter_info(&self) -> Result<(GpuVendor, String), D3d11Error> {
        unsafe {
            let d3d_device = ID3D11Device::from_raw(self.device.as_ptr() as *mut _);
            let dxgi: IDXGIDevice = d3d_device
                .cast()
                .map_err(|e| D3d11Error::Hresult(format!("IDXGIDevice: {e}")))?;
            let adapter: IDXGIAdapter = dxgi
                .GetAdapter()
                .map_err(|e| D3d11Error::Hresult(format!("GetAdapter: {e}")))?;

            let desc = adapter
                .GetDesc()
                .map_err(|e| D3d11Error::Hresult(format!("GetDesc: {e}")))?;

            std::mem::forget(d3d_device);

            let name = String::from_utf16_lossy(
                &desc
                    .Description
                    .iter()
                    .take_while(|&&c| c != 0)
                    .copied()
                    .collect::<Vec<_>>(),
            );
            Ok((GpuVendor::from_vendor_id(desc.VendorId), name))
        }
    }
}
