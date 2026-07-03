//! Linux X11 鼠标/键盘注入（XTest）。

use std::collections::HashMap;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    get_keyboard_mapping, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, KEY_PRESS_EVENT,
    KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT,
};
use x11rb::protocol::xtest;
use x11rb::rust_connection::RustConnection;

use crate::keysym::browser_to_keysym;

const MOTION_ABSOLUTE: u8 = 0;

pub struct X11MouseInjector {
    conn: RustConnection,
    root: u32,
    width: u32,
    height: u32,
    keysym_to_keycode: HashMap<u32, u8>,
}

impl X11MouseInjector {
    pub fn open(display: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let (conn, screen_num) = RustConnection::connect(Some(display))?;
        let setup = conn.setup();
        let screen = &setup.roots[screen_num];
        let root = screen.root;
        let width = screen.width_in_pixels as u32;
        let height = screen.height_in_pixels as u32;

        let _ = xtest::get_version(&conn, 2, 2)?.reply()?;
        let keysym_to_keycode = build_keysym_map(&conn)?;

        Ok(Self {
            conn,
            root,
            width,
            height,
            keysym_to_keycode,
        })
    }

    pub fn screen_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn map_normalized(&self, x: f64, y: f64) -> (i16, i16) {
        let x = x.clamp(0.0, 1.0);
        let y = y.clamp(0.0, 1.0);
        let px = (x * (self.width.saturating_sub(1)) as f64).round() as i16;
        let py = (y * (self.height.saturating_sub(1)) as f64).round() as i16;
        (px, py)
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
        self.button_event(BUTTON_PRESS_EVENT, button)
    }

    pub fn mouse_up_norm(
        &mut self,
        x: f64,
        y: f64,
        button: u8,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let (px, py) = self.map_normalized(x, y);
        self.mouse_move_abs(px, py)?;
        self.button_event(BUTTON_RELEASE_EVENT, button)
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
        self.key_event(KEY_PRESS_EVENT, code, key)
    }

    pub fn key_up(
        &mut self,
        code: &str,
        key: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.key_event(KEY_RELEASE_EVENT, code, key)
    }

    fn key_event(
        &mut self,
        kind: u8,
        code: &str,
        key: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let keysym = browser_to_keysym(code, key)
            .ok_or_else(|| format!("unknown key code={code:?} key={key:?}"))?;
        let keycode = self
            .keysym_to_keycode
            .get(&keysym)
            .copied()
            .ok_or_else(|| format!("no keycode for keysym 0x{keysym:x} ({code})"))?;
        xtest::fake_input(&self.conn, kind, keycode, 0, 0, 0, 0, 0)?;
        self.conn.flush()?;
        Ok(())
    }

    fn mouse_move_abs(&mut self, x: i16, y: i16) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        xtest::fake_input(
            &self.conn,
            MOTION_NOTIFY_EVENT,
            MOTION_ABSOLUTE,
            0,
            self.root,
            x,
            y,
            0,
        )?;
        self.conn.flush()?;
        Ok(())
    }

    fn button_event(&mut self, kind: u8, button: u8) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let btn = normalize_button(button);
        xtest::fake_input(&self.conn, kind, btn, 0, self.root, 0, 0, 0)?;
        self.conn.flush()?;
        Ok(())
    }
}

fn normalize_button(button: u8) -> u8 {
    match button {
        0 => 1,
        b => b,
    }
}

fn build_keysym_map(conn: &RustConnection) -> Result<HashMap<u32, u8>, Box<dyn std::error::Error + Send + Sync>> {
    let setup = conn.setup();
    let min_kc = setup.min_keycode;
    let max_kc = setup.max_keycode;
    let count = max_kc.saturating_sub(min_kc).saturating_add(1);
    let mapping = get_keyboard_mapping(conn, min_kc, count)?.reply()?;
    let stride = mapping.keysyms_per_keycode as usize;
    let mut map = HashMap::new();
    for (i, chunk) in mapping.keysyms.chunks(stride).enumerate() {
        let keycode = min_kc.saturating_add(i as u8);
        for &keysym in chunk {
            if keysym != 0 {
                map.entry(keysym).or_insert(keycode);
            }
        }
    }
    Ok(map)
}
