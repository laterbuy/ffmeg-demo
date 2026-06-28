use std::path::Path;

use ffmpeg_next as ffmpeg;
use ffmpeg::{codec, encoder, format, frame, Dictionary, Packet, Rational};
use ffmpeg_sys_next as sys;

use crate::d3d11::AVBufferRefGuard;

/// d3d11/NV12 零拷贝硬编码器 → H.264 裸流。
pub struct HwVideoEncoder {
    encoder: encoder::Video,
    stream_index: usize,
    octx: format::context::Output,
    time_base: Rational,
    frame_index: i64,
    _hw_frames_ref: AVBufferRefGuard,
}

impl HwVideoEncoder {
    pub fn open(
        path: impl AsRef<Path>,
        hw_frames: *mut sys::AVBufferRef,
        width: u32,
        height: u32,
        framerate: u32,
        codec_name: &str,
    ) -> Result<Self, ffmpeg::Error> {
        let path = path.as_ref();
        let mut octx = format::output_as(path, "h264")?;
        let codec = encoder::find_by_name(codec_name).ok_or(ffmpeg::Error::InvalidData)?;

        let hw_frames_ref = unsafe {
            let r = sys::av_buffer_ref(hw_frames);
            if r.is_null() {
                return Err(ffmpeg::Error::Bug);
            }
            AVBufferRefGuard { ptr: r }
        };

        let enc_ctx = codec::context::Context::new_with_codec(codec);
        let mut encoder = enc_ctx.encoder().video()?;
        encoder.set_width(width);
        encoder.set_height(height);
        encoder.set_format(format::Pixel::D3D11);
        encoder.set_time_base(Rational::new(1, framerate as i32));
        encoder.set_frame_rate(Some(Rational::new(framerate as i32, 1)));
        encoder.set_aspect_ratio(Rational::new(1, 1));

        unsafe {
            let ctx = encoder.as_mut_ptr();
            (*ctx).hw_frames_ctx = sys::av_buffer_ref(hw_frames_ref.ptr);
            if (*ctx).hw_frames_ctx.is_null() {
                return Err(ffmpeg::Error::Bug);
            }
        }

        let opts = encoder_options(codec_name);
        let encoder = encoder.open_with(opts)?;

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
            time_base: Rational::new(1, framerate as i32),
            frame_index: 0,
            _hw_frames_ref: hw_frames_ref,
        })
    }

    pub fn encode_frame(&mut self, frame: &mut frame::Video) -> Result<(), ffmpeg::Error> {
        frame.set_pts(Some(self.frame_index));
        self.frame_index += 1;

        self.encoder.send_frame(frame)?;

        let mut packet = Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(self.stream_index);
            packet.rescale_ts(self.time_base, self.time_base);
            packet.write_interleaved(&mut self.octx)?;
        }

        unsafe {
            sys::av_frame_unref(frame.as_mut_ptr());
        }

        Ok(())
    }

    pub fn finish(mut self) -> Result<(), ffmpeg::Error> {
        self.encoder.send_eof()?;

        let mut packet = Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(self.stream_index);
            packet.rescale_ts(self.time_base, self.time_base);
            packet.write_interleaved(&mut self.octx)?;
        }

        self.octx.write_trailer()?;
        Ok(())
    }
}

fn encoder_options(codec_name: &str) -> Dictionary<'static> {
    let mut opts = Dictionary::new();
    if codec_name.ends_with("_mf") {
        opts.set("hw_encoding", "1");
        opts.set("scenario", "display_remoting");
    } else if codec_name.ends_with("_amf") {
        opts.set("quality", "balanced");
        opts.set("usage", "lowlatency");
    } else if codec_name.ends_with("_nvenc") {
        opts.set("preset", "p4");
        opts.set("tune", "ll");
    }
    opts
}

pub fn find_hw_encoder_name() -> Option<&'static str> {
    const CANDIDATES: &[&str] = &["h264_amf", "h264_mf", "h264_nvenc"];
    CANDIDATES
        .iter()
        .find(|name| encoder::find_by_name(name).is_some())
        .copied()
}
