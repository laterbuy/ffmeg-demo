//! 接口 3：H.264 编码（按平台 / 硬件自动选择）。

use std::fmt;
use std::path::{Path, PathBuf};

use ffmpeg_next as ffmpeg;
use ffmpeg::frame;

use crate::encode::MuxerDestination;

#[derive(Debug, Clone)]
pub struct EncodeOptions {
    pub destination: MuxerDestination,
    pub width: u32,
    pub height: u32,
    pub framerate: u32,
    /// 强制编码器名或别名（Windows：`amf` / `nvenc` / `mf`）。
    #[cfg(windows)]
    pub codec: Option<String>,
}

impl EncodeOptions {
    pub fn new(output: impl Into<PathBuf>, width: u32, height: u32, framerate: u32) -> Self {
        Self {
            destination: MuxerDestination::raw_h264(output.into()),
            width,
            height,
            framerate,
            #[cfg(windows)]
            codec: None,
        }
    }

    pub fn rtmp(url: impl Into<String>, width: u32, height: u32, framerate: u32) -> Self {
        Self {
            destination: MuxerDestination::rtmp(url.into()),
            width,
            height,
            framerate,
            #[cfg(windows)]
            codec: None,
        }
    }

    /// 从采集帧推导宽高（采集与编码解耦时的推荐用法）。
    pub fn from_frame(
        output: impl Into<PathBuf>,
        frame: &frame::Video,
        framerate: u32,
    ) -> Self {
        Self::new(output, frame.width(), frame.height(), framerate)
    }

    pub fn from_frame_rtmp(
        url: impl Into<String>,
        frame: &frame::Video,
        framerate: u32,
    ) -> Self {
        Self::rtmp(url, frame.width(), frame.height(), framerate)
    }

    #[cfg(windows)]
    pub fn codec(mut self, name: impl Into<String>) -> Self {
        self.codec = Some(name.into());
        self
    }

    pub fn output_path(&self) -> Option<&Path> {
        match &self.destination {
            MuxerDestination::RawH264(p) => Some(p),
            MuxerDestination::RtmpFlv(_) => None,
        }
    }
}

#[derive(Debug)]
pub enum EncodeError {
    Ffmpeg(ffmpeg::Error),
    Message(String),
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ffmpeg(e) => write!(f, "{e}"),
            Self::Message(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for EncodeError {}

impl From<ffmpeg::Error> for EncodeError {
    fn from(value: ffmpeg::Error) -> Self {
        Self::Ffmpeg(value)
    }
}

#[cfg(windows)]
impl From<crate::d3d11::D3d11Error> for EncodeError {
    fn from(value: crate::d3d11::D3d11Error) -> Self {
        Self::Message(value.to_string())
    }
}

#[cfg(windows)]
impl From<crate::gpu_convert::ConvertError> for EncodeError {
    fn from(value: crate::gpu_convert::ConvertError) -> Self {
        Self::Message(value.to_string())
    }
}

/// 返回当前平台可用的 H.264 编码器名称（按优先级）。
pub fn list_h264_codecs() -> Vec<&'static str> {
    #[cfg(windows)]
    return vec!["h264_amf", "h264_nvenc", "h264_mf"];
    #[cfg(target_os = "linux")]
    return vec!["h264_vaapi", "libx264"];
    #[cfg(not(any(windows, target_os = "linux")))]
    return vec![];
}

/// H.264 裸流编码器（与采集解耦；Windows 内部含 BGRA→NV12 转换）。
pub struct H264Encoder {
    inner: EncoderInner,
    codec_name: String,
    frames_written: u64,
}

enum EncoderInner {
    #[cfg(windows)]
    Windows(WindowsEncoder),
    #[cfg(target_os = "linux")]
    Linux(LinuxEncoder),
}

impl H264Encoder {
    /// 按平台 / 硬件自动选择编码器；首帧写入时按实际分辨率 lazy 初始化。
    pub fn open(opts: EncodeOptions) -> Result<Self, EncodeError> {
        #[cfg(windows)]
        {
            Ok(Self {
                inner: EncoderInner::Windows(WindowsEncoder::new(opts)),
                codec_name: String::new(),
                frames_written: 0,
            })
        }
        #[cfg(target_os = "linux")]
        {
            Ok(Self {
                inner: EncoderInner::Linux(LinuxEncoder::new(opts)),
                codec_name: String::new(),
                frames_written: 0,
            })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        Err(EncodeError::Message("不支持的平台".into()))
    }

    pub fn codec_name(&self) -> &str {
        &self.codec_name
    }

    pub fn frames_written(&self) -> u64 {
        self.frames_written
    }

    pub fn output_path(&self) -> Option<&Path> {
        match &self.inner {
            #[cfg(windows)]
            EncoderInner::Windows(e) => e.opts.output_path(),
            #[cfg(target_os = "linux")]
            EncoderInner::Linux(e) => e.opts.output_path(),
        }
    }

    /// 编码一帧（Windows：d3d11 采集帧；Linux：任意像素格式，内部转 YUV420P）。
    pub fn encode_frame(&mut self, frame: &mut frame::Video) -> Result<(), EncodeError> {
        match &mut self.inner {
            #[cfg(windows)]
            EncoderInner::Windows(e) => {
                let name = e.encode_frame(frame)?;
                if self.codec_name.is_empty() {
                    self.codec_name = name;
                }
            }
            #[cfg(target_os = "linux")]
            EncoderInner::Linux(e) => {
                let name = e.encode_frame(frame)?;
                if self.codec_name.is_empty() {
                    self.codec_name = name;
                }
            }
        }
        self.frames_written += 1;
        Ok(())
    }

    /// 刷写剩余包并写 trailer。
    pub fn finish(self) -> Result<(), EncodeError> {
        match self.inner {
            #[cfg(windows)]
            EncoderInner::Windows(e) => e.finish().map_err(EncodeError::from),
            #[cfg(target_os = "linux")]
            EncoderInner::Linux(e) => e.finish().map_err(EncodeError::from),
        }
    }
}

#[cfg(windows)]
mod windows_impl {
    use crate::d3d11::{D3d11Device, D3d11Frame};
    use crate::encode::HwVideoEncoder;
    use crate::gpu_convert::D3d11BgraToNv12;

    use super::*;

    pub struct WindowsEncoder {
        pub opts: EncodeOptions,
        converter: D3d11BgraToNv12,
        device: Option<D3d11Device>,
        encoder: Option<HwVideoEncoder>,
    }

    impl WindowsEncoder {
        pub fn new(opts: EncodeOptions) -> Self {
            Self {
                converter: D3d11BgraToNv12::new(opts.framerate),
                device: None,
                encoder: None,
                opts,
            }
        }

        /// 返回实际选用的编码器名（首次初始化后）。
        pub fn encode_frame(&mut self, src: &mut frame::Video) -> Result<String, EncodeError> {
            if self.device.is_none() {
                let hw_frames = unsafe { (*src.as_ptr()).hw_frames_ctx };
                if hw_frames.is_null() {
                    return Err(EncodeError::Message("非 d3d11 硬件帧".into()));
                }
                let device = unsafe { D3d11Device::from_hw_frames_ctx(hw_frames)? };
                if let Ok((vendor, name)) = device.adapter_info() {
                    eprintln!("[encode] capture GPU: {name} ({})", vendor.label());
                }
                self.device = Some(device);
            }

            let device = self.device.as_ref().unwrap();
            let width = src.width();
            let height = src.height();

            if self.encoder.is_none() {
                self.converter.init(device, width, height, None)?;
            }

            let enc_size = self.converter.output_size();
            let d3d11 = D3d11Frame::try_from_video(src)?;
            if self.encoder.is_none() {
                eprintln!(
                    "[encode] 首帧 {}x{} texture={:?}",
                    d3d11.width, d3d11.height, d3d11.texture
                );
            }

            let hw_frames_for_encoder = if self.encoder.is_none() {
                self.converter.hw_frames_ref()
            } else {
                None
            };

            let nv12 = self.converter.process_frame(src)?;

            if self.encoder.is_none() {
                let (enc_w, enc_h) = enc_size;
                let hw_frames = hw_frames_for_encoder.ok_or(ffmpeg::Error::InvalidData)?;
                let (vendor, _) = device.adapter_info()?;
                let override_codec = self.opts.codec.as_deref();
                let (encoder, codec_name) = HwVideoEncoder::open_auto(
                    &self.opts.destination,
                    hw_frames,
                    enc_w,
                    enc_h,
                    self.opts.framerate,
                    vendor,
                    override_codec,
                )?;
                eprintln!("使用编码器: {codec_name} (d3d11/nv12 {enc_w}x{enc_h})");
                self.encoder = Some(encoder);
                self.encoder.as_mut().unwrap().encode_frame(nv12)?;
                return Ok(codec_name);
            }

            self.encoder.as_mut().unwrap().encode_frame(nv12)?;
            Ok(String::new())
        }

        pub fn finish(self) -> Result<(), ffmpeg::Error> {
            if let Some(enc) = self.encoder {
                enc.finish()?;
            }
            Ok(())
        }
    }
}

#[cfg(windows)]
use windows_impl::WindowsEncoder;

#[cfg(target_os = "linux")]
mod linux_impl {
    use crate::encode::LinuxVideoEncoder;
    use crate::transform::PixelConverter;

    use super::*;

    pub struct LinuxEncoder {
        pub opts: EncodeOptions,
        encoder: Option<LinuxVideoEncoder>,
        converter: Option<PixelConverter>,
        yuv_frame: frame::Video,
    }

    impl LinuxEncoder {
        pub fn new(opts: EncodeOptions) -> Self {
            Self {
                encoder: None,
                converter: None,
                yuv_frame: frame::Video::empty(),
                opts,
            }
        }

        pub fn encode_frame(&mut self, src: &mut frame::Video) -> Result<String, EncodeError> {
            let width = src.width();
            let height = src.height();
            let src_fmt = src.format();

            if self.encoder.is_none() {
                let (encoder, codec_name) = LinuxVideoEncoder::open_auto(
                    &self.opts.destination,
                    width,
                    height,
                    self.opts.framerate,
                )?;
                let dst_fmt = encoder.sw_format();
                let (dst_w, dst_h) = encoder.sw_size(width, height);
                self.converter = Some(
                    PixelConverter::new(src_fmt, width, height, dst_fmt, dst_w, dst_h)
                        .map_err(EncodeError::from)?,
                );
                self.yuv_frame = frame::Video::empty();
                eprintln!("使用编码器: {codec_name} ({dst_fmt:?} {dst_w}x{dst_h})");
                self.encoder = Some(encoder);
                self.converter
                    .as_mut()
                    .unwrap()
                    .convert(src, &mut self.yuv_frame)
                    .map_err(EncodeError::from)?;
                self.encoder
                    .as_mut()
                    .unwrap()
                    .encode_frame(&mut self.yuv_frame)?;
                return Ok(codec_name);
            }

            self.converter
                .as_mut()
                .unwrap()
                .convert(src, &mut self.yuv_frame)
                .map_err(EncodeError::from)?;
            self.encoder
                .as_mut()
                .unwrap()
                .encode_frame(&mut self.yuv_frame)?;
            Ok(String::new())
        }

        pub fn finish(self) -> Result<(), ffmpeg::Error> {
            if let Some(enc) = self.encoder {
                enc.finish()?;
            }
            Ok(())
        }
    }
}

#[cfg(target_os = "linux")]
use linux_impl::LinuxEncoder;
