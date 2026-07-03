#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;

use std::fmt;

pub use crate::common::{SourceKind, VideoSize};

/// 与 [`SourceKind`] 同义，保留旧名兼容。
pub type CaptureSourceKind = SourceKind;

/// 一条可采集源（显示器或窗口）。
#[derive(Debug, Clone)]
pub struct CaptureSource {
    pub kind: SourceKind,
    /// 采集 ID：显示器为 `--monitor` 索引，窗口为 `--hwnd` 值。
    pub id: u64,
    pub title: String,
    /// 源原生分辨率（若已知）。
    pub native_size: Option<VideoSize>,
    /// 分辨率、位置等附加信息（人类可读）。
    pub meta: Option<String>,
}

impl CaptureSource {
    pub fn id_hex(&self) -> String {
        format!("0x{:X}", self.id)
    }
}

/// 枚举选项。
#[derive(Debug, Clone, Default)]
pub struct ListSourcesOptions {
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

pub fn list_sources(opts: &ListSourcesOptions) -> Result<Vec<CaptureSource>, SourcesError> {
    #[cfg(windows)]
    return windows::list_sources(opts);
    #[cfg(target_os = "linux")]
    return linux::list_sources(opts);
    #[cfg(not(any(windows, target_os = "linux")))]
    Err(SourcesError::Message("不支持的平台".into()))
}

pub fn list_monitors(opts: &ListSourcesOptions) -> Result<Vec<CaptureSource>, SourcesError> {
    Ok(list_sources(opts)?
        .into_iter()
        .filter(|s| s.kind == SourceKind::Monitor)
        .collect())
}

pub fn list_windows(opts: &ListSourcesOptions) -> Result<Vec<CaptureSource>, SourcesError> {
    Ok(list_sources(opts)?
        .into_iter()
        .filter(|s| s.kind == SourceKind::Window)
        .collect())
}

pub fn format_sources(sources: &[CaptureSource]) -> String {
    let mut lines = vec![format!("{:<8} {:<14} 标题 / 名称", "类型", "ID")];
    lines.push("-".repeat(60));
    for s in sources {
        let id = s.id_hex();
        let size = s
            .native_size
            .map(|v| format!(" {}x{}", v.width, v.height))
            .unwrap_or_default();
        let meta = s
            .meta
            .as_ref()
            .map(|m| format!(" ({m})"))
            .unwrap_or_default();
        lines.push(format!(
            "{:<8} {:<14} {}{size}{meta}",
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
