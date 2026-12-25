//! - 通过 GNOME Shell 的 D-Bus 接口从 extensions.gnome.org 安装扩展（弹确认框，无需注销）
//! - 用 `pkexec` 把 Keypop 设成 `input` 组的 setgid 程序，授权读取键盘（重新启动应用生效）

use crate::i18n::{t, ts};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Authorize,
    InstallExtension,
    CheckExtension,
}

/// 后台任务的结果，由 UI 线程在下一次 `update` 时取走。
pub type JobResult = (Job, Result<String, String>);
pub type JobQueue = Arc<Mutex<Vec<JobResult>>>;

pub fn new_job_queue() -> JobQueue {
    Arc::new(Mutex::new(Vec::new()))
}

/// 在线程里跑一个耗时命令，结束后把结果放进队列并唤醒 UI。
pub fn run_in_background<F>(queue: &JobQueue, waker: cpui::Waker, kind: Job, job: F)
where
    F: FnOnce() -> Result<String, String> + Send + 'static,
{
    let queue = Arc::clone(queue);
    std::thread::spawn(move || {
        let result = job();
        queue.lock().unwrap().push((kind, result));
        waker.wake();
    });
}

/// 取走已完成的结果。
pub fn take_results(queue: &JobQueue) -> Vec<JobResult> {
    std::mem::take(&mut *queue.lock().unwrap())
}

/// 扩展的本地安装目录（EGO 安装与本地软链都在这里）。
pub fn extension_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| {
        Path::new(&home)
            .join(".local/share/gnome-shell/extensions")
            .join(crate::proto::EXTENSION_UUID)
    })
}

pub fn extension_installed() -> bool {
    extension_dir().is_some_and(|p| p.exists())
}

/// GNOME 会弹出“下载并安装？”确认框；确认后立即加载，不需要注销。
pub fn install_extension() -> Result<String, String> {
    let out = helper("/usr/bin/busctl")
        .args([
            "--user",
            "call",
            "org.gnome.Shell",
            "/org/gnome/Shell",
            "org.gnome.Shell.Extensions",
            "InstallRemoteExtension",
            "s",
            crate::proto::EXTENSION_UUID,
        ])
        .output()
        .map_err(|e| {
            format!(
                "{}: {e}",
                t(
                    "无法调用 GNOME Shell（busctl）",
                    "Failed to call GNOME Shell (busctl)"
                )
            )
        })?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        let detail = if stderr.is_empty() { stdout } else { stderr };
        return Err(format!(
            "{}: {detail}",
            t("GNOME Shell 拒绝了请求", "GNOME Shell rejected the request")
        ));
    }
    // 成功时返回 `s ""`，失败时返回 `s "<错误信息>"`
    let msg = stdout.trim_start_matches('s').trim().trim_matches('"');
    if msg.is_empty() {
        Ok(ts("扩展已安装并启用", "Extension installed and enabled"))
    } else {
        Err(format!("{}: {msg}", t("安装失败", "Installation failed")))
    }
}

/// Keypop 是否已经授权：属于 `input` 组且带 setgid 位（`-rwxr-s---`，即 2750）。
pub fn app_authorized(bin: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = std::fs::metadata(bin) else {
        return false;
    };
    let input_gid = group_gid("input");
    let mode = meta.mode() & 0o7777;
    meta.uid() == current_uid() && mode == 0o2750 && input_gid.is_some_and(|gid| meta.gid() == gid)
}

// 使用真实主组执行外部工具，不让工具继承 input 有效组。
fn helper(path: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(path);
    let status = std::fs::read_to_string("/proc/self/status").expect("procfs");
    let gid = status
        .lines()
        .find(|l| l.starts_with("Gid:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .expect("real gid");
    cmd.gid(gid);
    cmd
}

/// 当前用户的 uid（避免引入 libc：读 /proc/self 的 status）。
fn current_uid() -> u32 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("Uid:"))
                .and_then(|l| l.split_whitespace().nth(1).and_then(|v| v.parse().ok()))
        })
        .unwrap_or(u32::MAX)
}

fn group_gid(name: &str) -> Option<u32> {
    std::fs::read_to_string("/etc/group").ok().and_then(|s| {
        s.lines()
            .find(|l| l.starts_with(&format!("{name}:")))
            .and_then(|l| l.split(':').nth(2).and_then(|g| g.parse().ok()))
    })
}

/// 用 `pkexec` 把 Keypop 设为 `input` 组的 setgid 程序（`chgrp input` + `chmod 2750`）。
/// 之后 Keypop 一启动就带有 input 组权限，不需要注销；用户自己改了二进制，内核会清掉 setgid 位。
pub fn authorize_keyboard() -> Result<String, String> {
    let bin = std::env::current_exe().map_err(|e| e.to_string())?;
    if app_authorized(&bin) {
        return Ok(ts(
            "已授权，请彻底退出并重新打开 Keypop",
            "Authorized. Quit and reopen Keypop to take effect",
        ));
    }
    let out = helper("/usr/bin/pkexec")
        .args([
            "/usr/bin/sh",
            "-c",
            r#"chgrp input "$1" && chmod 2750 "$1""#,
            "keypop",
        ])
        .arg(&bin)
        .output();
    let out =
        out.map_err(|e| format!("{}: {e}", t("无法启动 pkexec", "Failed to start pkexec")))?;
    if out.status.success() && app_authorized(&bin) {
        Ok(ts(
            "已授权，请彻底退出并重新打开 Keypop",
            "Authorized. Quit and reopen Keypop to take effect",
        ))
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(
            if stderr.contains("dismissed") || stderr.contains("canceled") {
                ts("已取消", "Canceled")
            } else {
                format!("{}: {stderr}", t("授权失败", "Authorization failed"))
            },
        )
    }
}

fn startup_file() -> Result<PathBuf, String> {
    directories::BaseDirs::new()
        .map(|d| d.config_dir().join("autostart/keypop.desktop"))
        .ok_or_else(|| "找不到配置目录".to_string())
}
pub fn autostart() -> bool {
    startup_file().is_ok_and(|p| p.is_file())
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    write_startup(&startup_file()?, enabled)
}
fn write_startup(path: &Path, enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let name = exe.to_str().ok_or("程序路径无法写入启动项")?;
        if name.contains(['\n', '\r', '"', '`', '$', '\\']) {
            return Err("程序路径含不支持的字符".into());
        }
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Keypop\nExec=\"{}\" --autostart\nIcon=keypop\nTerminal=false\n",
            name.replace('%', "%%")
        );
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let temp = path.with_extension("desktop.tmp");
        std::fs::write(&temp, entry)
            .and_then(|_| std::fs::rename(temp, path))
            .map_err(|e| e.to_string())
    } else {
        std::fs::remove_file(path).map_err(|e| e.to_string())
    }
}

pub fn extension_status() -> Result<String, String> {
    let result = helper("/usr/bin/gnome-extensions")
        .args(["list", "--enabled"])
        .output()
        .map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err(ts("无法查询扩展状态", "Unable to query extension status"));
    }
    if String::from_utf8_lossy(&result.stdout)
        .lines()
        .any(|line| line == crate::proto::EXTENSION_UUID)
    {
        Ok(ts("已启用，弹窗连接异常", "Enabled, overlay disconnected"))
    } else if extension_installed() {
        Ok(ts(
            "已安装，未启用或尚未加载",
            "Installed, not enabled or not loaded yet",
        ))
    } else {
        Ok(ts("未安装", "Not installed"))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_group_and_uid_from_proc() {
        // /proc/self 目录的属主就是当前进程的 uid，用它交叉验证
        use std::os::unix::fs::MetadataExt;
        let proc_uid = std::fs::metadata("/proc/self").unwrap().uid();
        assert_eq!(current_uid(), proc_uid);
        assert!(
            group_gid("input").is_some_and(|g| g > 0),
            "input 组应存在于 /etc/group"
        );
        assert!(group_gid("no-such-group-xyz").is_none());
    }

    #[test]
    fn unauthorized_binary_is_reported_as_such() {
        let exe = std::env::current_exe().unwrap();
        assert!(!app_authorized(&exe));
        assert!(!app_authorized(Path::new("/nonexistent/keypop-gui")));
    }
    #[test]
    fn autostart_is_opt_in_and_removable() {
        let dir = std::env::temp_dir().join(format!("keypop-start-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("keypop.desktop");
        write_startup(&path, true).unwrap();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("--autostart")
        );
        write_startup(&path, false).unwrap();
        assert!(!path.exists());
        std::fs::remove_dir(dir).unwrap();
    }
}
