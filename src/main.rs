use std::env;
use std::path::PathBuf;

use ffmpeg_demo::api::{
    format_classified, init, list_all, CaptureOptions, Capturer, EncodeOptions, H264Encoder,
    ListSourcesOptions, SourceKind, SourceRef,
};
use ffmpeg_next as ffmpeg;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    init()?;
    ffmpeg::log::set_level(ffmpeg::log::Level::Info);

    if env::args().any(|a| a == "--list-sources" || a == "--list") {
        return run_list_sources();
    }

    #[cfg(windows)]
    return run_windows_pipeline();

    #[cfg(target_os = "linux")]
    {
        run_capture_encode()?;
        Ok(())
    }
}

fn run_list_sources() -> Result<(), Box<dyn std::error::Error>> {
    let opts = parse_list_sources_opts()?;
    let sources = list_all(&opts)?;
    println!("{}", format_classified(&sources));
    Ok(())
}

fn parse_list_sources_opts() -> Result<ListSourcesOptions, String> {
    let args: Vec<String> = env::args().collect();
    let mut opts = ListSourcesOptions::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--list-sources" | "--list" => {}
            #[cfg(target_os = "linux")]
            "--display" | "-d" => {
                i += 1;
                opts = opts.display(
                    args.get(i)
                        .ok_or("--display 需要参数")?
                        .clone(),
                );
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other if other.starts_with('-') => {
                return Err(format!("未知参数: {other}"));
            }
            _ => {}
        }
        i += 1;
    }
    Ok(opts)
}

#[cfg(target_os = "linux")]
fn run_capture_encode() -> Result<(), Box<dyn std::error::Error>> {
    let (source, output, max_frames, fps, display) = parse_run_args()?;
    eprintln!(
        "[capture] {} @ {}fps",
        match source.kind {
            SourceKind::Monitor => format!("显示器 {}", source.id),
            SourceKind::Window => format!("窗口 {}", source.id_hex()),
        },
        fps
    );

    let mut cap_opts = CaptureOptions::new().framerate(fps);
    cap_opts = cap_opts.display(display);

    let mut capturer = Capturer::open(source, cap_opts)?;
    let mut frame = ffmpeg::frame::Video::empty();
    let mut encoder: Option<H264Encoder> = None;
    let mut count = 0u64;

    while count < max_frames {
        capturer.read_frame(&mut frame)?;

        if encoder.is_none() {
            let enc = H264Encoder::open(EncodeOptions::from_frame(&output, &frame, fps))?;
            eprintln!("[encode] {}", capturer.describe());
            encoder = Some(enc);
        }

        if count == 0 || count % 30 == 0 {
            eprintln!(
                "[frame {count}] {}x{} fmt={:?}",
                frame.width(),
                frame.height(),
                frame.format()
            );
        }

        encoder.as_mut().unwrap().encode_frame(&mut frame)?;
        count += 1;
    }

    if let Some(enc) = encoder {
        eprintln!("使用编码器: {}", enc.codec_name());
        enc.finish()?;
    }

    println!("已编码 {count} 帧到 {}", output.display());
    Ok(())
}

#[cfg(target_os = "linux")]
fn parse_run_args() -> Result<(SourceRef, PathBuf, u64, u32, String), String> {
    let args: Vec<String> = env::args().collect();
    let mut monitor: Option<u32> = Some(0);
    let mut hwnd: Option<u64> = None;
    let mut max_framerate = 30u32;
    let mut max_frames = 60u64;
    let mut output = PathBuf::from("output.h264");
    let mut display = env::var("DISPLAY").unwrap_or_else(|_| ":0".into());

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--list-sources" | "--list" => {
                return Err("请单独使用 --list-sources".into());
            }
            "--monitor" | "-m" => {
                monitor = Some(parse_u32(&args, &mut i, "monitor")?);
                hwnd = None;
            }
            "--desktop" => {
                monitor = Some(0);
                hwnd = None;
            }
            "--hwnd" => {
                hwnd = Some(parse_hwnd(&next_arg(&args, &mut i, "hwnd")?)?);
                monitor = None;
            }
            "--display" | "-d" => {
                display = next_arg(&args, &mut i, "display")?;
            }
            "--fps" | "-f" => {
                max_framerate = parse_u32(&args, &mut i, "fps")?;
            }
            "--frames" | "-n" => {
                max_frames = parse_u64(&args, &mut i, "frames")?;
            }
            "--output" | "-o" => {
                output = PathBuf::from(next_arg(&args, &mut i, "output")?);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other => return Err(format!("未知参数: {other}（使用 --help 查看用法）")),
        }
        i += 1;
    }

    let source = if let Some(h) = hwnd {
        SourceRef::window(h)
    } else {
        SourceRef::monitor(monitor.unwrap_or(0) as u64)
    };

    Ok((source, output, max_frames, max_framerate, display))
}

#[cfg(windows)]
fn run_windows_pipeline() -> Result<(), Box<dyn std::error::Error>> {
    use ffmpeg_demo::capture::{CaptureConfig, CaptureTarget};
    use ffmpeg_demo::pipeline::{CapturePipeline, PipelineConfig};

    let (capture, output, max_frames, codec_name) = parse_windows_args()?;
    eprintln!("[capture] {}", capture.describe());

    let config = PipelineConfig {
        capture,
        output: output.clone(),
        max_frames: Some(max_frames),
        codec_name,
    };

    let mut pipeline = CapturePipeline::new(config)?;
    println!("Pipeline:\n{}", pipeline.filter_dump());

    let written = pipeline.run()?;
    println!("已编码 {written} 帧到 {}", output.display());
    Ok(())
}

#[cfg(windows)]
fn parse_windows_args() -> Result<(ffmpeg_demo::capture::CaptureConfig, PathBuf, u64, Option<String>), String> {
    use ffmpeg_demo::capture::{CaptureConfig, CaptureTarget};
    let args: Vec<String> = env::args().collect();
    let mut monitor: Option<u32> = Some(0);
    let mut hwnd: Option<u64> = None;
    let mut max_framerate = 30u32;
    let mut max_frames = 60u64;
    let mut output = PathBuf::from("output.h264");
    let mut codec_name: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--monitor" | "-m" => monitor = Some(parse_u32(&args, &mut i, "monitor")?),
            "--desktop" => {
                monitor = Some(0);
                hwnd = None;
            }
            "--hwnd" => {
                hwnd = Some(parse_hwnd(&next_arg(&args, &mut i, "hwnd")?)?);
                monitor = None;
            }
            "--fps" | "-f" => max_framerate = parse_u32(&args, &mut i, "fps")?,
            "--frames" | "-n" => max_frames = parse_u64(&args, &mut i, "frames")?,
            "--output" | "-o" => output = PathBuf::from(next_arg(&args, &mut i, "output")?),
            "--codec" | "-c" => codec_name = Some(next_arg(&args, &mut i, "codec")?),
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other => return Err(format!("未知参数: {other}")),
        }
        i += 1;
    }

    let target = if let Some(h) = hwnd {
        CaptureTarget::Window(h)
    } else {
        CaptureTarget::Monitor(monitor.unwrap_or(0))
    };

    Ok((
        CaptureConfig {
            target,
            max_framerate,
        },
        output,
        max_frames,
        codec_name,
    ))
}

fn next_arg(args: &[String], i: &mut usize, name: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("--{name} 需要参数"))
}

fn parse_u32(args: &[String], i: &mut usize, name: &str) -> Result<u32, String> {
    next_arg(args, i, name)?
        .parse()
        .map_err(|_| format!("--{name} 需要无符号整数"))
}

fn parse_u64(args: &[String], i: &mut usize, name: &str) -> Result<u64, String> {
    next_arg(args, i, name)?
        .parse()
        .map_err(|_| format!("--{name} 需要无符号整数"))
}

fn parse_hwnd(s: &str) -> Result<u64, String> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).map_err(|_| format!("无效窗口 ID: {s}"))
    } else {
        s.parse::<u64>()
            .map_err(|_| format!("无效窗口 ID: {s}（可用十进制或 0x 前缀）"))
    }
}

fn print_help() {
    #[cfg(windows)]
    print_help_windows();
    #[cfg(target_os = "linux")]
    print_help_linux();
}

#[cfg(windows)]
fn print_help_windows() {
    eprintln!(
        r#"用法: ffmpeg-demo [选项]

  -m, --monitor IDX       显示器索引
      --hwnd HANDLE       窗口 HWND
      --list-sources      列出可采集源
  -f, --fps N             帧率（默认 30）
  -n, --frames N          帧数（默认 60）
  -o, --output PATH       输出 .h264
  -c, --codec NAME        amf / nvenc / mf
"#
    );
}

#[cfg(target_os = "linux")]
fn print_help_linux() {
    eprintln!(
        r#"用法: ffmpeg-demo [选项]

三类接口解耦：枚举源 → 采集（原生分辨率）→ 编码

  --list-sources          列出显示器 / 窗口
  -d, --display DISP      X11 DISPLAY
  -m, --monitor IDX       显示器索引（默认 0）
      --hwnd ID           窗口 ID
  -f, --fps N             帧率（默认 30）
  -n, --frames N          帧数（默认 60）
  -o, --output PATH       输出 .h264

输出: 原生分辨率（与源一致）
编码器: 自动 h264_vaapi → libx264
"#
    );
}
