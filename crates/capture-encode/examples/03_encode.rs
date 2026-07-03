//! 接口 3 示例：采集 + H.264 编码（三类接口组合调用）。
//!
//! ```powershell
//! cargo run --example 03_encode
//! cargo run --example 03_encode -- --monitor 0 -n 60 -o demo.h264
//! cargo run --example 03_encode -- --codec nvenc
//! ```

use std::path::PathBuf;

use capture_encode::api::{
    init, list_all, list_h264_codecs, CaptureOptions, CaptureSourceKind, Capturer, EncodeOptions,
    H264Encoder, ListSourcesOptions, SourceRef,
};
use ffmpeg_next as ffmpeg;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    init()?;
    ffmpeg::log::set_level(ffmpeg::log::Level::Info);

    eprintln!("可用 H.264 编码器: {}", list_h264_codecs().join(", "));

    let (source, output, frames, fps, codec) = parse_args()?;
    eprintln!(
        "源: {} → {} ({} 帧 @ {}fps)",
        describe_source(&source),
        output.display(),
        frames,
        fps
    );

    // --- 接口 2：采集 ---
    let mut capturer = Capturer::open(
        source,
        CaptureOptions::new().framerate(fps),
    )?;
    let mut frame = ffmpeg::frame::Video::empty();
    capturer.read_frame(&mut frame)?;

    let width = frame.width();
    let height = frame.height();

    // --- 接口 3：编码 ---
    let mut encode_opts = EncodeOptions::from_frame(&output, &frame, fps);
    #[cfg(windows)]
    if let Some(c) = codec {
        encode_opts = encode_opts.codec(c);
    }
    let mut encoder = H264Encoder::open(encode_opts)?;
    encoder.encode_frame(&mut frame)?;

    for _ in 1..frames {
        capturer.read_frame(&mut frame)?;
        encoder.encode_frame(&mut frame)?;
    }

    let codec_name = encoder.codec_name().to_string();
    let frames_read = capturer.frames_read();
    let out = output.display().to_string();
    encoder.finish()?;
    eprintln!(
        "完成：编码器={codec_name}，采集 {frames_read} 帧，输出 {out}"
    );
    Ok(())
}

fn describe_source(source: &SourceRef) -> String {
    match source.kind {
        CaptureSourceKind::Monitor => format!("显示器 {}", source.id),
        CaptureSourceKind::Window => format!("窗口 {}", source.id_hex()),
    }
}

fn parse_args() -> Result<(SourceRef, PathBuf, u64, u32, Option<String>), String> {
    let args: Vec<String> = std::env::args().collect();
    let mut monitor: Option<u64> = None;
    let mut hwnd: Option<u64> = None;
    let mut frames = 60u64;
    let mut fps = 30u32;
    let mut output = PathBuf::from("output.h264");
    let mut codec: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--monitor" | "-m" => {
                i += 1;
                monitor = Some(parse_u64(&args, i, "monitor")?);
            }
            "--desktop" => {
                monitor = Some(0);
            }
            "--hwnd" => {
                i += 1;
                hwnd = Some(parse_hwnd(&args[i])?);
            }
            "--frames" | "-n" => {
                i += 1;
                frames = parse_u64(&args, i, "frames")?;
            }
            "--fps" | "-f" => {
                i += 1;
                fps = parse_u64(&args, i, "fps")? as u32;
            }
            "--output" | "-o" => {
                i += 1;
                output = PathBuf::from(args.get(i).ok_or("--output 需要参数")?);
            }
            #[cfg(windows)]
            "--codec" | "-c" => {
                i += 1;
                codec = Some(args.get(i).ok_or("--codec 需要参数")?.clone());
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other if other.starts_with('-') => return Err(format!("未知参数: {other}")),
            _ => {}
        }
        i += 1;
    }

    let source = if let Some(id) = hwnd {
        SourceRef::window(id)
    } else if let Some(id) = monitor {
        SourceRef::monitor(id)
    } else {
        let all = list_all(&ListSourcesOptions::new()).map_err(|e| e.to_string())?;
        let first = all.monitors.first().ok_or("没有可用显示器")?;
        SourceRef::from_parts(CaptureSourceKind::Monitor, first.id)
    };

    Ok((source, output, frames, fps, codec))
}

fn parse_u64(args: &[String], i: usize, name: &str) -> Result<u64, String> {
    args.get(i)
        .ok_or_else(|| format!("--{name} 需要参数"))?
        .parse()
        .map_err(|_| format!("--{name} 需要无符号整数"))
}

fn parse_hwnd(s: &str) -> Result<u64, String> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).map_err(|_| format!("无效窗口 ID: {s}"))
    } else {
        s.parse().map_err(|_| format!("无效窗口 ID: {s}"))
    }
}

fn print_help() {
    #[cfg(windows)]
    eprintln!(
        r#"用法: 03_encode [选项]

  --desktop           同 --monitor 0
  -m, --monitor IDX   显示器索引
      --hwnd ID       窗口 ID
  -n, --frames N      编码帧数（默认 60）
  -f, --fps N         帧率（默认 30）
  -o, --output PATH   输出 .h264（默认 output.h264）
  -c, --codec NAME    amf / nvenc / mf
"#
    );
    #[cfg(target_os = "linux")]
    eprintln!(
        r#"用法: 03_encode [选项]

  --desktop           同 --monitor 0
  -m, --monitor IDX   显示器索引
      --hwnd ID       窗口 ID
  -n, --frames N      编码帧数（默认 60）
  -f, --fps N         帧率（默认 30）
  -o, --output PATH   输出 .h264（默认 output.h264）

编码器: 自动 h264_vaapi → libx264
"#
    );
}
