//! Windows 鼠标/键盘注入（SendInput / SetCursorPos）。

use std::mem::size_of;

use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SetCursorPos, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

use crate::vk_code::browser_to_vk;

pub struct PlatformInjector {
    origin_x: i32,
    origin_y: i32,
    width: u32,
    height: u32,
}

struct MonitorSearch {
    index: u32,
    target: u32,
    rect: Option<RECT>,
}

impl PlatformInjector {
    /// `monitor_index` 与 gfxcapture 的 `monitor_idx` 一致（默认 0）。
    pub fn open(monitor_index: u32) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        if let Some(rect) = monitor_rect(monitor_index) {
            let width = (rect.right - rect.left).max(1) as u32;
            let height = (rect.bottom - rect.top).max(1) as u32;
            eprintln!(
                "[remote_control] 映射显示器 {monitor_index}: {}x{} @ ({}, {})",
                width, height, rect.left, rect.top
            );
            return Ok(Self {
                origin_x: rect.left,
                origin_y: rect.top,
                width,
                height,
            });
        }

        eprintln!(
            "[remote_control] 未找到显示器 {monitor_index}，回退虚拟屏幕"
        );
        unsafe {
            let origin_x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let origin_y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let width = GetSystemMetrics(SM_CXVIRTUALSCREEN) as u32;
            let height = GetSystemMetrics(SM_CYVIRTUALSCREEN) as u32;
            if width == 0 || height == 0 {
                return Err("无法获取屏幕尺寸".into());
            }
            Ok(Self {
                origin_x,
                origin_y,
                width,
                height,
            })
        }
    }

    pub fn screen_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn mouse_move_norm(&mut self, x: f64, y: f64) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let (px, py) = self.map_normalized(x, y);
        self.mouse_move_abs(px, py)
    }

    pub fn mouse_down_norm(
        &mut self,
        x: f64,
        y: f64,
        button: u8,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let (px, py) = self.map_normalized(x, y);
        self.mouse_move_abs(px, py)?;
        self.mouse_button(true, button)
    }

    pub fn mouse_up_norm(
        &mut self,
        x: f64,
        y: f64,
        button: u8,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let (px, py) = self.map_normalized(x, y);
        self.mouse_move_abs(px, py)?;
        self.mouse_button(false, button)
    }

    pub fn click_norm(
        &mut self,
        x: f64,
        y: f64,
        button: u8,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let btn = normalize_button(button);
        self.mouse_down_norm(x, y, btn)?;
        self.mouse_up_norm(x, y, btn)
    }

    pub fn key_down(
        &mut self,
        code: &str,
        key: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.key_event(false, code, key)
    }

    pub fn key_up(
        &mut self,
        code: &str,
        key: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.key_event(true, code, key)
    }

    fn map_normalized(&self, x: f64, y: f64) -> (i32, i32) {
        let x = x.clamp(0.0, 1.0);
        let y = y.clamp(0.0, 1.0);
        let px = self.origin_x
            + (x * (self.width.saturating_sub(1)) as f64).round() as i32;
        let py = self.origin_y
            + (y * (self.height.saturating_sub(1)) as f64).round() as i32;
        (px, py)
    }

    fn mouse_move_abs(&self, x: i32, y: i32) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        unsafe {
            SetCursorPos(x, y)?;
        }
        Ok(())
    }

    fn mouse_button(&self, down: bool, button: u8) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let btn = normalize_button(button);
        let flags = match (btn, down) {
            (1, true) => MOUSEEVENTF_LEFTDOWN,
            (1, false) => MOUSEEVENTF_LEFTUP,
            (2, true) => MOUSEEVENTF_MIDDLEDOWN,
            (2, false) => MOUSEEVENTF_MIDDLEUP,
            (3, true) => MOUSEEVENTF_RIGHTDOWN,
            (3, false) => MOUSEEVENTF_RIGHTUP,
            _ => return Err(format!("unsupported mouse button {btn}").into()),
        };
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        send_inputs(&[input])
    }

    fn key_event(
        &self,
        key_up: bool,
        code: &str,
        key: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let vk = browser_to_vk(code, key)
            .ok_or_else(|| format!("unknown key code={code:?} key={key:?}"))?;
        let mut flags = KEYBDINPUT::default();
        flags.wVk = VIRTUAL_KEY(vk);
        if key_up {
            flags.dwFlags = KEYEVENTF_KEYUP;
        }
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: flags,
            },
        };
        send_inputs(&[input])
    }
}

fn monitor_rect(monitor_index: u32) -> Option<RECT> {
    let mut search = MonitorSearch {
        index: 0,
        target: monitor_index,
        rect: None,
    };
    unsafe {
        let ok = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_monitor),
            LPARAM(&mut search as *mut MonitorSearch as _),
        );
        if !ok.as_bool() {
            return None;
        }
    }
    search.rect
}

unsafe extern "system" fn enum_monitor(
    _hmonitor: HMONITOR,
    _hdc: HDC,
    lprc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    unsafe {
        let search = &mut *(lparam.0 as *mut MonitorSearch);
        if search.index == search.target {
            search.rect = Some(*lprc);
            return BOOL(0);
        }
        search.index += 1;
        BOOL(1)
    }
}

fn normalize_button(button: u8) -> u8 {
    match button {
        0 => 1,
        b => b,
    }
}

fn send_inputs(inputs: &[INPUT]) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    unsafe {
        let sent = SendInput(inputs, size_of::<INPUT>() as i32);
        if sent != inputs.len() as u32 {
            return Err("SendInput 失败".into());
        }
    }
    Ok(())
}
