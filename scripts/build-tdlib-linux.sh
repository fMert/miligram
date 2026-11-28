#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build TDLib (libtdjson.so) from source for Linux from the pinned commit.

set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
TDLIB_REPO="https://github.com/tdlib/td.git"
TDLIB_COMMIT="e7ac61dd69409c31b3c8c7367b33b07eecce701f"

SRC_DIR="$ROOT_DIR/third_party/tdlib/src"
BUILD_DIR="$ROOT_DIR/third_party/tdlib/build/linux"
INSTALL_DIR="$ROOT_DIR/third_party/tdlib/install/linux"
JOBS="${JOBS:-$(nproc)}"

for tool in git cmake gperf openssl; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "error: missing required tool '$tool'" >&2
    exit 1
  }
done
command -v g++ >/dev/null 2>&1 || command -v clang++ >/dev/null 2>&1 || {
  echo "error: missing required C++ compiler (g++ or clang++)" >&2
  exit 1
}
command -v make >/dev/null 2>&1 || command -v ninja >/dev/null 2>&1 || {
  echo "error: missing required build tool (make or ninja)" >&2
  exit 1
}

if [[ ! -d "$SRC_DIR/.git" ]]; then
  mkdir -p "$SRC_DIR"
  git -C "$SRC_DIR" init
  git -C "$SRC_DIR" remote add origin "$TDLIB_REPO"
fi

if ! git -C "$SRC_DIR" cat-file -e "${TDLIB_COMMIT}^{commit}" 2>/dev/null; then
  git -C "$SRC_DIR" fetch --depth 1 origin "$TDLIB_COMMIT" || git -C "$SRC_DIR" fetch origin
fi
git -C "$SRC_DIR" checkout --detach "$TDLIB_COMMIT"
[[ "$(git -C "$SRC_DIR" rev-parse HEAD)" == "$TDLIB_COMMIT" ]]

cmake -S "$SRC_DIR" -B "$BUILD_DIR" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX="$INSTALL_DIR" \
  -DTD_ENABLE_LTO=OFF

cmake --build "$BUILD_DIR" --target tdjson -j "$JOBS"

# Copy only tdjson outputs so we don't have to build tdstatic/tdclient for cmake --install.
mkdir -p "$INSTALL_DIR/lib"
cp -a "$BUILD_DIR"/libtdjson.so* "$INSTALL_DIR/lib/"

test -f "$INSTALL_DIR/lib/libtdjson.so"
echo "Installed $INSTALL_DIR/lib/libtdjson.so"
