//! Windows 音频采集（DirectShow / dshow）。

use std::ffi::CString;

use ffmpeg_next as ffmpeg;
use ffmpeg::format::context::Input;
use ffmpeg::{codec, device, format, frame, media, Dictionary, Format};

/// dshow 音频采集后端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioBackend {
    Dshow,
}

impl AudioBackend {
    pub fn input_name(self) -> &'static str {
        "dshow"
    }
}

/// 音频采集配置。
#[derive(Debug, Clone)]
pub struct AudioCaptureConfig {
    /// dshow 设备名（不含 `audio=` 前缀），或完整 `audio=设备名`。
    pub device: String,
    pub sample_rate: u32,
    pub channels: u16,
}

impl Default for AudioCaptureConfig {
    fn default() -> Self {
        Self {
            device: String::new(),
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

/// 格式化为 dshow 输入字符串（仅音频）。
pub fn format_dshow_device(device: &str) -> String {
    let device = device.trim();
    if device.is_empty() {
        return String::new();
    }
    if device.starts_with("audio=") {
        device.to_string()
    } else {
        format!("audio={device}")
    }
}

pub fn available_backends() -> Vec<AudioBackend> {
    device::register_all();
    if find_input_format("dshow").is_some() {
        vec![AudioBackend::Dshow]
    } else {
        vec![]
    }
}

pub fn validate() -> Result<(), ffmpeg::Error> {
    if available_backends().is_empty() {
        return Err(ffmpeg::Error::InvalidData);
    }
    Ok(())
}

/// DirectShow 音频采集。
pub struct WindowsAudioCapture {
    input: Input,
    stream_index: usize,
    decoder: codec::decoder::Audio,
    expected_rate: u32,
    expected_channels: u16,
}

impl WindowsAudioCapture {
    pub fn open(config: &AudioCaptureConfig) -> Result<Self, ffmpeg::Error> {
        validate()?;
        Self::open_dshow(config)
    }

    fn open_dshow(config: &AudioCaptureConfig) -> Result<Self, ffmpeg::Error> {
        device::register_all();

        let device_str = format_dshow_device(&config.device);
        if device_str.is_empty() {
            return Err(ffmpeg::Error::InvalidData);
        }

        let iformat = find_input_format("dshow").ok_or(ffmpeg::Error::InvalidData)?;

        let mut opts = Dictionary::new();
        opts.set("sample_rate", &config.sample_rate.to_string());
        opts.set("channels", &config.channels.to_string());
        opts.set("audio_buffer_size", "50");

        let ctx = format::open_with(&device_str, &Format::Input(iformat), opts)?;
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
            "[audio] dshow 已打开 device={device_str} rate={}Hz ch={} fmt={:?}",
            decoder.rate(),
            decoder.channels(),
            decoder.format()
        );

        Ok(Self {
            input,
            stream_index,
            decoder,
            expected_rate: config.sample_rate,
            expected_channels: config.channels,
        })
    }

    pub fn backend(&self) -> AudioBackend {
        AudioBackend::Dshow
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_device_adds_prefix() {
        assert_eq!(format_dshow_device("Mic"), "audio=Mic");
        assert_eq!(format_dshow_device("audio=Mic"), "audio=Mic");
    }
}
