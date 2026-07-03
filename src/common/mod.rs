//! 跨模块共享类型（源种类等）。

use std::fmt;

/// 可采集源种类（sources / capture 共用，与具体平台无关）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    Monitor,
    Window,
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Monitor => "显示器",
            Self::Window => "窗口",
        }
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// 宽高（像素）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSize {
    pub width: u32,
    pub height: u32,
}

impl VideoSize {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}
