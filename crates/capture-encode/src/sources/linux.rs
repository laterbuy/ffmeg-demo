use std::env;

use crate::x11;

use super::{CaptureSource, ListSourcesOptions, SourceKind, SourcesError, VideoSize};

pub fn list_sources(opts: &ListSourcesOptions) -> Result<Vec<CaptureSource>, SourcesError> {
    let display = opts
        .display
        .clone()
        .unwrap_or_else(|| env::var("DISPLAY").unwrap_or_else(|_| ":0".into()));

    let mut out = Vec::new();

    for m in x11::list_monitors(&display).map_err(|e| SourcesError::Message(e.to_string()))? {
        out.push(CaptureSource {
            kind: SourceKind::Monitor,
            id: m.index as u64,
            title: format!("显示器 {}", m.index),
            native_size: Some(VideoSize::new(m.width, m.height)),
            meta: Some(format!(
                "{} @ ({},{})",
                m.name, m.x, m.y
            )),
        });
    }

    for w in x11::list_windows(&display).map_err(|e| SourcesError::Message(e.to_string()))? {
        out.push(CaptureSource {
            kind: SourceKind::Window,
            id: w.id as u64,
            title: if w.title.is_empty() {
                "(无标题)".into()
            } else {
                w.title
            },
            native_size: None,
            meta: None,
        });
    }

    Ok(out)
}
