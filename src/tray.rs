//! 托盘使用桌面会话的 StatusNotifierWatcher，与按键弹窗独立。
use crate::i18n::t;
use crate::proto::{Command, DisplayMode};
use crate::server::Snapshot;
use ksni::{MenuItem, TrayMethods, menu::*};
use std::time::Duration;
use tokio::sync::{mpsc, watch};

const MODES: [(DisplayMode, &str, &str); 3] = [
    (DisplayMode::Combos, "组合键", "Combos"),
    (DisplayMode::Shortcuts, "快捷键", "Shortcuts"),
    (DisplayMode::All, "全键盘", "All keys"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Active,
    Paused,
    Unavailable,
}

fn status(s: &Snapshot) -> Status {
    if s.locked || s.paused {
        Status::Paused
    } else if !s.overlay || s.devices == 0 {
        Status::Unavailable
    } else {
        Status::Active
    }
}

struct Tray {
    paused: bool,
    mode: DisplayMode,
    zh: bool,
    commands: mpsc::Sender<Command>,
    online: watch::Sender<bool>,
    icon: ksni::Icon,
}

impl Tray {
    fn send(&self, command: Command) {
        if let Err(err) = self.commands.try_send(command) {
            eprintln!("托盘操作失败：{err}");
        }
    }
}

impl ksni::Tray for Tray {
    const MENU_ON_ACTIVATE: bool = false;
    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(Command::show_panel());
    }
    fn id(&self) -> String {
        "keypop".into()
    }
    fn title(&self) -> String {
        "Keypop".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }
    fn watcher_online(&self) {
        self.online.send_replace(true);
    }
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        self.online.send_replace(false);
        true
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let tr = |zh: &'static str, en: &'static str| if self.zh { zh } else { en };
        vec![
            CheckmarkItem {
                label: tr("显示按键", "Show keys").into(),
                checked: !self.paused,
                activate: Box::new(|tray: &mut Self| tray.send(Command::set_paused(!tray.paused))),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            RadioGroup {
                selected: MODES
                    .iter()
                    .position(|(mode, _, _)| *mode == self.mode)
                    .unwrap(),
                options: MODES
                    .iter()
                    .map(|(_, zh, en)| RadioItem {
                        label: tr(zh, en).into(),
                        ..Default::default()
                    })
                    .collect(),
                select: Box::new(|tray: &mut Self, i| tray.send(Command::set_mode(MODES[i].0))),
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: tr("打开控制面板", "Open panel").into(),
                activate: Box::new(|tray: &mut Self| tray.send(Command::show_panel())),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: tr("退出 Keypop", "Quit Keypop").into(),
                activate: Box::new(|tray: &mut Self| tray.send(Command::shutdown())),
                ..Default::default()
            }
            .into(),
        ]
    }
}

fn tray_icon(status: Status) -> ksni::Icon {
    let bitmap = crate::app_icon();
    let (w, h) = bitmap.size();
    let mut data = bitmap.rgba().to_vec();
    for (i, pixel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if status == Status::Paused {
            let gray = ((pixel[0] as u16 + pixel[1] as u16 + pixel[2] as u16) / 3) as u8;
            pixel[..3].fill(gray);
        }
        if status == Status::Unavailable {
            let x = (i as i32 % w as i32) - 100;
            let y = (i as i32 / w as i32) - 100;
            if x * x + y * y < 27 * 27 {
                *pixel = if x.abs() < 5 && ((-17..4).contains(&y) || (9..17).contains(&y)) {
                    [40, 22, 0, 255]
                } else {
                    [255, 183, 34, 255]
                };
            }
        }
        pixel.rotate_right(1);
    }
    ksni::Icon {
        width: w as i32,
        height: h as i32,
        data,
    }
}

pub async fn run(
    mut state: watch::Receiver<Snapshot>,
    commands: mpsc::Sender<Command>,
    online: watch::Sender<bool>,
) {
    loop {
        let (paused, mode, icon_state, zh) = {
            let snapshot = state.borrow_and_update();
            (
                snapshot.paused,
                snapshot.mode,
                status(&snapshot),
                crate::i18n::is_zh(),
            )
        };
        let tray = Tray {
            paused,
            mode,
            zh,
            commands: commands.clone(),
            online: online.clone(),
            icon: tray_icon(icon_state),
        };
        match tray.spawn().await {
            Ok(handle) => {
                let mut current = (paused, mode, icon_state, zh);
                online.send_replace(true);
                loop {
                    tokio::select! {
                        changed = state.changed() => {
                            if changed.is_err() {return}
                            let next = {
                                let snapshot=state.borrow_and_update();
                                (snapshot.paused,snapshot.mode,status(&snapshot),crate::i18n::is_zh())
                            };
                            if next==current {continue}
                            if handle.update(|tray| {
                                tray.paused=next.0;
                                tray.mode=next.1;
                                tray.zh=next.3;
                                if current.2!=next.2 {tray.icon=tray_icon(next.2);}
                            }).await.is_none(){break}
                            current=next;
                        }
                        _ = tokio::time::sleep(Duration::from_secs(5)) => if handle.is_closed(){break}
                    }
                }
                online.send_replace(false);
            }
            Err(err) => eprintln!(
                "{}：{err}",
                t("AppIndicator 托盘不可用", "AppIndicator tray unavailable")
            ),
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksni::Tray as _;

    #[tokio::test]
    #[ignore = "requires a live desktop StatusNotifierWatcher"]
    async fn desktop_registration() {
        let (commands, _rx) = mpsc::channel(8);
        let tray = Tray {
            paused: true,
            mode: DisplayMode::Shortcuts,
            zh: true,
            commands,
            online: watch::channel(false).0,
            icon: tray_icon(Status::Paused),
        };
        let handle = tray.spawn().await.expect("AppIndicator registration");
        assert!(
            handle
                .update(|tray| tray.mode = DisplayMode::Combos)
                .await
                .is_some()
        );
        handle.shutdown().await;
    }

    #[test]
    fn menu_tracks_state_and_dispatches_to_app() {
        let (commands, mut rx) = mpsc::channel(8);
        let (online, connection) = watch::channel(false);
        let mut tray = Tray {
            paused: true,
            mode: DisplayMode::Combos,
            zh: true,
            commands,
            online,
            icon: tray_icon(Status::Paused),
        };
        tray.watcher_online();
        assert!(*connection.borrow());
        for (i, (mode, label, _)) in MODES.iter().enumerate() {
            tray.mode = *mode;
            let items = tray.menu();
            let MenuItem::RadioGroup(group) = &items[2] else {
                panic!()
            };
            assert_eq!(group.selected, i);
            assert_eq!(group.options[i].label, *label);
            (group.select)(&mut tray, i);
            assert_eq!(rx.try_recv().unwrap(), Command::set_mode(*mode));
            assert!(tray.paused);
        }
        let items = tray.menu();
        let MenuItem::Checkmark(toggle) = &items[0] else {
            panic!()
        };
        assert!(!toggle.checked);
        (toggle.activate)(&mut tray);
        assert_eq!(rx.try_recv().unwrap(), Command::set_paused(false));
        for (item, expected) in items[4..]
            .iter()
            .zip([Command::show_panel(), Command::shutdown()])
        {
            let MenuItem::Standard(button) = item else {
                panic!()
            };
            (button.activate)(&mut tray);
            assert_eq!(rx.try_recv().unwrap(), expected);
        }
        tray.watcher_offline(ksni::OfflineReason::No);
        assert!(!*connection.borrow());
    }
    #[test]
    fn tray_appearance_changes_with_state() {
        let mut s = Snapshot {
            devices: 1,
            paused: false,
            locked: false,
            overlay: true,
            recording: false,
            dragging: false,
            mode: DisplayMode::All,
            config: Default::default(),
        };
        assert_eq!(status(&s), Status::Active);
        let normal = tray_icon(status(&s)).data;
        s.overlay = false;
        assert_eq!(status(&s), Status::Unavailable);
        assert_ne!(normal, tray_icon(status(&s)).data);
        s.paused = true;
        assert_eq!(status(&s), Status::Paused);
        assert_ne!(normal, tray_icon(status(&s)).data);
    }
}
