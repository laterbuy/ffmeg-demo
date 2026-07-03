use std::env;
use std::path::PathBuf;

use ffmpeg_demo::capture::{CaptureConfig, CaptureTarget};
use ffmpeg_demo::pipeline::{CapturePipeline, PipelineConfig};
use ffmpeg_demo::sources::{format_sources, list_sources, ListSourcesOptions};
use ffmpeg_next as ffmpeg;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    ffmpeg::init()?;
    ffmpeg::log::set_level(ffmpeg::log::Level::Info);

    if let Some(opts) = parse_list_sources_only()? {
        let sources = list_sources(&opts)?;
        println!("{}", format_sources(&sources));
        return Ok(());
    }

    let (capture, output, max_frames, codec_name) = parse_args()?;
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

/// 若仅列出采集源，返回 `ListSourcesOptions`。
fn parse_list_sources_only() -> Result<Option<ListSourcesOptions>, String> {
    let args: Vec<String> = env::args().collect();
    if !args.iter().any(|a| a == "--list-sources" || a == "--list") {
        return Ok(None);
    }

    let mut opts = ListSourcesOptions::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--list-sources" | "--list" => {}
            #[cfg(target_os = "linux")]
            "--display" | "-d" => {
                i += 1;
                let d = args.get(i).ok_or("--display 需要参数")?;
                opts = opts.display(d.clone());
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other if other.starts_with('-') => {
                return Err(format!("未知参数: {other}（使用 --help 查看用法）"));
            }
            _ => {}
        }
        i += 1;
    }
    Ok(Some(opts))
}

fn parse_args() -> Result<(CaptureConfig, PathBuf, u64, Option<String>), String> {
    let args: Vec<String> = env::args().collect();
    let mut monitor: Option<u32> = Some(0);
    let mut hwnd: Option<u64> = None;
    let mut max_framerate = 30u32;
    let mut max_frames = 60u64;
    let mut output = PathBuf::from("output.h264");
    let mut codec_name: Option<String> = None;
    #[cfg(target_os = "linux")]
    let mut display = env::var("DISPLAY").unwrap_or_else(|_| ":0".into());

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--list-sources" | "--list" => {
                return Err("请单独使用 --list-sources，勿与其它采集参数混用".into());
            }
            "--monitor" | "-m" => {
                monitor = Some(parse_u32(&args, &mut i, "monitor")?);
            }
            "--desktop" => {
                // 桌面采集等同显示器 0
                monitor = Some(0);
                hwnd = None;
            }
            "--hwnd" => {
                hwnd = Some(parse_hwnd(&next_arg(&args, &mut i, "hwnd")?)?);
                monitor = None;
            }
            #[cfg(target_os = "linux")]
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
            "--codec" | "-c" => {
                codec_name = Some(next_arg(&args, &mut i, "codec")?);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other => return Err(format!("未知参数: {other}（使用 --help 查看用法）")),
        }
        i += 1;
    }

    let target = if let Some(h) = hwnd {
        CaptureTarget::Window(h)
    } else {
        CaptureTarget::Monitor(monitor.unwrap_or(0))
    };

    let capture = CaptureConfig {
        target,
        max_framerate,
        #[cfg(target_os = "linux")]
        display,
    };

    Ok((capture, output, max_frames, codec_name))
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

Windows 零拷贝：gfxcapture → BGRA→NV12 → H.264 裸流

采集目标（默认：显示器 0，即整屏/桌面）:
  -m, --monitor IDX       捕获指定显示器
      --desktop           同 --monitor 0
      --hwnd HANDLE       捕获窗口（HWND）
      --list-sources      列出所有可采集的显示器与窗口

其它:
  -f, --fps N             最大采集帧率（默认 30）
  -n, --frames N          编码帧数（默认 60）
  -o, --output PATH       输出 .h264 路径（默认 output.h264）
  -c, --codec NAME        amf / nvenc / mf（默认按 GPU 自动选择）
  -h, --help              显示帮助

编码器: AMD→h264_amf  NVIDIA→h264_nvenc  Intel→h264_mf
"#
    );
}

#[cfg(target_os = "linux")]
fn print_help_linux() {
    eprintln!(
        r#"用法: ffmpeg-demo [选项]

Linux X11：x11grab 采集 + 独立 H.264 编码（YUV420P）

采集目标（默认：显示器 0，即整屏/桌面）:
  -d, --display DISP      X11 DISPLAY（默认 $DISPLAY 或 :0）
  -m, --monitor IDX       显示器索引（XRandR，0 起）
      --desktop           同 --monitor 0
      --hwnd ID           X11 窗口 ID（十进制或 0x 十六进制）
      --list-sources      列出所有可采集的显示器与窗口

其它:
  -f, --fps N             采集帧率（默认 30）
  -n, --frames N          编码帧数（默认 60）
  -o, --output PATH       输出 .h264 路径
  -c, --codec NAME        vaapi / nvenc / x264
  -h, --help              显示帮助

示例:
  ffmpeg-demo --list-sources
  ffmpeg-demo -m 1
  ffmpeg-demo --hwnd 0x3600008
"#
    );
}
