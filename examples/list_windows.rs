//! 枚举当前可见顶层窗口，输出 HWND（十六进制）与标题。
//!
//! ```powershell
//! cargo run --example list_windows
//! ```

use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible,
};

#[derive(Debug)]
struct WindowInfo {
    hwnd: isize,
    title: String,
}

fn main() {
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
