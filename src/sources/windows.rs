use std::cell::RefCell;

use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, GWL_EXSTYLE, GWL_STYLE, IsWindowVisible, WS_CHILD, WS_EX_TOOLWINDOW,
};

use super::{CaptureSource, CaptureSourceKind, ListSourcesOptions, SourcesError};

pub fn list_sources(_opts: &ListSourcesOptions) -> Result<Vec<CaptureSource>, SourcesError> {
    let mut out = Vec::new();
    out.extend(list_monitors()?);
    out.extend(list_windows()?);
    Ok(out)
}

fn list_monitors() -> Result<Vec<CaptureSource>, SourcesError> {
    let collected: RefCell<Vec<CaptureSource>> = RefCell::new(Vec::new());
    let index: RefCell<u32> = RefCell::new(0);

    unsafe {
        if !EnumDisplayMonitors(
            None,
            None,
            Some(monitor_enum),
            LPARAM(&(&collected, &index) as *const _ as isize),
        )
        .as_bool()
        {
            return Err(SourcesError::Message("EnumDisplayMonitors 失败".into()));
        }
    }

    Ok(collected.into_inner())
}

unsafe extern "system" fn monitor_enum(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    unsafe {
        let (collected, index) = &*(lparam.0 as *const (&RefCell<Vec<CaptureSource>>, &RefCell<u32>));

        let mut info = MONITORINFOEXW {
            monitorInfo: Default::default(),
            szDevice: [0; 32],
        };
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;

        if !GetMonitorInfoW(hmonitor, &mut info.monitorInfo).as_bool() {
            return BOOL(1);
        }

        let idx = *index.borrow();
        *index.borrow_mut() = idx + 1;

        let rect = info.monitorInfo.rcMonitor;
        let device: String = info
            .szDevice
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| char::from_u32(c as u32).unwrap_or('?'))
            .collect();

        let title = format!("显示器 {idx}");
        let device_meta = if device.is_empty() {
            String::new()
        } else {
            format!(" {device}")
        };

        collected.borrow_mut().push(CaptureSource {
            kind: CaptureSourceKind::Monitor,
            id: idx as u64,
            title,
            meta: Some(format!(
                "{}x{} @ ({},{}){device_meta}",
                rect.right - rect.left,
                rect.bottom - rect.top,
                rect.left,
                rect.top
            )),
        });
    }
    BOOL(1)
}

fn list_windows() -> Result<Vec<CaptureSource>, SourcesError> {
    let collected: RefCell<Vec<CaptureSource>> = RefCell::new(Vec::new());

    unsafe {
        EnumWindows(
            Some(window_enum),
            LPARAM(&collected as *const _ as isize),
        )
        .map_err(|e| SourcesError::Message(format!("EnumWindows: {e}")))?;
    }

    let mut windows = collected.into_inner();
    windows.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(windows)
}

/// 是否适合 WGC 窗口采集（对齐 [windows-capture `Window::is_valid`](https://github.com/NiiightmareXD/windows-capture/blob/main/src/window.rs)）。
fn is_capturable_window(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }

        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return false;
        }

        let mut client = RECT::default();
        if GetClientRect(hwnd, &mut client).is_err() {
            return false;
        }
        let cw = client.right - client.left;
        let ch = client.bottom - client.top;
        if cw <= 0 || ch <= 0 {
            return false;
        }

        let styles = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let ex_styles = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);

        if (ex_styles & (WS_EX_TOOLWINDOW.0 as isize)) != 0 {
            return false;
        }
        if (styles & (WS_CHILD.0 as isize)) != 0 {
            return false;
        }

        true
    }
}

unsafe extern "system" fn window_enum(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        if !is_capturable_window(hwnd) {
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
        if title.is_empty() {
            title = "(无标题)".into();
        }

        let mut client = RECT::default();
        let meta = if GetClientRect(hwnd, &mut client).is_ok() {
            Some(format!(
                "{}x{}",
                client.right - client.left,
                client.bottom - client.top
            ))
        } else {
            None
        };

        let collected = &*(lparam.0 as *const RefCell<Vec<CaptureSource>>);
        collected.borrow_mut().push(CaptureSource {
            kind: CaptureSourceKind::Window,
            id: hwnd.0 as u64,
            title,
            meta,
        });
    }
    BOOL(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capturable_rejects_null_hwnd() {
        assert!(!is_capturable_window(HWND::default()));
    }
}
