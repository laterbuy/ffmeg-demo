use std::path::PathBuf;

use ffmpeg_next as ffmpeg;
use ffmpeg::{filter, frame};

use crate::capture::CaptureConfig;
use crate::d3d11::{D3d11Device, D3d11Frame};
use crate::encode::HwVideoEncoder;
use crate::gpu_convert::{ConvertError, D3d11BgraToNv12};

struct FilterGraph {
    graph: filter::Graph,
}

impl FilterGraph {
    fn new(capture: &CaptureConfig) -> Result<Self, ffmpeg::Error> {
        capture.validate()?;

        let mut graph = filter::Graph::new();
        graph.add(&filter::find("buffersink").unwrap(), "gpu_out", "")?;
        let spec = format!("{}[gpu_out]", capture.capture_spec());
        graph.input("gpu_out", 0)?.parse(&spec)?;
        graph.validate()?;

        Ok(Self { graph })
    }

    fn dump(&self) -> String {
        self.graph.dump()
    }

    fn pull_frame(&mut self, frame: &mut frame::Video) -> Result<(), ffmpeg::Error> {
        self.graph
            .get("gpu_out")
            .ok_or(ffmpeg::Error::InvalidData)?
            .sink()
            .frame(frame)
    }
}

pub struct PipelineConfig {
    pub capture: CaptureConfig,
    pub output: PathBuf,
    pub max_frames: Option<u64>,
    pub codec_name: Option<String>,
}

/// Windows：gfxcapture d3d11 零拷贝 → NV12 → H.264 裸流。
pub struct CapturePipeline {
    graph: FilterGraph,
    device: Option<D3d11Device>,
    converter: D3d11BgraToNv12,
    encoder: Option<HwVideoEncoder>,
    config: PipelineConfig,
}

impl CapturePipeline {
    pub fn new(config: PipelineConfig) -> Result<Self, ffmpeg::Error> {
        Ok(Self {
            graph: FilterGraph::new(&config.capture)?,
            device: None,
            converter: D3d11BgraToNv12::new(config.capture.max_framerate),
            encoder: None,
            config,
        })
    }

    pub fn filter_dump(&self) -> String {
        self.graph.dump()
    }

    pub fn run(&mut self) -> Result<u64, PipelineError> {
        let mut src_frame = frame::Video::empty();
        let mut count = 0u64;
        let max_frames = self.config.max_frames.unwrap_or(u64::MAX);

        while count < max_frames {
            match self.graph.pull_frame(&mut src_frame) {
                Ok(()) => {}
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    continue;
                }
                Err(ffmpeg::Error::Eof) => break,
                Err(e) => return Err(e.into()),
            }

            if self.device.is_none() {
                let hw_frames = unsafe { (*src_frame.as_ptr()).hw_frames_ctx };
                if hw_frames.is_null() {
                    return Err(ffmpeg::Error::InvalidData.into());
                }
                let device = unsafe { D3d11Device::from_hw_frames_ctx(hw_frames)? };
                if let Ok((vendor, name)) = device.adapter_info() {
                    eprintln!("[d3d11] capture GPU: {name} ({})", vendor.label());
                }
                self.device = Some(device);
            }

            let device = self.device.as_ref().unwrap();
            let width = src_frame.width();
            let height = src_frame.height();

            if self.encoder.is_none() {
                self.converter.init(device, width, height)?;
            }

            let enc_size = self.converter.output_size();

            let d3d11 = D3d11Frame::try_from_video(&src_frame)?;
            log_frame(count, &d3d11);

            let hw_frames_for_encoder = if self.encoder.is_none() {
                self.converter.hw_frames_ref()
            } else {
                None
            };

            let nv12 = self.converter.process_frame(&src_frame)?;

            if self.encoder.is_none() {
                let (enc_w, enc_h) = enc_size;
                let hw_frames = hw_frames_for_encoder.ok_or(ffmpeg::Error::InvalidData)?;
                let (vendor, _) = device.adapter_info()?;
                let override_codec = self.config.codec_name.as_deref();
                let (encoder, codec_name) = HwVideoEncoder::open_auto(
                    &self.config.output,
                    hw_frames,
                    enc_w,
                    enc_h,
                    self.config.capture.max_framerate,
                    vendor,
                    override_codec,
                )?;
                eprintln!("使用编码器: {codec_name} (d3d11/nv12 硬编 {enc_w}x{enc_h})");
                self.encoder = Some(encoder);
            }

            self.encoder.as_mut().unwrap().encode_frame(nv12)?;
            count += 1;
        }

        if let Some(enc) = self.encoder.take() {
            enc.finish()?;
        }

        Ok(count)
    }
}

fn log_frame(index: u64, frame: &D3d11Frame<'_>) {
    if index == 0 || index % 30 == 0 {
        eprintln!(
            "[gpu tap] frame={index} {}x{} texture={:?} index={}",
            frame.width, frame.height, frame.texture, frame.index
        );
    }
}

#[derive(Debug)]
pub enum PipelineError {
    Ffmpeg(ffmpeg::Error),
    D3d11(crate::d3d11::D3d11Error),
    Convert(ConvertError),
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ffmpeg(e) => write!(f, "{e}"),
            Self::D3d11(e) => write!(f, "{e}"),
            Self::Convert(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PipelineError {}

impl From<ffmpeg::Error> for PipelineError {
    fn from(value: ffmpeg::Error) -> Self {
        Self::Ffmpeg(value)
    }
}

impl From<crate::d3d11::D3d11Error> for PipelineError {
    fn from(value: crate::d3d11::D3d11Error) -> Self {
        Self::D3d11(value)
    }
}

impl From<ConvertError> for PipelineError {
    fn from(value: ConvertError) -> Self {
        Self::Convert(value)
    }
}
