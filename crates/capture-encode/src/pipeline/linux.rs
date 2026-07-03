//! 可选的一体化管线（内部组合 api 三类接口，无额外逻辑）。

use std::fmt;
use std::path::PathBuf;

use ffmpeg_next as ffmpeg;
use ffmpeg::frame;

use crate::api::{CaptureOptions, Capturer, EncodeOptions, H264Encoder, SourceRef};
use crate::capture::{CaptureConfig, CaptureTarget};

pub struct PipelineConfig {
    pub capture: CaptureConfig,
    pub output: PathBuf,
    pub max_frames: Option<u64>,
}

/// 采集 + 编码薄封装（推荐直接使用 `api::Capturer` + `api::H264Encoder`）。
pub struct CapturePipeline {
    capturer: Capturer,
    encoder: Option<H264Encoder>,
    config: PipelineConfig,
}

impl CapturePipeline {
    pub fn new(config: PipelineConfig) -> Result<Self, ffmpeg::Error> {
        let source = capture_config_to_source(&config.capture);
        let mut cap_opts = CaptureOptions::new().framerate(config.capture.max_framerate);
        #[cfg(target_os = "linux")]
        {
            cap_opts = cap_opts.display(config.capture.display.clone());
        }

        let capturer = Capturer::open(source, cap_opts).map_err(|e| match e {
            crate::api::CaptureError::Ffmpeg(err) => err,
            crate::api::CaptureError::Message(msg) => {
                eprintln!("[pipeline] {msg}");
                ffmpeg::Error::InvalidData
            }
        })?;

        Ok(Self {
            capturer,
            encoder: None,
            config,
        })
    }

    pub fn filter_dump(&self) -> String {
        format!("Capture: {}\n{}", self.config.capture.capture_spec(), self.capturer.describe())
    }

    pub fn run(&mut self) -> Result<u64, PipelineError> {
        let mut frame = frame::Video::empty();
        let mut count = 0u64;
        let max_frames = self.config.max_frames.unwrap_or(u64::MAX);

        while count < max_frames {
            match self.capturer.read_frame(&mut frame) {
                Ok(()) => {}
                Err(crate::api::CaptureError::Ffmpeg(ffmpeg::Error::Eof)) => break,
                Err(crate::api::CaptureError::Ffmpeg(e)) => return Err(e.into()),
                Err(crate::api::CaptureError::Message(msg)) => {
                    return Err(PipelineError::Message(msg));
                }
            }

            if self.encoder.is_none() {
                let enc = H264Encoder::open(EncodeOptions::from_frame(
                    &self.config.output,
                    &frame,
                    self.config.capture.max_framerate,
                ))
                .map_err(|e| PipelineError::Message(e.to_string()))?;
                self.encoder = Some(enc);
            }

            if count == 0 || count % 30 == 0 {
                eprintln!(
                    "[capture] frame={count} {}x{} fmt={:?}",
                    frame.width(),
                    frame.height(),
                    frame.format()
                );
            }

            self.encoder
                .as_mut()
                .unwrap()
                .encode_frame(&mut frame)
                .map_err(|e| PipelineError::Message(e.to_string()))?;
            count += 1;
        }

        if let Some(enc) = self.encoder.take() {
            enc.finish().map_err(|e| PipelineError::Message(e.to_string()))?;
        }

        Ok(count)
    }
}

fn capture_config_to_source(config: &CaptureConfig) -> SourceRef {
    match config.target {
        CaptureTarget::Monitor(idx) => SourceRef::monitor(idx as u64),
        CaptureTarget::Window(id) => SourceRef::window(id),
    }
}

#[derive(Debug)]
pub enum PipelineError {
    Ffmpeg(ffmpeg::Error),
    Message(String),
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ffmpeg(e) => write!(f, "{e}"),
            Self::Message(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for PipelineError {}

impl From<ffmpeg::Error> for PipelineError {
    fn from(value: ffmpeg::Error) -> Self {
        Self::Ffmpeg(value)
    }
}
