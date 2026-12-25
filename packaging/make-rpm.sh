#!/usr/bin/env bash
# 构建 Keypop RPM 安装包（Fedora / RHEL 系）。
#
#   ./packaging/make-rpm.sh           构建 release 并打包 RPM 到 target/rpm/
#   ./packaging/make-rpm.sh --no-build 复用已有 target/release/keypop-gui 直接打包
#
set -euo pipefail

cd "$(dirname "$0")/.."
command -v rpmbuild >/dev/null || { echo "未找到 rpmbuild，请先安装：sudo dnf install rpm-build" >&2; exit 1; }

NO_BUILD=0
case "${1:-}" in
    --no-build) NO_BUILD=1 ;;
    "") ;;
    *) echo "用法：$0 [--no-build]" >&2; exit 2 ;;
esac

if ((NO_BUILD == 0)); then
    cargo build --locked --release
fi

BIN="target/release/keypop-gui"
[[ -x "$BIN" ]] || { echo "未找到 $BIN，请先编译 release 版本。" >&2; exit 1; }

VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n1)"
ARCH="$(uname -m)"
mkdir -p target/rpm
WORK="$(mktemp -d target/rpm/.work.XXXXXXXX)"
WORK="$(cd "$WORK" && pwd)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$WORK"/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS,tmp}

cp "$BIN" "$WORK/SOURCES/keypop-gui"
cp -r assets extension LICENSE README.md README.zh-CN.md CHANGELOG.md "$WORK/SOURCES/"
cat >"$WORK/SOURCES/keypop.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Keypop
Comment=On-screen keystroke display for GNOME Wayland
Comment[zh_CN]=适用于 GNOME Wayland 的屏幕按键显示工具
Exec=/usr/bin/keypop-gui
Icon=keypop
Terminal=false
Categories=Utility;
StartupWMClass=keypop
EOF

# Keep spec version aligned with Cargo.toml
sed "s/^Version:.*/Version:        $VERSION/" packaging/keypop.spec >"$WORK/SPECS/keypop.spec"

rpmbuild -bb \
    --define "_topdir $WORK" \
    --define "_tmppath $WORK/tmp" \
    --define "sourcedir $WORK/SOURCES" \
    --define "_build_id_links none" \
    --target "$ARCH" \
    "$WORK/SPECS/keypop.spec"

cp "$WORK/RPMS/$ARCH"/keypop-*.rpm target/rpm/
echo "==> RPM 已生成："
ls -lh target/rpm/keypop-*.rpm
