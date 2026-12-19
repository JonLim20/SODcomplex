#!/usr/bin/env bash
# Builds the browser version into dist/: the threaded build at the top, the single-threaded
# fallback in dist/st/. Needs trunk, a nightly toolchain with rust-src and the
# wasm32-unknown-unknown target on both stable and nightly (see docs/BUILDING.md).
#   web/build.sh                 # site served from /
#   web/build.sh /SODcomplex/    # site served from /SODcomplex/ (GitHub Pages)
set -euo pipefail
cd "$(dirname "$0")/.."
BASE="${1:-/}"
rm -rf dist

# threaded: shared memory between Web Workers (nightly: std rebuilt with atomics)
RUSTUP_TOOLCHAIN=nightly \
RUSTFLAGS="-C target-feature=+atomics,+bulk-memory -C link-arg=--shared-memory -C link-arg=--import-memory -C link-arg=--max-memory=4294967296 -C link-arg=--export=__wasm_init_tls -C link-arg=--export=__tls_size -C link-arg=--export=__tls_align -C link-arg=--export=__tls_base" \
CARGO_UNSTABLE_BUILD_STD="panic_abort,std" \
CARGO_TARGET_DIR=target/mt \
  trunk build --release --public-url "$BASE" --dist dist index.html

# single-threaded fallback (stable), without the isolation loader
sed '/<!--threaded-->/,/<!--\/threaded-->/d' index.html > index-st.html
trap 'rm -f index-st.html' EXIT
CARGO_TARGET_DIR=target/web-single \
  trunk build --release --public-url "${BASE}st/" --dist dist/st index-st.html
