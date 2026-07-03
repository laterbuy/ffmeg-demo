//! Linux 音频采集（PulseAudio / ALSA 输入设备）。

use std::ffi::CString;

use ffmpeg_next as ffmpeg;
use ffmpeg::format::context::Input;
use ffmpeg::{codec, device, format, frame, media, Dictionary, Format};

/// 音频采集后端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioBackend {
    Pulse,
    Alsa,
}

impl AudioBackend {
    pub fn input_name(self) -> &'static str {
        match self {
            Self::Pulse => "pulse",
            Self::Alsa => "alsa",
        }
    }
}

/// 音频采集配置。
#[derive(Debug, Clone)]
pub struct AudioCaptureConfig {
    /// 设备名，如 `default`。
    pub device: String,
    pub sample_rate: u32,
    pub channels: u16,
}

impl Default for AudioCaptureConfig {
    fn default() -> Self {
        Self {
            device: "default".into(),
            sample_rate: 48_000,
            channels: 2,
        }
    }
}

fn find_input_format(name: &str) -> Option<format::Input> {
    let cname = CString::new(name).ok()?;
    unsafe {
        let ptr = ffmpeg::ffi::av_find_input_format(cname.as_ptr());
        if ptr.is_null() {
            None
        } else {
            Some(format::Input::wrap(ptr as *mut _))
        }
    }
}

/// 返回当前 FFmpeg 已编入的音频采集后端（优先级：pulse → alsa）。
pub fn available_backends() -> Vec<AudioBackend> {
    device::register_all();
    let mut out = Vec::new();
    if find_input_format("pulse").is_some() {
        out.push(AudioBackend::Pulse);
    }
    if find_input_format("alsa").is_some() {
        out.push(AudioBackend::Alsa);
    }
    out
}

pub fn validate() -> Result<(), ffmpeg::Error> {
    if available_backends().is_empty() {
        return Err(ffmpeg::Error::InvalidData);
    }
    Ok(())
}

/// PulseAudio / ALSA 音频采集。
pub struct LinuxAudioCapture {
    backend: AudioBackend,
    input: Input,
    stream_index: usize,
    decoder: codec::decoder::Audio,
    expected_rate: u32,
    expected_channels: u16,
}

impl LinuxAudioCapture {
    pub fn open(config: &AudioCaptureConfig) -> Result<Self, ffmpeg::Error> {
        let mut last_err = ffmpeg::Error::InvalidData;
        for backend in available_backends() {
            match Self::open_backend(backend, config) {
                Ok(c) => return Ok(c),
                Err(e) => {
                    eprintln!("[audio] {} 打开失败: {e}，尝试下一个", backend.input_name());
                    last_err = e;
                }
            }
        }
        Err(last_err)
    }

    pub fn open_backend(
        backend: AudioBackend,
        config: &AudioCaptureConfig,
    ) -> Result<Self, ffmpeg::Error> {
        device::register_all();

        let iformat = find_input_format(backend.input_name()).ok_or(ffmpeg::Error::InvalidData)?;

        let mut opts = Dictionary::new();
        opts.set("sample_rate", &config.sample_rate.to_string());
        opts.set("channels", &config.channels.to_string());

        let ctx = format::open_with(&config.device, &Format::Input(iformat), opts)?;
        let input = ctx.input();
        let stream = input
            .streams()
            .best(media::Type::Audio)
            .ok_or(ffmpeg::Error::StreamNotFound)?;
        let stream_index = stream.index();

        let context = codec::context::Context::from_parameters(stream.parameters())?;
        let mut decoder = context.decoder().audio()?;
        decoder.set_time_base(stream.time_base());

        eprintln!(
            "[audio] {} 已打开 device={} rate={}Hz ch={} fmt={:?}",
            backend.input_name(),
            config.device,
            decoder.rate(),
            decoder.channels(),
            decoder.format()
        );

        Ok(Self {
            backend,
            input,
            stream_index,
            decoder,
            expected_rate: config.sample_rate,
            expected_channels: config.channels,
        })
    }

    pub fn backend(&self) -> AudioBackend {
        self.backend
    }

    pub fn read_frame(&mut self, frame: &mut frame::Audio) -> Result<(), ffmpeg::Error> {
        for (stream, packet) in self.input.packets() {
            if stream.index() != self.stream_index {
                continue;
            }
            self.decoder.send_packet(&packet)?;
            match self.decoder.receive_frame(frame) {
                Ok(()) => {
                    normalize_frame(frame, self.expected_channels, self.expected_rate);
                    return Ok(());
                }
                Err(ffmpeg::Error::Other { errno })
                    if errno == ffmpeg::util::error::EAGAIN =>
                {
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
        Err(ffmpeg::Error::Eof)
    }
}

fn channel_layout(channels: u16) -> ffmpeg::ChannelLayout {
    match channels {
        1 => ffmpeg::ChannelLayout::MONO,
        2 => ffmpeg::ChannelLayout::STEREO,
        n => ffmpeg::ChannelLayout::default(n as i32),
    }
}

fn normalize_frame(frame: &mut frame::Audio, channels: u16, rate: u32) {
    if frame.channel_layout().is_empty() {
        frame.set_channel_layout(channel_layout(channels));
    }
    if frame.rate() == 0 {
        frame.set_rate(rate);
    }
}
