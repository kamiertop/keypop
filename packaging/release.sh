#!/usr/bin/env bash
# 按当前 Fedora 主机平台构建，在临时 HOME 内验收，成功后才输出到 dist。
set -euo pipefail
cd "$(dirname "$0")/.."
for script in packaging/*.sh; do bash -n "$script"; done
for module in extension/*.js; do node --input-type=module --check < "$module"; done
node tests/overlay.mjs
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
host=$(rustc -vV | awk '/^host:/ {print $2}')
cargo build --locked --release --target-dir target --target "$host"
./packaging/make-extension-zip.sh
python3 packaging/release.py "$host"
