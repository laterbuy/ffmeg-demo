//! VAAPI 硬件帧池：NV12 软件帧 → GPU surface（等效 hwupload）。

use std::ffi::CString;

use ffmpeg_next as ffmpeg;
use ffmpeg_sys_next as sys;

pub(crate) struct AVBufferRefGuard {
    pub(crate) ptr: *mut sys::AVBufferRef,
}

impl Drop for AVBufferRefGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                sys::av_buffer_unref(&mut self.ptr);
            }
        }
    }
}

/// NV12 要求宽高为偶数。
pub fn align_nv12_size(width: u32, height: u32) -> (u32, u32) {
    (width & !1, height & !1)
}

pub(crate) struct VaapiHwPool {
    pub device_ref: AVBufferRefGuard,
    pub frames_ref: AVBufferRefGuard,
}

pub(crate) fn vaapi_device_paths() -> Vec<Option<String>> {
    let mut paths: Vec<Option<String>> = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/dev/dri") {
        let mut render_nodes: Vec<String> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("renderD"))
            .map(|n| format!("/dev/dri/{n}"))
            .collect();
        render_nodes.sort();
        for p in render_nodes {
            paths.push(Some(p));
        }
    }
    paths.push(None);
    paths
}

fn try_create_device(device: Option<&str>) -> Result<*mut sys::AVBufferRef, ffmpeg::Error> {
    unsafe {
        let mut device_ref = std::ptr::null_mut();
        let device_c = device
            .map(|p| CString::new(p).map_err(|_| ffmpeg::Error::InvalidData))
            .transpose()?;
        let device_ptr = device_c
            .as_ref()
            .map_or(std::ptr::null(), |c| c.as_ptr());

        let ret = sys::av_hwdevice_ctx_create(
            &mut device_ref,
            sys::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
            device_ptr,
            std::ptr::null_mut(),
            0,
        );
        if ret < 0 {
            return Err(ffmpeg::Error::from(ret));
        }
        Ok(device_ref)
    }
}

fn try_init_frames(
    device_ref: *mut sys::AVBufferRef,
    width: u32,
    height: u32,
) -> Result<*mut sys::AVBufferRef, ffmpeg::Error> {
    unsafe {
        let mut frames_ref = sys::av_hwframe_ctx_alloc(device_ref);
        if frames_ref.is_null() {
            return Err(ffmpeg::Error::Bug);
        }

        let frames_ctx = (*frames_ref).data as *mut sys::AVHWFramesContext;
        (*frames_ctx).format = sys::AVPixelFormat::AV_PIX_FMT_VAAPI;
        (*frames_ctx).sw_format = sys::AVPixelFormat::AV_PIX_FMT_NV12;
        (*frames_ctx).width = width as i32;
        (*frames_ctx).height = height as i32;
        (*frames_ctx).initial_pool_size = 20;

        let ret = sys::av_hwframe_ctx_init(frames_ref);
        if ret < 0 {
            sys::av_buffer_unref(&mut frames_ref);
            return Err(ffmpeg::Error::from(ret));
        }
        Ok(frames_ref)
    }
}

pub(crate) fn try_create_vaapi_pool(
    device: Option<&str>,
    width: u32,
    height: u32,
) -> Result<VaapiHwPool, ffmpeg::Error> {
    let device_label = device.unwrap_or("default");
    let device_ref = try_create_device(device)?;
    let frames_ref = match try_init_frames(device_ref, width, height) {
        Ok(r) => r,
        Err(e) => {
            unsafe {
                sys::av_buffer_unref(&mut (device_ref as *mut _));
            }
            return Err(e);
        }
    };

    eprintln!("[vaapi] 帧池就绪 {device_label} ({width}x{height} NV12→VAAPI)");
    Ok(VaapiHwPool {
        device_ref: AVBufferRefGuard { ptr: device_ref },
        frames_ref: AVBufferRefGuard { ptr: frames_ref },
    })
}
