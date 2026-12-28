#!/usr/bin/env bash
# Builds the web app into dist/. Pass --debug for a faster, larger build.
set -euo pipefail
cd "$(dirname "$0")/.."

profile=release
[[ "${1:-}" == --debug ]] && profile=debug
flags=()
[[ $profile == release ]] && flags=(--release)

net=crates/app/public/net
out=target/dx/tailsend/$profile/web/public
# dx keeps the files of earlier builds beside the new ones.
rm -rf "$net" "$out" dist
cargo build -p tailsend-worker --target wasm32-unknown-unknown "${flags[@]}"
wasm-bindgen --target web --no-typescript --out-dir "$net" \
  "target/wasm32-unknown-unknown/$profile/tailsend_worker.wasm"
cp crates/worker/worker.js "$net/"

(cd crates/app && dx build --platform web --features web "${flags[@]}")
cp -r "$out" dist

# Their licenses ask for this text to travel with the binary.
cat LICENSE vendor/tailcat-rs/LICENSE vendor/tailcat-rs/THIRD_PARTY_NOTICES.md > dist/licenses.txt
