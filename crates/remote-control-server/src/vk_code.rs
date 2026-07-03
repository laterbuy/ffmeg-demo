//! 浏览器 KeyboardEvent.code / key → Windows 虚拟键码 (VK_*)。

/// 将浏览器按键解析为 VK 码（优先 `code`）。
pub fn browser_to_vk(code: &str, key: &str) -> Option<u16> {
    if let Some(vk) = vk_from_code(code) {
        return Some(vk);
    }
    let mut chars = key.chars();
    let first = chars.next()?;
    if chars.next().is_none() && first.is_ascii() && !first.is_control() {
        return Some(first.to_ascii_uppercase() as u16);
    }
    if let Some(c) = code.strip_prefix("Key").and_then(|s| s.chars().next()) {
        return Some(c.to_ascii_uppercase() as u16);
    }
    if let Some(d) = code.strip_prefix("Digit").and_then(|s| s.chars().next()) {
        return Some(d as u16);
    }
    None
}

fn vk_from_code(code: &str) -> Option<u16> {
    Some(match code {
        "Enter" | "NumpadEnter" => 0x0D,
        "Backspace" => 0x08,
        "Tab" => 0x09,
        "Escape" => 0x1B,
        "Delete" => 0x2E,
        "Insert" => 0x2D,
        "Home" => 0x24,
        "End" => 0x23,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "ArrowLeft" => 0x25,
        "ArrowRight" => 0x27,
        "ArrowUp" => 0x26,
        "ArrowDown" => 0x28,
        "Space" => 0x20,
        "CapsLock" => 0x14,
        "ShiftLeft" | "ShiftRight" => 0x10,
        "ControlLeft" | "ControlRight" => 0x11,
        "AltLeft" | "AltRight" => 0x12,
        "MetaLeft" | "MetaRight" | "OSLeft" | "OSRight" => 0x5B,
        "Backquote" => 0xC0,
        "Minus" => 0xBD,
        "Equal" => 0xBB,
        "BracketLeft" => 0xDB,
        "BracketRight" => 0xDD,
        "Backslash" => 0xDC,
        "Semicolon" => 0xBA,
        "Quote" => 0xDE,
        "Comma" => 0xBC,
        "Period" => 0xBE,
        "Slash" => 0xBF,
        "F1" => 0x70,
        "F2" => 0x71,
        "F3" => 0x72,
        "F4" => 0x73,
        "F5" => 0x74,
        "F6" => 0x75,
        "F7" => 0x76,
        "F8" => 0x77,
        "F9" => 0x78,
        "F10" => 0x79,
        "F11" => 0x7A,
        "F12" => 0x7B,
        "Numpad0" => 0x60,
        "Numpad1" => 0x61,
        "Numpad2" => 0x62,
        "Numpad3" => 0x63,
        "Numpad4" => 0x64,
        "Numpad5" => 0x65,
        "Numpad6" => 0x66,
        "Numpad7" => 0x67,
        "Numpad8" => 0x68,
        "Numpad9" => 0x69,
        "NumpadAdd" => 0x6B,
        "NumpadSubtract" => 0x6D,
        "NumpadMultiply" => 0x6A,
        "NumpadDivide" => 0x6F,
        "NumpadDecimal" => 0x6E,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_enter_and_letters() {
        assert_eq!(browser_to_vk("Enter", "Enter"), Some(0x0D));
        assert_eq!(browser_to_vk("KeyA", "a"), Some(b'A' as u16));
    }
}
