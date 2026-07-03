//! 接口 2 示例：按源 ID 采集若干帧（不编码）。
//!
//! ```powershell
//! cargo run --example 02_capture
//! cargo run --example 02_capture -- --monitor 0 --frames 10
//! cargo run --example 02_capture -- --hwnd 0x860BF0 --frames 5
//! ```

use capture_encode::api::{
    init, list_all, CaptureOptions, CaptureSourceKind, Capturer, ListSourcesOptions, SourceRef,
};
use ffmpeg_next as ffmpeg;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    init()?;
    ffmpeg::log::set_level(ffmpeg::log::Level::Info);

    let (source, frames, fps) = parse_args()?;
    eprintln!(
        "采集 {}，帧数={frames} fps={fps}",
        match source.kind {
            CaptureSourceKind::Monitor => format!("显示器 {}", source.id),
            CaptureSourceKind::Window => format!("窗口 {}", source.id_hex()),
        }
    );

    let mut capturer = Capturer::open(source, CaptureOptions::new().framerate(fps))?;
    let mut frame = ffmpeg::frame::Video::empty();

    for i in 0..frames {
        capturer.read_frame(&mut frame)?;
        if i == 0 || i % 30 == 0 {
            eprintln!(
                "[frame {i}] {}x{} fmt={:?} pts={:?}",
                frame.width(),
                frame.height(),
                frame.format(),
                frame.pts()
            );
        }
    }

    eprintln!("共采集 {} 帧", capturer.frames_read());
    Ok(())
}

fn parse_args() -> Result<(SourceRef, u64, u32), String> {
    let args: Vec<String> = std::env::args().collect();
    let mut monitor: Option<u64> = None;
    let mut hwnd: Option<u64> = None;
    let mut frames = 5u64;
    let mut fps = 30u32;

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
        let first = all
            .monitors
            .first()
            .ok_or("没有可用显示器，请 --monitor 或 --hwnd")?;
        SourceRef::from_parts(CaptureSourceKind::Monitor, first.id)
    };

    Ok((source, frames, fps))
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
    eprintln!(
        r#"用法: 02_capture [选项]

  --desktop           同 --monitor 0
  -m, --monitor IDX   显示器索引（默认：第一个可用显示器）
      --hwnd ID       窗口 ID（十进制或 0x）
  -n, --frames N      采集帧数（默认 5）
  -f, --fps N         帧率（默认 30）
"#
    );
}
