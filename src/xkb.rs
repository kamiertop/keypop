//! xkbcommon 封装：按系统键盘布局（`$XKB_DEFAULT_*` / xkb 规则）把 evdev 键码翻译成可读名称，
//! 并维护 XKB 状态（Shift / CapsLock / 布局切换）以便得到实际字符。

use xkbcommon::xkb::keysyms;
use xkbcommon::xkb::{self, KeyDirection, Keycode, Keymap, Keysym, State};

/// 一个按键按下后的翻译结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyLabel {
    /// 显示文本，如 `T`、`Enter`、`F5`、`Left`。
    pub text: String,
    /// 是否为特殊功能键（非可打印字符）。
    pub special: bool,
}

/// evdev 键码 → 显示名称的翻译器。
pub struct KeyTranslator {
    /// `State` 内部引用 keymap，需保持其存活。
    _keymap: Keymap,
    state: State,
}

impl KeyTranslator {
    /// 使用系统默认布局创建；失败时返回 `None`（调用方退化为显示原始键码）。
    pub fn system() -> Option<Self> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        // 传空字符串表示各项均取默认值。
        let keymap =
            Keymap::new_from_names(&context, "", "", "", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS)?;
        let state = State::new(&keymap);
        Some(Self {
            _keymap: keymap,
            state,
        })
    }

    /// 按键按下：先更新修饰 / 布局状态，再翻译。
    pub fn press(&mut self, evdev_code: u16) -> KeyLabel {
        let key = keycode(evdev_code);
        self.state.update_key(key, KeyDirection::Down);
        self.label(key, evdev_code)
    }

    /// 按键抬起：只更新状态。
    pub fn release(&mut self, evdev_code: u16) {
        self.state.update_key(keycode(evdev_code), KeyDirection::Up);
    }

    fn label(&self, key: Keycode, evdev_code: u16) -> KeyLabel {
        let syms = self.state.key_get_syms(key);
        let Some(&sym) = syms.first() else {
            return KeyLabel {
                text: format!("Key({evdev_code})"),
                special: true,
            };
        };
        if is_special(sym) {
            let text = pretty_name(sym)
                .map(str::to_string)
                .unwrap_or_else(|| xkb::keysym_get_name(sym));
            return KeyLabel {
                text,
                special: true,
            };
        }
        // 普通键：优先用布局给出的 UTF-8 字符；Ctrl 组合下会得到控制字符，此时退回 keysym 名。
        let utf8 = self.state.key_get_utf8(key);
        if !utf8.is_empty() && utf8.chars().all(|c| !c.is_control()) {
            return KeyLabel {
                text: utf8,
                special: false,
            };
        }
        KeyLabel {
            text: xkb::keysym_get_name(sym),
            special: is_special(sym),
        }
    }
}

/// evdev 键码与 X keycode 之间固定相差 8。
fn keycode(evdev_code: u16) -> Keycode {
    Keycode::new(u32::from(evdev_code) + 8)
}

/// 特殊功能键：Esc / Enter / Tab / Backspace / Delete / 方向键 / F1–F35 / 小键盘 / 修饰键等。
#[allow(non_upper_case_globals)] // X keysym 常量沿用 X11 的混合大小写命名
fn is_special(sym: Keysym) -> bool {
    use keysyms::*;
    if sym.is_function_key()
        || sym.is_cursor_key()
        || sym.is_pf_key()
        || sym.is_keypad_key()
        || sym.is_misc_function_key()
        || sym.is_modifier_key()
    {
        return true;
    }
    matches!(
        sym.raw(),
        KEY_Escape
            | KEY_Return
            | KEY_KP_Enter
            | KEY_BackSpace
            | KEY_Tab
            | KEY_ISO_Left_Tab
            | KEY_space
            | KEY_Delete
            | KEY_Insert
            | KEY_Menu
            | KEY_Print
            | KEY_Pause
            | KEY_Caps_Lock
            | KEY_Num_Lock
            | KEY_Scroll_Lock
            | KEY_Sys_Req
            | KEY_Break
            | KEY_Multi_key
            | KEY_Execute
            | KEY_Cancel
            | KEY_Help
            | KEY_Undo
            | KEY_Redo
            | KEY_Find
            | KEY_Select
            | KEY_Mode_switch
    )
}

/// 常见特殊键的友好名称；未列出的（如 `F5`、`KP_1`）直接使用 keysym 名。
#[allow(non_upper_case_globals)]
fn pretty_name(sym: Keysym) -> Option<&'static str> {
    use keysyms::*;
    Some(match sym.raw() {
        KEY_Escape => "Esc",
        KEY_Return | KEY_KP_Enter => "Enter",
        KEY_BackSpace => "Backspace",
        KEY_Delete => "Delete",
        KEY_Insert => "Insert",
        KEY_Home => "Home",
        KEY_End => "End",
        KEY_Page_Up => "PageUp",
        KEY_Page_Down => "PageDown",
        KEY_Left => "Left",
        KEY_Up => "Up",
        KEY_Right => "Right",
        KEY_Down => "Down",
        KEY_Print => "PrtSc",
        // 多数布局下 Pause 键的 keysym 是 Break（或二者可切换）
        KEY_Pause | KEY_Break => "Pause",
        KEY_Menu => "Menu",
        KEY_space => "Space",
        KEY_Tab | KEY_ISO_Left_Tab => "Tab",
        KEY_Caps_Lock => "CapsLock",
        KEY_Num_Lock => "NumLock",
        KEY_Scroll_Lock => "ScrollLock",
        KEY_Super_L | KEY_Super_R => "Super",
        KEY_Shift_L | KEY_Shift_R => "Shift",
        KEY_Control_L | KEY_Control_R => "Ctrl",
        KEY_Alt_L | KEY_Alt_R => "Alt",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 需要 xkb 数据文件（`xkb-data` / `xkeyboard-config`）；缺失时跳过。
    fn translator() -> Option<KeyTranslator> {
        KeyTranslator::system()
    }

    #[test]
    fn letters_follow_shift_state() {
        let Some(mut xkb) = translator() else { return };
        // evdev: KEY_A = 30, KEY_LEFTSHIFT = 42
        assert_eq!(xkb.press(30).text, "a");
        xkb.press(42);
        assert_eq!(xkb.press(30).text, "A");
        xkb.release(42);
        assert_eq!(xkb.press(30).text, "a");
    }

    #[test]
    fn special_keys_have_friendly_names() {
        let Some(mut xkb) = translator() else { return };
        // KEY_ENTER = 28, KEY_BACKSPACE = 14, KEY_ESC = 1, KEY_F5 = 63, KEY_UP = 103, KEY_PAUSE = 119
        for (code, text) in [
            (28, "Enter"),
            (14, "Backspace"),
            (1, "Esc"),
            (63, "F5"),
            (103, "Up"),
            (119, "Pause"),
        ] {
            let label = xkb.press(code);
            assert!(label.special, "{code} should be special: {label:?}");
            assert_eq!(label.text, text);
            xkb.release(code);
        }
    }

    #[test]
    fn ctrl_combo_falls_back_to_keysym_name() {
        let Some(mut xkb) = translator() else { return };
        // KEY_LEFTCTRL = 29 按住时按 KEY_A = 30：UTF-8 为控制字符 \x01，应退回 keysym 名。
        xkb.press(29);
        assert_eq!(xkb.press(30).text, "a");
    }
}
