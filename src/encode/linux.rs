use std::path::Path;

use ffmpeg_next as ffmpeg;
use ffmpeg::{codec, encoder, format, frame, Dictionary, Packet, Rational};

/// Linux 软件/VA-API/NVENC H.264 编码 → 裸流（与 X11 采集解耦）。
pub struct LinuxVideoEncoder {
    encoder: encoder::Video,
    stream_index: usize,
    octx: format::context::Output,
    time_base: Rational,
    frame_index: i64,
}

const ALL_H264_ENCODERS: &[&str] = &["h264_vaapi", "h264_nvenc", "libx264"];

impl LinuxVideoEncoder {
    pub fn open(
        path: impl AsRef<Path>,
        width: u32,
        height: u32,
        framerate: u32,
        codec_name: &str,
    ) -> Result<Self, ffmpeg::Error> {
        let path = path.as_ref();
        let mut octx = format::output_as(path, "h264")?;
        let codec = encoder::find_by_name(codec_name).ok_or(ffmpeg::Error::InvalidData)?;

        let enc_ctx = codec::context::Context::new_with_codec(codec);
        let mut encoder = enc_ctx.encoder().video()?;
        encoder.set_width(width);
        encoder.set_height(height);
        encoder.set_format(format::Pixel::YUV420P);
        encoder.set_time_base(Rational::new(1, framerate as i32));
        encoder.set_frame_rate(Some(Rational::new(framerate as i32, 1)));
        encoder.set_aspect_ratio(Rational::new(1, 1));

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
        })
    }

    pub fn open_auto(
        path: impl AsRef<Path>,
        width: u32,
        height: u32,
        framerate: u32,
        override_codec: Option<&str>,
    ) -> Result<(Self, String), ffmpeg::Error> {
        let candidates = encoder_candidates(override_codec);
        let mut last_err = ffmpeg::Error::InvalidData;

        for codec_name in &candidates {
            if encoder::find_by_name(codec_name).is_none() {
                eprintln!("[encode] {codec_name} 未编入 FFmpeg，跳过");
                continue;
            }
            match Self::open(path.as_ref(), width, height, framerate, codec_name) {
                Ok(enc) => return Ok((enc, codec_name.clone())),
                Err(e) => {
                    eprintln!("[encode] {codec_name} 打开失败: {e}，尝试下一个");
                    last_err = e;
                }
            }
        }
        Err(last_err)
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

fn encoder_candidates(override_codec: Option<&str>) -> Vec<String> {
    if let Some(name) = override_codec {
        return vec![normalize_codec_name(name).to_string()];
    }
    ALL_H264_ENCODERS.iter().map(|s| (*s).to_string()).collect()
}

fn normalize_codec_name(name: &str) -> &str {
    match name {
        "x264" | "libx264" => "libx264",
        "vaapi" | "h264_vaapi" => "h264_vaapi",
        "nvenc" | "h264_nvenc" => "h264_nvenc",
        other => other,
    }
}

fn encoder_options(codec_name: &str) -> Dictionary<'static> {
    let mut opts = Dictionary::new();
    if codec_name == "libx264" {
        opts.set("preset", "ultrafast");
        opts.set("tune", "zerolatency");
    } else if codec_name.ends_with("_vaapi") {
        opts.set("profile", "main");
    } else if codec_name.ends_with("_nvenc") {
        opts.set("preset", "p4");
        opts.set("tune", "ll");
        opts.set("delay", "0");
    }
    opts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_order() {
        let c = encoder_candidates(None);
        assert_eq!(c[0], "h264_vaapi");
        assert_eq!(c[2], "libx264");
    }
}
