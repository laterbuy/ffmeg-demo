use std::path::Path;

use ffmpeg_next as ffmpeg;
use ffmpeg::format::sample::Type;
use ffmpeg::{codec, encoder, format, frame, Dictionary, Packet, Rational};
use ffmpeg_sys_next as sys;

/// Linux AAC 编码 → ADTS（`.aac`）。
pub struct LinuxAudioEncoder {
    encoder: encoder::Audio,
    stream_index: usize,
    octx: format::context::Output,
    time_base: Rational,
    sample_index: i64,
    frame_size: usize,
    sample_format: format::Sample,
    channel_layout: ffmpeg::ChannelLayout,
    sample_rate: u32,
    fifo: AudioFifo,
    chunk: frame::Audio,
}

impl LinuxAudioEncoder {
    pub fn open(
        path: impl AsRef<Path>,
        sample_rate: u32,
        channels: u16,
        codec_name: &str,
    ) -> Result<Self, ffmpeg::Error> {
        let mut octx = format::output_as(path.as_ref(), "adts")?;
        let codec = encoder::find_by_name(codec_name).ok_or(ffmpeg::Error::InvalidData)?;

        let sample_format = format::Sample::F32(Type::Planar);
        let channel_layout = channel_layout(channels);

        let enc_ctx = codec::context::Context::new_with_codec(codec);
        let mut encoder = enc_ctx.encoder().audio()?;
        encoder.set_rate(sample_rate as i32);
        encoder.set_format(sample_format);
        encoder.set_channel_layout(channel_layout);
        encoder.set_time_base(Rational::new(1, sample_rate as i32));

        let mut opts = Dictionary::new();
        opts.set("b", "128k");
        let encoder = encoder.open_with(opts)?;
        let frame_size = encoder.frame_size().max(1) as usize;

        let stream_index = {
            let mut stream = octx.add_stream(codec)?;
            stream.set_parameters(&encoder);
            stream.index()
        };
        octx.write_header()?;

        Ok(Self {
            encoder,
            stream_index,
            octx,
            time_base: Rational::new(1, sample_rate as i32),
            sample_index: 0,
            frame_size,
            sample_format,
            channel_layout,
            sample_rate,
            fifo: AudioFifo::new(sample_format, channel_layout.channels())?,
            chunk: frame::Audio::empty(),
        })
    }

    pub fn encode_frame(&mut self, frame: &mut frame::Audio) -> Result<(), ffmpeg::Error> {
        self.fifo.write(frame)?;
        self.drain_fifo()
    }

    pub fn finish(mut self) -> Result<(), ffmpeg::Error> {
        let remaining = self.fifo.size() as usize;
        if remaining > 0 {
            let pad = self.frame_size.saturating_sub(remaining);
            if pad > 0 {
                let mut silence = frame::Audio::new(
                    self.sample_format,
                    pad,
                    self.channel_layout,
                );
                silence.set_rate(self.sample_rate);
                zero_audio_frame(&mut silence);
                self.fifo.write(&silence)?;
            }
            self.drain_fifo()?;
        }

        self.encoder.send_eof()?;
        self.flush_packets()?;
        self.octx.write_trailer()?;
        Ok(())
    }

    fn drain_fifo(&mut self) -> Result<(), ffmpeg::Error> {
        while self.fifo.size() >= self.frame_size as i32 {
            self.chunk = frame::Audio::empty();
            unsafe {
                self.chunk.alloc(
                    self.sample_format,
                    self.frame_size,
                    self.channel_layout,
                );
            }
            self.chunk.set_rate(self.sample_rate);
            self.fifo.read(&mut self.chunk, self.frame_size as i32)?;

            self.chunk.set_pts(Some(self.sample_index));
            self.sample_index += self.frame_size as i64;

            self.encoder.send_frame(&self.chunk)?;
            self.receive_packets()?;
        }
        Ok(())
    }

    fn receive_packets(&mut self) -> Result<(), ffmpeg::Error> {
        let mut packet = Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(self.stream_index);
            packet.rescale_ts(self.time_base, self.time_base);
            packet.write_interleaved(&mut self.octx)?;
        }
        Ok(())
    }

    fn flush_packets(&mut self) -> Result<(), ffmpeg::Error> {
        loop {
            let mut packet = Packet::empty();
            match self.encoder.receive_packet(&mut packet) {
                Ok(()) => {
                    packet.set_stream(self.stream_index);
                    packet.rescale_ts(self.time_base, self.time_base);
                    packet.write_interleaved(&mut self.octx)?;
                }
                Err(ffmpeg::Error::Other { errno })
                    if errno == ffmpeg::util::error::EAGAIN =>
                {
                    break;
                }
                Err(ffmpeg::Error::Eof) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

struct AudioFifo {
    ptr: *mut sys::AVAudioFifo,
}

impl AudioFifo {
    fn new(format: format::Sample, channels: i32) -> Result<Self, ffmpeg::Error> {
        unsafe {
            let ptr = sys::av_audio_fifo_alloc(format.into(), channels, 1024);
            if ptr.is_null() {
                return Err(ffmpeg::Error::Bug);
            }
            Ok(Self { ptr })
        }
    }

    fn write(&mut self, frame: &frame::Audio) -> Result<(), ffmpeg::Error> {
        unsafe {
            let frame_ptr = frame.as_ptr();
            let ret = sys::av_audio_fifo_write(
                self.ptr,
                (*frame_ptr).data.as_ptr() as *const *mut std::ffi::c_void,
                frame.samples() as i32,
            );
            if ret < frame.samples() as i32 {
                return Err(ffmpeg::Error::from(ret));
            }
        }
        Ok(())
    }

    fn size(&self) -> i32 {
        unsafe { sys::av_audio_fifo_size(self.ptr) }
    }

    fn read(&mut self, frame: &mut frame::Audio, nb_samples: i32) -> Result<(), ffmpeg::Error> {
        unsafe {
            let ret = sys::av_audio_fifo_read(
                self.ptr,
                (*frame.as_mut_ptr()).data.as_ptr() as *const *mut std::ffi::c_void,
                nb_samples,
            );
            if ret < nb_samples {
                return Err(ffmpeg::Error::from(ret));
            }
            frame.set_samples(ret as usize);
        }
        Ok(())
    }
}

impl Drop for AudioFifo {
    fn drop(&mut self) {
        unsafe {
            sys::av_audio_fifo_free(self.ptr);
        }
    }
}

fn channel_layout(channels: u16) -> ffmpeg::ChannelLayout {
    match channels {
        1 => ffmpeg::ChannelLayout::MONO,
        2 => ffmpeg::ChannelLayout::STEREO,
        n => ffmpeg::ChannelLayout::default(n as i32),
    }
}

fn zero_audio_frame(frame: &mut frame::Audio) {
    unsafe {
        let ret = sys::av_samples_set_silence(
            (*frame.as_mut_ptr()).data.as_ptr() as *mut *mut u8,
            0,
            frame.samples() as i32,
            frame.channels() as i32,
            frame.format().into(),
        );
        if ret < 0 {
            eprintln!("[audio] av_samples_set_silence 失败: {ret}");
        }
    }
}
