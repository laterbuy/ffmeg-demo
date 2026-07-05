mod audio_aac;
mod muxer;
mod software;

#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod vaapi;

pub use muxer::{
    configure_video_stream, ensure_h264_key_flag, fix_h264_key_flag, patch_codecpar_for_flv,
    should_write_h264_packet,
    write_packet, MuxerDestination,
};
pub use software::{release_frame, SoftwareVideoEncoder};

#[cfg(windows)]
pub use windows::HwVideoEncoder;

#[cfg(target_os = "linux")]
pub use linux::LinuxVideoEncoder;

pub use audio_aac::AacAudioEncoder;

#[cfg(target_os = "linux")]
pub mod audio_linux;
#[cfg(target_os = "linux")]
pub use audio_linux::LinuxAudioEncoder;
