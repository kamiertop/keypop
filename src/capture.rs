//! 设备只读打开。inotify 监听热插拔与授权变化，失败时才定时重扫。
use evdev::{Device, EventSummary, KeyCode};
use inotify::{Inotify, WatchMask};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, UNIX_EPOCH},
};
use tokio::sync::{mpsc, watch};

pub struct RawKey {
    pub code: u16,
    pub value: i32,
    pub ts: u64,
}

struct Devices {
    paths: Mutex<HashSet<PathBuf>>,
    count: watch::Sender<Option<u32>>,
    keys: mpsc::Sender<RawKey>,
    locked: watch::Receiver<bool>,
}

impl Devices {
    fn scan(self: &Arc<Self>) {
        let mut paths = self.paths.lock().unwrap();
        if let Ok(entries) = std::fs::read_dir("/dev/input") {
            for entry in entries.flatten() {
                let path = entry.path();
                if !entry.file_name().as_encoded_bytes().starts_with(b"event")
                    || paths.contains(&path)
                {
                    continue;
                }
                let Ok(file) = std::fs::File::open(&path) else {
                    continue;
                };
                let Ok(mut device) = Device::from_fd(file.into()) else {
                    continue;
                };
                if !device
                    .supported_keys()
                    .is_some_and(|keys| keys.contains(KeyCode::KEY_ESC))
                {
                    continue;
                }
                let devices = self.clone();
                let tracked = path.clone();
                if thread::Builder::new()
                    .name("keypop-input".into())
                    .stack_size(256 * 1024)
                    .spawn(move || {
                        while let Ok(events) = device.fetch_events() {
                            for ev in events {
                                if *devices.locked.borrow() {
                                    continue;
                                }
                                let EventSummary::Key(_, code, value) = ev.destructure() else {
                                    continue;
                                };
                                let ts = ev
                                    .timestamp()
                                    .duration_since(UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_millis() as u64;
                                if devices
                                    .keys
                                    .blocking_send(RawKey {
                                        code: code.0,
                                        value,
                                        ts,
                                    })
                                    .is_err()
                                {
                                    return;
                                }
                            }
                        }
                        let mut paths = devices.paths.lock().unwrap();
                        paths.remove(&tracked);
                        devices.count.send_replace(Some(paths.len() as u32));
                    })
                    .is_ok()
                {
                    paths.insert(path);
                }
            }
        }
        let n = Some(paths.len() as u32);
        self.count.send_if_modified(|old| {
            if *old == n {
                return false;
            }
            *old = n;
            true
        });
    }
    fn watch(self: &Arc<Self>) -> std::io::Result<()> {
        let mut events = Inotify::init()?;
        events.watches().add(
            "/dev/input",
            WatchMask::CREATE | WatchMask::MOVED_TO | WatchMask::ATTRIB | WatchMask::DELETE,
        )?;
        self.scan();
        let mut buf = [0; 4096];
        loop {
            events.read_events_blocking(&mut buf)?;
            thread::sleep(Duration::from_millis(120));
            self.scan();
        }
    }
}

pub fn spawn(
    locked: watch::Receiver<bool>,
) -> (mpsc::Receiver<RawKey>, watch::Receiver<Option<u32>>) {
    let (keys, rx) = mpsc::channel(64);
    let (count, counts) = watch::channel(None);
    let devices = Arc::new(Devices {
        keys,
        count,
        paths: Mutex::default(),
        locked,
    });
    let _ = thread::Builder::new()
        .name("keypop-inotify".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            while !devices.keys.is_closed() {
                if devices.watch().is_err() {
                    devices.scan();
                    thread::sleep(Duration::from_secs(10));
                }
            }
        });
    (rx, counts)
}
