# Miligram

> **Telegram API ToS Disclosure:** Miligram is an **unofficial** messaging client built on the [Telegram API](https://core.telegram.org/api) via [TDLib](https://github.com/tdlib/td). Miligram is **not affiliated with, endorsed by, or sponsored by Telegram FZ-LLC**, and does not use Telegram branding, trademarks, or logos.

Lightweight, FOSS cross-platform client (`org.miligram.app`) written in Rust and Kotlin.

## License & F-Droid Compliance

- **License:** GNU General Public License v3.0 or later ([`GPL-3.0-or-later`](LICENSE)).
- **Zero proprietary dependencies:** No Google Play Services, no Firebase Cloud Messaging (FCM), no proprietary analytics or crash SDKs.
- **100% build-from-source:** Zero prebuilt `.so` binaries are committed to git (`apps/android/app/src/main/jniLibs/` and `third_party/` are gitignored). TDLib, OpenSSL, and Rust native libraries are compiled from pinned upstream sources.
- **Pinned toolchain & upstream versions:**
  - Rust toolchain: `1.99.0` ([`rust-toolchain.toml`](rust-toolchain.toml))
  - `cargo-ndk`: `4.1.2`
  - Android NDK: `27.1.12297006` (minSdk 26 / `arm64-v8a`)
  - TDLib (`https://github.com/tdlib/td.git`): `e7ac61dd69409c31b3c8c7367b33b07eecce701f`
  - OpenSSL (Android cross-compile): `3.5.9` (SHA-256 verified)
  - GPUI (`https://github.com/zed-industries/zed.git`): `f00a94318c059f03892e04f82343e899fbfaa844`
  - Mozilla UniFFI: `0.33.0`
  - UnifiedPush Android Connector: `3.3.6`

## Architecture

- **`crates/miligram-core`** — Shared headless Rust core:
  - Hand-written dynamic FFI (`libloading`) against TDLib's modern C JSON API (`td_create_client_id`, `td_send`, `td_receive`, `td_execute`).
  - Dedicated blocking OS thread for `td_receive`, bridged to `tokio` and exported to Kotlin via UniFFI `0.33.0`.
  - Auth state machine, optimistic messaging, Forkgram-inspired preferences, and graceful shutdown.
- **`apps/desktop`** — Linux desktop client built with GPUI.
- **`apps/android`** — Native Android client (`org.miligram.app`, programmatic Kotlin Views + AMOLED `#000000` theme):
  - **Push delivery:** Registers a [UnifiedPush](https://unifiedpush.org/) WebPush endpoint (`org.unifiedpush.android:connector:3.3.6`) with TDLib when a distributor is installed, and falls back to an Android `dataSync` Foreground Service to keep TDLib connected when no UnifiedPush distributor is available.
- **`scripts/`** — Reproducible source build scripts for TDLib (Linux and Android) and the Android Rust core + UniFFI bindings.

## Credentials Setup

Obtain an `api_id` and `api_hash` from [my.telegram.org](https://my.telegram.org). Never commit credentials to git.

1. **Local development (`.env`):** Copy [`.env.example`](.env.example) to `.env` and fill in `MILIGRAM_API_ID` and `MILIGRAM_API_HASH`.
2. **Runtime entry in app:** If no build-time or `.env` credentials are present, the app prompts for `api_id` and `api_hash` at runtime.
3. **F-Droid / reproducible Android builds:** `apps/android/app/build.gradle.kts` defaults `BuildConfig.MILIGRAM_API_ID` to `0` and `BuildConfig.MILIGRAM_API_HASH` to `""` when unset so F-Droid builds succeed without secrets (you may optionally pass `-PMILIGRAM_API_ID=... -PMILIGRAM_API_HASH=...` or set env vars for private builds).
4. **Test DC default:** `use_test_dc` defaults to `true` in debug builds (`BuildConfig.USE_TEST_DC` / `cfg!(debug_assertions)`) and `false` in release builds. Override locally with `MILIGRAM_USE_TEST_DC=false` in `.env` when testing against production DCs.

## Build & Run

### Linux Desktop

Prerequisites: Rust `1.99.0` (via `rustup`), `git`, `cmake`, `gperf`, `g++` or `clang++`, `make` (or `ninja`), and OpenSSL dev headers (`libssl-dev` / `openssl-devel`).

```bash
# 1. Build TDLib from pinned source into third_party/tdlib/install/linux/lib/libtdjson.so
./scripts/build-tdlib-linux.sh

# 2. Configure local dev credentials (or enter them in-app at runtime)
cp .env.example .env

# 3. Run the desktop client
cargo run -p miligram-desktop
```

### Android (`arm64-v8a` APK)

Prerequisites: Rust `1.99.0` with `aarch64-linux-android` target, `cargo-ndk` `4.1.2` (`cargo install cargo-ndk --version 4.1.2 --locked`), Android SDK (API 35) + NDK `27.1.12297006`, JDK 17, `git`, `cmake`, `gperf`, `curl`, `tar`, `perl`, `make`, and a host C++ compiler.

```bash
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.1.12297006"

# 1. Cross-compile OpenSSL 3.5.9 + TDLib for arm64-v8a (API 26+)
./scripts/build-tdlib-android.sh

# 2. Build miligram-core for arm64-v8a and generate UniFFI Kotlin bindings
./scripts/build-android-rust.sh          # or pass --release

# 3. Assemble the Android APK and install over ADB
cd apps/android
./gradlew assembleDebug                  # or assembleRelease
adb install -r app/build/outputs/apk/debug/app-debug.apk
```
