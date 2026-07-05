//! 联调栈：MediaMTX + 远程反控（+ 可选 RTMP 推流）。

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use capture_encode::api::{init as ffmpeg_init, stop_publisher, RtmpStreamOptions};
use capture_encode::capture::{CaptureConfig, CaptureTarget};
use mediamtx_service::spawn as spawn_mediamtx;
use mediamtx_service::wait_for_path;
use remote_control_server::{init_tracing, run_server, RunOptions};
use tokio::signal;

#[derive(Debug, Clone)]
pub struct ServeOptions {
    pub remote: RunOptions,
    pub with_stream: bool,
    #[cfg(windows)]
    pub monitor_idx: u32,
    #[cfg(target_os = "linux")]
    pub display: String,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            remote: RunOptions::default(),
            with_stream: false,
            #[cfg(windows)]
            monitor_idx: 0,
            #[cfg(target_os = "linux")]
            display: std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into()),
        }
    }
}

pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let opts = parse_serve_options(args)?;
    print_banner(&opts);

    init_tracing();
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(run_stack(opts))
}

async fn run_stack(opts: ServeOptions) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut mediamtx = spawn_mediamtx()?;
    tokio::time::sleep(Duration::from_millis(500)).await;

    let mut stream = if opts.with_stream {
        Some(spawn_rtmp_stream(&opts)?)
    } else {
        None
    };

    if opts.with_stream {
        eprintln!("[stack] 等待推流就绪（desktop）…");
        let wait = tokio::task::spawn_blocking(|| {
            wait_for_path("desktop", Duration::from_secs(30))
        })
        .await;
        match wait {
            Ok(Ok(())) => eprintln!("[stack] 推流已就绪（首帧码流已确认）"),
            Ok(Err(e)) => eprintln!("[stack] 警告: {e}，控制页可能暂时无画面"),
            Err(e) => eprintln!("[stack] 警告: 等待推流任务失败: {e}"),
        }
    } else {
        tokio::time::sleep(Duration::from_millis(600)).await;
    }

    eprintln!("[stack] 反控服务启动中 …");
    let remote = opts.remote.clone();
    eprintln!("[stack] 可以打开控制页: http://{}/", remote.bind);

    tokio::select! {
        res = run_server(remote) => {
            if let Err(e) = res {
                eprintln!("[stack] 反控服务退出: {e}");
            }
        }
        _ = signal::ctrl_c() => {
            eprintln!("\n[stack] 收到 Ctrl+C，正在停止 …");
        }
    }

    stop_rtmp_stream(&mut stream);
    kill_and_wait(&mut mediamtx, "MediaMTX");
    Ok(())
}

struct RtmpStreamHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

fn spawn_rtmp_stream(opts: &ServeOptions) -> Result<RtmpStreamHandle, Box<dyn std::error::Error + Send + Sync>> {
    let publish_url = "rtsp://127.0.0.1:8554/desktop".to_string();

    eprintln!("[stack] 启动硬编 RTSP 推流（d3d11/nv12）→ {publish_url}");

    #[cfg(windows)]
    let stream_opts = RtmpStreamOptions::new(
        publish_url,
        CaptureConfig {
            target: CaptureTarget::Monitor(opts.monitor_idx),
            max_framerate: 30,
        },
    );

    #[cfg(target_os = "linux")]
    let stream_opts = RtmpStreamOptions::new(
        publish_url,
        CaptureConfig {
            target: CaptureTarget::Monitor(0),
            max_framerate: 30,
            display: opts.display.clone(),
        },
    );

    ffmpeg_init()?;
    let (thread, stop) = capture_encode::api::RtmpPublisher::spawn_thread(stream_opts)?;
    Ok(RtmpStreamHandle {
        stop,
        thread: Some(thread),
    })
}

fn stop_rtmp_stream(stream: &mut Option<RtmpStreamHandle>) {
    if let Some(handle) = stream.take() {
        if let Some(thread) = handle.thread {
            stop_publisher(&handle.stop, thread);
            eprintln!("[stack] 已停止 RTMP 推流");
        }
    }
}

fn kill_and_wait(child: &mut std::process::Child, label: &str) {
    let _ = child.kill();
    let _ = child.wait();
    eprintln!("[stack] 已停止 {label}");
}

fn parse_serve_options(args: &[String]) -> Result<ServeOptions, String> {
    let mut opts = ServeOptions::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--with-stream" => opts.with_stream = true,
            "--bind" | "-b" => {
                i += 1;
                opts.remote.bind = args.get(i).ok_or("--bind 需要参数")?.clone();
            }
            "--stream-url" | "-s" => {
                i += 1;
                opts.remote.stream_url = args.get(i).ok_or("--stream-url 需要参数")?.clone();
            }
            #[cfg(unix)]
            "--display" | "-d" => {
                i += 1;
                let d = args.get(i).ok_or("--display 需要参数")?.clone();
                opts.display = d.clone();
                opts.remote.display = d;
            }
            #[cfg(windows)]
            "--monitor" | "-m" => {
                i += 1;
                let idx: u32 = args
                    .get(i)
                    .ok_or("--monitor 需要参数")?
                    .parse()
                    .map_err(|_| "--monitor 需要无符号整数")?;
                opts.monitor_idx = idx;
                opts.remote.monitor_index = idx;
            }
            "help" | "--help" | "-h" => {
                print_serve_help();
                std::process::exit(0);
            }
            other if other.starts_with('-') => return Err(format!("未知参数: {other}")),
            _ => return Err(format!("未知参数: {}", args[i])),
        }
        i += 1;
    }
    Ok(opts)
}

fn print_banner(opts: &ServeOptions) {
    eprintln!("═══════════════════════════════════════════");
    eprintln!("  ffmpeg-demo run — 联调栈");
    eprintln!("  MediaMTX + 远程反控{}", if opts.with_stream { " + 推流" } else { "" });
    eprintln!("═══════════════════════════════════════════");
    eprintln!("  控制页:  http://127.0.0.1:9000/");
    eprintln!("  WebRTC:  http://127.0.0.1:8889/desktop");
    if !opts.with_stream {
        eprintln!();
        eprintln!("  提示: 未推流时控制页无画面，可加 --with-stream 或另开终端推 RTMP");
    }
    eprintln!("  Ctrl+C 停止全部服务");
    eprintln!();
}

pub fn is_serve_flag(s: &str) -> bool {
    matches!(
        s,
        "--with-stream" | "--bind" | "-b" | "--stream-url" | "-s" | "help" | "--help" | "-h"
    ) || {
        #[cfg(unix)]
        {
            matches!(s, "--display" | "-d")
        }
        #[cfg(windows)]
        {
            matches!(s, "--monitor" | "-m")
        }
        #[cfg(not(any(unix, windows)))]
        {
            false
        }
    }
}

pub fn print_serve_help() {
    eprintln!(
        r#"用法: ffmpeg-demo run [选项]

  一键启动 MediaMTX + 远程反控（无参数时默认执行此命令）。

  --with-stream          同时启动硬编 RTMP 推流（AMF/NVENC/MF）
  -b, --bind ADDR        反控监听（默认 0.0.0.0:9000）
  -s, --stream-url URL   控制页 iframe 地址
"#
    );
    #[cfg(windows)]
    eprintln!("  -m, --monitor INDEX    显示器序号 / 推流 monitor_idx（默认 0）");
    #[cfg(unix)]
    eprintln!("  -d, --display DISP     X11 DISPLAY / 推流源");
}
