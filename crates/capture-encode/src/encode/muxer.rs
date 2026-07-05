use std::ffi::CString;
use std::path::PathBuf;

use ffmpeg_next as ffmpeg;
use ffmpeg::{format, format::context::Output, Dictionary, Packet, Rational};
use ffmpeg::packet::{Mut, Ref};
use ffmpeg_sys_next as sys;

/// 编码器输出目标：裸 H.264 文件或 RTMP/FLV 推流。
#[derive(Debug, Clone)]
pub enum MuxerDestination {
    RawH264(PathBuf),
    RtmpFlv(String),
}

impl MuxerDestination {
    pub fn raw_h264(path: impl Into<PathBuf>) -> Self {
        Self::RawH264(path.into())
    }

    pub fn rtmp(url: impl Into<String>) -> Self {
        Self::RtmpFlv(url.into())
    }

    pub fn is_streaming(&self) -> bool {
        matches!(self, Self::RtmpFlv(_))
    }

    pub fn open_output(&self) -> Result<format::context::Output, ffmpeg::Error> {
        match self {
            Self::RawH264(path) => format::output_as(path, "h264"),
            Self::RtmpFlv(url) => open_streaming_output_deferred(url),
        }
    }

    pub fn muxer_header_options(&self) -> Dictionary<'static> {
        Dictionary::new()
    }

    pub fn write_header(&self, octx: &mut format::context::Output) -> Result<(), ffmpeg::Error> {
        if self.is_streaming() {
            let mut opts = Dictionary::new();
            if let Some(url) = streaming_url(octx) {
                if url.starts_with("rtsp://") {
                    opts.set("rtsp_transport", "tcp");
                } else if url.starts_with("rtmp://") {
                    opts.set("rtmp_live", "live");
                }
            }
            let _ = octx.write_header_with(opts)?;
        } else {
            octx.write_header()?;
        }
        Ok(())
    }
}

fn streaming_url(octx: &Output) -> Option<String> {
    unsafe {
        let ctx = octx.as_ptr();
        if ctx.is_null() || (*ctx).url.is_null() {
            return None;
        }
        Some(
            std::ffi::CStr::from_ptr((*ctx).url)
                .to_string_lossy()
                .into_owned(),
        )
    }
}

fn streaming_format_name(url: &str) -> &'static str {
    if url.starts_with("rtsp://") {
        "rtsp"
    } else {
        "flv"
    }
}

/// 推流：只 alloc 上下文；avio 在 add_stream 之后由 write_header 打开（ffmpeg-next output_as 会过早 avio_open）。
fn open_streaming_output_deferred(url: &str) -> Result<Output, ffmpeg::Error> {
    unsafe {
        let mut ctx = std::ptr::null_mut();
        let path = CString::new(url).map_err(|_| ffmpeg::Error::InvalidData)?;
        let format = CString::new(streaming_format_name(url)).unwrap();
        let ret = sys::avformat_alloc_output_context2(
            &mut ctx,
            std::ptr::null_mut(),
            format.as_ptr(),
            path.as_ptr(),
        );
        if ret < 0 {
            return Err(ffmpeg::Error::from(ret));
        }
        Ok(Output::wrap(ctx))
    }
}

pub fn configure_video_stream(
    stream: &mut format::stream::StreamMut,
    encoder: &ffmpeg::encoder::Video,
    framerate: u32,
) {
    let tb = Rational::new(1, framerate as i32);
    stream.set_time_base(tb);
    stream.set_avg_frame_rate(Rational::new(framerate as i32, 1));
    stream.set_parameters(encoder);
}

/// 硬编 encoder 的 codecpar 会带上 pix_fmt=D3D11，FLV/RTMP muxer 无法据此封装 AVCC，需修正。
pub fn patch_codecpar_for_flv(octx: &format::context::Output, stream_index: usize) {
    unsafe {
        let ctx = octx.as_ptr();
        if ctx.is_null() {
            return;
        }
        let streams = (*ctx).streams;
        if streams.is_null() {
            return;
        }
        let st = *streams.add(stream_index);
        if st.is_null() {
            return;
        }
        let par = (*st).codecpar;
        if par.is_null() {
            return;
        }

        (*par).format = sys::AVPixelFormat::AV_PIX_FMT_YUV420P as i32;

        let ofmt = (*ctx).oformat;
        let fmt_name = if ofmt.is_null() {
            "?".to_string()
        } else {
            std::ffi::CStr::from_ptr((*ofmt).name)
                .to_string_lossy()
                .into_owned()
        };
        if !ofmt.is_null() && fmt_name == "flv" && !(*ofmt).codec_tag.is_null() {
            let tag = sys::av_codec_get_tag(
                (*ofmt).codec_tag,
                sys::AVCodecID::AV_CODEC_ID_H264,
            );
            if tag != 0 {
                (*par).codec_tag = tag;
            }
        }

        eprintln!(
            "[dbg][mux] patched codecpar ofmt={} format={} codec_tag={} extradata_size={}",
            fmt_name,
            (*par).format,
            (*par).codec_tag,
            (*par).extradata_size
        );
    }
}

/// h264_amf 等硬编常不置 `AV_PKT_FLAG_KEY`；MediaMTX WebRTC 依赖该标志向新订阅者发 IDR。
pub fn fix_h264_key_flag(packet: &mut Packet) {
    if packet.is_key() {
        return;
    }
    if h264_packet_contains_idr(packet) {
        force_packet_key_flag(packet);
    }
}

/// 推流写包前：仅当包内确有 IDR 时补 KEY 标志。
pub fn ensure_h264_key_flag(packet: &mut Packet, _force_gop: bool) {
    fix_h264_key_flag(packet);
}

pub fn force_packet_key_flag(packet: &mut Packet) {
    unsafe {
        let p = packet.as_mut_ptr();
        if !p.is_null() {
            (*p).flags |= sys::AV_PKT_FLAG_KEY as i32;
        }
    }
}

/// 跳过仅含 SPS/PPS/AUD 的配置包（无 slice/IDR，WebRTC 无法解码）。
pub fn should_write_h264_packet(packet: &Packet) -> bool {
    !h264_packet_is_config_only(packet)
}

fn h264_packet_is_config_only(packet: &Packet) -> bool {
    unsafe {
        let p = packet.as_ptr();
        if p.is_null() || (*p).size <= 0 || (*p).data.is_null() {
            return true;
        }
        let data = std::slice::from_raw_parts((*p).data, (*p).size as usize);
        h264_slice_is_config_only(data)
    }
}

fn h264_slice_is_config_only(data: &[u8]) -> bool {
    let nals = collect_h264_nals(data);
    !nals.iter().any(|nal| {
        let t = nal[0] & 0x1F;
        t == 1 || t == 5
    })
}

fn h264_packet_contains_idr(packet: &Packet) -> bool {
    unsafe {
        let p = packet.as_ptr();
        if p.is_null() || (*p).size <= 0 || (*p).data.is_null() {
            return false;
        }
        let data = std::slice::from_raw_parts((*p).data, (*p).size as usize);
        h264_slice_contains_idr(data)
    }
}

fn h264_slice_contains_idr(data: &[u8]) -> bool {
    if collect_h264_nals(data)
        .iter()
        .any(|nal| !nal.is_empty() && (nal[0] & 0x1F) == 5)
    {
        return true;
    }
    scan_annex_b_idr(data)
}

fn scan_annex_b_idr(data: &[u8]) -> bool {
    let mut i = 0usize;
    while i + 4 < data.len() {
        let nal_idx = if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            i + 3
        } else if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 0 && data[i + 3] == 1 {
            i + 4
        } else {
            i += 1;
            continue;
        };
        if nal_idx < data.len() && (data[nal_idx] & 0x1F) == 5 {
            return true;
        }
        i = nal_idx;
    }
    false
}

fn collect_h264_nals(data: &[u8]) -> Vec<&[u8]> {
    if let Some(nals) = collect_avcc_nals(data) {
        return nals;
    }
    collect_annex_b_nals(data)
}

fn collect_avcc_nals(data: &[u8]) -> Option<Vec<&[u8]>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 4 <= data.len() {
        let len = u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        if len == 0 || i + 4 + len > data.len() {
            break;
        }
        out.push(&data[i + 4..i + 4 + len]);
        i += 4 + len;
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn collect_annex_b_nals(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 3 < data.len() {
        let (sc_len, nal_start) = if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            (3usize, i + 3)
        } else if i + 3 < data.len()
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            (4usize, i + 4)
        } else {
            i += 1;
            continue;
        };
        let mut j = nal_start;
        while j + 3 < data.len() {
            if (data[j] == 0 && data[j + 1] == 0 && data[j + 2] == 1)
                || (j + 3 < data.len()
                    && data[j] == 0
                    && data[j + 1] == 0
                    && data[j + 2] == 0
                    && data[j + 3] == 1)
            {
                break;
            }
            j += 1;
        }
        if nal_start < data.len() {
            out.push(&data[nal_start..j.min(data.len())]);
        }
        i = nal_start.max(i + sc_len);
    }
    out
}

pub fn write_packet(
    octx: &mut format::context::Output,
    packet: &mut Packet,
    stream_index: usize,
    enc_time_base: Rational,
    flush: bool,
) -> Result<(), ffmpeg::Error> {
    fix_h264_key_flag(packet);
    let stream_tb = octx
        .stream(stream_index)
        .ok_or(ffmpeg::Error::InvalidData)?
        .time_base();
    packet.set_stream(stream_index);
    packet.rescale_ts(enc_time_base, stream_tb);
    packet.write_interleaved(octx)?;
    if flush {
        flush_output(octx);
    }
    Ok(())
}

fn h264_packet_bytes(packet: &Packet) -> Option<&[u8]> {
    unsafe {
        let p = packet.as_ptr();
        if p.is_null() || (*p).size <= 0 || (*p).data.is_null() {
            return None;
        }
        Some(std::slice::from_raw_parts((*p).data, (*p).size as usize))
    }
}

fn packet_bitstream_format(data: &[u8]) -> &'static str {
    if data.len() >= 4 && data[0] == 0 && data[1] == 0 && (data[2] == 1 || (data[2] == 0 && data[3] == 1)) {
        "annexb"
    } else if collect_avcc_nals(data).is_some() {
        "avcc"
    } else {
        "unknown"
    }
}

fn nal_type_label(nal: &[u8]) -> String {
    if nal.is_empty() {
        return "?".into();
    }
    let t = nal[0] & 0x1F;
    let name = match t {
        1 => "slc",
        5 => "idr",
        6 => "sei",
        7 => "sps",
        8 => "pps",
        9 => "aud",
        _ => return format!("nal{t}"),
    };
    format!("{t}:{name}")
}

/// 描述 H.264 包内 NAL 组成（诊断用，不做修复）。
pub fn describe_h264_packet(packet: &Packet) -> String {
    let Some(data) = h264_packet_bytes(packet) else {
        return "empty".into();
    };
    let fmt = packet_bitstream_format(data);
    let nals = collect_h264_nals(data);
    let nal_desc: Vec<String> = nals.iter().map(|n| nal_type_label(n)).collect();
    format!("fmt={fmt} nals=[{}]", nal_desc.join(","))
}

pub fn log_extradata(label: &str, data: &[u8]) {
    let show = data.len().min(24);
    let hex: Vec<String> = data[..show].iter().map(|b| format!("{b:02x}")).collect();
    eprintln!("{label} len={} hex={}{}", data.len(), hex.join(" "), if data.len() > show { " …" } else { "" });
}

/// 推流写包诊断：前 50 包全量，之后每 100 包；skip 前 20 包全量。
pub fn log_streaming_packet(seq: usize, packet: &Packet, skipped: bool) {
    let verbose = if skipped { seq <= 20 } else { seq <= 50 || seq % 100 == 0 };
    if !verbose {
        return;
    }
    let action = if skipped { "SKIP" } else { "WRITE" };
    eprintln!(
        "[dbg][rtsp] pkt#{seq:04} {action} size={} key={} pts={:?} {}",
        packet.size(),
        packet.is_key(),
        packet.pts(),
        describe_h264_packet(packet)
    );
}

fn flush_output(octx: &mut format::context::Output) {
    unsafe {
        let ctx = octx.as_mut_ptr();
        if !ctx.is_null() {
            let pb = (*ctx).pb;
            if !pb.is_null() {
                let _ = sys::avio_flush(pb);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_annex_b_idr() {
        let data = [0, 0, 0, 1, 0x65, 0x88, 0x00];
        assert!(h264_slice_contains_idr(&data));
    }

    #[test]
    fn detects_avcc_idr() {
        let data = [0, 0, 0, 3, 0x65, 0x88, 0x00];
        assert!(h264_slice_contains_idr(&data));
    }

    #[test]
    fn config_only_sps_pps() {
        let data = [
            0, 0, 0, 1, 0x67, 0x42, 0, 0, 0, 0, 0, 1, 0x68, 0xce, 0x38, 0x80,
        ];
        assert!(h264_slice_is_config_only(&data));
    }
}
