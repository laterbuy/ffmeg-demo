//! 接口 2：按源 ID 采集视频帧（原生分辨率，与编码解耦）。

use std::fmt;

use ffmpeg_next as ffmpeg;
use ffmpeg::frame;

use crate::capture::{CaptureConfig, CaptureTarget};
use crate::common::{SourceKind, VideoSize};

/// 采集源引用（显示器索引 / 窗口 ID）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceRef {
    pub kind: SourceKind,
    pub id: u64,
}

impl SourceRef {
    pub fn monitor(index: u64) -> Self {
        Self {
            kind: SourceKind::Monitor,
            id: index,
        }
    }

    pub fn window(id: u64) -> Self {
        Self {
            kind: SourceKind::Window,
            id,
        }
    }

    pub fn from_parts(kind: SourceKind, id: u64) -> Self {
        Self { kind, id }
    }

    pub fn id_hex(&self) -> String {
        format!("0x{:X}", self.id)
    }

    fn to_capture_config(&self, opts: &CaptureOptions) -> CaptureConfig {
        let target = match self.kind {
            SourceKind::Monitor => CaptureTarget::Monitor(self.id as u32),
            SourceKind::Window => CaptureTarget::Window(self.id),
        };
        CaptureConfig {
            target,
            max_framerate: opts.framerate,
            #[cfg(target_os = "linux")]
            display: opts
                .display
                .clone()
                .unwrap_or_else(|| std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into())),
        }
    }
}

impl From<&crate::sources::CaptureSource> for SourceRef {
    fn from(value: &crate::sources::CaptureSource) -> Self {
        SourceRef::from_parts(value.kind, value.id)
    }
}

/// 采集参数。
#[derive(Debug, Clone)]
pub struct CaptureOptions {
    pub framerate: u32,
    #[cfg(target_os = "linux")]
    pub display: Option<String>,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            framerate: 30,
            #[cfg(target_os = "linux")]
            display: None,
        }
    }
}

impl CaptureOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn framerate(mut self, fps: u32) -> Self {
        self.framerate = fps;
        self
    }

    #[cfg(target_os = "linux")]
    pub fn display(mut self, display: impl Into<String>) -> Self {
        self.display = Some(display.into());
        self
    }
}

#[derive(Debug)]
pub enum CaptureError {
    Ffmpeg(ffmpeg::Error),
    Message(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ffmpeg(e) => write!(f, "{e}"),
            Self::Message(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for CaptureError {}

impl From<ffmpeg::Error> for CaptureError {
    fn from(value: ffmpeg::Error) -> Self {
        Self::Ffmpeg(value)
    }
}

/// 视频帧采集器（输出与源同分辨率）。
pub struct Capturer {
    inner: CapturerInner,
    source: SourceRef,
    output_dimensions: Option<VideoSize>,
    frames_read: u64,
}

enum CapturerInner {
    #[cfg(windows)]
    Windows(WindowsCapturer),
    #[cfg(target_os = "linux")]
    Linux(LinuxCapturer),
}

impl Capturer {
    pub fn open(source: SourceRef, opts: CaptureOptions) -> Result<Self, CaptureError> {
        let config = source.to_capture_config(&opts);
        config.validate()?;

        #[cfg(windows)]
        {
            let inner = WindowsCapturer::open(&config)?;
            Ok(Self {
                inner: CapturerInner::Windows(inner),
                source,
                output_dimensions: None,
                frames_read: 0,
            })
        }
        #[cfg(target_os = "linux")]
        {
            let inner = LinuxCapturer::open(&config)?;
            Ok(Self {
                inner: CapturerInner::Linux(inner),
                source,
                output_dimensions: None,
                frames_read: 0,
            })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        Err(CaptureError::Message("不支持的平台".into()))
    }

    pub fn source(&self) -> SourceRef {
        self.source
    }

    pub fn frames_read(&self) -> u64 {
        self.frames_read
    }

    /// 实际输出尺寸（首帧读取后可知）。
    pub fn output_dimensions(&self) -> Option<VideoSize> {
        self.output_dimensions
    }

    pub fn describe(&self) -> String {
        let base = match self.source.kind {
            SourceKind::Monitor => format!("显示器 {}", self.source.id),
            SourceKind::Window => format!("窗口 {}", self.source.id_hex()),
        };
        if let Some(dim) = self.output_dimensions {
            format!("{base} → {}x{}", dim.width, dim.height)
        } else {
            base
        }
    }

    pub fn read_frame(&mut self, frame: &mut frame::Video) -> Result<(), CaptureError> {
        match &mut self.inner {
            #[cfg(windows)]
            CapturerInner::Windows(c) => c.read_frame(frame)?,
            #[cfg(target_os = "linux")]
            CapturerInner::Linux(c) => {
                let dim = c.read_frame(frame)?;
                self.output_dimensions = Some(dim);
            }
        }
        self.frames_read += 1;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use crate::capture::X11Capture;

    use super::*;

    pub struct LinuxCapturer {
        capture: X11Capture,
    }

    impl LinuxCapturer {
        pub fn open(config: &CaptureConfig) -> Result<Self, CaptureError> {
            Ok(Self {
                capture: X11Capture::open(config)?,
            })
        }

        pub fn read_frame(&mut self, out: &mut frame::Video) -> Result<VideoSize, CaptureError> {
            self.capture.read_frame(out).map_err(CaptureError::from)?;
            Ok(VideoSize::new(out.width(), out.height()))
        }
    }
}

#[cfg(target_os = "linux")]
use linux_impl::LinuxCapturer;

#[cfg(windows)]
mod windows_impl {
    use ffmpeg::filter;
    use ffmpeg::frame;

    use super::*;

    pub struct WindowsCapturer {
        graph: filter::Graph,
    }

    impl WindowsCapturer {
        pub fn open(config: &CaptureConfig) -> Result<Self, CaptureError> {
            let mut graph = filter::Graph::new();
            graph
                .add(&filter::find("buffersink").unwrap(), "out", "")
                .map_err(CaptureError::from)?;
            let spec = format!("{}[out]", config.capture_spec());
            graph
                .input("out", 0)?
                .parse(&spec)
                .map_err(CaptureError::from)?;
            graph.validate().map_err(CaptureError::from)?;
            Ok(Self { graph })
        }

        pub fn read_frame(&mut self, frame: &mut frame::Video) -> Result<(), CaptureError> {
            loop {
                match self
                    .graph
                    .get("out")
                    .ok_or(ffmpeg::Error::InvalidData)?
                    .sink()
                    .frame(frame)
                {
                    Ok(()) => return Ok(()),
                    Err(ffmpeg::Error::Other { errno })
                        if errno == ffmpeg::util::error::EAGAIN =>
                    {
                        continue;
                    }
                    Err(ffmpeg::Error::Eof) => {
                        return Err(CaptureError::Ffmpeg(ffmpeg::Error::Eof));
                    }
                    Err(e) => return Err(CaptureError::from(e)),
                }
            }
        }
    }
}

#[cfg(windows)]
use windows_impl::WindowsCapturer;
