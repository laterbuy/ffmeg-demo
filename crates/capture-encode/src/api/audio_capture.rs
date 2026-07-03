//! 接口 4：音频采集（Linux pulse/alsa，Windows dshow）。

use std::fmt;

use ffmpeg_next as ffmpeg;
use ffmpeg::frame;

#[cfg(target_os = "linux")]
use crate::capture::audio_linux::{self, AudioBackend as LinuxBackend, AudioCaptureConfig, LinuxAudioCapture};
#[cfg(windows)]
use crate::capture::audio_windows::{self, AudioBackend as WinBackend, AudioCaptureConfig, WindowsAudioCapture};

/// 音频采集参数。
#[derive(Debug, Clone)]
pub struct AudioCaptureOptions {
    /// Linux: `default`；Windows: dshow 设备名（`ffmpeg -list_devices true -f dshow -i dummy` 列出）。
    pub device: String,
    pub sample_rate: u32,
    pub channels: u16,
}

impl Default for AudioCaptureOptions {
    fn default() -> Self {
        Self {
            device: "default".into(),
            sample_rate: 48_000,
            channels: 2,
        }
    }
}

impl AudioCaptureOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn device(mut self, name: impl Into<String>) -> Self {
        self.device = name.into();
        self
    }

    pub fn sample_rate(mut self, rate: u32) -> Self {
        self.sample_rate = rate;
        self
    }

    pub fn channels(mut self, ch: u16) -> Self {
        self.channels = ch;
        self
    }

    #[cfg(target_os = "linux")]
    fn to_config(&self) -> AudioCaptureConfig {
        AudioCaptureConfig {
            device: self.device.clone(),
            sample_rate: self.sample_rate,
            channels: self.channels,
        }
    }

    #[cfg(windows)]
    fn to_config(&self) -> AudioCaptureConfig {
        AudioCaptureConfig {
            device: self.device.clone(),
            sample_rate: self.sample_rate,
            channels: self.channels,
        }
    }
}

#[derive(Debug)]
pub enum AudioCaptureError {
    Ffmpeg(ffmpeg::Error),
    Message(String),
}

impl fmt::Display for AudioCaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ffmpeg(e) => write!(f, "{e}"),
            Self::Message(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for AudioCaptureError {}

impl From<ffmpeg::Error> for AudioCaptureError {
    fn from(value: ffmpeg::Error) -> Self {
        Self::Ffmpeg(value)
    }
}

/// 返回当前 FFmpeg 已编入的音频采集后端。
pub fn list_audio_backends() -> Vec<&'static str> {
    #[cfg(target_os = "linux")]
    {
        return audio_linux::available_backends()
            .into_iter()
            .map(|b| b.input_name())
            .collect();
    }
    #[cfg(windows)]
    {
        return audio_windows::available_backends()
            .into_iter()
            .map(|b| b.input_name())
            .collect();
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    vec![]
}

enum CapturerInner {
    #[cfg(target_os = "linux")]
    Linux(LinuxAudioCapture),
    #[cfg(windows)]
    Windows(WindowsAudioCapture),
}

/// 音频帧采集器。
pub struct AudioCapturer {
    inner: CapturerInner,
    frames_read: u64,
}

impl AudioCapturer {
    pub fn open(opts: AudioCaptureOptions) -> Result<Self, AudioCaptureError> {
        #[cfg(target_os = "linux")]
        {
            audio_linux::validate().map_err(|_| {
                AudioCaptureError::Message(
                    "FFmpeg 未编入 pulse/alsa，请运行 scripts/build-ffmpeg-linux.sh 重编".into(),
                )
            })?;
            let inner = LinuxAudioCapture::open(&opts.to_config())?;
            Ok(Self {
                inner: CapturerInner::Linux(inner),
                frames_read: 0,
            })
        }
        #[cfg(windows)]
        {
            if opts.device.is_empty() || opts.device == "default" {
                return Err(AudioCaptureError::Message(
                    "Windows dshow 需指定设备名，例如:\n  \
                     ffmpeg -list_devices true -f dshow -i dummy\n  \
                     cargo run --example 04_audio_capture -- --device \"麦克风名称\""
                        .into(),
                ));
            }
            audio_windows::validate().map_err(|_| {
                AudioCaptureError::Message("FFmpeg 未编入 dshow 音频采集".into())
            })?;
            let inner = WindowsAudioCapture::open(&opts.to_config())?;
            Ok(Self {
                inner: CapturerInner::Windows(inner),
                frames_read: 0,
            })
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = opts;
            Err(AudioCaptureError::Message("不支持的平台".into()))
        }
    }

    /// 当前使用的后端名称（pulse / alsa / dshow）。
    pub fn backend_name(&self) -> &'static str {
        match &self.inner {
            #[cfg(target_os = "linux")]
            CapturerInner::Linux(c) => c.backend().input_name(),
            #[cfg(windows)]
            CapturerInner::Windows(c) => c.backend().input_name(),
        }
    }

    pub fn frames_read(&self) -> u64 {
        self.frames_read
    }

    pub fn read_frame(&mut self, frame: &mut frame::Audio) -> Result<(), AudioCaptureError> {
        match &mut self.inner {
            #[cfg(target_os = "linux")]
            CapturerInner::Linux(c) => c.read_frame(frame)?,
            #[cfg(windows)]
            CapturerInner::Windows(c) => c.read_frame(frame)?,
        }
        self.frames_read += 1;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
impl AudioCapturer {
    pub fn backend(&self) -> LinuxBackend {
        match &self.inner {
            CapturerInner::Linux(c) => c.backend(),
        }
    }
}

#[cfg(windows)]
impl AudioCapturer {
    pub fn backend(&self) -> WinBackend {
        match &self.inner {
            CapturerInner::Windows(c) => c.backend(),
        }
    }
}
