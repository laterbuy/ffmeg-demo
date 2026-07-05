use std::thread;
use std::time::{Duration, Instant};

use ffmpeg_next as ffmpeg;
use ffmpeg::{codec, encoder, format, frame, packet::Mut, packet::Ref, Dictionary, Packet, Rational};
use ffmpeg_sys_next as sys;

use crate::d3d11::{GpuVendor, ALL_H264_ENCODERS, AVBufferRefGuard};
use super::muxer::{
    describe_h264_packet, ensure_h264_key_flag, log_extradata, log_streaming_packet,
    patch_codecpar_for_flv, should_write_h264_packet, write_packet, MuxerDestination,
};
use super::{configure_video_stream, release_frame};

/// 推流 GOP（帧数）。
const STREAMING_GOP: i64 = 10;

/// d3d11/NV12 零拷贝硬编码器 → H.264 裸流或 RTMP/FLV。
pub struct HwVideoEncoder {
    encoder: encoder::Video,
    stream_index: usize,
    octx: format::context::Output,
    time_base: Rational,
    frame_index: i64,
    streaming: bool,
    _hw_frames_ref: AVBufferRefGuard,
    first_packet_logged: bool,
    write_log_count: u32,
    pending_force_key: bool,
}

impl HwVideoEncoder {
    pub fn open(
        dest: &MuxerDestination,
        hw_frames: *mut sys::AVBufferRef,
        width: u32,
        height: u32,
        framerate: u32,
        codec_name: &str,
    ) -> Result<Self, ffmpeg::Error> {
        let mut octx = dest.open_output()?;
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

        let streaming = dest.is_streaming();
        if streaming {
            unsafe {
                let ctx = encoder.as_mut_ptr();
                (*ctx).flags |= sys::AV_CODEC_FLAG_LOW_DELAY as i32;
                // WebRTC 需要 in-band SPS/PPS + IDR，必须关闭 GLOBAL_HEADER
                (*ctx).flags &= !(sys::AV_CODEC_FLAG_GLOBAL_HEADER as i32);
                (*ctx).max_b_frames = 0;
            }
        }

        let opts = encoder_options(codec_name, streaming, framerate);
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

        if streaming {
            log_encoder_streaming_flags(&encoder);
            log_muxer_output(&octx);
            log_stream_extradata(&encoder, "encoder after open");
            if let Some(st) = octx.stream(stream_index) {
                unsafe {
                    let par = st.parameters().as_ptr();
                    if !par.is_null() {
                        eprintln!(
                            "[dbg][rtsp] stream codecpar format={} codec_tag={} extradata_size={} codec_id={:?}",
                            (*par).format,
                            (*par).codec_tag,
                            (*par).extradata_size,
                            (*par).codec_id
                        );
                        if (*par).extradata_size > 0 && !(*par).extradata.is_null() {
                            let ed = std::slice::from_raw_parts(
                                (*par).extradata,
                                (*par).extradata_size as usize,
                            );
                            log_extradata("[dbg][rtsp] codecpar extradata", ed);
                        }
                    }
                }
            }
        }

        dest.write_header(&mut octx)?;

        if streaming {
            log_avio_pos(&octx, "after write_header");
        }

        Ok(Self {
            encoder,
            stream_index,
            octx,
            time_base,
            frame_index: 0,
            streaming,
            _hw_frames_ref: hw_frames_ref,
            first_packet_logged: false,
            write_log_count: 0,
            pending_force_key: false,
        })
    }

    pub fn open_auto(
        dest: &MuxerDestination,
        hw_frames: *mut sys::AVBufferRef,
        width: u32,
        height: u32,
        framerate: u32,
        vendor: GpuVendor,
        override_codec: Option<&str>,
    ) -> Result<(Self, String), ffmpeg::Error> {
        let candidates = encoder_candidates(vendor, override_codec);
        if candidates.is_empty() {
            return Err(ffmpeg::Error::InvalidData);
        }

        let mut last_err = ffmpeg::Error::InvalidData;
        for codec_name in &candidates {
            if encoder::find_by_name(codec_name).is_none() {
                eprintln!("[encode] {codec_name} 未编入 FFmpeg，跳过");
                continue;
            }
            match Self::open(
                dest,
                hw_frames,
                width,
                height,
                framerate,
                codec_name,
            ) {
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
        let idx = self.frame_index;
        if self.streaming {
            eprintln!("[dbg][enc] enter frame={idx} pts={:?}", frame.pts());
        }

        if self.streaming && (self.frame_index == 0 || self.frame_index % STREAMING_GOP == 0) {
            frame.set_kind(ffmpeg::picture::Type::I);
            unsafe {
                let f = frame.as_mut_ptr();
                if !f.is_null() {
                    (*f).pict_type = sys::AVPictureType::AV_PICTURE_TYPE_I;
                    (*f).flags |= sys::AV_FRAME_FLAG_KEY as i32;
                }
            }
        }
        self.pending_force_key = self.streaming
            && (self.frame_index == 0 || self.frame_index % STREAMING_GOP == 0);
        frame.set_pts(Some(self.frame_index));
        self.frame_index += 1;

        let t = Instant::now();
        self.drain_packets(false, idx, "pre_send")?;
        if self.streaming {
            eprintln!(
                "[dbg][enc] frame={idx} pre_send drain ok +{}ms",
                t.elapsed().as_millis()
            );
        }

        let mut send_tries = 0u32;
        loop {
            send_tries += 1;
            if send_tries > 64 {
                eprintln!("[dbg][enc] frame={idx} send_frame 超过 64 次 EAGAIN，放弃");
                return Err(ffmpeg::Error::Other {
                    errno: ffmpeg::util::error::EAGAIN,
                });
            }
            match self.encoder.send_frame(frame) {
                Ok(()) => break,
                Err(ffmpeg::Error::Other { errno })
                    if errno == ffmpeg::util::error::EAGAIN =>
                {
                    if self.streaming && (send_tries == 1 || send_tries % 5 == 0) {
                        eprintln!(
                            "[dbg][enc] frame={idx} send_frame EAGAIN try={send_tries}，drain…"
                        );
                    }
                    self.drain_packets(self.streaming, idx, "send_eagain")?;
                }
                Err(e) => {
                    eprintln!("[dbg][enc] frame={idx} send_frame ERR {e}");
                    return Err(e);
                }
            }
        }
        if self.streaming {
            eprintln!("[dbg][enc] frame={idx} send_frame ok tries={send_tries}");
        }

        let t = Instant::now();
        if self.streaming {
            self.drain_packets(true, idx, "post_send_wait")?;
        } else {
            self.drain_packets(false, idx, "post_send")?;
        }
        if self.streaming {
            eprintln!(
                "[dbg][enc] frame={idx} post_send drain ok +{}ms",
                t.elapsed().as_millis()
            );
        }

        release_frame(frame);
        if self.streaming {
            eprintln!("[dbg][enc] exit frame={idx} released nv12");
            self.pending_force_key = false;
        }
        Ok(())
    }

    /// 取出编码 packet，深拷贝后写出，立即 unref 原 packet，不拖累下一帧编码。
    fn drain_packets(
        &mut self,
        mut wait_for_first: bool,
        frame_idx: i64,
        phase: &str,
    ) -> Result<(), ffmpeg::Error> {
        let mut packet = Packet::empty();
        let mut got = false;
        let mut pkt_count = 0u32;
        let deadline = Instant::now() + Duration::from_secs(3);
        let t = Instant::now();

        if self.streaming {
            eprintln!(
                "[dbg][enc] drain phase={phase} frame={frame_idx} wait={wait_for_first}"
            );
        }

        loop {
            match self.encoder.receive_packet(&mut packet) {
                Ok(()) => {
                    pkt_count += 1;
                    if self.streaming {
                        eprintln!(
                            "[dbg][enc] drain phase={phase} frame={frame_idx} pkt#{pkt_count} size={} key={} pts={:?}",
                            packet.size(),
                            packet.is_key(),
                            packet.pts()
                        );
                    }
                    let wt = Instant::now();
                    self.emit_packet_copy(&mut packet)?;
                    if self.streaming {
                        eprintln!(
                            "[dbg][enc] drain phase={phase} frame={frame_idx} pkt#{pkt_count} write ok +{}ms",
                            wt.elapsed().as_millis()
                        );
                    }
                    got = true;
                    wait_for_first = false;
                }
                Err(ffmpeg::Error::Other { errno })
                    if errno == ffmpeg::util::error::EAGAIN =>
                {
                    if got && !wait_for_first {
                        break;
                    }
                    if wait_for_first {
                        if Instant::now() >= deadline {
                            eprintln!(
                                "[dbg][enc] drain phase={phase} frame={frame_idx} TIMEOUT 3s got={got} pkts={pkt_count} elapsed={}ms",
                                t.elapsed().as_millis()
                            );
                            return Err(ffmpeg::Error::Other {
                                errno: ffmpeg::util::error::EAGAIN,
                            });
                        }
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    break;
                }
                Err(ffmpeg::Error::Eof) => {
                    eprintln!("[dbg][enc] drain phase={phase} frame={frame_idx} EOF");
                    break;
                }
                Err(e) => {
                    eprintln!("[dbg][enc] drain phase={phase} frame={frame_idx} ERR {e}");
                    return Err(e);
                }
            }
        }

        if self.streaming {
            eprintln!(
                "[dbg][enc] drain phase={phase} frame={frame_idx} done got={got} pkts={pkt_count} +{}ms",
                t.elapsed().as_millis()
            );
        }
        Ok(())
    }

    fn emit_packet_copy(&mut self, packet: &mut Packet) -> Result<(), ffmpeg::Error> {
        let mut owned = Packet::empty();
        unsafe {
            let ret = sys::av_packet_ref(owned.as_mut_ptr(), packet.as_mut_ptr());
            if ret < 0 {
                return Err(ffmpeg::Error::from(ret));
            }
            sys::av_packet_unref(packet.as_mut_ptr());
        }
        if self.streaming && !should_write_h264_packet(&owned) {
            log_streaming_packet((self.write_log_count + 1) as usize, &owned, true);
            unsafe {
                sys::av_packet_unref(owned.as_mut_ptr());
            }
            return Ok(());
        }
        let force_gop = self.pending_force_key;
        ensure_h264_key_flag(&mut owned, force_gop);
        if self.streaming && force_gop {
            eprintln!(
                "[dbg][rtsp] GOP pkt size={} key={} {}",
                owned.size(),
                owned.is_key(),
                describe_h264_packet(&owned)
            );
            if !owned.is_key() {
                eprintln!("[dbg][rtsp] WARN GOP 帧无 IDR/KEY，WebRTC 订阅者可能黑屏");
            }
        }
        if self.streaming && !self.first_packet_logged {
            self.first_packet_logged = true;
        }
        let pkt_seq = (self.write_log_count + 1) as usize;
        log_streaming_packet(pkt_seq, &owned, false);
        write_packet(
            &mut self.octx,
            &mut owned,
            self.stream_index,
            self.time_base,
            self.streaming,
        )?;
        if self.streaming {
            self.write_log_count += 1;
            if self.write_log_count <= 3 {
                log_avio_pos(&self.octx, &format!("after write_packet #{}", self.write_log_count));
            }
        }
        unsafe {
            sys::av_packet_unref(owned.as_mut_ptr());
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), ffmpeg::Error> {
        self.encoder.send_eof()?;
        self.drain_packets(false, self.frame_index, "finish")?;
        self.octx.write_trailer()?;
        Ok(())
    }
}

fn encoder_candidates(vendor: GpuVendor, override_codec: Option<&str>) -> Vec<String> {
    if let Some(name) = override_codec {
        return vec![normalize_codec_name(name).to_string()];
    }

    let mut out = Vec::new();
    for &name in vendor.h264_encoder_candidates() {
        out.push(name.to_string());
    }
    for &name in ALL_H264_ENCODERS {
        let s = name.to_string();
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

fn normalize_codec_name(name: &str) -> &str {
    match name {
        "amf" | "h264_amf" => "h264_amf",
        "nvenc" | "h264_nvenc" => "h264_nvenc",
        "mf" | "h264_mf" => "h264_mf",
        other => other,
    }
}

fn encoder_options(codec_name: &str, streaming: bool, _framerate: u32) -> Dictionary<'static> {
    let mut opts = Dictionary::new();
    if codec_name.ends_with("_mf") {
        opts.set("hw_encoding", "1");
        opts.set("scenario", "display_remoting");
    } else if codec_name.ends_with("_amf") {
        opts.set("quality", "speed");
        opts.set("usage", "lowlatency");
        opts.set("rc", "cbr");
    } else if codec_name.ends_with("_nvenc") {
        opts.set("preset", "p4");
        opts.set("tune", "ll");
        opts.set("delay", "0");
    }
    if streaming {
        opts.set("g", &STREAMING_GOP.to_string());
        opts.set("bf", "0");
        opts.set("repeat_headers", "1");
        if codec_name.ends_with("_amf") {
            opts.set("async_depth", "1");
            opts.set("header_insertion_mode", "idr");
            opts.set("preencode", "0");
            // I 帧必须产出 IDR(5)，否则 WebRTC 无法起播（日志曾全是 1:slc）
            opts.set("forced_idr", "1");
            opts.set("profile", "main");
        } else if codec_name.ends_with("_nvenc") {
            opts.set("rc-lookahead", "0");
            opts.set("async_depth", "1");
            opts.set("profile", "baseline");
        }
        // h264_mf 不设 profile（字符串 baseline/main 均可能报错）
    }
    opts
}

fn log_encoder_streaming_flags(encoder: &encoder::Video) {
    unsafe {
        let ctx = encoder.as_ptr();
        if ctx.is_null() {
            return;
        }
        let flags = (*ctx).flags;
        let global_header = (flags & sys::AV_CODEC_FLAG_GLOBAL_HEADER as i32) != 0;
        eprintln!(
            "[dbg][rtsp] encoder flags=0x{flags:x} GLOBAL_HEADER={global_header} extradata_size={} profile={} level={}",
            (*ctx).extradata_size,
            (*ctx).profile,
            (*ctx).level
        );
        if (*ctx).extradata_size > 0 && !(*ctx).extradata.is_null() {
            let ed = std::slice::from_raw_parts((*ctx).extradata, (*ctx).extradata_size as usize);
            log_extradata("[dbg][rtsp] encoder extradata", ed);
        }
    }
}

fn log_muxer_output(octx: &format::context::Output) {
    unsafe {
        let ctx = octx.as_ptr();
        if ctx.is_null() {
            eprintln!("[dbg][rtsp] muxer octx null");
            return;
        }
        let ofmt = (*ctx).oformat;
        let fmt_name = if ofmt.is_null() {
            "?".to_string()
        } else {
            std::ffi::CStr::from_ptr((*ofmt).name)
                .to_string_lossy()
                .into_owned()
        };
        let url = if (*ctx).url.is_null() {
            "?".to_string()
        } else {
            std::ffi::CStr::from_ptr((*ctx).url)
                .to_string_lossy()
                .into_owned()
        };
        eprintln!("[dbg][rtsp] muxer ofmt={fmt_name} url={url}");
    }
}

fn log_packet_prefix(packet: &Packet) {
    unsafe {
        let p = packet.as_ptr();
        if p.is_null() || (*p).size < 4 {
            return;
        }
        let data = (*p).data;
        if data.is_null() {
            return;
        }
        eprintln!(
            "[dbg][mux] pkt prefix {:02x} {:02x} {:02x} {:02x} (AVCC=len prefix, AnnexB=00 00 00 01)",
            *data,
            *data.add(1),
            *data.add(2),
            *data.add(3)
        );
    }
}

fn log_stream_extradata(encoder: &encoder::Video, label: &str) {
    unsafe {
        let ctx = encoder.as_ptr();
        if ctx.is_null() {
            eprintln!("[dbg][mux] {label}: encoder ctx null");
            return;
        }
        eprintln!(
            "[dbg][mux] {label}: extradata_size={} width={} height={} pix_fmt={:?}",
            (*ctx).extradata_size,
            (*ctx).width,
            (*ctx).height,
            (*ctx).pix_fmt
        );
    }
}

fn log_avio_pos(octx: &format::context::Output, label: &str) {
    unsafe {
        let ctx = octx.as_ptr();
        if ctx.is_null() {
            eprintln!("[dbg][mux] {label}: octx null");
            return;
        }
        let pb = (*ctx).pb;
        if pb.is_null() {
            eprintln!("[dbg][mux] {label}: pb=null（未连接 IO？）");
            return;
        }
        let bytes_written = (*pb).bytes_written;
        let pos = (*pb).pos;
        eprintln!("[dbg][mux] {label}: avio pos={pos} bytes_written={bytes_written}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::d3d11::GpuVendor;

    #[test]
    fn amd_prefers_amf() {
        let c = encoder_candidates(GpuVendor::Amd, None);
        assert_eq!(c[0], "h264_amf");
    }
}
