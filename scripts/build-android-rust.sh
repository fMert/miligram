#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build crates/miligram-core for Android arm64-v8a and generate UniFFI Kotlin bindings.

set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
JNILIBS_DIR="$ROOT_DIR/apps/android/app/src/main/jniLibs"
KOTLIN_OUT_DIR="$ROOT_DIR/apps/android/app/src/main/java"
LIB_PATH="$JNILIBS_DIR/arm64-v8a/libmiligram_core.so"

CARGO_FLAGS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --release)
      CARGO_FLAGS+=(--release)
      shift
      ;;
    *)
      echo "usage: $0 [--release]" >&2
      exit 2
      ;;
  esac
done

command -v cargo >/dev/null 2>&1 || {
  echo "error: missing required tool 'cargo'" >&2
  exit 1
}
cargo ndk --version >/dev/null 2>&1 || {
  echo "error: cargo-ndk is required (install pinned: cargo install cargo-ndk --version 4.1.2 --locked)" >&2
  exit 1
}

cd "$ROOT_DIR"

cargo ndk -t arm64-v8a -P 26 -o "$JNILIBS_DIR" build -p miligram-core "${CARGO_FLAGS[@]}"
test -s "$LIB_PATH"

cargo run -p miligram-core --features bindgen-cli --bin uniffi-bindgen -- \
  generate --library "$LIB_PATH" --config "$ROOT_DIR/apps/android/uniffi.toml" \
  --language kotlin --out-dir "$KOTLIN_OUT_DIR"

test -f "$KOTLIN_OUT_DIR/uniffi/miligram_core/miligram_core.kt"
echo "Built $LIB_PATH and generated Kotlin bindings in $KOTLIN_OUT_DIR"
