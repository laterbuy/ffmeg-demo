//! 远程反控服务启动选项与入口。

use std::net::SocketAddr;
use std::path::PathBuf;

use crate::{ControlServer, ServerConfig};

#[derive(Debug, Clone)]
pub struct RunOptions {
    pub bind: String,
    pub stream_url: String,
    #[cfg(unix)]
    pub display: String,
    #[cfg(windows)]
    pub monitor_index: u32,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0:9000".to_string(),
            stream_url: "http://127.0.0.1:8889/desktop".to_string(),
            #[cfg(unix)]
            display: std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into()),
            #[cfg(windows)]
            monitor_index: 0,
        }
    }
}

pub fn default_static_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../static/remote_control")
}

pub async fn run(opts: RunOptions) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let static_dir = default_static_dir();
    let addr: SocketAddr = opts.bind.parse()?;

    #[cfg(unix)]
    let display = opts.display;
    #[cfg(windows)]
    let display = String::new();

    let server = ControlServer::new(ServerConfig {
        display,
        #[cfg(windows)]
        monitor_index: opts.monitor_index,
        static_dir,
        mediamtx_stream_url: opts.stream_url,
    });

    server.run(addr).await
}

pub fn init_tracing() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .try_init();
}
