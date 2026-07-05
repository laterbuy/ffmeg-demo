use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use ffmpeg_next as ffmpeg;
use ffmpeg::{filter, frame};

use crate::capture::CaptureConfig;
use crate::d3d11::{D3d11Device, D3d11Frame};
use crate::encode::{release_frame, HwVideoEncoder, MuxerDestination};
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

    /// 推流时丢弃积压帧，只保留最新 GPU 帧，避免显存队列增长。
    /// 返回 Ok(dropped) 表示成功拉取，dropped 为丢弃的旧帧数。
    fn pull_latest_frame(&mut self, frame: &mut frame::Video) -> Result<u32, ffmpeg::Error> {
        const MAX_DROP: u32 = 4;

        let mut out = self
            .graph
            .get("gpu_out")
            .ok_or(ffmpeg::Error::InvalidData)?;
        let mut sink = out.sink();

        let mut scratch = frame::Video::empty();
        let mut got = false;
        let mut dropped = 0u32;

        loop {
            match sink.frame(&mut scratch) {
                Ok(()) => {
                    if got {
                        dropped += 1;
                        if dropped > MAX_DROP {
                            release_frame(frame);
                            std::mem::swap(frame, &mut scratch);
                            release_frame(&mut scratch);
                            break;
                        }
                        release_frame(frame);
                    }
                    std::mem::swap(frame, &mut scratch);
                    got = true;
                }
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    break;
                }
                Err(ffmpeg::Error::Eof) => {
                    release_frame(&mut scratch);
                    return if got {
                        Ok(dropped)
                    } else {
                        Err(ffmpeg::Error::Eof)
                    };
                }
                Err(e) => {
                    release_frame(&mut scratch);
                    return Err(e);
                }
            }
        }

        release_frame(&mut scratch);
        if got {
            Ok(dropped)
        } else {
            Err(ffmpeg::Error::Other {
                errno: ffmpeg::util::error::EAGAIN,
            })
        }
    }
}

pub struct PipelineConfig {
    pub capture: CaptureConfig,
    pub destination: MuxerDestination,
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
        self.run_inner(None)
    }

    pub fn run_until_stopped(&mut self, stop: &AtomicBool) -> Result<u64, PipelineError> {
        self.run_inner(Some(stop))
    }

    fn run_inner(&mut self, stop: Option<&AtomicBool>) -> Result<u64, PipelineError> {
        let mut src_frame = frame::Video::empty();
        let mut count = 0u64;
        let max_frames = self.config.max_frames.unwrap_or(u64::MAX);
        let streaming = self.config.destination.is_streaming();

        if streaming {
            eprintln!("[rtmp] 硬编推流: gfxcapture → d3d11/nv12 → AMF/NVENC/MF");
        }

        let t0 = Instant::now();
        let mut pull_eagain = 0u64;

        while count < max_frames {
            if stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
                eprintln!("[dbg][pipe] stop 信号 +{}ms", t0.elapsed().as_millis());
                break;
            }

            let pull = if streaming {
                self.graph.pull_latest_frame(&mut src_frame).map(|d| (true, d))
            } else {
                self.graph.pull_frame(&mut src_frame).map(|()| (false, 0))
            };

            match pull {
                Ok((is_latest, dropped)) => {
                    let _ = is_latest;
                    pull_eagain = 0;
                    if streaming {
                        eprintln!(
                            "[dbg][pipe] pull ok iter={count} dropped={dropped} pts={:?} +{}ms",
                            src_frame.pts(),
                            t0.elapsed().as_millis()
                        );
                    }
                }
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    pull_eagain += 1;
                    if streaming && (pull_eagain == 1 || pull_eagain % 500 == 0) {
                        eprintln!(
                            "[dbg][pipe] pull EAGAIN x{pull_eagain} iter={count} +{}ms",
                            t0.elapsed().as_millis()
                        );
                    }
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
                Err(ffmpeg::Error::Eof) => {
                    eprintln!("[dbg][pipe] pull EOF iter={count} +{}ms", t0.elapsed().as_millis());
                    break;
                }
                Err(e) => {
                    eprintln!("[dbg][pipe] pull ERR {e} iter={count} +{}ms", t0.elapsed().as_millis());
                    return Err(e.into());
                }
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
                let max_enc = if streaming { Some(1920) } else { None };
                self.converter.init(device, width, height, max_enc)?;
            }

            let enc_size = self.converter.output_size();

            let d3d11 = D3d11Frame::try_from_video(&src_frame)?;
            if !streaming {
                log_frame(count, &d3d11);
            }

            let hw_frames_for_encoder = if self.encoder.is_none() {
                self.converter.hw_frames_ref()
            } else {
                None
            };

            if streaming {
                eprintln!(
                    "[dbg][pipe] convert start iter={count} +{}ms",
                    t0.elapsed().as_millis()
                );
            }
            let nv12 = match self.converter.process_frame(&src_frame) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!(
                        "[dbg][pipe] convert ERR {e} iter={count} +{}ms",
                        t0.elapsed().as_millis()
                    );
                    release_frame(&mut src_frame);
                    return Err(e.into());
                }
            };
            if streaming {
                eprintln!(
                    "[dbg][pipe] convert done iter={count} nv12_pts={:?} +{}ms",
                    nv12.pts(),
                    t0.elapsed().as_millis()
                );
            }

            if self.encoder.is_none() {
                let (enc_w, enc_h) = enc_size;
                let hw_frames = hw_frames_for_encoder.ok_or(ffmpeg::Error::InvalidData)?;
                let (vendor, _) = device.adapter_info()?;
                let override_codec = self.config.codec_name.as_deref();
                let (encoder, codec_name) = HwVideoEncoder::open_auto(
                    &self.config.destination,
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

            if streaming {
                eprintln!(
                    "[dbg][pipe] encode start iter={count} +{}ms",
                    t0.elapsed().as_millis()
                );
            }
            if let Err(e) = self.encoder.as_mut().unwrap().encode_frame(nv12) {
                eprintln!(
                    "[dbg][pipe] encode ERR {e} iter={count} +{}ms",
                    t0.elapsed().as_millis()
                );
                release_frame(&mut src_frame);
                return Err(e.into());
            }
            if streaming {
                eprintln!(
                    "[dbg][pipe] encode done iter={count} +{}ms",
                    t0.elapsed().as_millis()
                );
            }
            release_frame(&mut src_frame);
            if streaming && (count == 0 || count % 90 == 0) {
                eprintln!("[rtmp] 已编码 {} 帧", count + 1);
            }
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
