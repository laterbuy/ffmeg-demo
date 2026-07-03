//! WebSocket 远程反控服务（独立二进制入口）。

use remote_control_server::{init_tracing, run_server, RunOptions};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    init_tracing();

    let mut opts = RunOptions::default();
    let args: Vec<String> = std::env::args().collect();

    let mut i = 1;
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

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(run_server(opts))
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
