//! 浏览器 KeyboardEvent.code / key → X11 keysym。

/// 将浏览器按键解析为 X11 keysym（优先 `code`，可打印字符用 `key`）。
pub fn browser_to_keysym(code: &str, key: &str) -> Option<u32> {
    if let Some(ks) = keysym_from_code(code) {
        return Some(ks);
    }
    let mut chars = key.chars();
    let first = chars.next()?;
    if chars.next().is_none() && !first.is_control() {
        return Some(first as u32);
    }
    if let Some(c) = code.strip_prefix("Key").and_then(|s| s.chars().next()) {
        return Some(c.to_ascii_lowercase() as u32);
    }
    if let Some(d) = code.strip_prefix("Digit").and_then(|s| s.chars().next()) {
        return Some(d as u32);
    }
    None
}

fn keysym_from_code(code: &str) -> Option<u32> {
    Some(match code {
        "Enter" | "NumpadEnter" => 0xff0d,
        "Backspace" => 0xff08,
        "Tab" => 0xff09,
        "Escape" => 0xff1b,
        "Delete" => 0xffff,
        "Insert" => 0xff63,
        "Home" => 0xff50,
        "End" => 0xff57,
        "PageUp" => 0xff55,
        "PageDown" => 0xff56,
        "ArrowLeft" => 0xff51,
        "ArrowRight" => 0xff53,
        "ArrowUp" => 0xff52,
        "ArrowDown" => 0xff54,
        "Space" => 0x20,
        "CapsLock" => 0xffe5,
        "ShiftLeft" => 0xffe1,
        "ShiftRight" => 0xffe2,
        "ControlLeft" => 0xffe3,
        "ControlRight" => 0xffe4,
        "AltLeft" => 0xffe9,
        "AltRight" => 0xffea,
        "MetaLeft" | "OSLeft" => 0xffeb,
        "MetaRight" | "OSRight" => 0xffec,
        "Backquote" => 0x60,
        "Minus" => 0x2d,
        "Equal" => 0x3d,
        "BracketLeft" => 0x5b,
        "BracketRight" => 0x5d,
        "Backslash" => 0x5c,
        "Semicolon" => 0x3b,
        "Quote" => 0x27,
        "Comma" => 0x2c,
        "Period" => 0x2e,
        "Slash" => 0x2f,
        "F1" => 0xffbe,
        "F2" => 0xffbf,
        "F3" => 0xffc0,
        "F4" => 0xffc1,
        "F5" => 0xffc2,
        "F6" => 0xffc3,
        "F7" => 0xffc4,
        "F8" => 0xffc5,
        "F9" => 0xffc6,
        "F10" => 0xffc7,
        "F11" => 0xffc8,
        "F12" => 0xffc9,
        "Numpad0" => 0xffb0,
        "Numpad1" => 0xffb1,
        "Numpad2" => 0xffb2,
        "Numpad3" => 0xffb3,
        "Numpad4" => 0xffb4,
        "Numpad5" => 0xffb5,
        "Numpad6" => 0xffb6,
        "Numpad7" => 0xffb7,
        "Numpad8" => 0xffb8,
        "Numpad9" => 0xffb9,
        "NumpadAdd" => 0xffab,
        "NumpadSubtract" => 0xffad,
        "NumpadMultiply" => 0xffaa,
        "NumpadDivide" => 0xffaf,
        "NumpadDecimal" => 0xffae,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_enter_and_letters() {
        assert_eq!(browser_to_keysym("Enter", "Enter"), Some(0xff0d));
        assert_eq!(browser_to_keysym("KeyA", "a"), Some(b'a' as u32));
        assert_eq!(browser_to_keysym("KeyA", "A"), Some(b'A' as u32));
    }
}
