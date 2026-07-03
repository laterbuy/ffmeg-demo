#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;

use std::fmt;

/// 可采集源类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSourceKind {
    /// 物理显示器（整屏采集，含桌面）
    Monitor,
    /// 应用窗口
    Window,
}

impl CaptureSourceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Monitor => "显示器",
            Self::Window => "窗口",
        }
    }
}

/// 一条可采集源（显示器或窗口）。
#[derive(Debug, Clone)]
pub struct CaptureSource {
    pub kind: CaptureSourceKind,
    /// 采集 ID：显示器为 `--monitor` 索引，窗口为 `--hwnd` 值。
    pub id: u64,
    pub title: String,
    /// 分辨率、位置等附加信息。
    pub meta: Option<String>,
}

impl CaptureSource {
    /// 十六进制 ID，用于 CLI / 日志。
    pub fn id_hex(&self) -> String {
        format!("0x{:X}", self.id)
    }
}

/// 枚举选项。
#[derive(Debug, Clone, Default)]
pub struct ListSourcesOptions {
    /// X11 DISPLAY；默认 `$DISPLAY` 或 `:0`。
    #[cfg(target_os = "linux")]
    pub display: Option<String>,
}

impl ListSourcesOptions {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(target_os = "linux")]
    pub fn display(mut self, display: impl Into<String>) -> Self {
        self.display = Some(display.into());
        self
    }
}

#[derive(Debug)]
pub enum SourcesError {
    Message(String),
}

impl fmt::Display for SourcesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Message(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for SourcesError {}

/// 枚举当前平台所有可采集源（显示器 + 窗口）。
pub fn list_sources(opts: &ListSourcesOptions) -> Result<Vec<CaptureSource>, SourcesError> {
    #[cfg(windows)]
    return windows::list_sources(opts);
    #[cfg(target_os = "linux")]
    return linux::list_sources(opts);
    #[cfg(not(any(windows, target_os = "linux")))]
    Err(SourcesError::Message("不支持的平台".into()))
}

/// 仅枚举显示器。
pub fn list_monitors(opts: &ListSourcesOptions) -> Result<Vec<CaptureSource>, SourcesError> {
    Ok(list_sources(opts)?
        .into_iter()
        .filter(|s| s.kind == CaptureSourceKind::Monitor)
        .collect())
}

/// 仅枚举窗口。
pub fn list_windows(opts: &ListSourcesOptions) -> Result<Vec<CaptureSource>, SourcesError> {
    Ok(list_sources(opts)?
        .into_iter()
        .filter(|s| s.kind == CaptureSourceKind::Window)
        .collect())
}

/// 格式化为终端表格文本。
pub fn format_sources(sources: &[CaptureSource]) -> String {
    let mut lines = vec![format!("{:<8} {:<14} 标题 / 名称", "类型", "ID")];
    lines.push("-".repeat(60));
    for s in sources {
        let id = s.id_hex();
        let meta = s
            .meta
            .as_ref()
            .map(|m| format!(" ({m})"))
            .unwrap_or_default();
        lines.push(format!(
            "{:<8} {:<14} {}{meta}",
            s.kind.label(),
            id,
            s.title
        ));
    }
    lines.push(format!("\n共 {} 个可采集源", sources.len()));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_empty() {
        assert!(format_sources(&[]).contains("共 0 个"));
    }
}
