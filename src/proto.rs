//! keypop 共享协议与配置模型。
//!
//! - [`Message`]：主程序 → 扩展 的事件推送（JSON Lines，每行一条）
//! - [`Command`]：扩展 → 主程序 的控制指令（JSON Lines）
//! - [`Config`]：`~/.config/keypop/config.toml` 的结构与读写
//!
//! 主程序与 GNOME 扩展都只依赖这一份定义，便于用 `socat` / `nc -U` 调试。

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// 软件名，同时用作配置目录名（`~/.config/keypop`）。
pub const APP_NAME: &str = "keypop";
/// Unix Socket 文件名。
pub const SOCKET_NAME: &str = "keypop-gui.sock";
/// GNOME Shell 扩展 uuid。
pub const EXTENSION_UUID: &str = "keypop@gmail.com";

/// Unix Socket 路径：`$XDG_RUNTIME_DIR/keypop-gui.sock`，按当前用户天然隔离。
///
/// 极少数没有 `XDG_RUNTIME_DIR` 的环境（纯 tty、ssh）退化为 `/tmp/keypop-gui-<USER>.sock`。
pub fn socket_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        return Path::new(&dir).join(SOCKET_NAME);
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "anon".to_string());
    std::env::temp_dir().join(format!("keypop-gui-{user}.sock"))
}

/// 配置目录：`~/.config/keypop`。
pub fn config_dir() -> Option<PathBuf> {
    ProjectDirs::from("", "", APP_NAME).map(|dirs| dirs.config_dir().to_path_buf())
}

/// 配置文件路径：`~/.config/keypop/config.toml`。
pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("config.toml"))
}

// ---------------------------------------------------------------------------
// 基础枚举
// ---------------------------------------------------------------------------

/// 界面语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    /// 跟随系统环境变量（`LC_ALL` / `LC_MESSAGES` / `LANG`）。
    #[default]
    #[serde(rename = "auto")]
    Auto,
    /// 简体中文。
    #[serde(rename = "zh-CN", alias = "zh", alias = "zh_CN", alias = "zh-cn")]
    ZhCn,
    /// English.
    #[serde(rename = "en", alias = "en-US", alias = "en_US", alias = "en-us")]
    En,
}

/// 显示模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DisplayMode {
    /// 仅组合键：只显示带修饰键的组合（Ctrl / Shift / Alt / Super + 键），最安静。
    Combos,
    /// 快捷键：组合键 + 单独按下的特殊功能键（Esc / Enter / F 键 / Backspace / 方向键）。
    #[default]
    Shortcuts,
    /// 全键盘：所有按键，普通字符在时间窗口内拼接为一行。
    All,
}

impl fmt::Display for DisplayMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Combos => "combos",
            Self::Shortcuts => "shortcuts",
            Self::All => "all",
        })
    }
}

/// 按键事件的类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyKind {
    /// 带修饰键的组合，如 `Ctrl + Shift + T`。
    Combo,
    /// 单独按下的特殊功能键，如 `Esc`、`Enter`、`F5`、`Backspace`、方向键。
    Special,
    /// 全键盘模式下拼接出的普通字符行。
    Text,
}

/// 主程序 要求界面层执行的动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiAction {
    /// 进入 / 退出“拖动定位”模式。
    SetDragMode,
}

/// 控制指令的动作名。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CmdAction {
    SetPaused,
    SetMode,
    ReloadConfig,
    SavePosition,
    SetDragMode,
    ShowPanel,
    OsdReady,
    Shutdown,
}

/// 控制指令的 `value` 字段：布尔或显示模式，按 `action` 解释。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CmdValue {
    Bool(bool),
    Mode(DisplayMode),
}

// ---------------------------------------------------------------------------
// 配置模型（TOML）
// ---------------------------------------------------------------------------

/// OSD 相对显示器的弹出位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Position {
    pub x: i32,
    pub y: i32,
    pub monitor: u32,
    #[serde(default)]
    pub anchor: Option<u8>,
}

impl Default for Position {
    fn default() -> Self {
        // 文档示例值；扩展加载时会把悬浮框钳制到显示器范围内。
        Self {
            x: 640,
            y: 900,
            monitor: 0,
            anchor: Some(7),
        }
    }
}

/// 外观。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub keycaps: bool,
    pub animate: bool,
    /// 字号（pt）。
    pub font_size: f32,
    /// 圆角（px）。
    pub border_radius: f32,
    /// 背景不透明度 0.0 – 1.0。
    pub opacity: f32,
    /// 按键后停留时长（ms），之后开始淡出。
    pub hide_delay_ms: u64,
    /// 淡出动画时长（ms）。
    pub fade_duration_ms: u64,
    /// 背景色，`#rrggbb`。
    pub bg_color: String,
    /// 文字色，`#rrggbb`。
    pub text_color: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            keycaps: true,
            animate: true,
            font_size: 28.0,
            border_radius: 16.0,
            opacity: 0.92,
            hide_delay_ms: 1200,
            fade_duration_ms: 400,
            bg_color: "#14141a".to_string(),
            text_color: "#ffffff".to_string(),
        }
    }
}

/// 解析 `#rrggbb`（不区分大小写）为 `(r, g, b)`。
pub fn parse_hex_color(s: &str) -> Option<(u8, u8, u8)> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// 校验并规范化颜色字符串为 `#rrggbb` 小写；非法时返回 None。
#[cfg(test)]
pub fn normalize_hex_color(s: &str) -> Option<String> {
    parse_hex_color(s).map(|(r, g, b)| format!("#{r:02x}{g:02x}{b:02x}"))
}

/// 时间窗口。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timing {
    /// 同一按键 / 组合在此窗口内连续触发时合并为 `repeat` 递增（ms）。
    pub merge_window_ms: u64,
    /// 全键盘模式下普通字符的拼接窗口（ms），超时后下一键另起一行。
    pub line_window_ms: u64,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            merge_window_ms: 1000,
            line_window_ms: 800,
        }
    }
}

/// 完整配置，对应 `config.toml`。缺省字段自动补默认值。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// 是否暂停捕获。
    pub paused: bool,
    /// 显示模式。
    pub mode: DisplayMode,
    /// 全局暂停 / 恢复热键，如 `Ctrl+Alt+Pause`。
    pub pause_hotkey: String,
    pub start_hidden: bool,
    pub history: bool,
    /// 单独按下并松开修饰键（Super / Ctrl / Shift / Alt）时也显示。
    pub solo_modifiers: bool,
    /// 界面语言（`auto` / `zh-CN` / `en`）。
    pub language: Language,
    /// 弹出位置。
    pub position: Position,
    /// 外观。
    pub appearance: Appearance,
    /// 时间窗口。
    pub timing: Timing,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            start_hidden: false,
            history: true,
            solo_modifiers: false,
            language: Language::Auto,
            paused: false,
            mode: DisplayMode::Shortcuts,
            pause_hotkey: "Ctrl+Alt+Pause".to_string(),
            position: Position::default(),
            appearance: Appearance::default(),
            timing: Timing::default(),
        }
    }
}

/// 读取 `config.toml`；文件不存在时返回默认值，解析失败返回错误。
pub fn load_config() -> io::Result<Config> {
    let Some(path) = config_path() else {
        return Ok(Config::default());
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {e}", path.display()),
            )
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(e),
    }
}

/// 写入 `config.toml`（先写临时文件再 rename，避免读取未写完的内容）。
pub fn save_config(config: &Config) -> io::Result<PathBuf> {
    let Some(dir) = config_dir() else {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "无法确定配置目录（HOME / XDG_CONFIG_HOME 未设置）",
        ));
    };
    std::fs::create_dir_all(&dir)?;
    let text = toml::to_string_pretty(config)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let tmp = dir.join(format!(".config-{}.tmp", std::process::id()));
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(text.as_bytes())?;
    let path = dir.join("config.toml");
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

// ---------------------------------------------------------------------------
// IPC 消息（JSON Lines）
// ---------------------------------------------------------------------------

/// 主程序 → 扩展 的事件推送。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    /// 按键显示事件；`repeat` 为连击合并后的次数。
    Key {
        text: String,
        kind: KeyKind,
        repeat: u32,
        /// Unix 时间戳（ms）。
        ts: u64,
    },
    Release,
    Test,
    /// 运行状态同步。`devices` 为当前可读的键盘设备数（0 表示尚未授权）。
    State {
        paused: bool,
        mode: DisplayMode,
        dragging: bool,
        #[serde(default)]
        devices: u32,
    },
    /// 要求界面层进入 / 退出某种模式。
    UiCmd {
        action: UiAction,
        enabled: bool,
    },
    /// 完整配置快照：客户端连接时及配置变更后推送，扩展据此渲染外观与位置。
    ///
    /// 序列化为 `{"type":"config", ...Config 各字段...}`。
    Config(Config),
}

impl Message {
    /// 构造按键事件。
    pub fn key(text: impl Into<String>, kind: KeyKind, repeat: u32, ts: u64) -> Self {
        Self::Key {
            text: text.into(),
            kind,
            repeat,
            ts,
        }
    }
}

/// 扩展 → 主程序 的控制指令。
///
/// 线格式：`{"type":"cmd","action":..., ...}`，各动作附带自己的字段：
/// - `set_paused` 带 `value: bool`
/// - `set_mode` 带 `value: "combos" | "shortcuts" | "all"`
/// - `reload_config` 无附加字段
/// - `save_position` 带 `x`、`y`、`monitor`
/// - `set_drag_mode` 带 `value: bool`
/// - `shutdown` 无附加字段：主程序 清理 socket 后退出
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    Cmd {
        action: CmdAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<CmdValue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        monitor: Option<u32>,
    },
}

impl Command {
    fn cmd(action: CmdAction) -> Self {
        Self::Cmd {
            action,
            value: None,
            x: None,
            y: None,
            monitor: None,
        }
    }

    pub fn set_paused(paused: bool) -> Self {
        let mut c = Self::cmd(CmdAction::SetPaused);
        c.set_value(CmdValue::Bool(paused));
        c
    }

    pub fn set_mode(mode: DisplayMode) -> Self {
        let mut c = Self::cmd(CmdAction::SetMode);
        c.set_value(CmdValue::Mode(mode));
        c
    }

    pub fn reload_config() -> Self {
        Self::cmd(CmdAction::ReloadConfig)
    }

    #[cfg(test)]
    pub fn save_position(x: i32, y: i32, monitor: u32) -> Self {
        Self::Cmd {
            action: CmdAction::SavePosition,
            value: None,
            x: Some(x),
            y: Some(y),
            monitor: Some(monitor),
        }
    }

    pub fn set_drag_mode(enabled: bool) -> Self {
        let mut c = Self::cmd(CmdAction::SetDragMode);
        c.set_value(CmdValue::Bool(enabled));
        c
    }

    pub fn show_panel() -> Self {
        Self::cmd(CmdAction::ShowPanel)
    }

    pub fn shutdown() -> Self {
        Self::cmd(CmdAction::Shutdown)
    }

    fn set_value(&mut self, value: CmdValue) {
        let Self::Cmd { value: slot, .. } = self;
        *slot = Some(value);
    }

    /// 动作名。
    pub fn action(&self) -> CmdAction {
        let Self::Cmd { action, .. } = self;
        *action
    }

    /// `value` 字段，若存在。
    pub fn value(&self) -> Option<CmdValue> {
        let Self::Cmd { value, .. } = self;
        *value
    }

    /// 布尔型 `value`，若存在且为布尔。
    pub fn value_as_bool(&self) -> Option<bool> {
        match self.value()? {
            CmdValue::Bool(b) => Some(b),
            CmdValue::Mode(_) => None,
        }
    }

    /// 模式型 `value`，若存在且为显示模式。
    pub fn value_as_mode(&self) -> Option<DisplayMode> {
        match self.value()? {
            CmdValue::Mode(m) => Some(m),
            CmdValue::Bool(_) => None,
        }
    }

    /// 位置字段 `(x, y, monitor)`，三者齐全时返回。
    pub fn monitor_count(&self) -> u32 {
        let Self::Cmd { monitor, .. } = self;
        monitor.unwrap_or(1).clamp(1, 32)
    }

    pub fn position(&self) -> Option<(i32, i32, u32)> {
        let Self::Cmd { x, y, monitor, .. } = self;
        Some(((*x)?, (*y)?, (*monitor)?))
    }
}

// ---------------------------------------------------------------------------
// JSON Lines 编解码
// ---------------------------------------------------------------------------

/// 序列化为一行 JSON（含结尾 `\n`）。
pub fn to_line<T: Serialize>(value: &T) -> String {
    let mut s = serde_json::to_string(value).unwrap_or_else(|e| {
        // 只有 String/f32/u64 等基本字段，序列化实际上不会失败；兜底为错误对象。
        format!(
            r#"{{"type":"error","message":{}}}"#,
            serde_json::Value::String(e.to_string())
        )
    });
    s.push('\n');
    s
}

/// 从一行 JSON 反序列化；空白行返回 `Ok(None)`。
pub fn from_line<T: DeserializeOwned>(line: &str) -> io::Result<Option<T>> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(line)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_wire_format_matches_doc() {
        let key = Message::key("Ctrl + Shift + T", KeyKind::Combo, 1, 1_766_377_200_123);
        assert_eq!(
            to_line(&key),
            "{\"type\":\"key\",\"text\":\"Ctrl + Shift + T\",\"kind\":\"combo\",\"repeat\":1,\"ts\":1766377200123}\n"
        );

        let state = Message::State {
            paused: false,
            mode: DisplayMode::Shortcuts,
            dragging: false,
            devices: 0,
        };
        assert_eq!(
            to_line(&state),
            "{\"type\":\"state\",\"paused\":false,\"mode\":\"shortcuts\",\"dragging\":false,\"devices\":0}\n"
        );
        // 旧版客户端发来的没有 devices 字段也能解析
        let m: Message =
            from_line("{\"type\":\"state\",\"paused\":true,\"mode\":\"all\",\"dragging\":false}\n")
                .unwrap()
                .unwrap();
        assert!(matches!(
            m,
            Message::State {
                paused: true,
                devices: 0,
                ..
            }
        ));

        let ui = Message::UiCmd {
            action: UiAction::SetDragMode,
            enabled: true,
        };
        assert_eq!(
            to_line(&ui),
            "{\"type\":\"ui_cmd\",\"action\":\"set_drag_mode\",\"enabled\":true}\n"
        );
    }

    #[test]
    fn command_wire_format_matches_doc() {
        assert_eq!(
            to_line(&Command::set_paused(true)),
            "{\"type\":\"cmd\",\"action\":\"set_paused\",\"value\":true}\n"
        );
        assert_eq!(
            to_line(&Command::set_mode(DisplayMode::All)),
            "{\"type\":\"cmd\",\"action\":\"set_mode\",\"value\":\"all\"}\n"
        );
        assert_eq!(
            to_line(&Command::reload_config()),
            "{\"type\":\"cmd\",\"action\":\"reload_config\"}\n"
        );
        assert_eq!(
            to_line(&Command::save_position(640, 900, 0)),
            "{\"type\":\"cmd\",\"action\":\"save_position\",\"x\":640,\"y\":900,\"monitor\":0}\n"
        );
    }

    #[test]
    fn command_round_trip() {
        for cmd in [
            Command::set_paused(false),
            Command::set_mode(DisplayMode::Shortcuts),
            Command::reload_config(),
            Command::save_position(1, 2, 3),
            Command::set_drag_mode(true),
            Command::shutdown(),
        ] {
            let back: Command = from_line(&to_line(&cmd)).unwrap().unwrap();
            assert_eq!(back, cmd);
        }
        assert_eq!(Command::set_paused(true).value_as_bool(), Some(true));
        assert_eq!(
            Command::set_mode(DisplayMode::All).value_as_mode(),
            Some(DisplayMode::All)
        );
        assert_eq!(Command::save_position(1, 2, 3).position(), Some((1, 2, 3)));
        assert_eq!(Command::reload_config().position(), None);
    }

    #[test]
    fn config_message_is_tagged_and_flattened() {
        let line = to_line(&Message::Config(Config::default()));
        assert!(
            line.starts_with("{\"type\":\"config\",\"paused\":false,\"mode\":\"shortcuts\""),
            "{line}"
        );
        match from_line::<Message>(&line).unwrap().unwrap() {
            Message::Config(cfg) => assert_eq!(cfg, Config::default()),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn config_toml_round_trip_and_partial() {
        let cfg = Config::default();
        let text = toml::to_string_pretty(&cfg).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), cfg);

        // 只写了部分字段的旧配置也能读，缺省字段补默认值。
        let partial = "paused = true\n[appearance]\nfont_size = 36.0\n";
        let cfg: Config = toml::from_str(partial).unwrap();
        assert!(cfg.paused);
        assert_eq!(cfg.appearance.font_size, 36.0);
        assert_eq!(cfg.appearance.opacity, Appearance::default().opacity);
        assert_eq!(cfg.timing, Timing::default());
        // 旧配置没有颜色字段也能读
        assert_eq!(cfg.appearance.bg_color, "#14141a");
        assert_eq!(cfg.appearance.text_color, "#ffffff");
    }

    #[test]
    fn hex_color_parsing() {
        assert_eq!(parse_hex_color("#14141A"), Some((0x14, 0x14, 0x1a)));
        assert_eq!(normalize_hex_color(" FFFFFF "), Some("#ffffff".into()));
        assert_eq!(parse_hex_color("#fff"), None);
        assert_eq!(parse_hex_color("#zzzzzz"), None);
    }

    #[test]
    fn from_line_skips_blank() {
        let none: Option<Message> = from_line("  \n").unwrap();
        assert!(none.is_none());
        assert!(from_line::<Message>("not json").is_err());
    }
}
