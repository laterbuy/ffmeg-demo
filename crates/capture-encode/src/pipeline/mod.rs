#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod linux;

#[cfg(windows)]
pub use windows::{CapturePipeline, PipelineConfig};
#[cfg(windows)]
pub use windows::PipelineError;

#[cfg(target_os = "linux")]
pub use linux::{CapturePipeline, PipelineConfig};
#[cfg(target_os = "linux")]
pub use linux::PipelineError;
