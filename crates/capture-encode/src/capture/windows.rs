use ffmpeg_next as ffmpeg;
use ffmpeg::filter;

use super::CaptureConfig;

pub fn validate() -> Result<(), ffmpeg::Error> {
    filter::find("gfxcapture")
        .ok_or(ffmpeg::Error::InvalidData)
        .map(|_| ())
}

pub fn filter_spec(config: &CaptureConfig) -> String {
    let mut opts = vec![format!("max_framerate={}", config.max_framerate)];

    match config.target {
        super::CaptureTarget::Monitor(idx) => opts.push(format!("monitor_idx={idx}")),
        super::CaptureTarget::Window(hwnd) => opts.push(format!("hwnd={hwnd}")),
    }

    format!("gfxcapture={}", opts.join(":"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::{CaptureConfig, CaptureTarget};

    #[test]
    fn monitor_spec() {
        let cfg = CaptureConfig {
            target: CaptureTarget::Monitor(1),
            max_framerate: 30,
        };
        assert_eq!(
            filter_spec(&cfg),
            "gfxcapture=max_framerate=30:monitor_idx=1"
        );
    }

    #[test]
    fn window_spec() {
        let cfg = CaptureConfig {
            target: CaptureTarget::Window(0x123456),
            max_framerate: 60,
        };
        assert_eq!(
            filter_spec(&cfg),
            "gfxcapture=max_framerate=60:hwnd=1193046"
        );
    }
}
