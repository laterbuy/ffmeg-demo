//! 联调栈：MediaMTX + 远程反控（+ 可选 FFmpeg 推流）。

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use mediamtx_service::{self, workspace_root};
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
    let mut mediamtx = mediamtx_service::spawn()?;
    let mut stream_child = if opts.with_stream {
        Some(spawn_stream(&opts)?)
    } else {
        None
    };

    tokio::time::sleep(Duration::from_millis(600)).await;

    eprintln!("[stack] 反控服务启动中 …");
    let remote = opts.remote.clone();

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

    stop_child(&mut stream_child, "ffmpeg 推流");
    kill_and_wait(&mut mediamtx, "MediaMTX");
    Ok(())
}

fn kill_and_wait(child: &mut Child, label: &str) {
    let _ = child.kill();
    let _ = child.wait();
    eprintln!("[stack] 已停止 {label}");
}

fn stop_child(child: &mut Option<Child>, label: &str) {
    if let Some(c) = child {
        kill_and_wait(c, label);
    }
}

fn spawn_stream(opts: &ServeOptions) -> Result<Child, Box<dyn std::error::Error + Send + Sync>> {
    let ffmpeg = resolve_ffmpeg()?;

    eprintln!("[stack] 启动桌面推流 → rtmp://127.0.0.1:1935/desktop");
    eprintln!("[stack] ffmpeg: {}", ffmpeg.display());

    let mut cmd = Command::new(&ffmpeg);
    if let Some(bin_dir) = ffmpeg.parent() {
        prepend_path(&mut cmd, bin_dir);
    }

    #[cfg(windows)]
    {
        let filter = format!(
            "gfxcapture=monitor_idx={}:max_framerate=30,hwdownload,format=bgra",
            opts.monitor_idx
        );
        cmd.args([
            "-filter_complex",
            &filter,
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-tune",
            "zerolatency",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "60",
            "-f",
            "flv",
            "rtmp://127.0.0.1:1935/desktop",
        ]);
    }

    #[cfg(target_os = "linux")]
    {
        cmd.args([
            "-f",
            "x11grab",
            "-draw_mouse",
            "1",
            "-framerate",
            "30",
            "-i",
            &opts.display,
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-tune",
            "zerolatency",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "60",
            "-f",
            "flv",
            "rtmp://127.0.0.1:1935/desktop",
        ]);
        cmd.env("DISPLAY", &opts.display);
    }

    cmd.stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| e.into())
}

fn prepend_path(cmd: &mut Command, dir: &std::path::Path) {
    let sep = if cfg!(windows) { ";" } else { ":" };
    let path = std::env::var("PATH").unwrap_or_default();
    cmd.env("PATH", format!("{}{}{}", dir.display(), sep, path));
}

fn resolve_ffmpeg() -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    let bundled = bundled_ffmpeg();
    if bundled.is_file() {
        return Ok(bundled);
    }
    resolve_ffmpeg_in_path().ok_or_else(|| "PATH 与 local_deps 均未找到 ffmpeg".into())
}

fn resolve_ffmpeg_in_path() -> Option<PathBuf> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    #[cfg(windows)]
    {
        let output = Command::new("where")
            .arg(name)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let line = stdout.lines().next()?.trim();
        let path = PathBuf::from(line);
        path.is_file().then_some(path)
    }
    #[cfg(not(windows))]
    {
        let output = Command::new("which")
            .arg(name)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let line = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let path = PathBuf::from(line);
        path.is_file().then_some(path)
    }
}

fn bundled_ffmpeg() -> PathBuf {
    #[cfg(windows)]
    {
        workspace_root().join("local_deps/ffmpeg-n8.1.2-win64-gpl-shared-8.1/bin/ffmpeg.exe")
    }
    #[cfg(not(windows))]
    {
        workspace_root().join("local_deps/ffmpeg-n8.1.2-linux-gpl-shared/bin/ffmpeg")
    }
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

  --with-stream          同时启动 FFmpeg 桌面推流到 rtmp://127.0.0.1:1935/desktop
  -b, --bind ADDR        反控监听（默认 0.0.0.0:9000）
  -s, --stream-url URL   控制页 iframe 地址
"#
    );
    #[cfg(windows)]
    eprintln!("  -m, --monitor INDEX    显示器序号 / 推流 monitor_idx（默认 0）");
    #[cfg(unix)]
    eprintln!("  -d, --display DISP     X11 DISPLAY / 推流源");
}
