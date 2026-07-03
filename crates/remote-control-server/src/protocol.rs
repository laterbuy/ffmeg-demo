//! Web → 控制服务 的 JSON 协议（与采集/编码无关）。

use serde::Deserialize;

/// 客户端发来的输入事件（坐标均为相对控制区域 0.0~1.0）。
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum InputEvent {
    MouseMove {
        x: f64,
        y: f64,
    },
    MouseDown {
        x: f64,
        y: f64,
        #[serde(default)]
        button: u8,
    },
    MouseUp {
        x: f64,
        y: f64,
        #[serde(default)]
        button: u8,
    },
    Click {
        x: f64,
        y: f64,
        #[serde(default = "default_button")]
        button: u8,
    },
    KeyDown {
        code: String,
        key: String,
    },
    KeyUp {
        code: String,
        key: String,
    },
}

fn default_button() -> u8 {
    1
}

impl InputEvent {
    pub fn parse_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_mousemove() {
        let ev = InputEvent::parse_json(r#"{"type":"mousemove","x":0.5,"y":0.5}"#).unwrap();
        assert!(matches!(ev, InputEvent::MouseMove { .. }));
    }

    #[test]
    fn parse_click_default_button() {
        let ev = InputEvent::parse_json(r#"{"type":"click","x":0.1,"y":0.2}"#).unwrap();
        match ev {
            InputEvent::Click { button, .. } => assert_eq!(button, 1),
            _ => panic!("expected click"),
        }
    }

    #[test]
    fn parse_keydown() {
        let ev = InputEvent::parse_json(r#"{"type":"keydown","code":"KeyA","key":"a"}"#).unwrap();
        assert!(matches!(ev, InputEvent::KeyDown { .. }));
    }
}
