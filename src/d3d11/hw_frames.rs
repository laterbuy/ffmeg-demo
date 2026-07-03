use ffmpeg_sys_next as sys;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_420_OPAQUE, DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC};

use super::device::D3d11Device;
use super::error::D3d11Error;
use super::frame::AVBufferRefGuard;

/// manual array 回退大小（本机 NV12 array>2 会崩溃）。
const ARRAY_POOL_SIZE: i32 = 2;

/// 与 `AVD3D11VAFramesContext` 布局一致。
#[repr(C)]
struct AVD3D11VAFramesContext {
    texture: *mut std::ffi::c_void,
    bind_flags: u32,
    misc_flags: u32,
    texture_infos: *mut std::ffi::c_void,
}

const BIND_RENDER_TARGET: u32 = 0x20;
const BIND_SHADER_RESOURCE: u32 = 0x8;
const BIND_DECODER: u32 = 0x200;

static BIND_FLAG_CANDIDATES: &[u32] = &[
    BIND_SHADER_RESOURCE | BIND_RENDER_TARGET,
    BIND_SHADER_RESOURCE,
    BIND_RENDER_TARGET,
    BIND_DECODER | BIND_RENDER_TARGET,
    0,
];

struct PoolFormat {
    dxgi: DXGI_FORMAT,
    sw: sys::AVPixelFormat,
    name: &'static str,
}

static POOL_FORMATS: &[PoolFormat] = &[
    PoolFormat {
        dxgi: DXGI_FORMAT_NV12,
        sw: sys::AVPixelFormat::AV_PIX_FMT_NV12,
        name: "NV12",
    },
    PoolFormat {
        dxgi: DXGI_FORMAT_420_OPAQUE,
        sw: sys::AVPixelFormat::AV_PIX_FMT_YUV420P,
        name: "420_OPAQUE",
    },
];

pub struct Nv12PoolConfig {
    #[allow(dead_code)]
    bind_flags: u32,
}

#[derive(Debug, Copy, Clone)]
enum PoolMode {
    /// initial_pool_size=0：FFmpeg 按帧分配独立纹理，无 static pool 上限。
    Dynamic,
    /// 手动 array x2（部分驱动 ArraySize>2 会崩溃）。
    ManualArray,
}

/// NV12/YUV420 要求宽高为偶数；窗口采集常出现奇数尺寸。
pub fn align_nv12_size(width: u32, height: u32) -> (u32, u32) {
    (width & !1, height & !1)
}

/// 在 VPP device 上创建 NV12/YUV420 硬件帧池。
pub(crate) unsafe fn create_nv12_pool(
    device: &D3d11Device,
    width: u32,
    height: u32,
) -> Result<(AVBufferRefGuard, Nv12PoolConfig), D3d11Error> {
    unsafe {
        let device_ref = device.device_ref_ptr();
        let dev_ret = sys::av_hwdevice_ctx_init(device_ref);
        if dev_ret < 0 {
            return Err(D3d11Error::Hresult(format!("av_hwdevice_ctx_init: {dev_ret}")));
        }
        eprintln!("[d3d11] creating NV12 pool {width}x{height}...");
        let d3d_device = ID3D11Device::from_raw(device.device.as_ptr() as *mut _);
        let mut last_err = String::from("no candidate");

        for pool_fmt in POOL_FORMATS {
            for &bind_flags in BIND_FLAG_CANDIDATES {
                if !probe_texture(&d3d_device, width, height, pool_fmt.dxgi, bind_flags) {
                    continue;
                }

                for mode in [PoolMode::Dynamic, PoolMode::ManualArray] {
                    match try_init_pool(
                        &d3d_device,
                        device_ref,
                        width,
                        height,
                        pool_fmt,
                        bind_flags,
                        mode,
                    ) {
                        Ok(frames_ref) => {
                            std::mem::forget(d3d_device);
                            return Ok((
                                AVBufferRefGuard { ptr: frames_ref },
                                Nv12PoolConfig { bind_flags },
                            ));
                        }
                        Err(e) => last_err = e.to_string(),
                    }
                }
            }
        }

        std::mem::forget(d3d_device);
        Err(D3d11Error::Hresult(format!("无法创建 NV12/420 D3D11 纹理: {last_err}")))
    }
}

unsafe fn try_init_pool(
    device: &ID3D11Device,
    device_ref: *mut sys::AVBufferRef,
    width: u32,
    height: u32,
    pool_fmt: &PoolFormat,
    bind_flags: u32,
    mode: PoolMode,
) -> Result<*mut sys::AVBufferRef, D3d11Error> {
    unsafe {
        let frames_ref = sys::av_hwframe_ctx_alloc(device_ref);
        if frames_ref.is_null() {
            return Err(D3d11Error::Hresult("av_hwframe_ctx_alloc failed".into()));
        }

        let frames_ctx = (*frames_ref).data as *mut sys::AVHWFramesContext;
        (*frames_ctx).format = sys::AVPixelFormat::AV_PIX_FMT_D3D11;
        (*frames_ctx).sw_format = pool_fmt.sw;
        (*frames_ctx).width = width as i32;
        (*frames_ctx).height = height as i32;

        let d3d11_frames = (*frames_ctx).hwctx as *mut AVD3D11VAFramesContext;
        (*d3d11_frames).bind_flags = bind_flags;
        (*d3d11_frames).misc_flags = 0;
        (*d3d11_frames).texture_infos = std::ptr::null_mut();
        (*d3d11_frames).texture = std::ptr::null_mut();

        let mode_label = match mode {
            PoolMode::Dynamic => {
                // 见 hwcontext_d3d11va.h：initial_pool_size=0 → 独立纹理，避免 AMF 预占耗尽 static pool。
                (*frames_ctx).initial_pool_size = 0;
                "dynamic"
            }
            PoolMode::ManualArray => {
                (*frames_ctx).initial_pool_size = ARRAY_POOL_SIZE;
                let array = create_texture(
                    device,
                    width,
                    height,
                    pool_fmt.dxgi,
                    bind_flags,
                    ARRAY_POOL_SIZE as u32,
                )?;
                (*d3d11_frames).texture = array.into_raw() as *mut _;
                "manual-array"
            }
        };

        let ret = sys::av_hwframe_ctx_init(frames_ref);
        if ret >= 0 {
            eprintln!(
                "[d3d11] {} hw pool ok ({mode_label}) bind_flags=0x{bind_flags:x} {width}x{height}",
                pool_fmt.name
            );
            return Ok(frames_ref);
        }

        sys::av_buffer_unref(&mut (frames_ref as *mut _));
        Err(D3d11Error::Hresult(format!("av_hwframe_ctx_init ({mode_label}): {ret}")))
    }
}

unsafe fn create_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    bind_flags: u32,
    array_size: u32,
) -> Result<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D, D3d11Error> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: array_size,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind_flags,
        CPUAccessFlags: Default::default(),
        MiscFlags: Default::default(),
    };

    let mut texture = None;
    unsafe {
        device
            .CreateTexture2D(&desc, None, Some(&mut texture))
            .map_err(|e| D3d11Error::Hresult(format!("CreateTexture2D array={array_size}: {e}")))?;
    }
    texture.ok_or(D3d11Error::NullTexture)
}

unsafe fn probe_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    bind_flags: u32,
) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    if (format == DXGI_FORMAT_NV12 || format == DXGI_FORMAT_420_OPAQUE)
        && (width % 2 != 0 || height % 2 != 0)
    {
        return false;
    }

    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind_flags,
        CPUAccessFlags: Default::default(),
        MiscFlags: Default::default(),
    };

    unsafe {
        match device.CreateTexture2D(&desc, None, None) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("[d3d11] probe {format:?} bind=0x{bind_flags:x} failed: {e}");
                false
            }
        }
    }
}
