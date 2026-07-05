use ffmpeg_next as ffmpeg;
use ffmpeg::{codec, encoder, format, frame, packet::Mut, Dictionary, Packet, Rational};
use ffmpeg_sys_next as sys;

use super::{configure_video_stream, patch_codecpar_for_flv, write_packet, MuxerDestination};
use super::vaapi::{align_nv12_size, try_create_vaapi_pool, vaapi_device_paths, AVBufferRefGuard};

/// Linux 软件/VA-API/NVENC H.264 编码 → 裸流（与 X11 采集解耦）。
pub struct LinuxVideoEncoder {
    backend: EncoderBackend,
}

enum EncoderBackend {
    Vaapi(VaapiEncoder),
    Software(SoftwareEncoder),
}

struct SoftwareEncoder {
    encoder: encoder::Video,
    stream_index: usize,
    octx: format::context::Output,
    time_base: Rational,
    frame_index: i64,
    streaming: bool,
}

struct VaapiEncoder {
    encoder: encoder::Video,
    stream_index: usize,
    octx: format::context::Output,
    time_base: Rational,
    frame_index: i64,
    streaming: bool,
    _hw_device_ref: AVBufferRefGuard,
    _hw_frames_ref: AVBufferRefGuard,
    hw_frame: frame::Video,
    encode_width: u32,
    encode_height: u32,
}

const ALL_H264_ENCODERS: &[&str] = &["h264_vaapi", "libx264"];

impl LinuxVideoEncoder {
    /// 编码器期望的软件像素格式（VAAPI 走 NV12 + hwupload，其余 YUV420P）。
    pub fn sw_format(&self) -> format::Pixel {
        match &self.backend {
            EncoderBackend::Vaapi(_) => format::Pixel::NV12,
            EncoderBackend::Software(_) => format::Pixel::YUV420P,
        }
    }

    /// swscale 输出尺寸（VAAPI/NV12 会对齐到偶数宽高）。
    pub fn sw_size(&self, src_width: u32, src_height: u32) -> (u32, u32) {
        match &self.backend {
            EncoderBackend::Vaapi(v) => (v.encode_width, v.encode_height),
            EncoderBackend::Software(_) => (src_width, src_height),
        }
    }

    pub fn open(
        dest: &MuxerDestination,
        width: u32,
        height: u32,
        framerate: u32,
        codec_name: &str,
    ) -> Result<Self, ffmpeg::Error> {
        if codec_name.ends_with("_vaapi") {
            return Self::open_vaapi(dest, width, height, framerate, codec_name);
        }
        Self::open_software(dest, width, height, framerate, codec_name)
            .map(|backend| Self { backend: EncoderBackend::Software(backend) })
    }

    pub fn open_auto(
        dest: &MuxerDestination,
        width: u32,
        height: u32,
        framerate: u32,
    ) -> Result<(Self, String), ffmpeg::Error> {
        let candidates = encoder_candidates();
        let mut last_err = ffmpeg::Error::InvalidData;

        for codec_name in &candidates {
            if encoder::find_by_name(codec_name).is_none() {
                eprintln!("[encode] {codec_name} 未编入 FFmpeg，跳过");
                continue;
            }
            match Self::open(dest, width, height, framerate, codec_name) {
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
        match &mut self.backend {
            EncoderBackend::Vaapi(enc) => enc.encode_frame(frame),
            EncoderBackend::Software(enc) => enc.encode_frame(frame),
        }
    }

    pub fn finish(self) -> Result<(), ffmpeg::Error> {
        match self.backend {
            EncoderBackend::Vaapi(enc) => enc.finish(),
            EncoderBackend::Software(enc) => enc.finish(),
        }
    }

    fn open_software(
        dest: &MuxerDestination,
        width: u32,
        height: u32,
        framerate: u32,
        codec_name: &str,
    ) -> Result<SoftwareEncoder, ffmpeg::Error> {
        let mut octx = dest.open_output()?;
        let codec = encoder::find_by_name(codec_name).ok_or(ffmpeg::Error::InvalidData)?;

        let enc_ctx = codec::context::Context::new_with_codec(codec);
        let mut encoder = enc_ctx.encoder().video()?;
        encoder.set_width(width);
        encoder.set_height(height);
        encoder.set_format(format::Pixel::YUV420P);
        encoder.set_time_base(Rational::new(1, framerate as i32));
        encoder.set_frame_rate(Some(Rational::new(framerate as i32, 1)));
        encoder.set_aspect_ratio(Rational::new(1, 1));

        let opts = encoder_options(codec_name, dest.is_streaming());
        let encoder = encoder.open_with(opts)?;

        let streaming = dest.is_streaming();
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

        Ok(SoftwareEncoder {
            encoder,
            stream_index,
            octx,
            time_base: Rational::new(1, framerate as i32),
            frame_index: 0,
            streaming,
        })
    }

    fn open_vaapi(
        dest: &MuxerDestination,
        width: u32,
        height: u32,
        framerate: u32,
        codec_name: &str,
    ) -> Result<Self, ffmpeg::Error> {
        let (encode_width, encode_height) = align_nv12_size(width, height);
        let mut last_err = ffmpeg::Error::InvalidData;

        for device in vaapi_device_paths() {
            let device_label = device.as_deref().unwrap_or("default");
            let pool = match try_create_vaapi_pool(device.as_deref(), encode_width, encode_height) {
                Ok(p) => p,
                Err(e) => {
                    last_err = e;
                    continue;
                }
            };

            let mut octx = match dest.open_output() {
                Ok(c) => c,
                Err(e) => return Err(e),
            };
            let codec = encoder::find_by_name(codec_name).ok_or(ffmpeg::Error::InvalidData)?;

            let enc_ctx = codec::context::Context::new_with_codec(codec);
            let mut encoder = enc_ctx.encoder().video()?;
            encoder.set_width(encode_width);
            encoder.set_height(encode_height);
            encoder.set_format(format::Pixel::VAAPI);
            encoder.set_time_base(Rational::new(1, framerate as i32));
            encoder.set_frame_rate(Some(Rational::new(framerate as i32, 1)));
            encoder.set_aspect_ratio(Rational::new(1, 1));

            unsafe {
                let ctx = encoder.as_mut_ptr();
                (*ctx).hw_frames_ctx = sys::av_buffer_ref(pool.frames_ref.ptr);
                if (*ctx).hw_frames_ctx.is_null() {
                    last_err = ffmpeg::Error::Bug;
                    continue;
                }
            }

            let opts = encoder_options(codec_name, dest.is_streaming());
            let mut encoder = match encoder.open_with(opts) {
                Ok(e) => e,
                Err(e) => {
                    eprintln!("[vaapi] 设备 {device_label} 编码器打开失败: {e}");
                    last_err = e;
                    continue;
                }
            };

            if let Err(e) = probe_vaapi_encode(
                &mut encoder,
                pool.frames_ref.ptr,
                encode_width,
                encode_height,
            ) {
                eprintln!("[vaapi] 设备 {device_label} 试编码失败: {e}");
                last_err = e;
                continue;
            }

            let streaming = dest.is_streaming();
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

            eprintln!("[vaapi] 使用设备 {device_label} 硬件编码");
            return Ok(Self {
                backend: EncoderBackend::Vaapi(VaapiEncoder {
                    encoder,
                    stream_index,
                    octx,
                    time_base: Rational::new(1, framerate as i32),
                    frame_index: 0,
                    streaming,
                    _hw_device_ref: pool.device_ref,
                    _hw_frames_ref: pool.frames_ref,
                    hw_frame: frame::Video::empty(),
                    encode_width,
                    encode_height,
                }),
            });
        }

        Err(last_err)
    }
}

impl SoftwareEncoder {
    fn encode_frame(&mut self, frame: &mut frame::Video) -> Result<(), ffmpeg::Error> {
        frame.set_pts(Some(self.frame_index));
        self.frame_index += 1;

        self.encoder.send_frame(frame)?;

        let mut packet = Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            write_packet(
                &mut self.octx,
                &mut packet,
                self.stream_index,
                self.time_base,
                self.streaming,
            )?;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(), ffmpeg::Error> {
        self.encoder.send_eof()?;

        let mut packet = Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            write_packet(
                &mut self.octx,
                &mut packet,
                self.stream_index,
                self.time_base,
                self.streaming,
            )?;
        }

        self.octx.write_trailer()?;
        Ok(())
    }
}

impl VaapiEncoder {
    fn encode_frame(&mut self, sw_frame: &mut frame::Video) -> Result<(), ffmpeg::Error> {
        unsafe {
            sys::av_frame_unref(self.hw_frame.as_mut_ptr());
            let ret = sys::av_hwframe_get_buffer(self._hw_frames_ref.ptr, self.hw_frame.as_mut_ptr(), 0);
            if ret < 0 {
                return Err(ffmpeg::Error::from(ret));
            }
            let ret = sys::av_hwframe_transfer_data(
                self.hw_frame.as_mut_ptr(),
                sw_frame.as_ptr() as *mut sys::AVFrame,
                0,
            );
            if ret < 0 {
                return Err(ffmpeg::Error::from(ret));
            }
        }

        self.hw_frame.set_pts(Some(self.frame_index));
        self.frame_index += 1;

        self.encoder.send_frame(&self.hw_frame)?;

        let mut packet = Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            write_packet(
                &mut self.octx,
                &mut packet,
                self.stream_index,
                self.time_base,
                self.streaming,
            )?;
        }

        unsafe {
            sys::av_frame_unref(self.hw_frame.as_mut_ptr());
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(), ffmpeg::Error> {
        self.encoder.send_eof()?;

        let mut packet = Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            write_packet(
                &mut self.octx,
                &mut packet,
                self.stream_index,
                self.time_base,
                self.streaming,
            )?;
        }

        self.octx.write_trailer()?;
        Ok(())
    }
}

fn encoder_candidates() -> Vec<String> {
    ALL_H264_ENCODERS.iter().map(|s| (*s).to_string()).collect()
}

/// 打开前试编码一帧，避免 write_header 后才发现 VAAPI 不可用。
fn probe_vaapi_encode(
    encoder: &mut encoder::Video,
    frames_ref: *mut sys::AVBufferRef,
    width: u32,
    height: u32,
) -> Result<(), ffmpeg::Error> {
    let mut sw_frame = frame::Video::empty();
    sw_frame.set_format(format::Pixel::NV12);
    sw_frame.set_width(width);
    sw_frame.set_height(height);
    unsafe {
        let ret = sys::av_frame_get_buffer(sw_frame.as_mut_ptr(), 32);
        if ret < 0 {
            return Err(ffmpeg::Error::from(ret));
        }
    }

    let mut hw_frame = frame::Video::empty();
    unsafe {
        let ret = sys::av_hwframe_get_buffer(frames_ref, hw_frame.as_mut_ptr(), 0);
        if ret < 0 {
            return Err(ffmpeg::Error::from(ret));
        }
        let ret = sys::av_hwframe_transfer_data(
            hw_frame.as_mut_ptr(),
            sw_frame.as_ptr() as *mut sys::AVFrame,
            0,
        );
        if ret < 0 {
            return Err(ffmpeg::Error::from(ret));
        }
    }

    hw_frame.set_pts(Some(0));
    encoder.send_frame(&hw_frame)?;

    let mut packet = Packet::empty();
    while encoder.receive_packet(&mut packet).is_ok() {
        unsafe {
            sys::av_packet_unref(packet.as_mut_ptr());
        }
    }
    Ok(())
}

fn encoder_options(codec_name: &str, streaming: bool) -> Dictionary<'static> {
    let mut opts = Dictionary::new();
    if codec_name == "libx264" {
        opts.set("preset", "ultrafast");
        opts.set("tune", "zerolatency");
    } else if codec_name.ends_with("_vaapi") {
        opts.set("profile", "main");
    }
    if streaming {
        opts.set("g", "60");
        opts.set("bf", "0");
    }
    opts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_order() {
        let c = encoder_candidates();
        assert_eq!(c[0], "h264_vaapi");
        assert_eq!(c[1], "libx264");
    }
}
