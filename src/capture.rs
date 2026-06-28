use ffmpeg_next as ffmpeg;
use ffmpeg::filter;

/// 采集目标：整屏显示器或指定 HWND 的窗口。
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

/// 屏幕/窗口采集配置，对应 `gfxcapture` 滤镜参数。
#[derive(Debug, Clone)]
pub struct CaptureConfig {
    pub target: CaptureTarget,
    pub max_framerate: u32,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            target: CaptureTarget::default(),
            max_framerate: 30,
        }
    }
}

impl CaptureConfig {
    pub fn monitor(idx: u32, max_framerate: u32) -> Self {
        Self {
            target: CaptureTarget::Monitor(idx),
            max_framerate,
        }
    }

    pub fn window(hwnd: u64, max_framerate: u32) -> Self {
        Self {
            target: CaptureTarget::Window(hwnd),
            max_framerate,
        }
    }

    pub fn describe(&self) -> String {
        match self.target {
            CaptureTarget::Monitor(idx) => format!("显示器 {idx}"),
            CaptureTarget::Window(hwnd) => format!("窗口 hwnd=0x{hwnd:x}"),
        }
    }

    /// 生成 gfxcapture 滤镜描述片段。
    pub fn filter_spec(&self) -> String {
        let mut opts = vec![format!("max_framerate={}", self.max_framerate)];

        match self.target {
            CaptureTarget::Monitor(idx) => opts.push(format!("monitor_idx={idx}")),
            CaptureTarget::Window(hwnd) => opts.push(format!("hwnd={hwnd}")),
        }

        format!("gfxcapture={}", opts.join(":"))
    }

    pub fn validate(&self) -> Result<(), ffmpeg::Error> {
        filter::find("gfxcapture")
            .ok_or(ffmpeg::Error::InvalidData)
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_spec() {
        let cfg = CaptureConfig::monitor(1, 30);
        assert_eq!(
            cfg.filter_spec(),
            "gfxcapture=max_framerate=30:monitor_idx=1"
        );
    }

    #[test]
    fn window_spec() {
        let cfg = CaptureConfig::window(0x123456, 60);
        assert_eq!(
            cfg.filter_spec(),
            "gfxcapture=max_framerate=60:hwnd=1193046"
        );
    }
}
