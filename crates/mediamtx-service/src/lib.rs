//! MediaMTX 流媒体服务：安装路径、下载与进程管理。

use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};

pub const VERSION: &str = "v1.19.2";
const DIR_NAME: &str = "mediamtx-v1.19.2";

/// 仓库根目录（`crates/mediamtx-service` 的上两级）。
pub fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

pub fn install_dir() -> PathBuf {
    workspace_root().join("local_deps").join(DIR_NAME)
}

pub fn config_path() -> PathBuf {
    install_dir().join("mediamtx.yml")
}

pub fn binary_path() -> PathBuf {
    #[cfg(windows)]
    {
        install_dir().join("mediamtx.exe")
    }
    #[cfg(not(windows))]
    {
        install_dir().join("mediamtx")
    }
}

pub fn is_installed() -> bool {
    binary_path().is_file()
}

pub fn print_endpoints() {
    println!("MediaMTX 配置: {}", config_path().display());
    println!("WebRTC/WHIP/WHEP: http://127.0.0.1:8889");
    println!("RTMP ingest:      rtmp://127.0.0.1:1935/<path>");
    println!("HLS playback:     http://127.0.0.1:8888/<path>");
    println!();
}

/// Windows：调用仓库脚本下载并解压 MediaMTX。
#[cfg(windows)]
pub fn setup() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let script = workspace_root().join("scripts/setup-mediamtx-windows.cmd");
    if !script.is_file() {
        return Err(format!("missing script: {}", script.display()).into());
    }
    let status = Command::new("cmd")
        .args(["/C", script.to_str().unwrap()])
        .status()?;
    if !status.success() {
        return Err(format!("setup failed with {status}").into());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn setup() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    Err(format!(
        "请手动下载 MediaMTX 到 {}，参考 docs/mediamtx/README.md",
        install_dir().display()
    )
    .into())
}

pub fn run_blocking() -> Result<ExitStatus, Box<dyn std::error::Error + Send + Sync>> {
    let mut child = spawn()?;
    let status = child.wait()?;
    Ok(status)
}

/// 后台启动 MediaMTX 子进程（供 `ffmpeg-demo run` 联调栈使用）。
pub fn spawn() -> Result<std::process::Child, Box<dyn std::error::Error + Send + Sync>> {
    if !is_installed() {
        eprintln!("MediaMTX not found at {}", binary_path().display());
        #[cfg(windows)]
        eprintln!("Run: ffmpeg-demo mediamtx setup");
        #[cfg(not(windows))]
        eprintln!("See docs/mediamtx/README.md for download instructions");
        std::process::exit(1);
    }

    print_endpoints();

    let bin = binary_path();
    let cfg = config_path();
    let child = Command::new(&bin)
        .arg(&cfg)
        .current_dir(install_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()?;

    Ok(child)
}

#[derive(Debug, Clone)]
pub struct MediaMtxPaths {
    pub root: PathBuf,
    pub install_dir: PathBuf,
    pub binary: PathBuf,
    pub config: PathBuf,
}

pub fn paths() -> MediaMtxPaths {
    MediaMtxPaths {
        root: workspace_root(),
        install_dir: install_dir(),
        binary: binary_path(),
        config: config_path(),
    }
}
