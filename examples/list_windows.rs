//! 枚举可见窗口与 XRandR 显示器。
//!
//! ```bash
//! # Linux
//! cargo run --example list_windows
//! cargo run --example list_windows -- :1
//!
//! # Windows
//! cargo run --example list_windows
//! ```

#[cfg(windows)]
fn main() {
    windows_impl::run();
}

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    linux_impl::run()?;
    Ok(())
}

#[cfg(windows)]
mod windows_impl {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible,
    };

    struct WindowInfo {
        hwnd: isize,
        title: String,
    }

    pub fn run() {
        let mut windows: Vec<WindowInfo> = Vec::new();
        unsafe {
            EnumWindows(
                Some(enum_window),
                LPARAM(&mut windows as *mut _ as isize),
            )
            .expect("EnumWindows failed");
        }

        windows.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));

        println!("{:<14} 标题", "HWND");
        println!("{}", "-".repeat(60));
        for w in &windows {
            let title = if w.title.is_empty() {
                "(无标题)"
            } else {
                &w.title
            };
            println!("0x{:X}  {title}", w.hwnd as usize);
        }
        eprintln!("\n共 {} 个可见窗口", windows.len());
    }

    unsafe extern "system" fn enum_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }

            let len = GetWindowTextLengthW(hwnd);
            let mut title = String::new();
            if len > 0 {
                let mut buf = vec![0u16; len as usize + 1];
                let copied = GetWindowTextW(hwnd, &mut buf);
                if copied > 0 {
                    title = String::from_utf16_lossy(&buf[..copied as usize]);
                }
            }

            let list = &mut *(lparam.0 as *mut Vec<WindowInfo>);
            list.push(WindowInfo {
                hwnd: hwnd.0 as isize,
                title,
            });
        }
        BOOL(1)
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use std::env;

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let display = env::args()
            .nth(1)
            .unwrap_or_else(|| env::var("DISPLAY").unwrap_or_else(|_| ":0".into()));

        eprintln!("DISPLAY={display}\n");

        println!("--- 显示器 (XRandR) ---");
        match ffmpeg_demo::x11::list_monitors(&display) {
            Ok(monitors) => {
                for m in &monitors {
                    println!(
                        "  [{}] {:<16}  {}x{} @ ({}, {})",
                        m.index, m.name, m.width, m.height, m.x, m.y
                    );
                }
                eprintln!("共 {} 个显示器（--monitor 0..={}）", monitors.len(), monitors.len().saturating_sub(1));
            }
            Err(e) => eprintln!("  无法枚举显示器: {e}"),
        }

        println!("\n{:<14} 标题", "Window ID");
        println!("{}", "-".repeat(60));
        match ffmpeg_demo::x11::list_windows(&display) {
            Ok(windows) => {
                for w in &windows {
                    let title = if w.title.is_empty() {
                        "(无标题)"
                    } else {
                        &w.title
                    };
                    println!("0x{:X}  {title}", w.id);
                }
                eprintln!("\n共 {} 个可见窗口", windows.len());
            }
            Err(e) => eprintln!("无法枚举窗口: {e}"),
        }
        Ok(())
    }
}
