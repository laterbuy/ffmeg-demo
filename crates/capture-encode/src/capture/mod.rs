#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub mod audio_linux;
#[cfg(windows)]
pub mod audio_windows;

/// 采集目标：显示器或指定窗口。
#[derive(Debug, Clone)]
pub enum CaptureTarget {
    Monitor(u32),
    Window(u64),
}

impl Default for CaptureTarget {
    fn default() -> Self {
        Self::Monitor(0)
    }
}

/// 跨平台采集配置。
#[derive(Debug, Clone)]
pub struct CaptureConfig {
    pub target: CaptureTarget,
    pub max_framerate: u32,
    /// X11 DISPLAY（仅 Linux），如 `:0.0`
    #[cfg(target_os = "linux")]
    pub display: String,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            target: CaptureTarget::default(),
            max_framerate: 30,
            #[cfg(target_os = "linux")]
            display: std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into()),
        }
    }
}

impl CaptureConfig {
    pub fn describe(&self) -> String {
        match self.target {
            CaptureTarget::Monitor(idx) => {
                #[cfg(target_os = "linux")]
                return format!("X11 显示器 {idx} ({})", self.display);
                #[cfg(windows)]
                return format!("显示器 {idx}");
            }
            CaptureTarget::Window(id) => {
                #[cfg(target_os = "linux")]
                return format!("X11 窗口 0x{id:x} ({})", self.display);
                #[cfg(windows)]
                return format!("窗口 hwnd=0x{id:x}");
            }
        }
    }

    pub fn validate(&self) -> Result<(), ffmpeg_next::Error> {
        #[cfg(windows)]
        return windows::validate();
        #[cfg(target_os = "linux")]
        return linux::validate();
    }

    /// Windows：gfxcapture 滤镜 spec；Linux：x11grab 摘要。
    pub fn capture_spec(&self) -> String {
        #[cfg(windows)]
        return windows::filter_spec(self);
        #[cfg(target_os = "linux")]
        return linux::capture_spec(self);
    }
}

#[cfg(target_os = "linux")]
pub use linux::X11Capture;
