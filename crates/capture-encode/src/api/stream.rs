use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use ffmpeg_next as ffmpeg;

use crate::capture::CaptureConfig;
use crate::encode::MuxerDestination;

#[cfg(windows)]
use crate::pipeline::{CapturePipeline, PipelineConfig, PipelineError};
#[cfg(target_os = "linux")]
use crate::pipeline::{CapturePipeline, PipelineConfig, PipelineError};

/// RTMP/FLV 推流选项。
#[derive(Debug, Clone)]
pub struct RtmpStreamOptions {
    pub url: String,
    pub capture: CaptureConfig,
    #[cfg(windows)]
    pub codec: Option<String>,
}

impl RtmpStreamOptions {
    pub fn new(url: impl Into<String>, capture: CaptureConfig) -> Self {
        Self {
            url: url.into(),
            capture,
            #[cfg(windows)]
            codec: None,
        }
    }

    #[cfg(windows)]
    pub fn codec(mut self, name: impl Into<String>) -> Self {
        self.codec = Some(name.into());
        self
    }
}

#[derive(Debug)]
pub enum StreamError {
    Ffmpeg(ffmpeg::Error),
    Pipeline(PipelineError),
    Message(String),
}

impl std::fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ffmpeg(e) => write!(f, "{e}"),
            Self::Pipeline(e) => write!(f, "{e}"),
            Self::Message(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for StreamError {}

impl From<ffmpeg::Error> for StreamError {
    fn from(value: ffmpeg::Error) -> Self {
        Self::Ffmpeg(value)
    }
}

impl From<PipelineError> for StreamError {
    fn from(value: PipelineError) -> Self {
        Self::Pipeline(value)
    }
}

/// 桌面采集 → H.264 → RTMP 推流。
pub struct RtmpPublisher {
    pipeline: CapturePipeline,
}

impl RtmpPublisher {
    pub fn open(opts: RtmpStreamOptions) -> Result<Self, StreamError> {
        #[cfg(windows)]
        let codec_name = opts.codec.clone();
        #[cfg(not(windows))]
        let _ = &opts;

        Ok(Self {
            pipeline: CapturePipeline::new(PipelineConfig {
                capture: opts.capture,
                destination: MuxerDestination::rtmp(opts.url),
                max_frames: None,
                #[cfg(windows)]
                codec_name,
            })?,
        })
    }

    pub fn filter_dump(&self) -> String {
        self.pipeline.filter_dump()
    }

    pub fn run_until_stopped(&mut self, stop: &AtomicBool) -> Result<u64, StreamError> {
        self.pipeline.run_until_stopped(stop).map_err(StreamError::from)
    }

    pub fn spawn_thread(
        opts: RtmpStreamOptions,
    ) -> Result<(std::thread::JoinHandle<()>, Arc<AtomicBool>), StreamError> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("rtmp-publisher".into())
            .spawn(move || {
                if let Err(e) = run_publisher_thread(opts, stop_flag) {
                    eprintln!("[rtmp] 推流退出: {e:?}");
                }
            })
            .map_err(|e| StreamError::Message(e.to_string()))?;
        Ok((handle, stop))
    }
}

fn run_publisher_thread(opts: RtmpStreamOptions, stop: Arc<AtomicBool>) -> Result<(), StreamError> {
    crate::api::init()?;
    ffmpeg::log::set_level(ffmpeg::log::Level::Warning);

    let mut backoff = Duration::from_secs(1);
    let mut logged_graph = false;
    while !stop.load(Ordering::Relaxed) {
        let mut publisher = match RtmpPublisher::open(opts.clone()) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("[rtsp] 打开推流失败: {e:?}，{backoff:?} 后重试…");
                thread::sleep(backoff);
                backoff = (backoff * 2).min(Duration::from_secs(10));
                continue;
            }
        };
        if !logged_graph {
            eprintln!("[rtmp] 管线:\n{}", publisher.filter_dump());
            logged_graph = true;
        }
        match publisher.run_until_stopped(&stop) {
            Ok(frames) => {
                eprintln!("[rtmp] 已推流 {frames} 帧");
                break;
            }
            Err(e) if stop.load(Ordering::Relaxed) => break,
            Err(e) => {
                eprintln!("[rtsp] 推流断开: {e:?}，{backoff:?} 后重连…");
                thread::sleep(backoff);
                backoff = (backoff * 2).min(Duration::from_secs(10));
            }
        }
    }
    Ok(())
}

pub fn stop_publisher(stop: &AtomicBool, handle: std::thread::JoinHandle<()>) {
    stop.store(true, Ordering::SeqCst);
    let _ = handle.join();
}
