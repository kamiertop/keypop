mod capture;
mod engine;
mod i18n;
mod proto;
mod runtime;
mod server;
mod tray;
mod xkb;
use cpui::Window;
mod session;
mod settings;
use runtime::{Input, Runtime};
use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
mod setup;

use std::collections::VecDeque;
use std::ops::RangeInclusive;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use cpui::{App, AppControl, Color, Num, Options, Style, Ui};
use proto::{
    CmdAction, Command, Config, DisplayMode, KeyKind, Message, load_config,
    save_config as write_config,
};

/// 柔和分层配色：自动适配浅色与深色系统主题。
#[derive(Clone, Copy)]
struct Palette {
    page_bg: u32,
    titlebar_bg: u32,
    card_bg: u32,
    card_border: u32,
    window_border: u32,
}

impl Palette {
    fn from_theme(theme: &cpui::Theme) -> Self {
        let bg = theme.background;
        let lum = 0.299 * bg.r + 0.587 * bg.g + 0.114 * bg.b;
        if lum < 0.5 {
            Self {
                page_bg: 0x1b1e24,
                titlebar_bg: 0x16191e,
                card_bg: 0x242830,
                card_border: 0x323844,
                window_border: 0x3d4554,
            }
        } else {
            Self {
                page_bg: 0xf3f5f9,
                titlebar_bg: 0xeef1f6,
                card_bg: 0xfdfeff,
                card_border: 0xe1e6ef,
                window_border: 0xd0d7e3,
            }
        }
    }
}

fn soft_card(theme: &cpui::Theme, p: f32, gap: f32) -> Style {
    let pal = Palette::from_theme(theme);
    Style::column()
        .bg(Color::hex(pal.card_bg))
        .border(1.0, Color::hex(pal.card_border))
        .rounded(12.0)
        .p(p)
        .gap(gap)
}

/// 最近按键流保留条数。
const HISTORY_CAP: usize = 50;
/// 外观改动后等待多久没有新改动再写配置。
const SAVE_DEBOUNCE: Duration = Duration::from_millis(400);
/// 提示信息显示时长。
const NOTICE_TTL: Duration = Duration::from_secs(5);
struct KeyEvent {
    text: String,
    kind: KeyKind,
    repeat: u32,
    /// Unix 时间戳（ms）。
    ts: u64,
}

struct KeypopApp {
    cfg: Config,
    preview_light_bg: bool,
    locked: bool,
    recording: bool,
    dragging: bool,
    autostart: bool,
    startup: Option<Instant>,
    monitors: u32,
    extension_status: String,
    listener: Option<UnixListener>,
    runtime: Option<Runtime>,
    tray: bool,
    overlay: bool,
    hidden: bool,
    jobs: setup::JobQueue,

    icon: cpui::Bitmap,
    permissions_open: bool,
    authorized: bool,
    scanning: bool,
    authorizing: bool,
    devices: u32,
    /// 外观有改动尚未写入 config.toml。
    dirty: bool,
    last_change: Instant,
    history: VecDeque<KeyEvent>,
    /// 预览框当前显示的按键与显示时刻。
    preview: Option<(String, Instant)>,
    notice: Option<(String, bool, Instant)>,
    /// 一次性计时线程的占位标志，避免重复起线程。
    save_timer: Arc<AtomicBool>,
    preview_timer: Arc<AtomicBool>,
}

/// 安排 `delay` 后唤醒一次；同一 `slot` 同时只会有一个计时线程。
fn wake_after(delay: Duration, slot: &Arc<AtomicBool>, waker: cpui::Waker) {
    if slot.swap(true, Ordering::Relaxed) {
        return;
    }
    let slot = Arc::clone(slot);
    thread::spawn(move || {
        thread::sleep(delay);
        slot.store(false, Ordering::Relaxed);
        waker.wake();
    });
}

impl KeypopApp {
    fn new(listener: UnixListener) -> Self {
        let cfg = load_config().unwrap_or_else(|e| {
            eprintln!("keypop-gui: 读取配置失败，使用默认值: {e}");
            Config::default()
        });
        i18n::set(cfg.language);
        Self::with_config(Some(listener), cfg)
    }

    fn with_config(listener: Option<UnixListener>, cfg: Config) -> Self {
        i18n::set(cfg.language);
        Self {
            startup: cfg.start_hidden.then(Instant::now),
            cfg,
            preview_light_bg: false,
            locked: true,
            recording: false,
            dragging: false,
            autostart: setup::autostart(),
            monitors: 1,
            extension_status: i18n::ts("检测中…", "Checking…"),
            listener,
            runtime: None,
            tray: false,
            overlay: false,
            hidden: false,
            jobs: setup::new_job_queue(),
            icon: app_icon(),
            permissions_open: false,
            authorized: std::env::current_exe().is_ok_and(|path| setup::app_authorized(&path)),
            scanning: true,
            authorizing: false,
            devices: 0,
            dirty: false,
            last_change: Instant::now(),
            history: VecDeque::new(),
            preview: None,
            notice: None,
            save_timer: Arc::default(),
            preview_timer: Arc::default(),
        }
    }

    fn notify(&mut self, text: impl Into<String>, error: bool) {
        self.notice = Some((text.into(), error, Instant::now()));
    }

    fn mark_dirty(&mut self) {
        self.dirty = true;
        self.last_change = Instant::now();
    }

    /// 预览框可见时长 = 停留 + 淡出。
    fn preview_ttl(&self) -> Duration {
        Duration::from_millis(
            self.cfg.appearance.hide_delay_ms + self.cfg.appearance.fade_duration_ms,
        )
    }

    fn snapshot(&self) -> server::Snapshot {
        server::Snapshot {
            locked: self.locked,
            overlay: self.overlay,
            recording: self.recording,
            paused: self.cfg.paused || self.locked,
            mode: self.cfg.mode,
            dragging: self.dragging,
            devices: self.devices,
            config: self.cfg.clone(),
        }
    }

    fn publish(&self) {
        if let Some(rt) = &self.runtime {
            let next = self.snapshot();
            let prev = rt.server.snapshot.borrow().clone();
            if prev == next {
                return;
            }
            if prev.config.appearance != next.config.appearance
                || prev.config.position != next.config.position
                || prev.config.language != next.config.language
            {
                let _ = rt
                    .server
                    .broadcast
                    .send(Message::Config(next.config.clone()));
            }
            if (prev.paused, prev.mode, prev.dragging, prev.devices)
                != (next.paused, next.mode, next.dragging, next.devices)
            {
                let _ = rt.server.broadcast.send(Message::State {
                    paused: next.paused,
                    mode: next.mode,
                    dragging: next.dragging,
                    devices: next.devices,
                });
            }
            rt.server.snapshot.send_replace(next);
        }
    }

    fn flush_config(&mut self) {
        if self.dirty {
            self.dirty = false;
            if let Err(e) = write_config(&self.cfg) {
                self.notify(format!("{}: {e}", i18n::t("保存失败", "Save failed")), true);
            }
            self.publish();
        }
    }

    fn send(&mut self, cmd: Command) {
        match cmd.action() {
            CmdAction::SetPaused => {
                if let Some(v) = cmd.value_as_bool() {
                    self.cfg.paused = v;
                    self.preview = None;
                }
            }
            CmdAction::SetMode => {
                if let Some(mode) = cmd.value_as_mode() {
                    self.cfg.mode = mode;
                }
            }
            CmdAction::SavePosition => {
                if let Some((x, y, monitor)) = cmd.position() {
                    self.cfg.position = proto::Position {
                        x,
                        y,
                        monitor,
                        anchor: None,
                    };
                    self.dragging = false;
                }
            }
            CmdAction::SetDragMode => {
                self.dragging = cmd.value_as_bool().unwrap_or(false);
                self.publish();
                return;
            }
            CmdAction::ReloadConfig => {
                match load_config() {
                    Ok(cfg) => {
                        if !cfg.history {
                            self.clear_history();
                        }
                        i18n::set(cfg.language);
                        self.cfg = cfg;
                    }
                    Err(e) => self.notify(e.to_string(), true),
                }
                self.publish();
                return;
            }
            _ => return,
        }

        self.dirty = true;
        self.flush_config();
    }

    fn permissions_banner(&mut self, ui: &mut Ui<'_>) {
        let extension_ok = self.overlay || setup::extension_installed();
        let needs_keyboard = !self.scanning && self.devices == 0;
        if !needs_keyboard && extension_ok && !self.permissions_open {
            return;
        }
        let theme = ui.theme();
        ui.container(soft_card(&theme, 12.0, 8.0)).children(|ui| {
            if self.scanning {
                ui.text(i18n::t("正在检测键盘…", "Scanning keyboards…")).text_sm();
            } else if self.devices == 0 {
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .gap(12)
                    .children(|ui| {
                        ui.text(if self.authorized {
                            i18n::t(
                                "已有读取权限，暂未检测到可用键盘。刚授权后请退出并重新打开 Keypop。",
                                "Permission granted, no keyboard found. Quit and reopen Keypop after authorizing.",
                            )
                        } else if self.authorizing {
                            i18n::t("等待管理员确认…", "Waiting for administrator approval…")
                        } else {
                            i18n::t(
                                "未检测到可读取的键盘，请检查连接或授权。",
                                "No readable keyboard detected. Check connections or authorize.",
                            )
                        })
                        .text_sm();
                        if !self.authorized
                            && !self.authorizing
                            && ui
                                .button(i18n::t("授权读取键盘", "Authorize"))
                                .primary()
                                .small()
                                .clicked()
                        {
                            self.authorizing = true;
                            setup::run_in_background(
                                &self.jobs,
                                ui.waker(),
                                setup::Job::Authorize,
                                setup::authorize_keyboard,
                            );
                        }
                    });
            }
            if !extension_ok {
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .gap(12)
                    .children(|ui| {
                        ui.text(i18n::t(
                            "未安装 Keypop GNOME 扩展。若在线安装不可用，请运行安装包中的脚本。",
                            "Keypop GNOME extension is not installed. Run install.sh if online install fails.",
                        ))
                        .text_sm();
                        let waker = ui.waker();
                        if ui
                            .button(i18n::t("安装扩展", "Install"))
                            .primary()
                            .small()
                            .clicked()
                        {
                            let jobs = Arc::clone(&self.jobs);
                            setup::run_in_background(
                                &jobs,
                                waker,
                                setup::Job::InstallExtension,
                                setup::install_extension,
                            );
                            self.notify(i18n::t("正在安装扩展…", "Installing extension…"), false);
                        }
                    });
            }
        });
    }

    fn status_badge(&self, ui: &mut Ui<'_>) {
        if self.locked {
            ui.badge(i18n::t("等待解锁", "Locked")).warning();
        } else if self.scanning {
            ui.badge(i18n::t("检测中", "Scanning"));
        } else if self.devices == 0 {
            ui.badge(i18n::t("无键盘", "No keyboard")).warning();
        } else if !self.overlay {
            ui.badge(i18n::t("弹窗未连接", "Overlay offline")).warning();
        } else if self.cfg.paused {
            ui.badge(i18n::t("已暂停", "Paused")).warning();
        } else {
            ui.badge(i18n::t("捕获中", "Active")).success();
        }
    }

    fn appearance_card(&mut self, ui: &mut Ui<'_>) {
        let mut a = self.cfg.appearance.clone();
        let mut reset = false;
        let text = self
            .preview
            .as_ref()
            .map(|(t, _)| t.clone())
            .unwrap_or_else(|| "Ctrl + C".to_string());
        let bg = hex_to_color(&a.bg_color).alpha(a.opacity);
        let fg = hex_to_color(&a.text_color);
        let (r, g, b) = proto::parse_hex_color(&a.bg_color).unwrap_or((0x14, 0x14, 0x1a));
        let lum = (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)) / 255.0;
        let key_border = if lum > 0.6 {
            Color::hex(0x000000).alpha(0.15)
        } else {
            Color::hex(0xffffff).alpha(0.16)
        };
        let stage_bg = if self.preview_light_bg {
            Color::hex(0xe8ecf3)
        } else {
            Color::hex(0x283044)
        };
        let stage_border = ui.theme().border;

        let theme = ui.theme();
        ui.container(
            soft_card(&theme, 12.0, 8.0)
                .w_fill()
                .h_fill()
                .justify_between(),
        )
        .children(|ui| {
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.text(i18n::t("外观", "Appearance")).font_semibold();
                    ui.row().gap(6).items_center().children(|ui| {
                        ui.segmented(&mut self.preview_light_bg).children(|g| {
                            g.item(false, i18n::t("深底", "Dark"));
                            g.item(true, i18n::t("浅底", "Light"));
                        });
                        if ui
                            .button(i18n::t("恢复默认", "Reset"))
                            .ghost()
                            .small()
                            .clicked()
                        {
                            reset = true;
                        }
                    });
                });
            // 实时预览区：紧凑清晰
            ui.container(
                Style::column()
                    .w_fill()
                    .min_h(68.0)
                    .center()
                    .py(10.0)
                    .bg(stage_bg)
                    .border(1.0, stage_border)
                    .rounded(10.0),
            )
            .children(|ui| {
                ui.row().gap(6).items_center().children(|ui| {
                    let keys = if a.keycaps {
                        text.split(" + ").collect::<Vec<_>>()
                    } else {
                        vec![text.as_str()]
                    };
                    for k in keys {
                        ui.container(
                            Style::row()
                                .px(12.)
                                .py(6.)
                                .bg(bg)
                                .border(1.0, key_border)
                                .rounded(a.border_radius),
                        )
                        .children(|ui| {
                            ui.text(k)
                                .text_color(fg)
                                .text_size(a.font_size * 4. / 3.)
                                .font_semibold();
                        });
                    }
                });
            });
            // 预设与开关紧凑一行
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .gap(8)
                .children(|ui| {
                    ui.row().gap(6).items_center().children(|ui| {
                        for (zh, en, bg_hex, fg_hex, alpha) in [
                            ("深色", "Dark", "#14141a", "#ffffff", 0.94),
                            ("浅色", "Light", "#f4f5fa", "#202132", 0.96),
                            ("半透明", "Glass", "#152347", "#ffffff", 0.60),
                        ] {
                            let active = a.bg_color.eq_ignore_ascii_case(bg_hex)
                                && a.text_color.eq_ignore_ascii_case(fg_hex)
                                && (a.opacity - alpha).abs() < 0.01;
                            let btn = ui.button(i18n::t(zh, en)).small();
                            let btn = if active { btn.primary() } else { btn.outline() };
                            if btn.clicked() {
                                a.bg_color = bg_hex.into();
                                a.text_color = fg_hex.into();
                                a.opacity = alpha;
                            }
                        }
                    });
                    ui.row().gap(10).items_center().children(|ui| {
                        ui.switch(&mut a.keycaps, i18n::t("键帽", "Keycaps"));
                        ui.switch(&mut a.animate, i18n::t("动画", "Motion"));
                    });
                });
            ui.separator();
            // 对称两列滑块 + 不透明度整行
            ui.row().w_fill().gap(14).children(|ui| {
                ui.column().w_fill().gap(6).children(|ui| {
                    slider_row(
                        ui,
                        i18n::t("字号", "Font size"),
                        &mut a.font_size,
                        12.0..=48.0,
                        1.0,
                        |v| format!("{v:.0} pt"),
                    );
                    slider_row(
                        ui,
                        i18n::t("停留时长", "Delay"),
                        &mut a.hide_delay_ms,
                        200..=5000,
                        100,
                        |v| format!("{v} ms"),
                    );
                });
                ui.column().w_fill().gap(6).children(|ui| {
                    slider_row(
                        ui,
                        i18n::t("圆角", "Radius"),
                        &mut a.border_radius,
                        0.0..=40.0,
                        1.0,
                        |v| format!("{v:.0} px"),
                    );
                    slider_row(
                        ui,
                        i18n::t("淡出动画", "Fade"),
                        &mut a.fade_duration_ms,
                        0..=1500,
                        50,
                        |v| format!("{v} ms"),
                    );
                });
            });
            slider_row(
                ui,
                i18n::t("不透明度", "Opacity"),
                &mut a.opacity,
                0.3..=1.0,
                0.05,
                |v| format!("{:.0}%", v * 100.0),
            );
            // 颜色选择紧凑双列
            let mut bg_c = hex_to_color(&a.bg_color);
            let mut fg_c = hex_to_color(&a.text_color);
            let mut bg_changed = false;
            let mut fg_changed = false;
            ui.row().w_fill().gap(14).items_start().children(|ui| {
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(i18n::t("背景色", "Background")).text_sm().muted();
                    bg_changed = ui.color_picker(&mut bg_c).presets(&BG_PRESETS).changed();
                });
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(i18n::t("文字色", "Text color")).text_sm().muted();
                    fg_changed = ui.color_picker(&mut fg_c).presets(&FG_PRESETS).changed();
                });
            });
            if bg_changed {
                a.bg_color = color_to_hex(bg_c);
            }
            if fg_changed {
                a.text_color = color_to_hex(fg_c);
            }
        });
        if reset {
            a = Default::default();
        }
        if reset || a != self.cfg.appearance {
            self.cfg.appearance = a;
            self.mark_dirty();
        }
    }

    fn history_card(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        ui.container(soft_card(&theme, 12.0, 8.0).w_fill())
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.text(i18n::t("最近按键", "Recent keys")).font_medium();
                        if ui
                            .button(i18n::t("清空", "Clear"))
                            .ghost()
                            .small()
                            .clicked()
                        {
                            self.clear_history();
                        }
                    });
                if self.history.is_empty() {
                    ui.text(i18n::t("等待按键…", "Waiting for keys…")).muted();
                } else {
                    ui.scroll().w_fill().h(150).gap(4).children(|ui| {
                        for ev in self.history.iter() {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.text(fmt_ts(ev.ts)).text_sm().muted();
                                ui.kbd(&ev.text);
                                if ev.repeat > 1 {
                                    ui.badge(format_args!("×{}", ev.repeat));
                                }
                                ui.text(kind_label(ev.kind)).text_sm().muted();
                            });
                        }
                    });
                }
            });
    }

    fn titlebar(&mut self, ui: &mut Ui<'_>) {
        let bar_bg = Color::hex(Palette::from_theme(&ui.theme()).titlebar_bg);
        let tray = self.tray;
        ui.container(
            Style::row()
                .w_fill()
                .h(40.0)
                .px(12.0)
                .gap(8.0)
                .items_center()
                .justify_between()
                .bg(bar_bg),
        )
        .drag_window()
        .children(|ui| {
            ui.row().gap(8).items_center().children(|ui| {
                ui.image(&self.icon).size(20, 20);
                ui.text("Keypop").font_semibold();
                self.status_badge(ui);
            });
            ui.row().gap(8).items_center().children(|ui| {
                let mut lang = self.cfg.language;
                ui.segmented(&mut lang).children(|g| {
                    g.item(proto::Language::Auto, i18n::t("自动", "Auto"));
                    g.item(proto::Language::ZhCn, "中");
                    g.item(proto::Language::En, "EN");
                });
                if lang != self.cfg.language {
                    self.cfg.language = lang;
                    i18n::set(lang);
                    self.dirty = true;
                    self.flush_config();
                }
                if tray
                    && ui
                        .button(i18n::t("收起到托盘", "Hide"))
                        .outline()
                        .small()
                        .clicked()
                {
                    ui.close_window();
                }
                let dark = Palette::from_theme(&ui.theme()).page_bg == 0x1b1e24;
                let min_hover_bg = Color::hex(if dark { 0x3a4252 } else { 0xd4dce8 });
                let close_hover_bg = Color::hex(0xe5484d);
                let icon_fg = Color::hex(if dark { 0xe5e9f0 } else { 0x2c3440 });
                ui.row().gap(4).items_center().children(|ui| {
                    let (_, min_resp) = ui
                        .container(Style::row().w(28.0).h(26.0).center().rounded(6.0))
                        .hover(|s| s.bg(min_hover_bg))
                        .children_with_response(|ui| {
                            ui.text("−").text_color(icon_fg).font_medium();
                        });
                    if min_resp.hovered() {
                        ui.set_cursor(cpui::CursorIcon::Pointer);
                    }
                    if min_resp.clicked() {
                        ui.minimize_window();
                    }

                    let (_, close_resp) = ui
                        .container(Style::row().w(28.0).h(26.0).center().rounded(6.0))
                        .hover(|s| s.bg(close_hover_bg))
                        .children_with_response(|ui| {
                            ui.text("×").text_color(icon_fg).font_medium();
                        });
                    if close_resp.hovered() {
                        ui.set_cursor(cpui::CursorIcon::Pointer);
                    }
                    if close_resp.clicked() {
                        ui.close_window();
                    }
                });
            });
        });
        ui.separator();
    }
}

impl App for KeypopApp {
    fn update(&mut self, app: &mut AppControl<'_>) {
        if let Some(listener) = self.listener.take() {
            self.check_extension(app.waker());
            if self.startup.is_some() {
                wake_after(Duration::from_secs(4), &Arc::default(), app.waker());
            }
            self.runtime = Some(Runtime::start(listener, self.snapshot(), app.waker()));
        }
        let was_connected = self.overlay;
        self.overlay = self
            .runtime
            .as_ref()
            .unwrap()
            .server
            .overlays
            .load(Ordering::SeqCst)
            > 0;
        self.monitors = self
            .runtime
            .as_ref()
            .unwrap()
            .server
            .monitors
            .load(Ordering::Relaxed)
            .clamp(1, 32) as u32;
        if was_connected != self.overlay {
            if !self.overlay {
                self.permissions_open = true;
                self.dragging = false;
                self.check_extension(app.waker());
            }
            self.publish();
        }
        for (kind, result) in setup::take_results(&self.jobs) {
            if kind == setup::Job::CheckExtension {
                self.extension_status = result.unwrap_or_else(|e| e);
                continue;
            }

            if kind == setup::Job::Authorize {
                self.authorizing = false;
                self.authorized = result.is_ok();
                self.permissions_open = result.is_err();
            }
            wake_after(NOTICE_TTL, &Arc::default(), app.waker());
            match result {
                Ok(msg) => self.notify(msg, false),
                Err(e) => self.notify(e, true),
            }
        }
        let mut show = false;
        while let Ok(event) = self.runtime.as_mut().unwrap().events.try_recv() {
            match event {
                Input::Tray(connected) => self.tray = connected,
                Input::Devices(n) => {
                    let previous = (!self.scanning).then_some(self.devices);
                    if let Some(open) = permission_change(previous, n, self.authorized) {
                        self.permissions_open =
                            open || (!self.overlay && !setup::extension_installed());
                    }
                    self.scanning = false;
                    self.devices = n;
                    self.publish();
                }
                Input::Command(cmd) => match cmd.action() {
                    CmdAction::Shutdown => {
                        self.flush_config();
                        app.quit();
                        return;
                    }
                    CmdAction::ShowPanel => show = true,
                    _ => self.send(cmd),
                },
                Input::LayoutError => self.notify(
                    i18n::t("无法加载键盘布局", "Failed to load keyboard layout"),
                    true,
                ),
                Input::Locked(active) => {
                    self.locked = active;
                    if active {
                        self.recording = false;
                        self.dragging = false;
                        self.clear_history();
                    }
                    self.publish();
                }
                Input::Shortcut(spec) => {
                    if self.recording {
                        self.recording = false;
                        if let Some(spec) = spec {
                            self.cfg.pause_hotkey = spec;
                            self.dirty = true;
                            self.flush_config();
                        }
                        self.publish();
                    }
                }
            }
        }
        let visible = !app.windows().is_empty();
        let panel = &self.runtime.as_ref().unwrap().panel;
        panel.visible.store(visible, Ordering::Relaxed);
        let pending = std::mem::take(&mut *panel.pending.lock().unwrap());
        for msg in pending {
            if self.locked || self.cfg.paused {
                continue;
            }
            if let Message::Key {
                text,
                kind,
                repeat,
                ts,
            } = msg
            {
                if visible {
                    let shown = if repeat > 1 {
                        format!("{text} ×{repeat}")
                    } else {
                        text.clone()
                    };
                    self.preview = Some((shown, Instant::now()));
                }
                if self.cfg.history {
                    self.history.push_front(KeyEvent {
                        text,
                        kind,
                        repeat,
                        ts,
                    });
                    self.history.truncate(HISTORY_CAP);
                }
            }
        }
        if !visible {
            self.preview = None;
            if self.recording {
                self.recording = false;
                self.publish();
            }
            if let Some(start) = self.startup {
                if wait_for_tray(start.elapsed(), self.tray, show) {
                    return;
                }
                self.startup = None;
                if !self.tray {
                    show = true;
                }
            }
        }
        if app.windows().is_empty() {
            self.flush_config();
            match closed_panel(self.tray, self.hidden, show) {
                PanelAction::Open => {
                    app.open_window(Window::MAIN, options(self.cfg.history));
                    self.runtime
                        .as_ref()
                        .unwrap()
                        .panel
                        .visible
                        .store(true, Ordering::Relaxed);
                    self.hidden = false;
                }
                PanelAction::Quit => app.quit(),
                PanelAction::StayHidden => self.hidden = true,
            }
        } else if show {
            app.focus_window(Window::MAIN);
        }

        // 预览到期后隐藏
        if let Some((_, at)) = self.preview {
            if at.elapsed() >= self.preview_ttl() {
                self.preview = None;
            } else {
                wake_after(
                    self.preview_ttl().saturating_sub(at.elapsed()),
                    &self.preview_timer,
                    app.waker(),
                );
            }
        }

        // 外观改动：停止操作 SAVE_DEBOUNCE 后写盘
        if self.dirty {
            let idle = self.last_change.elapsed();
            if idle >= SAVE_DEBOUNCE {
                self.flush_config();
            } else {
                wake_after(SAVE_DEBOUNCE - idle, &self.save_timer, app.waker());
            }
        }

        if let Some((_, _, at)) = self.notice
            && at.elapsed() >= NOTICE_TTL
        {
            self.notice = None;
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        let tray = self.tray;
        let notice = self.notice.as_ref().map(|(t, e, _)| (t.clone(), *e));
        let wide = ui.window_size().0 >= 780.0;

        if self.recording && !ui.window_focused() {
            self.recording = false;
            self.publish();
        }

        let pal = Palette::from_theme(&ui.theme());
        let page_bg = Color::hex(pal.page_bg);
        let page_border = Color::hex(pal.window_border);
        ui.container(
            Style::column()
                .w_fill()
                .h_fill()
                .gap(0.0)
                .bg(page_bg)
                .border(1.0, page_border)
                .rounded(14.0)
                .overflow_hidden(),
        )
        .children(|ui| {
            self.titlebar(ui);

            ui.scroll().w_fill().h_fill().children(|ui| {
                ui.column().w_fill().p(12).gap(8).children(|ui| {
                    if !tray {
                        ui.alert(i18n::t(
                            "AppIndicator 托盘未连接，关闭窗口将退出应用。",
                            "AppIndicator tray is unavailable. Closing this window will quit Keypop.",
                        ))
                        .warning();
                    }
                    if let Some((text, error)) = notice {
                        let alert = ui.alert(text);
                        if error {
                            alert.danger();
                        } else {
                            alert.success();
                        }
                    }

                    // 仅在异常/未授权时占用顶部空间
                    self.permissions_banner(ui);

                    // 主区域：左（捕获 + 位置） / 右（外观）严格顶底对齐
                    if wide {
                        ui.row().w_fill().items_stretch().gap(10).children(|ui| {
                            ui.column().w_fill().gap(8).children(|ui| {
                                self.status_card(ui);
                                self.positioning(ui);
                            });
                            ui.column().w_fill().children(|ui| self.appearance_card(ui));
                        });
                    } else {
                        self.status_card(ui);
                        self.appearance_card(ui);
                        self.positioning(ui);
                    }

                    // 底部紧凑功能条：启动 / 隐私 / 诊断
                    if wide {
                        ui.row().w_fill().items_stretch().gap(8).children(|ui| {
                            self.startup_card(ui);
                            self.privacy_card(ui);
                            self.diagnostics(ui);
                        });
                    } else {
                        self.startup_card(ui);
                        self.privacy_card(ui);
                        self.diagnostics(ui);
                    }

                    // 最近按键默认折叠
                    if self.cfg.history {
                        ui.collapsible(i18n::t("最近按键", "Recent keys"))
                            .children(|ui| self.history_card(ui));
                    }

                    if self.dirty {
                        wake_after(SAVE_DEBOUNCE, &self.save_timer, ui.waker());
                    }
                });
            });
        });
    }
}

/// OSD 背景色预设：深色系为主，最后一个是浅色（配深色文字）。
const BG_PRESETS: [Color; 6] = [
    Color {
        r: 0x14 as f32 / 255.0,
        g: 0x14 as f32 / 255.0,
        b: 0x1a as f32 / 255.0,
        a: 1.0,
    },
    Color {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    },
    Color {
        r: 0x1e as f32 / 255.0,
        g: 0x3a as f32 / 255.0,
        b: 0x5f as f32 / 255.0,
        a: 1.0,
    },
    Color {
        r: 0x3b as f32 / 255.0,
        g: 0x07 as f32 / 255.0,
        b: 0x64 as f32 / 255.0,
        a: 1.0,
    },
    Color {
        r: 0x06 as f32 / 255.0,
        g: 0x4e as f32 / 255.0,
        b: 0x3b as f32 / 255.0,
        a: 1.0,
    },
    Color {
        r: 0xf5 as f32 / 255.0,
        g: 0xf5 as f32 / 255.0,
        b: 0xf5 as f32 / 255.0,
        a: 1.0,
    },
];

/// OSD 文字色预设。
const FG_PRESETS: [Color; 6] = [
    Color {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    },
    Color {
        r: 0x11 as f32 / 255.0,
        g: 0x11 as f32 / 255.0,
        b: 0x11 as f32 / 255.0,
        a: 1.0,
    },
    Color {
        r: 0xfd as f32 / 255.0,
        g: 0xe0 as f32 / 255.0,
        b: 0x47 as f32 / 255.0,
        a: 1.0,
    },
    Color {
        r: 0x4a as f32 / 255.0,
        g: 0xde as f32 / 255.0,
        b: 0x80 as f32 / 255.0,
        a: 1.0,
    },
    Color {
        r: 0x38 as f32 / 255.0,
        g: 0xbd as f32 / 255.0,
        b: 0xf8 as f32 / 255.0,
        a: 1.0,
    },
    Color {
        r: 0xf4 as f32 / 255.0,
        g: 0x72 as f32 / 255.0,
        b: 0xb6 as f32 / 255.0,
        a: 1.0,
    },
];

/// `#rrggbb` → [`Color`]；非法时退回默认背景色。
fn hex_to_color(s: &str) -> Color {
    proto::parse_hex_color(s)
        .map(|(r, g, b)| Color {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: 1.0,
        })
        .unwrap_or(BG_PRESETS[0])
}

fn color_to_hex(c: Color) -> String {
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", to_u8(c.r), to_u8(c.g), to_u8(c.b))
}

/// 一行设置：标签 + 当前值，下方是滑块；返回用户是否改动了值。
fn slider_row<N: Num>(
    ui: &mut Ui<'_>,
    label: &str,
    value: &mut N,
    range: RangeInclusive<N>,
    step: N,
    fmt: impl Fn(N) -> String,
) -> bool {
    ui.column().w_fill().gap(4).children(|ui| {
        ui.row().w_fill().justify_between().children(|ui| {
            ui.text(label);
            ui.text(fmt(*value)).text_sm().muted();
        });
        ui.slider(value, range).step(step).changed()
    })
}

fn kind_label(kind: KeyKind) -> &'static str {
    match kind {
        KeyKind::Combo => i18n::t("组合键", "Combo"),
        KeyKind::Special => i18n::t("特殊键", "Special"),
        KeyKind::Text => i18n::t("字符", "Text"),
    }
}

/// Unix 毫秒时间戳 → `HH:MM:SS.mmm`（UTC，便于与 系统时间对照）。
fn fmt_ts(ts: u64) -> String {
    let secs = (ts / 1000) % 86_400;
    let ms = ts % 1000;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60,
        ms
    )
}

#[derive(Debug, PartialEq)]
enum PanelAction {
    Open,
    Quit,
    StayHidden,
}

// 托盘消失时恢复已收起的面板，避免用户无法停止显示。
fn wait_for_tray(elapsed: Duration, tray: bool, show: bool) -> bool {
    !show && !tray && elapsed < Duration::from_secs(4)
}

fn closed_panel(tray: bool, hidden: bool, show: bool) -> PanelAction {
    if show || (hidden && !tray) {
        PanelAction::Open
    } else if tray {
        PanelAction::StayHidden
    } else {
        PanelAction::Quit
    }
}

// 仅在首次扫描或可用性改变时调整折叠状态，保留手动选择。
fn permission_change(previous: Option<u32>, current: u32, authorized: bool) -> Option<bool> {
    match previous {
        None => Some(current == 0 && !authorized),
        Some(n) if (n == 0) != (current == 0) => Some(current == 0),
        _ => None,
    }
}

fn app_icon() -> cpui::Bitmap {
    cpui::Bitmap::from_png(include_bytes!("../assets/keypop.png")).expect("embedded Keypop icon")
}
fn window_size(history: bool) -> (f32, f32) {
    (860.0, if history { 620.0 } else { 592.0 })
}

fn options(history: bool) -> Options {
    let (w, h) = window_size(history);
    Options::new("Keypop")
        .app_id("keypop")
        .icon(app_icon())
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .size(w, h)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--version" || arg == "-V")
    {
        println!("Keypop {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    use std::os::unix::fs::PermissionsExt;
    if std::env::var_os("XDG_RUNTIME_DIR").is_none() {
        return Err("请从桌面会话启动 Keypop，缺少 XDG_RUNTIME_DIR".into());
    }
    let path = proto::socket_path();
    if path.exists() {
        match UnixStream::connect(&path) {
            Ok(mut stream) => {
                if !std::env::args_os().any(|arg| arg == "--autostart") {
                    stream.write_all(proto::to_line(&Command::show_panel()).as_bytes())?;
                }
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                std::fs::remove_file(&path)?
            }
            Err(e) => return Err(e.into()),
        }
    }
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    let app = KeypopApp::new(listener);
    let result = if app.startup.is_some() {
        cpui::run_in_background(options(app.cfg.history), app)
    } else {
        cpui::run(options(app.cfg.history), app)
    };
    let _ = std::fs::remove_file(path);
    Ok(result?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permission_panel_respects_existing_access_and_manual_choice() {
        assert_eq!(permission_change(None, 0, true), Some(false));
        assert_eq!(permission_change(None, 0, false), Some(true));
        assert_eq!(permission_change(None, 1, false), Some(false));
        assert_eq!(permission_change(Some(1), 2, true), None);
        assert_eq!(permission_change(Some(1), 0, true), Some(true));
        assert_eq!(permission_change(Some(0), 1, true), Some(false));
    }
    #[test]
    fn embedded_icon_loads() {
        assert_eq!(app_icon().size(), (128, 128));
    }
    #[test]
    fn close_requires_a_live_tray() {
        assert_eq!(closed_panel(true, false, false), PanelAction::StayHidden);
        assert_eq!(closed_panel(false, false, false), PanelAction::Quit);
    }
    #[test]
    fn hidden_panel_recovers_on_disconnect_or_launch() {
        assert_eq!(closed_panel(true, true, false), PanelAction::StayHidden);
        assert_eq!(closed_panel(false, true, false), PanelAction::Open);
        assert_eq!(closed_panel(true, true, true), PanelAction::Open);
    }
    #[test]
    fn tray_commands_match_extension() {
        for (name, action) in [
            ("show_panel", CmdAction::ShowPanel),
            ("osd_ready", CmdAction::OsdReady),
            ("shutdown", CmdAction::Shutdown),
        ] {
            let line = format!(r#"{{"type":"cmd","action":"{name}"}}"#);
            assert_eq!(
                proto::from_line::<Command>(&line)
                    .unwrap()
                    .unwrap()
                    .action(),
                action
            );
        }
    }
    #[test]
    fn scrolling_panel_renders_at_responsive_widths() {
        let mut app = KeypopApp::with_config(None, Config::default());
        app.overlay = true;
        app.tray = true;
        app.scanning = false;
        app.devices = 1;
        app.locked = false;
        for (width, monitors) in [(420, 4), (600, 2), (919, 1), (920, 3), (1000, 1), (1000, 4)] {
            app.monitors = monitors;
            let mut ctx = cpui::Context::new(cpui::Theme::light());
            let height = if width < 920 { 1600 } else { 900 };
            let mut target = cpui::Offscreen::new(width as f32, height as f32, 1.).unwrap();
            for _ in 0..2 {
                ctx.frame(&mut target, &mut app);
            }
            assert_eq!(target.snapshot().pixels.len(), width * height);
            if let Ok(dir) = std::env::var("KEYPOP_UI_TEST_OUTPUT") {
                let bytes: Vec<u8> = target
                    .snapshot()
                    .pixels
                    .iter()
                    .flat_map(|p| p.to_le_bytes())
                    .collect();
                std::fs::write(format!("{dir}/panel{width}-{monitors}.raw"), bytes).unwrap();
            }
        }
    }

    #[test]
    #[ignore = "generates screenshots and demo frames when KEYPOP_DEMO_OUTPUT is set"]
    fn render_demo_frames() {
        type Scenario = (
            &'static str,
            proto::Language,
            &'static str,
            &'static str,
            f32,
            bool,
            &'static str,
            u8,
        );
        let dir = std::env::var("KEYPOP_DEMO_OUTPUT").expect("KEYPOP_DEMO_OUTPUT must be set");
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (860usize, 592usize);
        let scenarios: [Scenario; 6] = [
            (
                "01-zh-dark-ctrl-c",
                proto::Language::ZhCn,
                "#14141a",
                "#ffffff",
                0.94,
                false,
                "Ctrl + C",
                7,
            ),
            (
                "02-zh-dark-super-shift-t",
                proto::Language::ZhCn,
                "#14141a",
                "#ffffff",
                0.94,
                false,
                "Super + Shift + T",
                7,
            ),
            (
                "03-zh-glass",
                proto::Language::ZhCn,
                "#152347",
                "#ffffff",
                0.60,
                false,
                "Ctrl + Alt + L",
                4,
            ),
            (
                "04-zh-light",
                proto::Language::ZhCn,
                "#f4f5fa",
                "#202132",
                0.96,
                true,
                "Shift + Enter",
                8,
            ),
            (
                "05-en-dark",
                proto::Language::En,
                "#14141a",
                "#ffffff",
                0.94,
                false,
                "Ctrl + Shift + P",
                7,
            ),
            (
                "06-en-light",
                proto::Language::En,
                "#f4f5fa",
                "#202132",
                0.96,
                true,
                "Super + Space",
                4,
            ),
        ];
        for (name, lang, bg, fg, alpha, light_stage, key, anchor) in scenarios {
            let cfg = Config {
                history: false,
                language: lang,
                appearance: proto::Appearance {
                    bg_color: bg.into(),
                    text_color: fg.into(),
                    opacity: alpha,
                    ..Default::default()
                },
                position: proto::Position {
                    anchor: Some(anchor),
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut app = KeypopApp::with_config(None, cfg);
            app.overlay = true;
            app.tray = true;
            app.scanning = false;
            app.devices = 2;
            app.monitors = 2;
            app.locked = false;
            app.preview_light_bg = light_stage;
            app.preview = Some((key.into(), Instant::now()));
            let mut ctx = cpui::Context::new(cpui::Theme::light());
            let mut target = cpui::Offscreen::new(w as f32, h as f32, 1.0).unwrap();
            for _ in 0..2 {
                ctx.frame(&mut target, &mut app);
            }
            let bytes: Vec<u8> = target
                .snapshot()
                .pixels
                .iter()
                .flat_map(|p| p.to_le_bytes())
                .collect();
            std::fs::write(format!("{dir}/{name}.raw"), bytes).unwrap();
        }
    }

    #[test]
    fn lock_preserves_pause_choice_and_clear_removes_preview() {
        let mut app = KeypopApp::with_config(None, Config::default());
        for choice in [true, false] {
            app.cfg.paused = choice;
            app.locked = true;
            assert!(app.snapshot().paused);
            app.locked = false;
            assert_eq!(app.snapshot().paused, choice);
        }
        app.preview = Some(("example".into(), Instant::now()));
        app.history.push_back(KeyEvent {
            text: "example".into(),
            kind: KeyKind::Text,
            repeat: 1,
            ts: 1,
        });
        app.clear_history();
        assert!(app.history.is_empty() && app.preview.is_none());
    }
    #[test]
    fn background_start_has_a_visible_fallback() {
        assert!(wait_for_tray(Duration::ZERO, false, false));
        assert!(!wait_for_tray(Duration::from_secs(4), false, false));
        assert!(!wait_for_tray(Duration::ZERO, true, false));
        assert!(!wait_for_tray(Duration::ZERO, false, true));
    }
}
