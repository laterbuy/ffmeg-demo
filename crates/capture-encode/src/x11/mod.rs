//! X11 内部实现：XRandR 显示器与窗口枚举。

use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, MapState};
use x11rb::rust_connection::RustConnection;

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub index: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub id: u32,
    pub title: String,
}

fn connect(display: &str) -> Result<(RustConnection, u32, usize), Box<dyn std::error::Error>> {
    let (conn, screen_num) = RustConnection::connect(Some(display))?;
    let root = conn.setup().roots[screen_num].root;
    Ok((conn, root, screen_num))
}

/// 枚举 XRandR 显示器（多屏 `--monitor` 用）。
pub fn list_monitors(display: &str) -> Result<Vec<MonitorInfo>, Box<dyn std::error::Error>> {
    let (conn, root, screen_num) = connect(display)?;

    if let Ok(reply) = conn.randr_get_monitors(root, true)?.reply() {
        if !reply.monitors.is_empty() {
            let mut out = Vec::with_capacity(reply.monitors.len());
            for (i, m) in reply.monitors.iter().enumerate() {
                let name = atom_name(&conn, m.name).unwrap_or_else(|_| format!("Monitor{i}"));
                out.push(MonitorInfo {
                    index: i as u32,
                    x: m.x as i32,
                    y: m.y as i32,
                    width: m.width as u32,
                    height: m.height as u32,
                    name,
                });
            }
            return Ok(out);
        }
    }

    // 回退：单屏 root 尺寸（无 XRandR 1.5 GetMonitors）
    let screen = &conn.setup().roots[screen_num];
    Ok(vec![MonitorInfo {
        index: 0,
        x: 0,
        y: 0,
        width: screen.width_in_pixels as u32,
        height: screen.height_in_pixels as u32,
        name: "Screen0".into(),
    }])
}

/// 按索引取显示器区域（x11grab 的 grab_x/grab_y/video_size）。
pub fn monitor_at(display: &str, idx: u32) -> Result<MonitorInfo, String> {
    let monitors = list_monitors(display).map_err(|e| e.to_string())?;
    let count = monitors.len();
    monitors
        .into_iter()
        .find(|m| m.index == idx)
        .ok_or_else(|| format!("显示器索引 {idx} 不存在（共 {count} 个，有效 0..={})", count.saturating_sub(1)))
}

/// 枚举 _NET_CLIENT_LIST 可见窗口。
pub fn list_windows(display: &str) -> Result<Vec<WindowInfo>, Box<dyn std::error::Error>> {
    let (conn, root, _) = connect(display)?;

    let net_client_list = intern_atom(&conn, b"_NET_CLIENT_LIST")?;
    let prop = conn
        .get_property(
            false,
            root,
            net_client_list,
            AtomEnum::WINDOW,
            0,
            u32::MAX / 4,
        )?
        .reply()?;

    let net_wm_name = intern_atom(&conn, b"_NET_WM_NAME")?;
    let wm_name = intern_atom(&conn, b"WM_NAME")?;
    let utf8_string = intern_atom(&conn, b"UTF8_STRING")?;

    let mut windows = Vec::new();
    for wid in prop.value32().into_iter().flatten() {
        let attrs = match conn.get_window_attributes(wid)?.reply() {
            Ok(a) => a,
            Err(_) => continue,
        };
        if attrs.map_state != MapState::VIEWABLE {
            continue;
        }
        let title = window_title(&conn, wid, net_wm_name, wm_name, utf8_string);
        windows.push(WindowInfo { id: wid, title });
    }

    windows.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(windows)
}

fn intern_atom(conn: &RustConnection, name: &[u8]) -> Result<Atom, Box<dyn std::error::Error>> {
    Ok(conn.intern_atom(false, name)?.reply()?.atom)
}

fn atom_name(conn: &RustConnection, atom: Atom) -> Result<String, Box<dyn std::error::Error>> {
    let name = conn.get_atom_name(atom)?.reply()?.name;
    Ok(String::from_utf8_lossy(&name).into_owned())
}

fn window_title(
    conn: &RustConnection,
    window: u32,
    net_wm_name: Atom,
    wm_name: Atom,
    utf8_string: Atom,
) -> String {
    if let Ok(cookie) = conn.get_property(false, window, net_wm_name, utf8_string, 0, 4096) {
        if let Ok(reply) = cookie.reply() {
            if !reply.value.is_empty() {
                return String::from_utf8_lossy(&reply.value).into_owned();
            }
        }
    }
    if let Ok(cookie) = conn.get_property(false, window, wm_name, AtomEnum::STRING, 0, 4096) {
        if let Ok(reply) = cookie.reply() {
            if !reply.value.is_empty() {
                return String::from_utf8_lossy(&reply.value)
                    .trim_end_matches('\0')
                    .to_owned();
            }
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_info_fields() {
        let m = MonitorInfo {
            index: 0,
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            name: "HDMI-1".into(),
        };
        assert_eq!(m.width, 1920);
    }
}
