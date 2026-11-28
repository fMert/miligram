#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Cross-compile OpenSSL and TDLib (libtdjson.so) from source for Android arm64-v8a (API 26+).

set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
TDLIB_REPO="https://github.com/tdlib/td.git"
TDLIB_COMMIT="e7ac61dd69409c31b3c8c7367b33b07eecce701f"

NDK_VERSION="27.1.12297006"
ANDROID_ABI="arm64-v8a"
ANDROID_API="26"

OPENSSL_VERSION="3.5.9"
OPENSSL_URL="https://github.com/openssl/openssl/releases/download/openssl-${OPENSSL_VERSION}/openssl-${OPENSSL_VERSION}.tar.gz"
OPENSSL_SHA256="603f5602e2eef00d77fbd429d34dcd5822bb301757a1bc9cdb24c670f1eb859a"

TDLIB_SRC_DIR="$ROOT_DIR/third_party/tdlib/src"
TDLIB_NATIVE_BUILD_DIR="$ROOT_DIR/third_party/tdlib/build/native"
TDLIB_ANDROID_BUILD_DIR="$ROOT_DIR/third_party/tdlib/build/android-${ANDROID_ABI}"
OPENSSL_BASE_DIR="$ROOT_DIR/third_party/openssl"
OPENSSL_TARBALL="$OPENSSL_BASE_DIR/openssl-${OPENSSL_VERSION}.tar.gz"
OPENSSL_SRC_DIR="$OPENSSL_BASE_DIR/src-${OPENSSL_VERSION}"
OPENSSL_INSTALL_DIR="$OPENSSL_BASE_DIR/install/android-arm64"
OUT_LIB="$ROOT_DIR/apps/android/app/src/main/jniLibs/${ANDROID_ABI}/libtdjson.so"
JOBS="${JOBS:-$(nproc)}"

for tool in git cmake gperf curl tar sha256sum perl make; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "error: missing required tool '$tool'" >&2
    exit 1
  }
done
command -v g++ >/dev/null 2>&1 || command -v clang++ >/dev/null 2>&1 || {
  echo "error: missing required host C++ compiler (g++ or clang++)" >&2
  exit 1
}

if [[ -z "${ANDROID_NDK_HOME:-}" ]]; then
  for sdk_root in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}"; do
    if [[ -n "$sdk_root" && -d "$sdk_root/ndk/$NDK_VERSION" ]]; then
      ANDROID_NDK_HOME="$sdk_root/ndk/$NDK_VERSION"
      break
    fi
  done
fi

TOOLCHAIN_FILE="${ANDROID_NDK_HOME:-}/build/cmake/android.toolchain.cmake"
if [[ ! -f "$TOOLCHAIN_FILE" ]]; then
  echo "error: set ANDROID_NDK_HOME to Android NDK $NDK_VERSION ($TOOLCHAIN_FILE not found)" >&2
  exit 1
fi
if ! grep -q "Pkg.Revision = ${NDK_VERSION}" "$ANDROID_NDK_HOME/source.properties" 2>/dev/null; then
  echo "error: ANDROID_NDK_HOME must be pinned NDK ${NDK_VERSION} (check $ANDROID_NDK_HOME/source.properties)" >&2
  exit 1
fi

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) HOST_TAG="linux-x86_64" ;;
  Darwin-arm64) HOST_TAG="darwin-arm64" ;;
  Darwin-x86_64) HOST_TAG="darwin-x86_64" ;;
  *)
    echo "error: unsupported host $(uname -s)-$(uname -m) for Android NDK prebuilt toolchain" >&2
    exit 1
    ;;
esac

# 1. Build static OpenSSL for android-arm64 so libtdjson.so needs no runtime libssl/libcrypto .so.
if [[ ! -f "$OPENSSL_INSTALL_DIR/lib/libssl.a" || ! -f "$OPENSSL_INSTALL_DIR/lib/libcrypto.a" ]]; then
  mkdir -p "$OPENSSL_BASE_DIR"
  if [[ ! -f "$OPENSSL_TARBALL" ]]; then
    curl -fsSL "$OPENSSL_URL" -o "$OPENSSL_TARBALL"
  fi
  echo "${OPENSSL_SHA256}  ${OPENSSL_TARBALL}" | sha256sum -c -

  rm -rf "$OPENSSL_SRC_DIR"
  mkdir -p "$OPENSSL_SRC_DIR"
  tar -xzf "$OPENSSL_TARBALL" --strip-components=1 -C "$OPENSSL_SRC_DIR"

  (
    cd "$OPENSSL_SRC_DIR"
    export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
    export PATH="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/${HOST_TAG}/bin:$PATH"
    ./Configure android-arm64 "-D__ANDROID_API__=${ANDROID_API}" \
      no-shared no-tests no-ui-console \
      --prefix="$OPENSSL_INSTALL_DIR" \
      --openssldir="$OPENSSL_INSTALL_DIR/ssl" \
      --libdir=lib
    make -j"$JOBS" build_libs
    make install_dev
  )
fi

# 2. Clone / checkout pinned TDLib commit.
if [[ ! -d "$TDLIB_SRC_DIR/.git" ]]; then
  mkdir -p "$TDLIB_SRC_DIR"
  git -C "$TDLIB_SRC_DIR" init
  git -C "$TDLIB_SRC_DIR" remote add origin "$TDLIB_REPO"
fi
if ! git -C "$TDLIB_SRC_DIR" cat-file -e "${TDLIB_COMMIT}^{commit}" 2>/dev/null; then
  git -C "$TDLIB_SRC_DIR" fetch --depth 1 origin "$TDLIB_COMMIT" || git -C "$TDLIB_SRC_DIR" fetch origin
fi
git -C "$TDLIB_SRC_DIR" checkout --detach "$TDLIB_COMMIT"
[[ "$(git -C "$TDLIB_SRC_DIR" rev-parse HEAD)" == "$TDLIB_COMMIT" ]]

# 3. Stage 1: native host codegen required before cross-compiling TDLib.
cmake -S "$TDLIB_SRC_DIR" -B "$TDLIB_NATIVE_BUILD_DIR" -DCMAKE_BUILD_TYPE=Release
cmake --build "$TDLIB_NATIVE_BUILD_DIR" --target prepare_cross_compiling -j "$JOBS"

# 4. Stage 2: Android arm64-v8a build. c++_static keeps libtdjson.so self-contained for dlopen.
cmake -S "$TDLIB_SRC_DIR" -B "$TDLIB_ANDROID_BUILD_DIR" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_TOOLCHAIN_FILE="$TOOLCHAIN_FILE" \
  -DANDROID_ABI="$ANDROID_ABI" \
  -DANDROID_PLATFORM="android-${ANDROID_API}" \
  -DANDROID_STL=c++_static \
  -DCMAKE_SHARED_LINKER_FLAGS="-Wl,-z,max-page-size=16384" \
  -DOPENSSL_ROOT_DIR="$OPENSSL_INSTALL_DIR" \
  -DOPENSSL_INCLUDE_DIR="$OPENSSL_INSTALL_DIR/include" \
  -DOPENSSL_CRYPTO_LIBRARY="$OPENSSL_INSTALL_DIR/lib/libcrypto.a" \
  -DOPENSSL_SSL_LIBRARY="$OPENSSL_INSTALL_DIR/lib/libssl.a" \
  -DTD_ENABLE_LTO=OFF

cmake --build "$TDLIB_ANDROID_BUILD_DIR" --target tdjson -j "$JOBS"

# Dereference any SONAME symlink so Android packages a real ELF file at libtdjson.so.
install -Dm755 "$(readlink -f "$TDLIB_ANDROID_BUILD_DIR/libtdjson.so")" "$OUT_LIB"
test -s "$OUT_LIB"
echo "Installed $OUT_LIB"
