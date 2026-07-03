//! 公共接口统一入口。
//!
//! 1. [`sources`] — 枚举可采集源（显示器 / 窗口）
//! 2. [`capture`] — 按源 ID 拉取视频帧
//! 3. [`encode`] — 平台 H.264 编码输出 `.h264`

pub mod sources;
pub mod capture;
pub mod encode;

use ffmpeg_next as ffmpeg;

/// 初始化 FFmpeg（所有 example / 应用入口应先调用）。
pub fn init() -> Result<(), ffmpeg::Error> {
    ffmpeg::init()
}

pub use sources::{
    format_classified, format_sources, list_all, list_monitors, list_windows, CaptureSource,
    CaptureSourceKind, CaptureSources, ListSourcesOptions, SourcesError, SourceKind, VideoSize,
};
pub use capture::{CaptureError, CaptureOptions, Capturer, SourceRef};
pub use encode::{EncodeError, EncodeOptions, H264Encoder, list_h264_codecs};
