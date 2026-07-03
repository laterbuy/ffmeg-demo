//! 接口 5：AAC 音频编码（ADTS `.aac`）。

use std::fmt;
use std::path::{Path, PathBuf};

use ffmpeg_next as ffmpeg;
use ffmpeg::format::sample::Type;
use ffmpeg::format::Sample;
use ffmpeg::frame;

use crate::encode::AacAudioEncoder;
use crate::transform::SampleConverter;

#[derive(Debug, Clone)]
pub struct AudioEncodeOptions {
    pub output: PathBuf,
    pub sample_rate: u32,
    pub channels: u16,
}

impl AudioEncodeOptions {
    pub fn new(output: impl Into<PathBuf>, sample_rate: u32, channels: u16) -> Self {
        Self {
            output: output.into(),
            sample_rate,
            channels,
        }
    }

    pub fn from_frame(output: impl Into<PathBuf>, frame: &frame::Audio) -> Self {
        Self::new(output, frame.rate(), frame.channels())
    }
}

#[derive(Debug)]
pub enum AudioEncodeError {
    Ffmpeg(ffmpeg::Error),
    Message(String),
}

impl fmt::Display for AudioEncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ffmpeg(e) => write!(f, "{e}"),
            Self::Message(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for AudioEncodeError {}

impl From<ffmpeg::Error> for AudioEncodeError {
    fn from(value: ffmpeg::Error) -> Self {
        Self::Ffmpeg(value)
    }
}

pub fn list_aac_codecs() -> Vec<&'static str> {
    vec!["aac"]
}

struct AacEncoderInner {
    encoder: AacAudioEncoder,
    converter: Option<SampleConverter>,
    pcm_frame: frame::Audio,
}

/// AAC 编码器（输出 ADTS）。
pub struct AacEncoder {
    output: PathBuf,
    inner: AacEncoderInner,
    codec_name: String,
    frames_written: u64,
}

impl AacEncoder {
    pub fn open(opts: AudioEncodeOptions) -> Result<Self, AudioEncodeError> {
        let encoder = AacAudioEncoder::open(
            &opts.output,
            opts.sample_rate,
            opts.channels,
            "aac",
        )?;
        Ok(Self {
            output: opts.output,
            inner: AacEncoderInner {
                encoder,
                converter: None,
                pcm_frame: frame::Audio::empty(),
            },
            codec_name: "aac".into(),
            frames_written: 0,
        })
    }

    pub fn codec_name(&self) -> &str {
        &self.codec_name
    }

    pub fn frames_written(&self) -> u64 {
        self.frames_written
    }

    pub fn output_path(&self) -> &Path {
        &self.output
    }

    pub fn encode_frame(&mut self, frame: &mut frame::Audio) -> Result<(), AudioEncodeError> {
        let src_layout = channel_layout(frame.channels());
        let dst_fmt = Sample::F32(Type::Planar);
        let dst_layout = src_layout;
        let dst_rate = frame.rate();

        if self.inner.converter.is_none() {
            self.inner.converter = Some(
                SampleConverter::new(
                    frame.format(),
                    src_layout,
                    frame.rate(),
                    dst_fmt,
                    dst_layout,
                    dst_rate,
                )
                .map_err(AudioEncodeError::from)?,
            );
            self.inner.pcm_frame = frame::Audio::empty();
            eprintln!(
                "使用编码器: aac ({:?} {}ch @ {}Hz → F32(Planar))",
                frame.format(),
                frame.channels(),
                frame.rate()
            );
        }

        self.inner
            .converter
            .as_mut()
            .unwrap()
            .convert(frame, &mut self.inner.pcm_frame)
            .map_err(AudioEncodeError::from)?;
        self.inner
            .encoder
            .encode_frame(&mut self.inner.pcm_frame)
            .map_err(AudioEncodeError::from)?;
        self.frames_written += 1;
        Ok(())
    }

    pub fn finish(self) -> Result<(), AudioEncodeError> {
        self.inner.encoder.finish().map_err(AudioEncodeError::from)
    }
}

fn channel_layout(channels: u16) -> ffmpeg::ChannelLayout {
    match channels {
        1 => ffmpeg::ChannelLayout::MONO,
        2 => ffmpeg::ChannelLayout::STEREO,
        n => ffmpeg::ChannelLayout::default(n as i32),
    }
}
