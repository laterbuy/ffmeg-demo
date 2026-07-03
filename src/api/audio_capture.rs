//! 接口 4：Linux 音频采集（PulseAudio / ALSA）。

use std::fmt;

use ffmpeg_next as ffmpeg;
use ffmpeg::frame;

#[cfg(target_os = "linux")]
use crate::capture::audio_linux::{self, AudioBackend, AudioCaptureConfig, LinuxAudioCapture};

/// 音频采集参数。
#[derive(Debug, Clone)]
pub struct AudioCaptureOptions {
    /// 设备名，如 `default`。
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
    #[cfg(not(target_os = "linux"))]
    vec![]
}

/// 音频帧采集器。
pub struct AudioCapturer {
    #[cfg(target_os = "linux")]
    inner: LinuxAudioCapture,
    frames_read: u64,
}

impl AudioCapturer {
    pub fn open(opts: AudioCaptureOptions) -> Result<Self, AudioCaptureError> {
        #[cfg(target_os = "linux")]
        {
            audio_linux::validate().map_err(|_| {
                AudioCaptureError::Message(
                    "FFmpeg 未编入 pulse/alsa 音频采集，请重编 FFmpeg（scripts/build-ffmpeg-linux.sh）"
                        .into(),
                )
            })?;
            let inner = LinuxAudioCapture::open(&opts.to_config())?;
            Ok(Self {
                inner,
                frames_read: 0,
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = opts;
            Err(AudioCaptureError::Message("仅 Linux 支持音频采集".into()))
        }
    }

    #[cfg(target_os = "linux")]
    pub fn backend(&self) -> AudioBackend {
        self.inner.backend()
    }

    pub fn frames_read(&self) -> u64 {
        self.frames_read
    }

    pub fn read_frame(&mut self, frame: &mut frame::Audio) -> Result<(), AudioCaptureError> {
        #[cfg(target_os = "linux")]
        {
            self.inner.read_frame(frame)?;
            self.frames_read += 1;
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = frame;
            Err(AudioCaptureError::Message("仅 Linux 支持音频采集".into()))
        }
    }
}
