//! MediaMTX 流媒体服务：安装路径、下载与进程管理。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const API_HOST: &str = "127.0.0.1";
const API_PORT: u16 = 9997;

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

/// 终止仍占用端口的旧 MediaMTX 实例（仅匹配本仓库 `local_deps` 下的二进制）。
pub fn cleanup_stale() -> Result<u32, Box<dyn std::error::Error + Send + Sync>> {
    let bin = binary_path();
    let canonical = bin.canonicalize().unwrap_or(bin);
    let killed = cleanup_stale_processes(&canonical)?;
    if killed > 0 {
        eprintln!("[mediamtx] 已清理 {killed} 个旧进程，等待端口释放 …");
        std::thread::sleep(Duration::from_millis(300));
    }
    Ok(killed)
}

#[cfg(windows)]
fn cleanup_stale_processes(binary: &Path) -> Result<u32, Box<dyn std::error::Error + Send + Sync>> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let path = binary.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$p = '{path}'; \
         Get-CimInstance Win32_Process -Filter \"Name='mediamtx.exe'\" | \
         Where-Object {{ $_.ExecutablePath -and ($_.ExecutablePath -ieq $p) }} | \
         ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue; 1 }} | \
         Measure-Object -Sum | Select-Object -ExpandProperty Sum"
    );

    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let sum = stdout.trim();
    Ok(sum.parse().unwrap_or(0))
}

#[cfg(unix)]
fn cleanup_stale_processes(binary: &Path) -> Result<u32, Box<dyn std::error::Error + Send + Sync>> {
    let output = Command::new("pgrep")
        .arg("-f")
        .arg(binary.as_os_str())
        .output()?;

    if !output.status.success() {
        return Ok(0);
    }

    let pids: Vec<u32> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect();

    for pid in &pids {
        let _ = Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status();
    }

    Ok(pids.len() as u32)
}

#[cfg(not(any(windows, unix)))]
fn cleanup_stale_processes(_binary: &Path) -> Result<u32, Box<dyn std::error::Error + Send + Sync>> {
    Ok(0)
}

/// 后台启动 MediaMTX 子进程（供 `ffmpeg-demo run` 联调栈使用）。
pub fn spawn() -> Result<std::process::Child, Box<dyn std::error::Error + Send + Sync>> {
    cleanup_stale()?;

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

/// 查询 MediaMTX path 是否已有推流（需 `mediamtx.yml` 中 `api: true`）。
pub fn path_ready(path: &str) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    Ok(path_info(path)?.map(|p| p.ready).unwrap_or(false))
}

/// 推流 path 已就绪且已收到足够码流（含首帧 IDR），WebRTC 可稳定解码。
pub fn path_playable(path: &str) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    const MIN_BYTES: u64 = 200_000;
    Ok(path_info(path)?
        .map(|p| p.ready && p.bytes_received >= MIN_BYTES)
        .unwrap_or(false))
}

fn path_info(path: &str) -> Result<Option<PathListItem>, Box<dyn std::error::Error + Send + Sync>> {
    let body = http_get("/v3/paths/list")?;
    let list: PathListResponse = serde_json::from_str(&body)?;
    Ok(list.items.into_iter().find(|item| item.name == path))
}

#[derive(Debug, serde::Deserialize)]
struct PathListResponse {
    items: Vec<PathListItem>,
}

#[derive(Debug, serde::Deserialize)]
struct PathListItem {
    name: String,
    ready: bool,
    #[serde(rename = "bytesReceived", default)]
    bytes_received: u64,
}

/// 阻塞等待 path 可播放（就绪 + 已收到首帧量级码流），超时返回错误。
pub fn wait_for_path(
    path: &str,
    timeout: Duration,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if path_playable(path).unwrap_or(false) {
            // 再等一小会儿，让 AMF 稳定输出关键帧
            std::thread::sleep(Duration::from_millis(400));
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(format!("等待 MediaMTX path '{path}' 可播放超时（{timeout:?}）").into())
}

/// 本机 API 诊断（供反控页代理，浏览器直连 :9997 会 401）。
pub fn stream_diag(path: &str) -> Result<serde_json::Value, Box<dyn std::error::Error + Send + Sync>> {
    let path_body = http_get(&format!("/v3/paths/get/{path}"))?;
    let webrtc_body = http_get("/v3/webrtcsessions/list")?;
    Ok(serde_json::json!({
        "path": serde_json::from_str::<serde_json::Value>(&path_body)?,
        "webrtc": serde_json::from_str::<serde_json::Value>(&webrtc_body)?,
    }))
}

fn http_get(path: &str) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    use std::net::TcpStream;

    let mut stream = TcpStream::connect((API_HOST, API_PORT))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;

    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {API_HOST}:{API_PORT}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes())?;

    let mut response = String::new();
    stream.read_to_string(&mut response)?;

    response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .ok_or_else(|| "invalid HTTP response".into())
}
