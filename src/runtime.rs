//! 输入翻译在独立线程中进行，托盘运行时不会为每次按键唤醒窗口。
use crate::{
    capture,
    engine::{Engine, Event},
    proto::{Command, Message},
    server::{self, ServerHandle, Snapshot},
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::{broadcast, mpsc, watch};

pub enum Input {
    Command(Command),
    Devices(u32),
    Tray(bool),
    Locked(bool),
    Shortcut(Option<String>),
    LayoutError,
}

#[derive(Default)]
pub struct Panel {
    pub visible: AtomicBool,
    pub pending: Mutex<VecDeque<Message>>,
}
impl Panel {
    fn queue(&self, msg: Message, history: bool) -> bool {
        let visible = self.visible.load(Ordering::Relaxed);
        if visible || history {
            let mut pending = self.pending.lock().unwrap();
            if pending.len() >= crate::HISTORY_CAP {
                pending.pop_front();
            }
            pending.push_back(msg);
        }
        visible
    }
}

pub struct Runtime {
    pub server: Arc<ServerHandle>,
    pub events: mpsc::Receiver<Input>,
    pub panel: Arc<Panel>,
}

impl Runtime {
    pub fn start(
        socket: std::os::unix::net::UnixListener,
        snapshot: Snapshot,
        waker: cpui::Waker,
    ) -> Self {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let (commands, mut rx) = mpsc::channel(16);
        let (online, mut tray_status) = watch::channel(false);
        let (lock_tx, mut locked) = watch::channel(true);
        let (snapshots, mut config) = watch::channel(snapshot);
        let server = Arc::new(ServerHandle {
            broadcast: broadcast::channel(64).0,
            commands,
            snapshot: snapshots,
            overlays: Default::default(),
            monitors: 1.into(),
            waker: waker.clone(),
        });
        let listener = {
            let _guard = runtime.enter();
            tokio::net::UnixListener::from_std(socket).expect("socket")
        };
        let (tx, events) = mpsc::channel(32);
        let panel = Arc::new(Panel::default());
        let ui = panel.clone();
        let broadcast = server.broadcast.clone();
        let server_bg = server.clone();
        std::thread::Builder::new()
            .name("keypop-engine".into())
            .stack_size(1024 * 1024)
            .spawn(move || {
                runtime.block_on(async move {
                    tokio::spawn(crate::session::run(lock_tx));
                    tokio::spawn(crate::tray::run(
                        server_bg.snapshot.subscribe(),
                        server_bg.commands.clone(),
                        online,
                    ));
                    tokio::spawn(server::accept_loop(listener, server_bg));
                    let (mut keys, mut count) = capture::spawn(locked.clone());
                    let mut engine = Engine::new(config.borrow().config.clone());
                    if !engine.has_xkb() {
                        let _ = tx.send(Input::LayoutError).await;
                        waker.wake();
                    }
                    let mut last_key = None;
                    loop {
                        // 先处理锁屏和配置变化，再消费键盘队列。
                        let event = tokio::select! {
                            biased;
                            change = locked.changed() => {
                                if change.is_err() { break }
                                let active = *locked.borrow_and_update();
                                engine = Engine::new(config.borrow().config.clone());
                                last_key = None;
                                while keys.try_recv().is_ok() {}
                                ui.pending.lock().unwrap().clear();
                                Input::Locked(active)
                            }
                            change = config.changed() => {
                                if change.is_err() { break }
                                let snap = config.borrow_and_update();
                                if engine.cfg != snap.config || engine.recording != snap.recording {
                                    engine.set_config(snap.config.clone());
                                    engine.recording = snap.recording;
                                    last_key = None;
                                }
                                continue
                            }
                            Ok(()) = tray_status.changed() => Input::Tray(*tray_status.borrow_and_update()),
                            Ok(()) = count.changed() => Input::Devices(count.borrow_and_update().unwrap_or_default()),
                            Some(cmd) = rx.recv() => Input::Command(cmd),
                            Some(k) = keys.recv() => {
                                if *locked.borrow() { continue }
                                if k.value == 0 && last_key == Some(k.code) {
                                    last_key = None;
                                    if engine.cfg.appearance.animate {
                                        let _ = broadcast.send(Message::Release);
                                    }
                                }
                                match engine.on_raw(k.code, k.value, k.ts) {
                                    Some(Event::Shortcut(spec)) => Input::Shortcut(spec),
                                    Some(Event::TogglePause) => {
                                        engine.cfg.paused = !engine.cfg.paused;
                                        Input::Command(Command::set_paused(engine.cfg.paused))
                                    }
                                    Some(Event::Broadcast(msg)) => {
                                        last_key = Some(k.code);
                                        let _ = broadcast.send(msg.clone());
                                        if ui.queue(msg, engine.cfg.history) {
                                            waker.wake();
                                        }
                                        continue
                                    }
                                    None => continue,
                                }
                            }
                        };
                        if tx.send(event).await.is_err() {
                            break;
                        }
                        waker.wake();
                    }
                })
            })
            .expect("input engine");
        Self {
            server,
            events,
            panel,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_panel_does_not_request_redraws() {
        let panel = Panel::default();
        assert!(!panel.queue(Message::Test, false));
        assert!(panel.pending.lock().unwrap().is_empty());
        for _ in 0..100 {
            assert!(!panel.queue(Message::Test, true));
        }
        assert_eq!(panel.pending.lock().unwrap().len(), crate::HISTORY_CAP);
        panel.visible.store(true, Ordering::Relaxed);
        assert!(panel.queue(Message::Test, false));
    }
}
