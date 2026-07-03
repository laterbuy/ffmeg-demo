#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod vaapi;

#[cfg(windows)]
pub use windows::HwVideoEncoder;

#[cfg(target_os = "linux")]
pub use linux::LinuxVideoEncoder;

#[cfg(target_os = "linux")]
pub mod audio_linux;
#[cfg(target_os = "linux")]
pub use audio_linux::LinuxAudioEncoder;
