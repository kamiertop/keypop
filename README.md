# Keypop

[English](README.md) | [简体中文](README.zh-CN.md)

**Keypop** is a lightweight on-screen keystroke display built for **Fedora GNOME (Wayland)** — designed for screencasts, tutorials, and live demos.

It splits cleanly into two small components:
- **`keypop-gui`** (Rust + `cpui`): Captures keyboard events read-only from `evdev`, translates them with `xkbcommon`, renders the single-page settings panel, and manages the AppIndicator tray icon.
- **Keypop GNOME Shell extension** (`extension/`): Displays the non-focus-stealing keystroke overlay on the Wayland compositor and handles monitor-aware positioning and drag-to-place.

> **Requirement:** The top-bar tray icon requires the GNOME AppIndicator extension (`appindicatorsupport@rgcjonas.gmail.com`).

![Keypop Demo](assets/demo.gif)

## Highlights

- **Single-page desktop panel** with a custom title bar, live status badge, and instant **English / 简体中文** switching (`Auto` / `中` / `EN`).
- **Three display modes**:
  - **Combos**: Modifier combinations only (e.g., `Ctrl + Shift + T`).
  - **Shortcuts**: Combos plus standalone special keys (`Esc`, `Enter`, `F5`, arrows, etc.).
  - **All keys**: All keystrokes, joining plain characters into a single line within a configurable window.
- **Customizable keycap overlay**: Separate keycaps or unified pill, press & release animation, Dark / Light / Glass presets, font size, corner radius, opacity, display delay, fade duration, custom colors, and a live preview with dark/light backdrop toggle.
- **Flexible positioning**: Multi-monitor selector, compact screen-zone snap grid, and free drag-to-position.
- **Privacy by design**: Only reads input devices read-only; automatically pauses and clears in-memory history when the screen locks or lock state cannot be confirmed; keystrokes are never written to disk or logs.

## Installation

### Option 1: RPM Package (Recommended on Fedora)

Download the `.rpm` from the [Releases](https://github.com/kamiertop/keypop/releases) page, then run:

```bash
sudo dnf install ./keypop-0.2.2-1.*.x86_64.rpm
```

Keyboard read access is preconfigured via `setgid input` (`2755 root:input`). After installing, **log out and log back in once**, then enable **Keypop** in GNOME Extensions.

### Option 2: Prebuilt Tarball

Target environment: Fedora Workstation, GNOME Shell 45–51, Wayland. Confirm your architecture with `uname -m`.

Place the tarball, extension `.zip`, and `SHA256SUMS` in the same directory, then run:

```bash
sha256sum -c SHA256SUMS
tar -xzf keypop-0.2.0-x86_64-unknown-linux-gnu.tar.gz
cd keypop-0.2.0-x86_64-unknown-linux-gnu
./packaging/install.sh
```

Stop if checksum verification fails. The release tarball already bundles the matching GNOME extension. Run `install.sh` as a normal user (system packages required: `libxkbcommon` and `xkeyboard-config`).

### Option 3: Build from Source

Requires **Rust 1.89+** and `libxkbcommon-devel` / `xkeyboard-config` (or distro equivalents).

```bash
git clone https://github.com/kamiertop/keypop.git
cd keypop
./packaging/install.sh
```

`install.sh` builds and installs `~/.local/bin/keypop-gui`, the desktop menu entry, and the matching GNOME extension (existing extension directories are backed up; symlinks pointing to this repo are preserved).

### First Run & Permissions

1. After installing or updating the local GNOME extension, **log out and log back in**.
2. Enable **Keypop** in GNOME Extensions.
3. Reading keyboard events requires `input` group access:
   - `install.sh` can set `chgrp input` + setgid (`2750`) via `sudo` (pass `--no-auth` to skip).
   - If you authorize later from inside the app, **quit Keypop completely from the tray and reopen it** for permissions to take effect.
   - Because setgid grants `input` group access to the entire executable, only authorize trusted builds.

## How to Use

Version `0.2.0` pairs with Keypop GNOME extension **v5**.

- **Title bar**: Shows connection/capture status (`Active`, `Paused`, `Locked`, `No keyboard`, `Overlay offline`), language switcher (`Auto` / `中` / `EN`), **Hide** to tray, and window controls.
- **Capture & Hotkey**: Toggle **Show keys**, switch between `Combos` / `Shortcuts` / `All keys`, click the hotkey button to record a new pause/resume shortcut (`Esc` cancels), or click **Test popup** to preview `Ctrl + C` without writing to history.
- **Position**: Choose a monitor, click a zone on the screen mockup to snap, or click **Drag freely** to drag the overlay anywhere on screen and release to save.
- **Appearance**: Preview keycaps on a dark or light backdrop, pick **Dark** / **Light** / **Glass** presets, toggle keycaps and motion, and fine-tune font size, radius, delay, fade duration, opacity, and colors.
- **Startup, Privacy & Diagnostics**: Toggle **Start at login**, **Start hidden in tray**, and **Keep recent keys** (up to 50 in-memory items, cleared on lock). Use **Reload**, **Check**, and **Reset key** for quick troubleshooting.
- **Tray icon**: Color = active, gray = paused, yellow `!` = no readable keyboard or overlay disconnected.

> **Privacy note:** **All keys** mode displays plain text including passwords. Turning off **Show keys** pauses display and history while keeping the resume hotkey (`Ctrl + Alt + Pause` by default) active. To stop reading keyboard events completely, choose **Quit Keypop** from the tray menu.

Settings are stored at `~/.config/keypop/config.toml`.

## Troubleshooting

- **No tray icon**: Verify AppIndicator is enabled: `gnome-extensions info appindicatorsupport@rgcjonas.gmail.com`.
- **No overlay popup**: Verify the extension is enabled and matches your app version: `gnome-extensions info keypop@gmail.com`. Log out and back in after updating `extension/`.
- **No keyboard detected**: Check the permission banner at the top of Keypop or expand authorization. Quit and reopen Keypop completely after authorizing.
- **Check version**: `~/.local/bin/keypop-gui --version` (exits without starting capture).

### Uninstall

Quit Keypop from the tray, run `./packaging/uninstall.sh`, then log out and back in. Your config file and previous extension backups are preserved.

## Developer Guide

### Architecture Overview

```text
/dev/input/event* (read-only evdev)
        │
        ▼
src/capture.rs ──► src/runtime.rs (dedicated thread)
                        ├── src/engine.rs (modifier ordering, mode filter, repeat merge)
                        ├── src/xkb.rs    (xkbcommon layout translation)
                        └── src/session.rs (GNOME ScreenSaver lock monitoring)
                        │
                        ▼  JSON Lines over $XDG_RUNTIME_DIR/keypop-gui.sock (0600)
                extension/extension.js (GNOME Shell overlay, verified by Shell PID)
```

### Project Structure

| Path | Responsibility |
| --- | --- |
| `src/main.rs` | Single-page `cpui` app, custom title bar, appearance card & live preview |
| `src/settings.rs` | Capture card, monitor mockup positioning, startup, privacy & diagnostics |
| `src/capture.rs` | Read-only `evdev` reader with `inotify` hotplug monitoring |
| `src/engine.rs` | Key combo state machine, display modes, repeat merging & pause hotkey |
| `src/xkb.rs` | `xkbcommon` keycode-to-label translation |
| `src/runtime.rs` | Background input/engine thread decoupled from UI redraws |
| `src/server.rs` | Unix socket IPC server with GNOME Shell peer PID verification |
| `src/proto.rs` | Shared config model (`config.toml`) and JSON Lines protocol definitions |
| `src/tray.rs` | StatusNotifier / AppIndicator tray menu (`ksni`) |
| `src/session.rs` | D-Bus screen-lock observer (`org.gnome.ScreenSaver`) |
| `src/setup.rs` | Extension status/install, `pkexec` authorization & autostart entry |
| `src/i18n.rs` | Zero-dependency English / Simplified Chinese localization |
| `extension/` | GNOME Shell 45–51 extension (`extension.js`, `prefs.js`, `metadata.json`) |
| `packaging/` | Install, uninstall, extension zip, and release scripts |
| `tests/overlay.mjs` | Headless unit test for extension layout, keycaps, animation & lock logic |

### Local Development Workflow

```bash
# Run the app directly from source
cargo run

# Format, test, and lint (matches CI)
cargo fmt --all -- --check
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings

# Test the GNOME extension logic
node tests/overlay.mjs

# Package the extension zip for testing or EGO upload
./packaging/make-extension-zip.sh

# Build an RPM package locally (output: target/rpm/)
./packaging/make-rpm.sh
```

> **Tip for testing extension changes on Wayland:** GNOME Wayland cannot hot-reload edited ES modules inside the main session. Either log out and back in, or run a nested Wayland Shell for quick iteration:
> ```bash
> dbus-run-session gnome-shell --devkit --wayland   # newer GNOME
> dbus-run-session gnome-shell --nested --wayland   # older GNOME
> ```

More details: [fedora_gnome_rust_cpui.md](fedora_gnome_rust_cpui.md) and [CHANGELOG.md](CHANGELOG.md).

## Contributing & Issues

Issues and pull requests are welcome in **English** or **中文**. Please use the bilingual templates in `.github/ISSUE_TEMPLATE/` when reporting bugs or proposing features.

## License

Licensed under the [MIT License](LICENSE).
