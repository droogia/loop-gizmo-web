#!/usr/bin/env bash
# Builds the web page into site/: the engine (engine.wasm, for the
# AudioWorklet), the panel (pkg/, via wasm-bindgen) and the files in web/.
#
# Needs: rustup target add wasm32-unknown-unknown, and wasm-bindgen-cli at the
# same version as the wasm-bindgen crate in Cargo.lock.
# Extra cargo flags can be passed in CARGO_FLAGS.
set -euo pipefail
cd "$(dirname "$0")/.."
T=wasm32-unknown-unknown
cargo build --release --target $T ${CARGO_FLAGS:-} -p loop-gizmo-engine -p loop-gizmo-gui
rm -rf site
mkdir -p site
cp -r web/. site/
cp target/$T/release/loop_gizmo_engine.wasm site/engine.wasm
# the service worker's cache is named after the page's VERSION (main.js)
VERSION=$(sed -n "s/^const VERSION = '\(.*\)';/\1/p" web/main.js)
test -n "$VERSION"
sed -i "s/__VERSION__/$VERSION/" site/sw.js
wasm-bindgen --target web --no-typescript --out-dir site/pkg target/$T/release/loop_gizmo_gui.wasm
ls -l site site/pkg
