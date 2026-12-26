use super::*;
use crate::i18n::{is_zh, t, ts};

impl KeypopApp {
    pub(super) fn test_popup(&mut self) {
        if !self.overlay {
            self.notify(
                t(
                    "按键弹窗扩展尚未连接，请检查设备与权限。",
                    "Overlay extension is not connected. Check devices and permissions.",
                ),
                true,
            );
            return;
        }
        if self.locked || self.dragging {
            self.notify(
                t(
                    "请先解锁并退出位置调整。",
                    "Unlock the session and exit position editing first.",
                ),
                true,
            );
            return;
        }
        self.flush_config();
        if let Some(rt) = &self.runtime {
            let _ = rt.server.broadcast.send(Message::Test);
        }
    }

    pub(super) fn status_card(&mut self, ui: &mut Ui<'_>) {
        let mut enabled = !self.cfg.paused;
        let mut mode = self.cfg.mode;
        let theme = ui.theme();
        ui.container(soft_card(&theme, 12.0, 8.0).w_fill())
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.text(t("显示按键", "Show keys")).font_medium();
                        ui.switch(&mut enabled, "");
                    });
                ui.segmented(&mut mode).children(|g| {
                    g.item(DisplayMode::Combos, t("组合键", "Combos"));
                    g.item(DisplayMode::Shortcuts, t("快捷键", "Shortcuts"));
                    g.item(DisplayMode::All, t("全键盘", "All keys"));
                });
                match mode {
                    DisplayMode::Combos => {
                        ui.text(t(
                            "只显示带修饰键的组合，如 Ctrl + C。",
                            "Show only modifier combos such as Ctrl + C.",
                        ))
                        .text_sm()
                        .muted();
                    }
                    DisplayMode::Shortcuts => {
                        ui.text(t(
                            "显示组合键，以及 Esc、Enter、方向键等功能键。",
                            "Show combos plus special keys such as Esc, Enter, and arrows.",
                        ))
                        .text_sm()
                        .muted();
                    }
                    DisplayMode::All => {
                        ui.alert(t(
                            "普通字符也会显示，输入密码前请暂停。",
                            "Shows plain text — pause before passwords.",
                        ))
                        .warning();
                    }
                }
                let mut solo = self.cfg.solo_modifiers;
                ui.switch(&mut solo, t("单独显示修饰键", "Show standalone modifiers"));
                if solo != self.cfg.solo_modifiers {
                    self.cfg.solo_modifiers = solo;
                    self.dirty = true;
                    self.flush_config();
                }
                ui.separator();
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.text(t("暂停 / 恢复", "Pause / Resume"));
                        if ui
                            .button(if self.recording {
                                ts("取消录制", "Cancel")
                            } else {
                                self.cfg.pause_hotkey.replace('+', " + ")
                            })
                            .outline()
                            .clicked()
                        {
                            if self.devices == 0 {
                                self.notify(
                                    t("请先连接可读取的键盘", "Connect a readable keyboard first"),
                                    true,
                                );
                            } else {
                                self.recording = !self.recording;
                                self.publish();
                            }
                        }
                    });
                if self.recording {
                    ui.text(t(
                        "按下修饰键和一个按键，Esc 取消。请避开系统快捷键。",
                        "Press modifiers and a key, or Esc to cancel. Avoid system shortcuts.",
                    ))
                    .text_sm()
                    .muted();
                }
                ui.row().gap(10).children(|ui| {
                    if ui.button(t("测试弹窗", "Test popup")).primary().clicked() {
                        self.test_popup();
                    }
                    if ui
                        .button(if self.dragging {
                            t("完成调整", "Done")
                        } else {
                            t("调整弹出位置", "Move overlay")
                        })
                        .outline()
                        .clicked()
                    {
                        if self.overlay {
                            self.send(Command::set_drag_mode(!self.dragging));
                        } else {
                            self.notify(
                                t(
                                    "请先连接 Keypop 弹窗扩展",
                                    "Connect the Keypop overlay extension first",
                                ),
                                true,
                            );
                        }
                    }
                });
                if self.dragging {
                    ui.text(t(
                        "拖动悬浮框，松开后保存位置。",
                        "Drag the overlay and release to save its position.",
                    ))
                    .text_sm();
                }
            });
        if enabled == self.cfg.paused {
            self.send(Command::set_paused(!enabled));
        }
        if mode != self.cfg.mode {
            self.send(Command::set_mode(mode));
        }
    }

    pub(super) fn positioning(&mut self, ui: &mut Ui<'_>) {
        let mut pos = self.cfg.position;
        let border = ui.theme().border;
        let screen_bg = ui.theme().muted;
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
                    ui.text(t("弹窗位置", "Position")).font_semibold();
                    if self.overlay {
                        ui.row().gap(6).items_center().children(|ui| {
                            ui.text(t("显示器", "Monitor")).text_sm().muted();
                            let mut selected = pos.monitor.min(self.monitors - 1);
                            if ui.segmented(&mut selected).children(|group| {
                                for i in 0..self.monitors.min(4) {
                                    group.item(i, format!("{}", i + 1));
                                }
                            }) {
                                pos.monitor = selected;
                            }
                        });
                    }
                });
            if !self.overlay {
                ui.container(
                    Style::column()
                        .w_fill()
                        .h(100.0)
                        .center()
                        .p(12.0)
                        .bg(screen_bg)
                        .border(1.0, border)
                        .rounded(10.0),
                )
                .children(|ui| {
                    ui.text(t(
                        "弹窗扩展连接后可选择显示器和位置",
                        "Connect the overlay extension to pick position",
                    ))
                    .text_sm()
                    .muted();
                });
                ui.text(t(
                    "更新扩展后请注销并重新登录 GNOME",
                    "Log out and back in after updating the extension",
                ))
                .text_sm()
                .muted();
                return;
            }
            // 显示器缩略框：紧凑九宫格
            ui.container(
                Style::column()
                    .w_fill()
                    .h(116.0)
                    .p(8.0)
                    .justify_between()
                    .bg(screen_bg)
                    .border(1.5, border)
                    .rounded(10.0),
            )
            .children(|ui| {
                let labels = if is_zh() {
                    [
                        "左上", "上方", "右上", "左侧", "居中", "右侧", "左下", "下方", "右下",
                    ]
                } else {
                    ["TL", "Top", "TR", "Left", "Mid", "Right", "BL", "Bot", "BR"]
                };
                for row in 0..3 {
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            for col in 0..3 {
                                let i = row * 3 + col;
                                let selected = pos.anchor == Some(i);
                                let b = ui.button(labels[i as usize]).small();
                                if (if selected { b.primary() } else { b.outline() }).clicked() {
                                    pos.anchor = Some(i);
                                }
                            }
                        });
                }
            });
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .children(|ui| {
                    if pos.anchor.is_none() {
                        ui.text(format!("{} ({}, {})", t("自定义", "Custom"), pos.x, pos.y))
                            .text_sm()
                            .muted();
                    } else {
                        ui.text(t("点击角落快速对齐", "Snap to a screen zone"))
                            .text_sm()
                            .muted();
                    }
                    if ui
                        .button(if self.dragging {
                            t("完成", "Done")
                        } else {
                            t("自由拖动", "Drag freely")
                        })
                        .outline()
                        .small()
                        .clicked()
                    {
                        self.send(Command::set_drag_mode(!self.dragging));
                    }
                });
        });
        if pos != self.cfg.position && self.overlay {
            self.cfg.position = pos;
            self.dirty = true;
            self.flush_config();
            self.test_popup();
        }
    }

    pub(super) fn startup_card(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        ui.container(soft_card(&theme, 12.0, 6.0).w_fill())
            .children(|ui| {
                ui.text(t("启动", "Startup")).font_semibold();
                let mut startup = self.autostart;
                ui.switch(&mut startup, t("登录后自动启动", "Start at login"));
                if startup != self.autostart {
                    match setup::set_autostart(startup) {
                        Ok(()) => self.autostart = startup,
                        Err(e) => self.notify(e, true),
                    }
                }
                let mut hidden = self.cfg.start_hidden;
                ui.switch(&mut hidden, t("启动时收起到托盘", "Start hidden in tray"));
                if hidden != self.cfg.start_hidden {
                    self.cfg.start_hidden = hidden;
                    self.mark_dirty();
                }
            });
    }

    pub(super) fn privacy_card(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        ui.container(soft_card(&theme, 12.0, 6.0).w_fill())
            .children(|ui| {
                ui.text(t("隐私", "Privacy")).font_semibold();
                let mut history = self.cfg.history;
                ui.switch(&mut history, t("保留最近按键", "Keep recent keys"));
                if history != self.cfg.history {
                    self.cfg.history = history;
                    self.clear_history();
                    let (w, h) = crate::window_size(history);
                    ui.set_window_size(w, h);
                    self.dirty = true;
                    self.flush_config();
                }
                ui.text(t(
                    "仅存内存（50 条），锁屏时自动清空。",
                    "In-memory only (50 items), cleared on lock.",
                ))
                .text_sm()
                .muted();
            });
    }

    pub(super) fn diagnostics(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        ui.container(soft_card(&theme, 12.0, 6.0).w_fill())
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.text(t("诊断", "Diagnostics")).font_semibold();
                        ui.text(concat!("v", env!("CARGO_PKG_VERSION")))
                            .text_sm()
                            .muted();
                    });
                let line = if is_zh() {
                    format!(
                        "键盘 {} · 托盘{} · 弹窗{}",
                        self.devices,
                        if self.tray { "已连接" } else { "未连接" },
                        self.extension_label()
                    )
                } else {
                    format!(
                        "Keys: {} · Tray: {} · OSD: {}",
                        self.devices,
                        if self.tray { "OK" } else { "Off" },
                        self.extension_label()
                    )
                };
                ui.text(line).text_sm().muted();
                ui.row().gap(6).children(|ui| {
                    if ui
                        .button(t("重载配置", "Reload"))
                        .outline()
                        .small()
                        .clicked()
                    {
                        self.flush_config();
                        self.send(Command::reload_config());
                    }
                    if ui
                        .button(t("检测扩展", "Check"))
                        .outline()
                        .small()
                        .clicked()
                    {
                        self.check_extension(ui.waker());
                    }
                    if ui
                        .button(t("重置热键", "Reset key"))
                        .ghost()
                        .small()
                        .clicked()
                    {
                        self.cfg.pause_hotkey = Config::default().pause_hotkey;
                        self.mark_dirty();
                    }
                });
            });
    }

    pub(super) fn clear_history(&mut self) {
        self.history.clear();
        self.history.shrink_to_fit();
        self.preview = None;
        if let Some(rt) = &self.runtime {
            let mut pending = rt.panel.pending.lock().unwrap();
            pending.clear();
            pending.shrink_to_fit();
        }
    }
    pub(super) fn extension_label(&self) -> &str {
        if self.overlay {
            t("已连接", "Connected")
        } else {
            &self.extension_status
        }
    }
    pub(super) fn check_extension(&mut self, waker: cpui::Waker) {
        self.extension_status = ts("检测中…", "Checking…");
        setup::run_in_background(
            &self.jobs,
            waker,
            setup::Job::CheckExtension,
            setup::extension_status,
        );
    }
}
