//! 修饰键与显示状态机：
//! - 统一输出顺序 `Super + Ctrl + Shift + Alt + Key`
//! - 三种显示模式：`combos`（仅组合键）/ `shortcuts`（组合键 + 特殊键）/ `all`（普通字符拼成一行）
//! - 防刷屏：同一按键 / 组合在合并窗口内连续触发（含内核自动重复）时递增 `repeat`
//! - 全局暂停热键（默认 `Ctrl+Alt+Pause`），暂停状态下同样生效以便恢复
//!
//! 所有设备线程送来的原始事件统一进入这里，因此修饰键状态是跨设备的。

use std::collections::HashSet;

use crate::proto::{Config, DisplayMode, KeyKind, Message};
use evdev::KeyCode;

use crate::xkb::{KeyLabel, KeyTranslator};

/// 参与组合显示的修饰键。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mod {
    Super,
    Ctrl,
    Shift,
    Alt,
}

/// 统一输出顺序。
const ORDER: [Mod; 4] = [Mod::Super, Mod::Ctrl, Mod::Shift, Mod::Alt];

// evdev 修饰键键码（linux/input-event-codes.h）
const LEFTCTRL: u16 = KeyCode::KEY_LEFTCTRL.0;
const RIGHTCTRL: u16 = KeyCode::KEY_RIGHTCTRL.0;
const LEFTSHIFT: u16 = KeyCode::KEY_LEFTSHIFT.0;
const RIGHTSHIFT: u16 = KeyCode::KEY_RIGHTSHIFT.0;
const LEFTALT: u16 = KeyCode::KEY_LEFTALT.0;
const RIGHTALT: u16 = KeyCode::KEY_RIGHTALT.0;
const LEFTMETA: u16 = KeyCode::KEY_LEFTMETA.0;
const RIGHTMETA: u16 = KeyCode::KEY_RIGHTMETA.0;

impl Mod {
    fn from_code(code: u16) -> Option<Self> {
        Some(match code {
            LEFTCTRL | RIGHTCTRL => Mod::Ctrl,
            LEFTSHIFT | RIGHTSHIFT => Mod::Shift,
            LEFTALT | RIGHTALT => Mod::Alt,
            LEFTMETA | RIGHTMETA => Mod::Super,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Mod::Super => "Super",
            Mod::Ctrl => "Ctrl",
            Mod::Shift => "Shift",
            Mod::Alt => "Alt",
        }
    }
}

/// 状态机产出的动作，由 main 决定如何处理。
#[derive(Debug, PartialEq)]
pub enum Event {
    /// 需要广播给所有客户端的消息。
    Broadcast(Message),
    /// 命中了暂停热键。
    TogglePause,
    Shortcut(Option<String>),
}

/// 最近一次推送的按键，用于连击合并。
#[derive(Debug)]
struct Last {
    text: String,
    kind: KeyKind,
    code: u16,
    label: String,
    ts: u64,
    repeat: u32,
}

/// 暂停热键，如 `Ctrl+Alt+Pause`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hotkey {
    mods: Vec<Mod>,
    key: String,
}

impl Hotkey {
    pub fn parse(spec: &str) -> Self {
        let mut mods = HashSet::new();
        let mut key = String::new();
        for part in spec.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "super" | "meta" | "win" | "cmd" => {
                    mods.insert(Mod::Super);
                }
                "ctrl" | "control" => {
                    mods.insert(Mod::Ctrl);
                }
                "shift" => {
                    mods.insert(Mod::Shift);
                }
                "alt" | "option" => {
                    mods.insert(Mod::Alt);
                }
                _ => key = part.to_string(),
            }
        }
        Self {
            mods: ORDER.iter().filter(|m| mods.contains(m)).copied().collect(),
            key,
        }
    }

    fn matches(&self, held: &[Mod], key: &str) -> bool {
        !self.key.is_empty()
            && held.len() == self.mods.len()
            && self.mods.iter().all(|m| held.contains(m))
            && key.eq_ignore_ascii_case(&self.key)
    }
}

/// 显示状态机。
pub struct Engine {
    xkb: Option<KeyTranslator>,
    /// 当前配置（主程序 是 config.toml 的权威副本）。
    pub cfg: Config,
    /// 当前按住的修饰键（按下顺序）。
    held: Vec<Mod>,
    /// 仅按下了修饰键且尚未触发任何其他键时记录该修饰键，用于松开时单独显示。
    solo_mod: Option<Mod>,
    last: Option<Last>,
    /// 全键盘模式下正在拼接的字符行。
    line: String,
    line_ts: u64,
    hotkey: Hotkey,
    pub recording: bool,
}

impl Engine {
    pub fn new(cfg: Config) -> Self {
        let hotkey = Hotkey::parse(&cfg.pause_hotkey);
        Self {
            xkb: KeyTranslator::system(),
            cfg,
            held: Vec::new(),
            solo_mod: None,
            last: None,
            line: String::new(),
            line_ts: 0,
            hotkey,
            recording: false,
        }
    }

    /// 是否成功加载了系统键盘布局。
    pub fn has_xkb(&self) -> bool {
        self.xkb.is_some()
    }

    /// 替换配置（热加载）；运行时状态复位。
    pub fn set_config(&mut self, cfg: Config) {
        self.hotkey = Hotkey::parse(&cfg.pause_hotkey);
        self.cfg = cfg;
        self.solo_mod = None;
        self.last = None;
        self.line.clear();
    }

    /// 处理一条原始按键事件。
    pub fn on_raw(&mut self, code: u16, value: i32, ts: u64) -> Option<Event> {
        if let Some(m) = Mod::from_code(code) {
            match value {
                1 => {
                    let was_empty = self.held.is_empty();
                    if !self.held.contains(&m) {
                        self.held.push(m);
                    }
                    self.solo_mod = if was_empty { Some(m) } else { None };
                    if let Some(xkb) = &mut self.xkb {
                        xkb.press(code);
                    }
                }
                0 => {
                    self.held.retain(|h| *h != m);
                    if let Some(xkb) = &mut self.xkb {
                        xkb.release(code);
                    }
                    let solo = self.solo_mod.take();
                    if solo == Some(m)
                        && self.held.is_empty()
                        && self.cfg.solo_modifiers
                        && !self.cfg.paused
                        && !self.recording
                    {
                        self.line.clear();
                        let text = m.name().to_string();
                        self.last = Some(Last {
                            text: text.clone(),
                            kind: KeyKind::Special,
                            code,
                            label: text.clone(),
                            ts,
                            repeat: 1,
                        });
                        return Some(Event::Broadcast(Message::key(
                            text,
                            KeyKind::Special,
                            1,
                            ts,
                        )));
                    }
                }
                _ => {}
            }
            return None;
        }

        if value == 1 {
            self.solo_mod = None;
        }

        match value {
            1 => self.on_press(code, ts),
            2 => self.on_repeat(code, ts),
            0 => {
                if let Some(xkb) = &mut self.xkb {
                    xkb.release(code);
                }
                None
            }
            _ => None,
        }
    }

    fn on_press(&mut self, code: u16, ts: u64) -> Option<Event> {
        let label = match &mut self.xkb {
            Some(xkb) => xkb.press(code),
            None => KeyLabel {
                text: format!("Key({code})"),
                special: true,
            },
        };

        if self.recording {
            if label.text == "Esc" {
                return Some(Event::Shortcut(None));
            }
            if self.held.is_empty() || label.text.contains('+') {
                return None;
            }
            let spec = format!(
                "{}+{}",
                self.mods_text().replace(" + ", "+"),
                upper_if_letter(&label.text)
            );
            return Some(Event::Shortcut(Some(spec)));
        }
        // 暂停热键优先于一切：暂停状态下也要能恢复。
        if self.hotkey.matches(&self.held, &label.text) {
            self.last = None;
            return Some(Event::TogglePause);
        }

        if self.cfg.paused {
            return None;
        }

        let kind = if !self.held.is_empty() {
            KeyKind::Combo
        } else if label.special {
            KeyKind::Special
        } else {
            KeyKind::Text
        };

        let text = match kind {
            KeyKind::Combo => format!("{} + {}", self.mods_text(), upper_if_letter(&label.text)),
            _ => label.text.clone(),
        };

        // 全键盘模式：普通字符拼成一行，超时后另起一行。
        if kind == KeyKind::Text && self.cfg.mode == DisplayMode::All {
            if ts.saturating_sub(self.line_ts) <= self.cfg.timing.line_window_ms
                && !self.line.is_empty()
            {
                if self.line.len() >= 160 {
                    self.line.clear()
                }
                self.line.push_str(&text);
            } else {
                self.line = text;
            }
            self.line_ts = ts;
            self.last = Some(Last {
                text: self.line.clone(),
                kind,
                code,
                label: label.text,
                ts,
                repeat: 1,
            });
            return Some(Event::Broadcast(Message::key(
                self.line.clone(),
                kind,
                1,
                ts,
            )));
        }

        self.line.clear();

        // 快捷键 / 仅组合键模式：不显示单独按下的普通字符；
        // 仅组合键模式：连单独按下的特殊键也不显示。
        if kind == KeyKind::Text
            || (kind == KeyKind::Special && self.cfg.mode == DisplayMode::Combos)
        {
            self.last = None;
            return None;
        }

        // 连击合并
        let repeat = match &self.last {
            Some(l)
                if l.text == text && ts.saturating_sub(l.ts) <= self.cfg.timing.merge_window_ms =>
            {
                l.repeat + 1
            }
            _ => 1,
        };
        self.last = Some(Last {
            text: text.clone(),
            kind,
            code,
            label: label.text,
            ts,
            repeat,
        });
        Some(Event::Broadcast(Message::key(text, kind, repeat, ts)))
    }

    /// 内核自动重复（value == 2）：视为同一键再次触发。
    fn on_repeat(&mut self, code: u16, ts: u64) -> Option<Event> {
        if self.cfg.paused {
            return None;
        }
        let Some(l) = &mut self.last else {
            return None;
        };
        if l.code != code {
            return None;
        }
        if ts.saturating_sub(l.ts) > self.cfg.timing.merge_window_ms {
            return None;
        }
        l.ts = ts;
        if l.kind == KeyKind::Text {
            if self.line.len() >= 160 {
                self.line.clear()
            }
            self.line.push_str(&l.label);
            l.text = self.line.clone();
            l.repeat = 1;
        } else {
            l.repeat += 1;
        }
        Some(Event::Broadcast(Message::key(
            l.text.clone(),
            l.kind,
            l.repeat,
            ts,
        )))
    }

    fn mods_text(&self) -> String {
        ORDER
            .iter()
            .filter(|m| self.held.contains(m))
            .map(|m| m.name())
            .collect::<Vec<_>>()
            .join(" + ")
    }
}

/// 组合键中的单个字母用大写显示：`Ctrl + a` → `Ctrl + A`。
fn upper_if_letter(s: &str) -> String {
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() => c.to_ascii_uppercase().to_string(),
        _ => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(mode: DisplayMode) -> Engine {
        Engine::new(Config {
            mode,
            ..Config::default()
        })
    }

    fn msgs(events: Vec<Option<Event>>) -> Vec<String> {
        events
            .into_iter()
            .filter_map(|e| match e {
                Some(Event::Broadcast(Message::Key { text, repeat, .. })) => Some(if repeat > 1 {
                    format!("{text} x{repeat}")
                } else {
                    text
                }),
                _ => None,
            })
            .collect()
    }

    // 键码：KEY_LEFTCTRL=29, KEY_LEFTSHIFT=42, KEY_LEFTALT=56, KEY_LEFTMETA=125, KEY_T=20, KEY_A=30,
    //       KEY_BACKSPACE=14, KEY_ENTER=28, KEY_F5=63, KEY_PAUSE=119
    #[test]
    fn combo_is_ordered_super_ctrl_shift_alt_key() {
        let mut e = engine(DisplayMode::Shortcuts);
        let out = vec![
            e.on_raw(42, 1, 1000),  // Shift
            e.on_raw(56, 1, 1000),  // Alt
            e.on_raw(125, 1, 1000), // Super
            e.on_raw(29, 1, 1000),  // Ctrl
            e.on_raw(20, 1, 1000),  // T
            e.on_raw(20, 0, 1100),
        ];
        assert_eq!(msgs(out), ["Super + Ctrl + Shift + Alt + T"]);
    }

    #[test]
    fn shortcuts_mode_hides_plain_chars() {
        let mut e = engine(DisplayMode::Shortcuts);
        let out = vec![e.on_raw(30, 1, 1000), e.on_raw(30, 0, 1100)];
        assert!(msgs(out).is_empty());
        let out = vec![e.on_raw(63, 1, 1200), e.on_raw(63, 0, 1300)];
        assert_eq!(msgs(out), ["F5"]);
    }

    #[test]
    fn combos_mode_shows_only_modifier_combos() {
        let mut e = engine(DisplayMode::Combos);
        // 单独的 F5 / Esc / 普通字母都不显示
        let out = vec![
            e.on_raw(63, 1, 1000),
            e.on_raw(63, 0, 1050),
            e.on_raw(1, 1, 1100), // KEY_ESC
            e.on_raw(1, 0, 1150),
            e.on_raw(30, 1, 1200),
            e.on_raw(30, 0, 1250),
        ];
        assert!(msgs(out).is_empty());
        // Ctrl + F5 显示
        let out = vec![
            e.on_raw(29, 1, 2000),
            e.on_raw(63, 1, 2000),
            e.on_raw(63, 0, 2050),
            e.on_raw(29, 0, 2100),
        ];
        assert_eq!(msgs(out), ["Ctrl + F5"]);
    }

    #[test]
    fn all_mode_joins_chars_into_a_line() {
        let mut e = engine(DisplayMode::All);
        let out = vec![
            e.on_raw(30, 1, 1000),
            e.on_raw(30, 0, 1050),
            e.on_raw(48, 1, 1200), // KEY_B
            e.on_raw(48, 0, 1250),
            e.on_raw(30, 1, 2200), // 超过 800ms 窗口：另起一行
            e.on_raw(30, 0, 2250),
        ];
        assert_eq!(msgs(out), ["a", "ab", "a"]);
    }

    #[test]
    fn repeat_merges_within_window() {
        let mut e = engine(DisplayMode::Shortcuts);
        let out = vec![
            e.on_raw(14, 1, 1000),
            e.on_raw(14, 0, 1050),
            e.on_raw(14, 1, 1500), // 500ms 内再次按下 → x2
            e.on_raw(14, 0, 1550),
            e.on_raw(14, 1, 1600),
            e.on_raw(14, 2, 1800), // 内核自动重复 → x4
            e.on_raw(14, 2, 1830),
            e.on_raw(14, 0, 1900),
            e.on_raw(14, 1, 3500), // 超出 1000ms 合并窗口 → 重新计数
            e.on_raw(14, 0, 3600),
        ];
        assert_eq!(
            msgs(out),
            [
                "Backspace",
                "Backspace x2",
                "Backspace x3",
                "Backspace x4",
                "Backspace x5",
                "Backspace"
            ]
        );
    }

    #[test]
    fn pause_hotkey_toggles_and_silences_while_paused() {
        let mut e = engine(DisplayMode::Shortcuts);
        let out = [
            e.on_raw(29, 1, 1000),
            e.on_raw(56, 1, 1000),
            e.on_raw(119, 1, 1000),
        ];
        assert_eq!(out[2], Some(Event::TogglePause));

        e.cfg.paused = true;
        let out = vec![e.on_raw(63, 1, 2000), e.on_raw(63, 0, 2100)];
        assert!(msgs(out).is_empty());

        // 暂停状态下热键仍然生效
        let out = e.on_raw(119, 1, 3000);
        assert_eq!(out, Some(Event::TogglePause));
    }

    #[test]
    fn hotkey_parser() {
        let h = Hotkey::parse("Ctrl + Alt + Pause");
        assert_eq!(h.mods, [Mod::Ctrl, Mod::Alt]);
        assert_eq!(h.key, "Pause");
        assert!(h.matches(&[Mod::Ctrl, Mod::Alt], "Pause"));
        assert!(!h.matches(&[Mod::Ctrl], "Pause"));
        assert!(!h.matches(&[Mod::Ctrl, Mod::Alt], "Esc"));
    }
    #[test]
    fn solo_modifier_fires_on_release_only_when_enabled() {
        let mut e = engine(DisplayMode::Shortcuts);
        let out = vec![e.on_raw(125, 1, 1000), e.on_raw(125, 0, 1100)];
        assert!(msgs(out).is_empty());

        e.cfg.solo_modifiers = true;
        let out = vec![e.on_raw(125, 1, 2000), e.on_raw(125, 0, 2100)];
        assert_eq!(msgs(out), ["Super"]);

        // 组合键不会额外触发单独修饰键
        let out = vec![
            e.on_raw(125, 1, 3000),
            e.on_raw(20, 1, 3050),
            e.on_raw(20, 0, 3100),
            e.on_raw(125, 0, 3150),
        ];
        assert_eq!(msgs(out), ["Super + T"]);
    }

    #[test]
    fn record_shortcut_and_cancel_without_broadcast() {
        let mut e = engine(DisplayMode::All);
        e.recording = true;
        assert_eq!(e.on_raw(30, 1, 1), None);
        e.on_raw(30, 0, 2);
        assert_eq!(e.on_raw(1, 1, 3), Some(Event::Shortcut(None)));
        e.on_raw(1, 0, 4);
        e.on_raw(29, 1, 5);
        e.on_raw(56, 1, 6);
        assert_eq!(
            e.on_raw(20, 1, 7),
            Some(Event::Shortcut(Some("Ctrl+Alt+T".into())))
        );
    }
}
