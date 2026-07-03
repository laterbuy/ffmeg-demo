#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod vaapi;
mod audio_aac;

#[cfg(windows)]
pub use windows::HwVideoEncoder;

#[cfg(target_os = "linux")]
pub use linux::LinuxVideoEncoder;

pub use audio_aac::AacAudioEncoder;

#[cfg(target_os = "linux")]
pub mod audio_linux;
#[cfg(target_os = "linux")]
pub use audio_linux::LinuxAudioEncoder;
