//! 扩展连接与弹窗生命周期。
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::proto::{CmdAction, Command, Config, DisplayMode, Message, from_line, to_line};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{broadcast, mpsc, watch};

/// 核心状态的只读快照，供新客户端初始化。
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub locked: bool,
    pub overlay: bool,
    pub recording: bool,
    pub paused: bool,
    pub mode: DisplayMode,
    pub dragging: bool,
    pub devices: u32,
    pub config: Config,
}

/// 核心与网络层之间的通道。
pub struct ServerHandle {
    /// 广播通道：核心 → 所有客户端。
    pub broadcast: broadcast::Sender<Message>,
    /// 控制指令：客户端 → 核心。
    pub commands: mpsc::Sender<Command>,
    /// 最新快照：核心 → 新连接的客户端。
    pub snapshot: watch::Sender<Snapshot>,
    /// 已完成握手的弹窗数。
    pub overlays: AtomicUsize,
    pub monitors: AtomicUsize,
    pub waker: cpui::Waker,
}

/// 连接计数守卫：离开作用域时自动减一。
struct OverlayGuard(Arc<ServerHandle>);

impl Drop for OverlayGuard {
    fn drop(&mut self) {
        self.0.overlays.fetch_sub(1, Ordering::SeqCst);
        self.0.waker.wake();
    }
}

/// 接受连接，为每个客户端起读写两个任务。
pub async fn accept_loop(listener: UnixListener, handle: Arc<ServerHandle>) -> std::io::Result<()> {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let handle = Arc::clone(&handle);
                tokio::spawn(async move {
                    if let Err(e) = serve_client(stream, handle).await {
                        eprintln!("[server] 客户端断开: {e}");
                    }
                });
            }
            Err(e) => {
                eprintln!("[server] accept 失败: {e}");
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        }
    }
}

async fn serve_client(stream: UnixStream, handle: Arc<ServerHandle>) -> std::io::Result<()> {
    // 重复启动只允许唤起面板。按键流仅发给当前会话的 GNOME Shell 进程。
    let peer = stream.peer_cred()?.pid();
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::with_capacity(2048, reader);
    let mut first = String::new();
    let mut input = (&mut reader).take(4096);
    let handshake = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        input.read_line(&mut first),
    )
    .await;
    if !matches!(handshake, Ok(Ok(_))) || !first.ends_with('\n') {
        return Ok(());
    }
    let Ok(Some(hello)) = from_line::<Command>(&first) else {
        return Ok(());
    };
    if hello.action() == CmdAction::ShowPanel {
        let _ = handle.commands.send(hello).await;
        return Ok(());
    }
    if hello.action() != CmdAction::OsdReady
        || peer.is_none()
        || peer != crate::session::shell_pid().await
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "未验证的弹窗连接",
        ));
    }
    handle
        .monitors
        .store(hello.monitor_count() as usize, Ordering::Relaxed);
    let mut rx = handle.broadcast.subscribe();
    let mut lines = reader.lines();
    handle.overlays.fetch_add(1, Ordering::SeqCst);
    let _guard = OverlayGuard(handle.clone());
    handle.waker.wake();

    // 1) 快照：先告诉客户端当前状态与配置
    let snap = handle.snapshot.borrow().clone();
    writer
        .write_all(
            to_line(&Message::State {
                paused: snap.paused,
                mode: snap.mode,
                dragging: snap.dragging,
                devices: snap.devices,
            })
            .as_bytes(),
        )
        .await?;
    writer
        .write_all(to_line(&Message::Config(snap.config)).as_bytes())
        .await?;

    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line? else {break};
                let Ok(Some(cmd)) = from_line::<Command>(&line) else {continue};
                match cmd.action(){
                    CmdAction::OsdReady=>{
                        handle.monitors.store(cmd.monitor_count() as usize,Ordering::Relaxed);
                        handle.waker.wake();
                    }
                    CmdAction::SavePosition if handle.commands.send(cmd).await.is_err()=>break,
                    _=>{}
                }
            }
            received = rx.recv() => match received {
                Ok(msg) => writer.write_all(to_line(&msg).as_bytes()).await?,
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    eprintln!("[server] 客户端处理不过来，跳过 {n} 条消息");
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
        }
    }
    Ok(())
}
