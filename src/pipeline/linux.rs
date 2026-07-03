use std::path::PathBuf;

use ffmpeg_next as ffmpeg;
use ffmpeg::{format, frame, software::scaling::{context::Context, flag::Flags}};

use crate::capture::{CaptureConfig, X11Capture};
use crate::encode::LinuxVideoEncoder;

pub struct PipelineConfig {
    pub capture: CaptureConfig,
    pub output: PathBuf,
    pub max_frames: Option<u64>,
    pub codec_name: Option<String>,
}

/// Linux：x11grab 采集与 H.264 编码分离；中间 swscale → YUV420P。
pub struct CapturePipeline {
    capture: X11Capture,
    encoder: Option<LinuxVideoEncoder>,
    scaler: Option<Context>,
    yuv_frame: frame::Video,
    config: PipelineConfig,
}

impl CapturePipeline {
    pub fn new(config: PipelineConfig) -> Result<Self, ffmpeg::Error> {
        config.capture.validate()?;
        let capture = X11Capture::open(&config.capture)?;
        Ok(Self {
            capture,
            encoder: None,
            scaler: None,
            yuv_frame: frame::Video::empty(),
            config,
        })
    }

    pub fn filter_dump(&self) -> String {
        format!(
            "Capture: {}\n{}",
            self.config.capture.capture_spec(),
            self.capture.spec()
        )
    }

    pub fn run(&mut self) -> Result<u64, PipelineError> {
        let mut src_frame = frame::Video::empty();
        let mut count = 0u64;
        let max_frames = self.config.max_frames.unwrap_or(u64::MAX);

        while count < max_frames {
            match self.capture.read_frame(&mut src_frame) {
                Ok(()) => {}
                Err(ffmpeg::Error::Eof) => break,
                Err(e) => return Err(e.into()),
            }

            let width = src_frame.width();
            let height = src_frame.height();
            let src_fmt = src_frame.format();

            if self.encoder.is_none() {
                self.scaler = Some(
                    Context::get(
                        width,
                        height,
                        src_fmt,
                        width,
                        height,
                        format::Pixel::YUV420P,
                        Flags::BILINEAR,
                    )
                    .map_err(PipelineError::Ffmpeg)?,
                );
                self.yuv_frame = frame::Video::empty();

                let override_codec = self.config.codec_name.as_deref();
                let (encoder, codec_name) = LinuxVideoEncoder::open_auto(
                    &self.config.output,
                    width,
                    height,
                    self.config.capture.max_framerate,
                    override_codec,
                )?;
                eprintln!("使用编码器: {codec_name} (yuv420p {width}x{height})");
                self.encoder = Some(encoder);
            }

            if count == 0 || count % 30 == 0 {
                eprintln!(
                    "[x11 tap] frame={count} {width}x{height} fmt={src_fmt:?}"
                );
            }

            self.scaler
                .as_mut()
                .unwrap()
                .run(&src_frame, &mut self.yuv_frame)
                .map_err(PipelineError::Ffmpeg)?;

            self.encoder
                .as_mut()
                .unwrap()
                .encode_frame(&mut self.yuv_frame)?;
            count += 1;
        }

        if let Some(enc) = self.encoder.take() {
            enc.finish()?;
        }

        Ok(count)
    }
}

#[derive(Debug)]
pub enum PipelineError {
    Ffmpeg(ffmpeg::Error),
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ffmpeg(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PipelineError {}

impl From<ffmpeg::Error> for PipelineError {
    fn from(value: ffmpeg::Error) -> Self {
        Self::Ffmpeg(value)
    }
}
