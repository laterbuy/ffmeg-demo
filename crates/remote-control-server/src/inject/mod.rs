//! 平台输入注入（Linux X11 / Windows SendInput）。

#[cfg(unix)]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use linux::PlatformInjector;
#[cfg(windows)]
pub use windows::PlatformInjector;
