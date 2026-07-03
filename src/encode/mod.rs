#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;

#[cfg(windows)]
pub use windows::HwVideoEncoder;

#[cfg(target_os = "linux")]
pub use linux::LinuxVideoEncoder;
