//! 接口 1：枚举可采集源（显示器 / 窗口）。

pub use crate::sources::{
    format_sources, list_monitors, list_windows, CaptureSource, ListSourcesOptions, SourcesError,
};
pub use crate::common::{SourceKind, VideoSize};

/// 与 [`SourceKind`] 同义，保留旧名。
pub type CaptureSourceKind = SourceKind;

/// 分类后的可采集源列表。
#[derive(Debug, Clone, Default)]
pub struct CaptureSources {
    pub monitors: Vec<CaptureSource>,
    pub windows: Vec<CaptureSource>,
}

impl CaptureSources {
    pub fn total(&self) -> usize {
        self.monitors.len() + self.windows.len()
    }
}

/// 枚举全部源，并按 **显示器 / 窗口** 分类返回。
pub fn list_all(opts: &ListSourcesOptions) -> Result<CaptureSources, SourcesError> {
    let monitors = list_monitors(opts)?;
    let windows = list_windows(opts)?;
    Ok(CaptureSources { monitors, windows })
}

/// 格式化分类输出。
pub fn format_classified(sources: &CaptureSources) -> String {
    let mut lines = Vec::new();

    lines.push("=== 显示器 ===".into());
    if sources.monitors.is_empty() {
        lines.push("  (无)".into());
    } else {
        for s in &sources.monitors {
            let size = s
                .native_size
                .map(|v| format!(" {}x{}", v.width, v.height))
                .unwrap_or_default();
            let meta = s.meta.as_deref().unwrap_or("");
            lines.push(format!(
                "  [{}] {}  {}{size}  {meta}",
                s.id,
                s.id_hex(),
                s.title
            ));
        }
    }

    lines.push(String::new());
    lines.push("=== 窗口 ===".into());
    if sources.windows.is_empty() {
        lines.push("  (无)".into());
    } else {
        for s in &sources.windows {
            let size = s
                .native_size
                .map(|v| format!(" {}x{}", v.width, v.height))
                .unwrap_or_default();
            lines.push(format!(
                "  {}  {}{size}  {}",
                s.id_hex(),
                s.title,
                s.meta.as_deref().unwrap_or("")
            ));
        }
    }

    lines.push(format!(
        "\n共 {} 个源（显示器 {}，窗口 {}）",
        sources.total(),
        sources.monitors.len(),
        sources.windows.len()
    ));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_classified() {
        let s = CaptureSources::default();
        assert!(format_classified(&s).contains("显示器"));
    }
}
