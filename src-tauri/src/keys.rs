//! Windows 虚拟键码 ↔ 快捷键里的键名（和 shortcuts.rs 用的写法一致，如 KeyA、Digit1、Space、F5）。
//! 纯函数，键盘钩子录入和「强制接管」查表都用它。

/// 修饰键位：和组合字符串里的顺序一致
pub const CTRL: u8 = 1;
pub const ALT: u8 = 2;
pub const SHIFT: u8 = 4;
pub const WIN: u8 = 8;

/// 修饰键本身的虚拟键码 → 修饰键位（左右键都算）
#[cfg_attr(not(windows), allow(dead_code))] // 只在 Windows 上调用，纯逻辑在各平台都能测
pub fn modifier_bit(vk: u16) -> Option<u8> {
    match vk {
        0x11 | 0xA2 | 0xA3 => Some(CTRL),  // VK_CONTROL, VK_LCONTROL, VK_RCONTROL
        0x12 | 0xA4 | 0xA5 => Some(ALT),   // VK_MENU, VK_LMENU, VK_RMENU
        0x10 | 0xA0 | 0xA1 => Some(SHIFT), // VK_SHIFT, VK_LSHIFT, VK_RSHIFT
        0x5B | 0x5C => Some(WIN),          // VK_LWIN, VK_RWIN
        _ => None,
    }
}

const NAMED: &[(u16, &str)] = &[
    (0x08, "Backspace"),
    (0x09, "Tab"),
    (0x0D, "Enter"),
    (0x13, "Pause"),
    (0x14, "CapsLock"),
    (0x1B, "Escape"),
    (0x20, "Space"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "ArrowLeft"),
    (0x26, "ArrowUp"),
    (0x27, "ArrowRight"),
    (0x28, "ArrowDown"),
    (0x2C, "PrintScreen"),
    (0x2D, "Insert"),
    (0x2E, "Delete"),
    (0x6A, "NumpadMultiply"),
    (0x6B, "NumpadAdd"),
    (0x6D, "NumpadSubtract"),
    (0x6E, "NumpadDecimal"),
    (0x6F, "NumpadDivide"),
    (0x91, "ScrollLock"),
    (0xBA, "Semicolon"),
    (0xBB, "Equal"),
    (0xBC, "Comma"),
    (0xBD, "Minus"),
    (0xBE, "Period"),
    (0xBF, "Slash"),
    (0xC0, "Backquote"),
    (0xDB, "BracketLeft"),
    (0xDC, "Backslash"),
    (0xDD, "BracketRight"),
    (0xDE, "Quote"),
];

/// 虚拟键码 → 键名；修饰键和不认识的键返回 None
pub fn vk_to_code(vk: u16) -> Option<String> {
    match vk {
        0x30..=0x39 => Some(format!("Digit{}", vk - 0x30)),
        0x41..=0x5A => Some(format!("Key{}", char::from(vk as u8))),
        0x60..=0x69 => Some(format!("Numpad{}", vk - 0x60)),
        0x70..=0x87 => Some(format!("F{}", vk - 0x70 + 1)),
        _ => NAMED.iter().find(|(v, _)| *v == vk).map(|(_, n)| n.to_string()),
    }
}

/// 键名 → 虚拟键码（vk_to_code 的反向）
pub fn code_to_vk(code: &str) -> Option<u16> {
    (0u16..=0xFF).find(|&vk| vk_to_code(vk).as_deref() == Some(code))
}

/// 修饰键位 + 主键 → 组合字符串，如 "control+alt+KeyK"；主键不认识返回 None
#[cfg_attr(not(windows), allow(dead_code))] // 只在 Windows 上调用，纯逻辑在各平台都能测
pub fn combo(mods: u8, vk: u16) -> Option<String> {
    let key = vk_to_code(vk)?;
    let names = modifier_names(mods);
    Some(if names.is_empty() { key } else { format!("{names}+{key}") })
}

/// 只有修饰键时的写法，如 "control+alt"（录入时实时显示用）
#[cfg_attr(not(windows), allow(dead_code))] // 只在 Windows 上调用，纯逻辑在各平台都能测
pub fn modifier_names(mods: u8) -> String {
    let names = [(CTRL, "control"), (ALT, "alt"), (SHIFT, "shift"), (WIN, "super")];
    names.iter().filter(|(b, _)| mods & b != 0).map(|(_, n)| *n).collect::<Vec<_>>().join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vk_names_by_category() {
        assert_eq!(vk_to_code(0x41).as_deref(), Some("KeyA"));
        assert_eq!(vk_to_code(0x5A).as_deref(), Some("KeyZ"));
        assert_eq!(vk_to_code(0x30).as_deref(), Some("Digit0"));
        assert_eq!(vk_to_code(0x69).as_deref(), Some("Numpad9"));
        assert_eq!(vk_to_code(0x70).as_deref(), Some("F1"));
        assert_eq!(vk_to_code(0x87).as_deref(), Some("F24"));
        assert_eq!(vk_to_code(0x20).as_deref(), Some("Space"));
        assert_eq!(vk_to_code(0xC0).as_deref(), Some("Backquote"));
        // 干扰数据：修饰键、紧挨着字母区的键码不能当主键
        for vk in [0x10, 0x11, 0x12, 0x5B, 0x5C, 0x40, 0x5D] {
            assert_eq!(vk_to_code(vk), None, "{vk:#x}");
        }
    }

    #[test]
    fn code_vk_round_trip() {
        for vk in 0u16..=0xFF {
            if let Some(code) = vk_to_code(vk) {
                assert_eq!(code_to_vk(&code), Some(vk), "{code}");
            }
        }
        assert_eq!(code_to_vk("KeyK"), Some(0x4B));
        assert_eq!(code_to_vk("Nope"), None);
    }

    #[test]
    fn combo_strings_parse_back_to_the_same_shortcut() {
        assert_eq!(combo(ALT, 0x20).as_deref(), Some("alt+Space"));
        assert_eq!(combo(WIN | CTRL, 0x4B).as_deref(), Some("control+super+KeyK"));
        assert_eq!(combo(0, 0x74).as_deref(), Some("F5"));
        assert_eq!(combo(ALT, 0x12), None);
        // 拼出来的字符串，快捷键解析认得，统一写法一致
        let s = combo(CTRL | ALT | SHIFT, 0x31).unwrap();
        assert_eq!(crate::shortcuts::canonical(&s).unwrap(), "shift+control+alt+Digit1");
    }

    #[test]
    fn every_key_name_is_accepted_by_the_shortcut_parser() {
        for vk in 0u16..=0xFF {
            if let Some(s) = combo(ALT, vk) {
                assert!(crate::shortcuts::parse(&s).is_ok(), "{s}");
            }
        }
    }

    #[test]
    fn modifier_names_in_fixed_order() {
        assert_eq!(modifier_names(WIN | CTRL), "control+super");
        assert_eq!(modifier_names(ALT), "alt");
        assert_eq!(modifier_names(0), "");
    }

    #[test]
    fn modifier_bits() {
        assert_eq!(modifier_bit(0xA4), Some(ALT));
        assert_eq!(modifier_bit(0x5C), Some(WIN));
        assert_eq!(modifier_bit(0x41), None);
    }
}
