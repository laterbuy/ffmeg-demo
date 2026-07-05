//! 公共接口统一入口。
//!
//! 1. [`sources`] — 枚举可采集源（显示器 / 窗口）
//! 2. [`capture`] — 按源 ID 拉取视频帧
//! 3. [`encode`] — 平台 H.264 编码输出 `.h264`
//! 4. [`audio_capture`] — 音频采集（Linux pulse/alsa，Windows dshow）
//! 5. [`audio_encode`] — AAC 编码输出 `.aac`
//! 6. [`stream`] — RTMP/FLV 低延迟推流（库 API）

pub mod stream;
pub mod sources;
pub mod capture;
pub mod encode;
pub mod audio_capture;
pub mod audio_encode;

use ffmpeg_next as ffmpeg;

/// 初始化 FFmpeg（所有 example / 应用入口应先调用）。
pub fn init() -> Result<(), ffmpeg::Error> {
    ffmpeg::init()?;
    ffmpeg::format::network::init();
    Ok(())
}

pub use sources::{
    format_classified, format_sources, list_all, list_monitors, list_windows, CaptureSource,
    CaptureSourceKind, CaptureSources, ListSourcesOptions, SourcesError, SourceKind, VideoSize,
};
pub use capture::{CaptureError, CaptureOptions, Capturer, SourceRef};
pub use encode::{EncodeError, EncodeOptions, H264Encoder, list_h264_codecs};
pub use stream::{stop_publisher, RtmpPublisher, RtmpStreamOptions, StreamError};
pub use audio_capture::{
    list_audio_backends, AudioCaptureError, AudioCaptureOptions, AudioCapturer,
};
pub use audio_encode::{
    list_aac_codecs, AacEncoder, AudioEncodeError, AudioEncodeOptions,
};
