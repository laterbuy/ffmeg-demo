//! 桌面采集 / 流媒体 / 远程反控 — 统一入口。

mod capture;
mod serve;

use std::env;
use std::process;

use mediamtx_service::{run_blocking as run_mediamtx, setup as setup_mediamtx};
use remote_control_server::{init_tracing, run_server, RunOptions};

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args: Vec<String> = env::args().collect();

    if args.len() < 2 {
        return serve::run(&[]);
    }

    let first = args[1].as_str();
    if first == "run" || serve::is_serve_flag(first) {
        let serve_args = if first == "run" { &args[2..] } else { &args[1..] };
        return serve::run(serve_args);
    }

    match first {
        "capture" => capture::run(&args[2..]).map_err(map_err),
        "mediamtx" => run_mediamtx_cmd(&args[2..]),
        "remote-control" => run_remote_control_cmd(&args[2..]),
        "help" | "--help" | "-h" => {
            print_root_help();
            Ok(())
        }
        other if is_subcommand(other) => {
            eprintln!("未知子命令: {other}");
            print_root_help();
            process::exit(1);
        }
        _ => capture::run(&args[1..]).map_err(map_err),
    }
}

fn map_err(e: Box<dyn std::error::Error>) -> Box<dyn std::error::Error + Send + Sync> {
    Box::new(std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
}

fn is_subcommand(s: &str) -> bool {
    matches!(s, "run" | "capture" | "mediamtx" | "remote-control")
}

fn run_mediamtx_cmd(args: &[String]) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    match args.first().map(String::as_str) {
        None | Some("start") => {
            let status = run_mediamtx()?;
            if !status.success() {
                process::exit(status.code().unwrap_or(1));
            }
        }
        Some("setup") => setup_mediamtx()?,
        Some("help") | Some("-h") | Some("--help") => print_mediamtx_help(),
        Some(other) => {
            eprintln!("未知 mediamtx 子命令: {other}");
            print_mediamtx_help();
            process::exit(1);
        }
    }
    Ok(())
}

fn run_remote_control_cmd(args: &[String]) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    init_tracing();

    let mut opts = RunOptions::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--bind" | "-b" => {
                i += 1;
                opts.bind = args.get(i).cloned().unwrap_or(opts.bind);
            }
            #[cfg(unix)]
            "--display" | "-d" => {
                i += 1;
                opts.display = args.get(i).cloned().unwrap_or(opts.display);
            }
            "--stream-url" | "-s" => {
                i += 1;
                opts.stream_url = args.get(i).cloned().unwrap_or(opts.stream_url);
            }
            #[cfg(windows)]
            "--monitor" | "-m" => {
                i += 1;
                opts.monitor_index = args
                    .get(i)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(opts.monitor_index);
            }
            "help" | "--help" | "-h" => {
                print_remote_control_help();
                return Ok(());
            }
            other if other.starts_with('-') => {
                eprintln!("未知参数: {other}");
                print_remote_control_help();
                process::exit(1);
            }
            _ => {}
        }
        i += 1;
    }

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(run_server(opts))?;
    Ok(())
}

fn print_root_help() {
    eprintln!(
        r#"ffmpeg-demo — 桌面采集 / 流媒体 / 远程反控

子命令:
  run              一键启动 MediaMTX + 远程反控（无参数时默认）
  capture          屏幕/窗口采集与 H.264 编码
  mediamtx         MediaMTX 流媒体网关（setup | start）
  remote-control   仅启动 WebSocket 反控服务

联调（推荐）:
  cargo run -p ffmpeg-demo                              # 默认 run
  cargo run -p ffmpeg-demo -- --with-stream             # 含推流（注意 cargo 需 --）
  cargo run -p ffmpeg-demo -- run --with-stream         # 同上，显式子命令

其他示例:
  ffmpeg-demo --list-sources
  ffmpeg-demo capture -m 0 -o out.h264
  ffmpeg-demo mediamtx setup

文档:
  crates/capture-encode/README.md
  crates/mediamtx-service/README.md
  crates/remote-control-server/README.md
"#
    );
}

fn print_mediamtx_help() {
    eprintln!(
        r#"用法: ffmpeg-demo mediamtx [setup|start]

  setup   下载 MediaMTX（Windows）
  start   启动 MediaMTX（默认）
"#
    );
}

fn print_remote_control_help() {
    #[cfg(unix)]
    eprintln!(
        r#"用法: ffmpeg-demo remote-control [选项]

  -b, --bind ADDR          监听地址（默认 0.0.0.0:9000）
  -d, --display DISPLAY    X11 DISPLAY
  -s, --stream-url URL     MediaMTX 播放页
"#
    );
    #[cfg(windows)]
    eprintln!(
        r#"用法: ffmpeg-demo remote-control [选项]

  -b, --bind ADDR          监听地址（默认 0.0.0.0:9000）
  -m, --monitor INDEX      显示器序号（默认 0）
  -s, --stream-url URL     MediaMTX 播放页
"#
    );
}
