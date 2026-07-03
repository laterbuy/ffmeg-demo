use mediamtx_service::{run_blocking, setup};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("setup") => setup()?,
        Some("start") | None => {
            let status = run_blocking()?;
            if !status.success() {
                std::process::exit(status.code().unwrap_or(1));
            }
        }
        Some("help") | Some("-h") | Some("--help") => print_help(),
        Some(other) => {
            eprintln!("unknown subcommand: {other}");
            print_help();
            std::process::exit(1);
        }
    }
    Ok(())
}

fn print_help() {
    eprintln!(
        r#"用法: mediamtx-service [setup|start]

  setup   下载 MediaMTX（Windows）
  start   启动 MediaMTX（默认）
"#
    );
}
