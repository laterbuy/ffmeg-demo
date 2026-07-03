use std::fmt;
use std::marker::PhantomData;
use std::ptr::NonNull;

use ffmpeg_next as ffmpeg;
use ffmpeg_sys_next as sys;

use super::error::D3d11Error;

/// 从 AVFrame 解析的 D3D11 硬件帧视图（不拥有纹理所有权）。
pub struct D3d11Frame<'a> {
    /// `AVFrame.data[0]` → `ID3D11Texture2D*`（直接存储，非二级指针）
    pub texture: NonNull<std::ffi::c_void>,
    /// `AVFrame.data[1]`，array texture 的 slice index
    pub index: usize,
    pub width: u32,
    pub height: u32,
    pub pts: Option<i64>,
    _hw_frames_ref: AVBufferRefGuard,
    _phantom: PhantomData<&'a ()>,
}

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

impl D3d11Frame<'_> {
    pub fn try_from_video(frame: &ffmpeg::frame::Video) -> Result<Self, D3d11Error> {
        unsafe { Self::from_av_frame(frame.as_ptr() as *const sys::AVFrame as *mut sys::AVFrame) }
    }

    pub unsafe fn from_av_frame(frame: *mut sys::AVFrame) -> Result<Self, D3d11Error> {
        unsafe {
            if (*frame).format != sys::AVPixelFormat::AV_PIX_FMT_D3D11 as i32 {
                return Err(D3d11Error::NotHardwareFrame);
            }

            let texture_ptr = (*frame).data[0] as *mut std::ffi::c_void;
            if texture_ptr.is_null() {
                return Err(D3d11Error::NullTexture);
            }

            if (*frame).hw_frames_ctx.is_null() {
                return Err(D3d11Error::NullHwFramesCtx);
            }

            let hw_frames_ref = sys::av_buffer_ref((*frame).hw_frames_ctx);
            if hw_frames_ref.is_null() {
                return Err(D3d11Error::NullHwFramesCtx);
            }

            let pts = match (*frame).pts {
                sys::AV_NOPTS_VALUE => None,
                v => Some(v),
            };

            Ok(Self {
                texture: NonNull::new_unchecked(texture_ptr),
                index: (*frame).data[1] as usize,
                width: (*frame).width as u32,
                height: (*frame).height as u32,
                pts,
                _hw_frames_ref: AVBufferRefGuard { ptr: hw_frames_ref },
                _phantom: PhantomData,
            })
        }
    }
}

impl fmt::Debug for D3d11Frame<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("D3d11Frame")
            .field("texture", &self.texture)
            .field("index", &self.index)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("pts", &self.pts)
            .finish()
    }
}
