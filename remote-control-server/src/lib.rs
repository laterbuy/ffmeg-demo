mod inject;
#[cfg(unix)]
mod keysym;
#[cfg(windows)]
mod vk_code;
mod protocol;
mod server;

pub use inject::PlatformInjector;
pub use protocol::InputEvent;
pub use server::{ControlServer, ServerConfig};
