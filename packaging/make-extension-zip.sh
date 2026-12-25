#!/usr/bin/env bash
# 打包 GNOME 扩展 zip，用于上传到 https://extensions.gnome.org/upload/
# （发布后用户就能在 keypop-gui 里一键从 EGO 安装，无需注销。）
set -euo pipefail
cd "$(dirname "$0")/.."
UUID="keypop@gmail.com"
OUT="target/$UUID.shell-extension.zip"
mkdir -p target
python3 - "$OUT" <<'EOF'
import sys, zipfile, pathlib
out = sys.argv[1]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    for name in ("metadata.json", "extension.js", "prefs.js"):
        z.write(pathlib.Path("extension") / name, name)
print("wrote", out)
EOF
unzip -l "$OUT"
