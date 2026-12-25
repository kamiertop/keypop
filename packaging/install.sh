#!/usr/bin/env bash
# keypop 安装脚本（Fedora + GNOME）。
#
#   ./packaging/install.sh          构建 release、安装到 ~/.local/bin、创建应用菜单项、授权读取键盘
#   ./packaging/install.sh --no-auth  跳过授权步骤（例如你已经把自己加入了 input 组）
#
set -euo pipefail

cd "$(dirname "$0")/.."
UUID="keypop@gmail.com"
EXT_DIR="$HOME/.local/share/gnome-shell/extensions/$UUID"
case "${1:-}" in
    --no-auth) SKIP_AUTH=1 ;;
    "") SKIP_AUTH=0 ;;
    *) echo "用法：$0 [--no-auth]" >&2; exit 2 ;;
esac

say()  { printf '\n\033[1;32m==>\033[0m \033[1m%s\033[0m\n' "$*"; }
ask()  { local def="$1" a=""; shift; read -r -p "$* [y/N] " a || return 1; [[ "${a^^}" == "$def" ]]; }

if [[ -f bin/keypop-gui ]]; then
    binary=bin/keypop-gui
    "$binary" --version
else
    # ---------------------------------------------------------------- 系统依赖
    say "检查编译依赖"
    missing=()
    for p in wayland-devel fontconfig-devel libxkbcommon-devel xkeyboard-config; do
        rpm -q "$p" >/dev/null 2>&1 || missing+=("$p")
    done
    if ((${#missing[@]})); then
        echo "缺少：${missing[*]}"
        if ask Y "现在用 dnf 安装？（需要 sudo）"; then
            sudo dnf install -y "${missing[@]}"
        else
            echo "请先安装再运行本脚本。"; exit 1
        fi
    fi
    command -v cargo >/dev/null || { echo "未找到 cargo，请先安装 Rust 1.89+：https://rustup.rs"; exit 1; }
    # ---------------------------------------------------------------- 编译 + 安装
    say "编译 release 版本"
    cargo build --locked --release --target-dir target
    binary=target/release/keypop-gui
fi

say "安装 keypop-gui 到 ~/.local/bin"
install -Dm755 -t ~/.local/bin "$binary"
install -Dm644 assets/keypop.svg "$HOME/.local/share/icons/hicolor/scalable/apps/keypop.svg"

say "创建应用菜单项（之后从“活动”里搜 Keypop 打开）"
install -Dm644 /dev/stdin ~/.local/share/applications/keypop.desktop <<EOF
[Desktop Entry]
Type=Application
Name=Keypop
Comment=屏幕按键显示：录屏 / 演示时在屏幕上显示按下的快捷键
Exec="$HOME/.local/bin/keypop-gui"
Icon=keypop
Terminal=false
Categories=Utility;
StartupWMClass=keypop
EOF

# ---------------------------------------------------------------- 键盘权限
APP="$HOME/.local/bin/keypop-gui"
app_authorized() {
    [[ "$(stat -c '%U %G %a' "$APP" 2>/dev/null)" == "$USER input 2750" ]]
}

say "授权读取键盘（需要 sudo 一次）"
if ((SKIP_AUTH)); then
    echo "按 --no-auth 跳过。没有权限时 keypop-gui 里也有「授权读取键盘」按钮。"
else
    if ask Y "现在把 $APP 设为 input 组的 setgid 程序？"; then
        sudo chgrp input "$APP" && sudo chmod 2750 "$APP"
        if app_authorized; then
            echo "已生效 ✓  $(ls -l "$APP")"
        else
            echo "未生效，请检查：$(ls -l "$APP")"
        fi
    else
        echo "跳过。之后可在 keypop-gui 里点「授权读取键盘」。"
    fi
fi

# ---------------------------------------------------------------- GNOME 扩展
say "安装配套的 GNOME 按键弹窗扩展"
mkdir -p "$(dirname "$EXT_DIR")"
if [[ -L "$EXT_DIR" && "$EXT_DIR" -ef "$PWD/extension" ]]; then
    echo "已链接到当前源码。"
else
    if [[ -e "$EXT_DIR" || -L "$EXT_DIR" ]]; then
        backup=$(mktemp -d "$HOME/.local/share/keypop-backup.XXXXXXXX")
        mv "$EXT_DIR" "$backup/"
        echo "原扩展已备份到 $backup"
    fi
    install -Dm644 -t "$EXT_DIR" extension/{metadata.json,extension.js,prefs.js}
fi
if [[ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
    gnome-extensions enable "$UUID" 2>/dev/null || true
fi
echo "请注销后重新登录，在扩展管理器中启用 Keypop，并从活动菜单打开应用。"
echo "启用 AppIndicator 后关闭窗口可收起到顶栏，选择「退出 Keypop」结束程序。"
