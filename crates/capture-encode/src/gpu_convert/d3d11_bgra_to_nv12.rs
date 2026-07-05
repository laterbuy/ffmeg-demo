use std::fmt;

use ffmpeg_next as ffmpeg;
use ffmpeg_sys_next as sys;

use crate::d3d11::{
    align_nv12_size, create_nv12_pool, AVBufferRefGuard, D3d11Device, D3d11Frame, D3d11Error,
    D3d11ShaderBgraToNv12, D3d11VideoProcessor, SharedBgraBridge,
};

#[derive(Debug)]
pub enum ConvertError {
    Ffmpeg(ffmpeg::Error),
    D3d11(D3d11Error),
    NotInitialized,
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ffmpeg(e) => write!(f, "FFmpeg 转换错误: {e}"),
            Self::D3d11(e) => write!(f, "D3D11 转换错误: {e}"),
            Self::NotInitialized => write!(f, "转换器尚未初始化"),
        }
    }
}

impl std::error::Error for ConvertError {}

impl From<ffmpeg::Error> for ConvertError {
    fn from(value: ffmpeg::Error) -> Self {
        Self::Ffmpeg(value)
    }
}

impl From<D3d11Error> for ConvertError {
    fn from(value: D3d11Error) -> Self {
        Self::D3d11(value)
    }
}

/// 等比缩放到不超过 `max_width`，宽高向下取偶数（NV12 对齐）。
fn scale_dimensions(src_w: u32, src_h: u32, max_width: u32) -> (u32, u32) {
    if src_w <= max_width {
        return (src_w & !1, src_h & !1);
    }
    let scale = max_width as f64 / src_w as f64;
    let w = max_width & !1;
    let h = ((src_h as f64 * scale).round() as u32) & !1;
    (w.max(2), h.max(2))
}

enum ConvertMode {
    Vpp {
        vpp: D3d11VideoProcessor,
        bridge: SharedBgraBridge,
    },
    Shader {
        shader: D3d11ShaderBgraToNv12,
        bridge: SharedBgraBridge,
    },
}

/// BGRA d3d11 → NV12 d3d11：VPP Blt 优先，失败则 GPU shader（单块 NV12 纹理）。
pub struct D3d11BgraToNv12 {
    vpp_device: Option<D3d11Device>,
    dst_frames_ref: AVBufferRefGuard,
    dst_frame: ffmpeg::frame::Video,
    mode: Option<ConvertMode>,
    framerate: u32,
    width: u32,
    height: u32,
    vpp_active: bool,
}

impl D3d11BgraToNv12 {
    pub fn new(framerate: u32) -> Self {
        Self {
            vpp_device: None,
            dst_frames_ref: AVBufferRefGuard {
                ptr: std::ptr::null_mut(),
            },
            dst_frame: ffmpeg::frame::Video::empty(),
            mode: None,
            framerate,
            width: 0,
            height: 0,
            vpp_active: false,
        }
    }

    pub fn init(
        &mut self,
        capture_device: &D3d11Device,
        capture_w: u32,
        capture_h: u32,
        max_encode_width: Option<u32>,
    ) -> Result<(), ConvertError> {
        let (encode_w, encode_h) = if let Some(max_w) = max_encode_width {
            scale_dimensions(capture_w, capture_h, max_w)
        } else {
            (capture_w, capture_h)
        };
        let (out_w, out_h) = align_nv12_size(encode_w, encode_h);
        if out_w == 0 || out_h == 0 {
            return Err(ConvertError::D3d11(D3d11Error::Hresult(format!(
                "无法对齐 NV12 尺寸: {capture_w}x{capture_h}"
            ))));
        }
        if encode_w != capture_w || encode_h != capture_h {
            eprintln!(
                "[convert] 推流缩放: {capture_w}x{capture_h} → {encode_w}x{encode_h} (NV12 {out_w}x{out_h})"
            );
        } else if out_w != capture_w || out_h != capture_h {
            eprintln!(
                "[convert] NV12 偶数对齐: {capture_w}x{capture_h} → {out_w}x{out_h}（裁掉右侧/下侧奇数像素）"
            );
        }

        self.width = out_w;
        self.height = out_h;
        self.dst_frame = ffmpeg::frame::Video::empty();

        let vpp_device = D3d11Device::create_video_on_adapter(capture_device)?;
        let bridge = SharedBgraBridge::new(capture_device, &vpp_device, capture_w, capture_h)
            .map_err(ConvertError::D3d11)?;

        let (pool, _cfg) = unsafe { create_nv12_pool(&vpp_device, out_w, out_h) }
            .map_err(ConvertError::D3d11)?;
        self.dst_frames_ref = pool;
        self.vpp_device = Some(vpp_device);

        let needs_scale = capture_w != out_w || capture_h != out_h;
        match D3d11VideoProcessor::new(
            self.vpp_device.as_ref().unwrap(),
            capture_w,
            capture_h,
            out_w,
            out_h,
            self.framerate,
        ) {
            Ok(vpp) if vpp.blt_available => {
                eprintln!("[convert] VideoProcessor BGRA→NV12");
                self.mode = Some(ConvertMode::Vpp { vpp, bridge });
                self.vpp_active = true;
            }
            Ok(_vpp) if needs_scale => {
                return Err(ConvertError::D3d11(D3d11Error::Hresult(
                    "推流缩放需要 VideoProcessor，当前设备 probe 失败".into(),
                )));
            }
            Ok(_vpp) => {
                eprintln!("[convert] VideoProcessor 不可用，使用 GPU shader");
                self.init_shader_mode(bridge)?;
            }
            Err(e) if needs_scale => {
                return Err(ConvertError::D3d11(D3d11Error::Hresult(format!(
                    "推流缩放需要 VideoProcessor，初始化失败: {e}"
                ))));
            }
            Err(e) => {
                eprintln!("[convert] VideoProcessor 初始化失败 ({e})，使用 GPU shader");
                self.init_shader_mode(bridge)?;
            }
        }
        Ok(())
    }

    pub fn process_frame(
        &mut self,
        src: &ffmpeg::frame::Video,
    ) -> Result<&mut ffmpeg::frame::Video, ConvertError> {
        let pts = src.pts();
        eprintln!("[dbg][cvt] process_frame enter pts={pts:?} vpp={}", self.vpp_active);

        if self.vpp_active {
            let mode = self.mode.take();
            if let Some(ConvertMode::Vpp { mut vpp, bridge }) = mode {
                let device_ref = self.vpp_device.as_ref().unwrap().device_ref_ptr();
                let frames_ref = self.dst_frames_ref.ptr;
                match Self::run_vpp(
                    &mut vpp,
                    &bridge,
                    device_ref,
                    frames_ref,
                    &mut self.dst_frame,
                    src,
                ) {
                    Ok(()) => {
                        self.mode = Some(ConvertMode::Vpp { vpp, bridge });
                        self.dst_frame.set_pts(src.pts());
                        eprintln!("[dbg][cvt] process_frame exit vpp ok pts={pts:?}");
                        return Ok(&mut self.dst_frame);
                    }
                    Err(e) => {
                        eprintln!("[convert] VideoProcessorBlt 失败 ({e})，回退 GPU shader");
                        self.vpp_active = false;
                        unsafe {
                            sys::av_frame_unref(self.dst_frame.as_mut_ptr());
                        }
                        self.init_shader_mode(bridge)?;
                    }
                }
            } else if let Some(m) = mode {
                self.mode = Some(m);
            }
        }

        match &self.mode {
            Some(ConvertMode::Shader { shader, bridge }) => {
                let device_ref = self.vpp_device.as_ref().unwrap().device_ref_ptr();
                let frames_ref = self.dst_frames_ref.ptr;
                Self::run_shader(
                    shader,
                    bridge,
                    device_ref,
                    frames_ref,
                    &mut self.dst_frame,
                    src,
                )?;
            }
            Some(ConvertMode::Vpp { .. }) => return Err(ConvertError::NotInitialized),
            None => return Err(ConvertError::NotInitialized),
        }

        self.dst_frame.set_pts(src.pts());
        eprintln!("[dbg][cvt] process_frame exit shader ok pts={pts:?}");
        Ok(&mut self.dst_frame)
    }

    pub fn output_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn hw_frames_ref(&self) -> Option<*mut sys::AVBufferRef> {
        if self.dst_frames_ref.ptr.is_null() {
            None
        } else {
            Some(self.dst_frames_ref.ptr)
        }
    }

    fn init_shader_mode(&mut self, bridge: SharedBgraBridge) -> Result<(), ConvertError> {
        let vpp_device = self.vpp_device.as_ref().ok_or(ConvertError::NotInitialized)?;
        let shader = D3d11ShaderBgraToNv12::new(vpp_device, &bridge, self.width, self.height)
            .map_err(ConvertError::D3d11)?;
        eprintln!("[convert] GPU shader BGRA→NV12 就绪 ({}x{})", self.width, self.height);
        self.mode = Some(ConvertMode::Shader { shader, bridge });
        Ok(())
    }

    fn run_vpp(
        vpp: &mut D3d11VideoProcessor,
        bridge: &SharedBgraBridge,
        device_ref: *mut sys::AVBufferRef,
        dst_frames_ref: *mut sys::AVBufferRef,
        dst_frame: &mut ffmpeg::frame::Video,
        src: &ffmpeg::frame::Video,
    ) -> Result<(), ConvertError> {
        let src_d3d = D3d11Frame::try_from_video(src).map_err(ConvertError::D3d11)?;
        bridge.copy_from_capture(&src_d3d).map_err(ConvertError::D3d11)?;

        unsafe {
            sys::av_frame_unref(dst_frame.as_mut_ptr());
            let ret = sys::av_hwframe_get_buffer(dst_frames_ref, dst_frame.as_mut_ptr(), 0);
            if ret < 0 {
                return Err(ffmpeg::Error::from(ret).into());
            }
        }

        let dst_d3d = D3d11Frame::try_from_video(dst_frame).map_err(ConvertError::D3d11)?;
        eprintln!("[dbg][cvt] vpp blt start");
        vpp.convert_textures(
            device_ref,
            bridge.vpp_input(),
            0,
            dst_d3d.texture,
            dst_d3d.index as u32,
        )
        .map_err(|e| {
            eprintln!("[dbg][cvt] vpp blt ERR {e}");
            unsafe {
                sys::av_frame_unref(dst_frame.as_mut_ptr());
            }
            ConvertError::D3d11(e)
        })?;
        eprintln!("[dbg][cvt] vpp blt done");
        Ok(())
    }

    fn run_shader(
        shader: &D3d11ShaderBgraToNv12,
        bridge: &SharedBgraBridge,
        device_ref: *mut sys::AVBufferRef,
        dst_frames_ref: *mut sys::AVBufferRef,
        dst_frame: &mut ffmpeg::frame::Video,
        src: &ffmpeg::frame::Video,
    ) -> Result<(), ConvertError> {
        let src_d3d = D3d11Frame::try_from_video(src).map_err(ConvertError::D3d11)?;
        bridge.copy_from_capture(&src_d3d).map_err(ConvertError::D3d11)?;

        unsafe {
            sys::av_frame_unref(dst_frame.as_mut_ptr());
            let ret = sys::av_hwframe_get_buffer(dst_frames_ref, dst_frame.as_mut_ptr(), 0);
            if ret < 0 {
                return Err(ffmpeg::Error::from(ret).into());
            }
        }

        let dst_d3d = D3d11Frame::try_from_video(dst_frame).map_err(ConvertError::D3d11)?;
        shader
            .convert(device_ref, dst_d3d.texture, dst_d3d.index as u32)
            .map_err(|e| {
                unsafe {
                    sys::av_frame_unref(dst_frame.as_mut_ptr());
                }
                ConvertError::D3d11(e)
            })
    }
}
