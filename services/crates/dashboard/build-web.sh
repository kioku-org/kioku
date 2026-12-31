#!/usr/bin/env bash
# Build from anywhere. Only publish the resulting directory, never the workspace.
set -euo pipefail
cd "$(dirname "$0")/../.."
target="${CARGO_TARGET_DIR:-target}"
out="${1:-$target/dashboard-site}"
cargo build --locked --profile web --target wasm32-unknown-unknown -p kioku-dashboard --lib
wasm="$target/wasm32-unknown-unknown/web/kioku_dashboard.wasm"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
wasm-bindgen --target web --out-dir "$tmp" --out-name dashboard "$wasm"
version=$(cd "$tmp" && sha256sum dashboard.js dashboard_bg.wasm | sha256sum | cut -c1-16)
mkdir -p "$out/$version"
for file in dashboard.js dashboard_bg.wasm; do
    cp "$tmp/$file" "$out/$version/$file"
    gzip -9nc "$tmp/$file" > "$out/$version/$file.gz"
done
sed "s/BUILD_ID/$version/g" crates/dashboard/web/index.html > "$out/index.html"
du -h "$out/$version/"*
