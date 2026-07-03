//! WebSocket 远程反控服务（Linux X11 / Windows SendInput），与 ffmpeg-demo 采集/编码完全解耦。
//!
//! ```bash
//! cargo run --manifest-path remote-control-server/Cargo.toml
//! ```
//!
//! ```powershell
//! cargo run --manifest-path remote-control-server/Cargo.toml
//! ```

use std::net::SocketAddr;
use std::path::PathBuf;

use remote_control_server::{ControlServer, ServerConfig};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    let args: Vec<String> = std::env::args().collect();
    let mut bind = "0.0.0.0:9000".to_string();
    #[cfg(unix)]
    let mut display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
    #[cfg(windows)]
    let display = String::new();
    #[cfg(windows)]
    let mut monitor_index = 0u32;
    let mut stream_url = "http://127.0.0.1:8889/desktop".to_string();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--bind" | "-b" => {
                i += 1;
                bind = args.get(i).cloned().unwrap_or(bind);
            }
            #[cfg(unix)]
            "--display" | "-d" => {
                i += 1;
                display = args.get(i).cloned().unwrap_or(display);
            }
            "--stream-url" | "-s" => {
                i += 1;
                stream_url = args.get(i).cloned().unwrap_or(stream_url);
            }
            #[cfg(windows)]
            "--monitor" | "-m" => {
                i += 1;
                monitor_index = args
                    .get(i)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(monitor_index);
            }
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            other if other.starts_with('-') => {
                eprintln!("未知参数: {other}");
                print_help();
                std::process::exit(1);
            }
            _ => {}
        }
        i += 1;
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let static_dir = manifest_dir.join("../static/remote_control");

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let server = ControlServer::new(ServerConfig {
            display,
            #[cfg(windows)]
            monitor_index,
            static_dir,
            mediamtx_stream_url: stream_url,
        });
        server.run(bind.parse::<SocketAddr>()?).await
    })
}

fn print_help() {
    #[cfg(unix)]
    eprintln!(
        r#"用法: remote-control-server [选项]

  -b, --bind ADDR          监听地址（默认 0.0.0.0:9000）
  -d, --display DISPLAY    X11 DISPLAY（默认 $DISPLAY 或 :0）
  -s, --stream-url URL     MediaMTX WebRTC 播放页（默认 http://127.0.0.1:8889/desktop）
"#
    );
    #[cfg(windows)]
    eprintln!(
        r#"用法: remote-control-server [选项]

  -b, --bind ADDR          监听地址（默认 0.0.0.0:9000）
  -m, --monitor INDEX      采集/映射的显示器序号（默认 0，与 gfxcapture monitor_idx 一致）
  -s, --stream-url URL     MediaMTX WebRTC 播放页（默认 http://127.0.0.1:8889/desktop）
"#
    );
}
