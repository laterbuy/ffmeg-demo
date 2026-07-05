use ffmpeg_next as ffmpeg;
use ffmpeg::{codec, encoder, format, frame, packet::Mut, Dictionary, Packet, Rational};
use ffmpeg_sys_next as sys;

use super::{configure_video_stream, patch_codecpar_for_flv, write_packet, MuxerDestination};

/// 软件 H.264 编码（libx264 等），用于 RTMP 低延迟推流。
pub struct SoftwareVideoEncoder {
    encoder: encoder::Video,
    stream_index: usize,
    octx: format::context::Output,
    time_base: Rational,
    frame_index: i64,
    streaming: bool,
}

impl SoftwareVideoEncoder {
    pub fn open(
        dest: &MuxerDestination,
        width: u32,
        height: u32,
        framerate: u32,
        codec_name: &str,
        pixel: format::Pixel,
    ) -> Result<Self, ffmpeg::Error> {
        let mut octx = dest.open_output()?;
        let codec = encoder::find_by_name(codec_name).ok_or(ffmpeg::Error::InvalidData)?;

        let enc_ctx = codec::context::Context::new_with_codec(codec);
        let mut encoder = enc_ctx.encoder().video()?;
        encoder.set_width(width);
        encoder.set_height(height);
        encoder.set_format(pixel);
        encoder.set_time_base(Rational::new(1, framerate as i32));
        encoder.set_frame_rate(Some(Rational::new(framerate as i32, 1)));
        encoder.set_aspect_ratio(Rational::new(1, 1));

        let streaming = dest.is_streaming();
        if streaming {
            unsafe {
                (*encoder.as_mut_ptr()).flags |= sys::AV_CODEC_FLAG_LOW_DELAY as i32;
                (*encoder.as_mut_ptr()).max_b_frames = 0;
            }
        }

        let opts = software_encoder_options(codec_name, streaming);
        let encoder = encoder.open_with(opts)?;

        let time_base = Rational::new(1, framerate as i32);
        let stream_index = {
            let mut stream = octx.add_stream(codec)?;
            if streaming {
                configure_video_stream(&mut stream, &encoder, framerate);
            } else {
                stream.set_parameters(&encoder);
            }
            stream.index()
        };
        if streaming {
            patch_codecpar_for_flv(&octx, stream_index);
        }
        dest.write_header(&mut octx)?;

        Ok(Self {
            encoder,
            stream_index,
            octx,
            time_base,
            frame_index: 0,
            streaming,
        })
    }

    /// RTMP 低延迟：libx264 ultrafast + zerolatency（与 ffmpeg CLI 推流一致）。
    pub fn open_libx264_stream(
        dest: &MuxerDestination,
        width: u32,
        height: u32,
        framerate: u32,
        pixel: format::Pixel,
    ) -> Result<Self, ffmpeg::Error> {
        Self::open(dest, width, height, framerate, "libx264", pixel)
    }

    pub fn encode_frame(&mut self, frame: &mut frame::Video) -> Result<(), ffmpeg::Error> {
        frame.set_pts(Some(self.frame_index));
        self.frame_index += 1;

        self.encoder.send_frame(frame)?;
        self.drain_packets()?;
        release_frame(frame);
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), ffmpeg::Error> {
        self.encoder.send_eof()?;
        self.drain_packets()?;
        self.octx.write_trailer()?;
        Ok(())
    }

    fn drain_packets(&mut self) -> Result<(), ffmpeg::Error> {
        let mut packet = Packet::empty();
        loop {
            match self.encoder.receive_packet(&mut packet) {
                Ok(()) => {
                    write_packet(
                        &mut self.octx,
                        &mut packet,
                        self.stream_index,
                        self.time_base,
                        self.streaming,
                    )?;
                    unsafe {
                        sys::av_packet_unref(packet.as_mut_ptr());
                    }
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

fn software_encoder_options(codec_name: &str, streaming: bool) -> Dictionary<'static> {
    let mut opts = Dictionary::new();
    if codec_name == "libx264" {
        opts.set("preset", "ultrafast");
        opts.set("tune", "zerolatency");
        if streaming {
            opts.set("g", "60");
            opts.set("bf", "0");
            opts.set("sync-lookahead", "0");
            opts.set("x264-params", "bframes=0:ref=1:rc-lookahead=0:sync-lookahead=0:sliced-threads=1");
        }
    }
    opts
}

pub fn release_frame(frame: &mut frame::Video) {
    unsafe {
        sys::av_frame_unref(frame.as_mut_ptr());
    }
}
