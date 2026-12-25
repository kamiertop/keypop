#!/usr/bin/env bash
# 仅移除 Keypop 的用户级安装，保留配置和扩展备份。
set -euo pipefail
: "${HOME:?}"
uuid=keypop@gmail.com
share="$HOME/.local/share"
ext="$share/gnome-shell/extensions/$uuid"
if [[ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
    gnome-extensions disable "$uuid" 2>/dev/null || true
fi
if [[ -L "$ext" ]]; then
    unlink "$ext"
elif [[ -d "$ext" ]]; then
    for file in metadata.json extension.js prefs.js; do
        rm -f -- "$ext/$file"
    done
    rmdir "$ext" 2>/dev/null || echo "扩展目录含其他文件，已保留。"
fi
rm -f -- "$HOME/.local/bin/keypop-gui" "$share/applications/keypop.desktop" \
    "$share/icons/hicolor/scalable/apps/keypop.svg"
rm -f -- "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/keypop.desktop"
echo "已卸载 Keypop。用户配置和旧扩展备份已保留。"
