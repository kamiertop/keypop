# Keypop

[English](README.md) | [简体中文](README.zh-CN.md)

**Keypop** 是一款专为 **Fedora GNOME（Wayland）** 设计的轻量级按键显示工具，适合录屏、教程制作和现场演示。

整个项目由两个清晰的组件组成：
- **`keypop-gui`**（Rust + `cpui`）：以只读方式通过 `evdev` 捕获按键，用 `xkbcommon` 翻译键位，提供单页设置面板与 AppIndicator 托盘菜单。
- **Keypop GNOME Shell 扩展**（`extension/`）：在 Wayland 合成器顶层显示不抢焦点的按键弹窗，并负责多显示器对齐与拖动定位。

> **前置条件**：顶栏托盘图标需要启用 GNOME AppIndicator 扩展（`appindicatorsupport@rgcjonas.gmail.com`）。

![Keypop 演示](assets/demo.gif)

## 软件特性

- **一屏单页桌面面板**：自带自定义标题栏、实时状态徽章，支持 **简体中文 / English** 即时切换（`自动` / `中` / `EN`）。
- **三种显示模式**：
  - **组合键**：仅显示带修饰键的组合（如 `Ctrl + Shift + T`）。
  - **快捷键**：组合键 + 单独按下的特殊功能键（`Esc`、`Enter`、`F5`、方向键等）。
  - **全键盘**：显示所有按键，普通字符会在时间窗口内拼成一行。
- **高度可定制弹窗**：独立键帽或合并胶囊、按下与松开动画、深色 / 浅色 / 半透明预设、字号、圆角、不透明度、停留时长、淡出动画、背景与文字颜色，内置支持深/浅底色切换的实时预览。
- **灵活定位**：支持多显示器选择、屏幕缩略框九宫格对齐与自由拖动定位。
- **隐私优先**：只读打开输入设备；锁屏或无法确认锁屏状态时自动暂停处理并清空内存历史；按键内容永不写入磁盘或日志。

## 安装方式

### 方式一：RPM 安装包（Fedora 推荐）

从 [Releases](https://github.com/kamiertop/keypop/releases) 下载 `.rpm` 后直接安装：

```bash
sudo dnf install ./keypop-0.2.2-1.*.x86_64.rpm
```

包内已预置 `setgid input`（`2755 root:input`）读取权限，无需手动执行 `usermod`。安装后**注销并重新登录一次** GNOME，然后在扩展管理器中启用 **Keypop** 即可。

### 方式二：免编译压缩包

目标环境：Fedora Workstation、GNOME Shell 45–51、Wayland。先用 `uname -m` 确认架构，将安装包、扩展 `.zip` 和 `SHA256SUMS` 放在同一目录后执行：

```bash
sha256sum -c SHA256SUMS
tar -xzf keypop-0.2.0-x86_64-unknown-linux-gnu.tar.gz
cd keypop-0.2.0-x86_64-unknown-linux-gnu
./packaging/install.sh
```

校验失败请停止安装。安装包已包含配套扩展。请以普通用户身份运行 `install.sh`（系统需提供 `libxkbcommon` 和 `xkeyboard-config`）。

### 方式三：源码编译安装

准备 **Rust 1.89+** 以及 `libxkbcommon-devel` / `xkeyboard-config`（或其他发行版对应开发包）：

```bash
git clone https://github.com/kamiertop/keypop.git
cd keypop
./packaging/install.sh
```

脚本会构建并安装 `~/.local/bin/keypop-gui`、应用菜单项与配套 GNOME 扩展（已有扩展目录会先备份，指向本仓库的软链接会保留）。

### 首次运行与授权

1. 安装或更新本地扩展后，请**注销并重新登录** GNOME。
2. 在 GNOME 扩展管理器中启用 **Keypop**。
3. 读取键盘事件需要 `input` 组权限：
   - `install.sh` 可通过 `sudo` 为主程序设置 `chgrp input` + setgid（`2750`），传入 `--no-auth` 可跳过。
   - 若在应用内完成授权，请**从托盘彻底退出 Keypop 并重新打开**以生效。
   - 该权限覆盖整个桌面程序，请只授权可信构建；升级替换二进制后需重新确认授权。

## 使用说明

`0.2.0` 配套 Keypop 扩展 **v5**。

- **标题栏**：左侧显示应用名与实时状态（`捕获中`、`已暂停`、`等待解锁`、`无键盘`、`弹窗未连接`）；右侧提供语言切换（`自动` / `中` / `EN`）、**收起到托盘** 与窗口控制按钮。
- **捕获与热键**：开关 **显示按键**，切换 `组合键` / `快捷键` / `全键盘`；点击热键按钮即可录入新的暂停/恢复热键（`Esc` 取消）；点击 **测试弹窗** 可预览 `Ctrl + C`，不会写入历史。
- **弹窗位置**：选择显示器，点击屏幕缩略框角落快速对齐，或点击 **自由拖动** 将悬浮框拖到任意位置并松手保存。
- **外观**：在深色/浅色底色上实时预览键帽效果，一键应用 **深色 / 浅色 / 半透明** 预设，切换键帽与动画，并细调字号、圆角、停留时长、淡出动画、不透明度及颜色。
- **启动、隐私与诊断**：底部三栏分别控制 **登录后自动启动 / 启动时收起到托盘**、**保留最近按键**（仅存内存最多 50 条，锁屏自动清空），以及 **重载配置 / 检测扩展 / 重置热键**。
- **托盘图标**：彩色为运行中，灰色为已暂停，黄色感叹号表示无可读键盘或弹窗未连接。

> **隐私提示**：**全键盘**模式可能显示密码等敏感字符。关闭 **显示按键** 会暂停展示和新增历史，但仍会响应默认恢复热键 `Ctrl + Alt + Pause`。要完全停止读取键盘，请从托盘选择 **退出 Keypop**。

配置文件位于 `~/.config/keypop/config.toml`。

## 常见问题与卸载

- **没有顶栏图标**：检查 AppIndicator 是否启用：`gnome-extensions info appindicatorsupport@rgcjonas.gmail.com`。
- **没有按键弹窗**：运行 `gnome-extensions info keypop@gmail.com` 确认扩展已启用且版本配套。更新 `extension/` 后需注销再登录。
- **无键盘**：检查顶部的权限提示条并完成授权，授权后务必彻底退出再重新打开。
- **核对版本**：`~/.local/bin/keypop-gui --version`（不会启动捕获）。

### 卸载

先从顶栏退出 Keypop，运行 `./packaging/uninstall.sh`，然后注销并重新登录。配置文件与旧扩展备份会保留。

## 开发者指南

### 架构概览

```text
/dev/input/event*（只读 evdev）
        │
        ▼
src/capture.rs ──► src/runtime.rs（独立输入线程）
                        ├── src/engine.rs（修饰键排序、模式过滤、连击合并）
                        ├── src/xkb.rs   （xkbcommon 布局翻译）
                        └── src/session.rs（GNOME 屏保锁屏监听）
                        │
                        ▼  JSON Lines（$XDG_RUNTIME_DIR/keypop-gui.sock，权限 0600）
                extension/extension.js（GNOME Shell 弹窗，校验 Shell PID）
```

### 目录结构

| 路径 | 职责 |
| --- | --- |
| `src/main.rs` | 单页 `cpui` 应用、自定义标题栏、外观卡片与实时预览 |
| `src/settings.rs` | 捕获卡片、显示器缩略框定位、启动、隐私与诊断 |
| `src/capture.rs` | 只读 `evdev` 采集与 `inotify` 热插拔监听 |
| `src/engine.rs` | 修饰键状态机、显示模式、连击合并与暂停热键 |
| `src/xkb.rs` | 基于 `xkbcommon` 的键码翻译 |
| `src/runtime.rs` | 与 UI 渲染解耦的独立输入处理线程 |
| `src/server.rs` | Unix Socket IPC 服务（校验 GNOME Shell 对端 PID） |
| `src/proto.rs` | 共享配置模型（`config.toml`）与 JSON Lines 协议定义 |
| `src/tray.rs` | AppIndicator / StatusNotifier 托盘菜单（`ksni`） |
| `src/session.rs` | D-Bus 锁屏状态监听（`org.gnome.ScreenSaver`） |
| `src/setup.rs` | 扩展检测/安装、`pkexec` 授权与开机自启管理 |
| `src/i18n.rs` | 零依赖中英文文案切换 |
| `extension/` | GNOME Shell 45–51 扩展（`extension.js`、`prefs.js`、`metadata.json`） |
| `packaging/` | 安装、卸载、扩展打包与发布脚本 |
| `tests/overlay.mjs` | 扩展布局、键帽、动画与锁屏逻辑的离线测试 |

### 本地开发与校验

```bash
# 直接运行
cargo run

# 格式化、单元测试与 lint（与 CI 一致）
cargo fmt --all -- --check
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings

# 运行 GNOME 扩展逻辑测试
node tests/overlay.mjs

# 打包扩展 ZIP（用于测试或上传 EGO）
./packaging/make-extension-zip.sh

# 本地构建 RPM 安装包（输出到 target/rpm/）
./packaging/make-rpm.sh
```

> **Wayland 下调试扩展的小技巧**：GNOME Wayland 不支持在当前主桌面热重载修改后的 ES Module。除注销再登录外，也可以起一个嵌套 Wayland Shell 快速验证：
> ```bash
> dbus-run-session gnome-shell --devkit --wayland   # 较新版本 GNOME
> dbus-run-session gnome-shell --nested --wayland   # 较旧版本 GNOME
> ```

更多设计细节与发布说明请见 [fedora_gnome_rust_cpui.md](fedora_gnome_rust_cpui.md) 和 [CHANGELOG.md](CHANGELOG.md)。

## 反馈与贡献

欢迎使用**中文**或**英文**提交 Issue 和 PR。反馈 Bug 或提出功能建议时，请使用 `.github/ISSUE_TEMPLATE/` 中的双语模板。

## 许可证

本项目基于 [MIT License](LICENSE) 开源。
