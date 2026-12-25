//! 未确认桌面已解锁时，不转发输入。先订阅信号再查询初始状态。
use futures_util::StreamExt;
use tokio::sync::watch;

async fn observe(locked: &watch::Sender<bool>) -> zbus::Result<()> {
    let bus = zbus::Connection::session().await?;
    let screen = zbus::Proxy::new(
        &bus,
        "org.gnome.ScreenSaver",
        "/org/gnome/ScreenSaver",
        "org.gnome.ScreenSaver",
    )
    .await?;
    let mut changes = screen.receive_signal("ActiveChanged").await?;
    let mut owners = screen.receive_owner_changed().await?;
    let active: bool = screen.call("GetActive", &()).await?;
    locked.send_replace(active);
    loop {
        tokio::select! {
            msg=changes.next()=> {
                let Some(msg)=msg else {break};
                let (active,):(bool,)=msg.body().deserialize()?;
                locked.send_replace(active);
            }
            _=owners.next()=>break,
        }
    }
    Ok(())
}

pub async fn run(locked: watch::Sender<bool>) {
    while !locked.is_closed() {
        if let Err(e) = observe(&locked).await {
            eprintln!("无法确认锁屏状态，已暂停显示：{e}");
        }
        locked.send_replace(true);
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    }
}

pub async fn shell_pid() -> Option<i32> {
    let bus = zbus::Connection::session().await.ok()?;
    let dbus = zbus::fdo::DBusProxy::new(&bus).await.ok()?;
    dbus.get_connection_unix_process_id("org.gnome.Shell".try_into().ok()?)
        .await
        .ok()?
        .try_into()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "needs GNOME desktop session"]
    async fn session_services() {
        let (tx, mut rx) = watch::channel(true);
        let task = tokio::spawn(async move { observe(&tx).await });
        tokio::time::timeout(std::time::Duration::from_secs(5), rx.changed())
            .await
            .unwrap()
            .unwrap();
        assert!(shell_pid().await.is_some());
        assert!(!task.is_finished());
        task.abort();
    }
}
