// SPDX-License-Identifier: GPL-3.0-or-later

//! Minimal hand-written FFI against TDLib's modern C JSON interface:
//! `td_create_client_id`, `td_send`, `td_receive`, and `td_execute`.
//!
//! Deliberately avoids the deprecated `td_json_client_*` functions and loads
//! `libtdjson.so` dynamically at runtime so source builds work cleanly on Linux
//! and Android (F-Droid build-from-source compliant, zero prebuilt `.so` binaries).

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int};
use std::path::PathBuf;
use std::sync::Arc;

use libloading::Library;

use crate::error::MiligramError;

type TdCreateClientIdFn = unsafe extern "C" fn() -> c_int;
type TdSendFn = unsafe extern "C" fn(c_int, *const c_char);
type TdReceiveFn = unsafe extern "C" fn(c_double) -> *const c_char;
type TdExecuteFn = unsafe extern "C" fn(*const c_char) -> *const c_char;

/// Abstraction over TDLib's modern C JSON interface, allowing clean dependency
/// injection for deterministic smoke tests alongside the real `DynamicTdlib`.
pub trait TdTransport: Send + Sync {
    fn create_client_id(&self) -> i32;
    fn send(&self, client_id: i32, request_json: &str);
    /// Blocking receive up to `timeout_secs`. Must ONLY be called from a dedicated OS thread.
    fn receive(&self, timeout_secs: f64) -> Option<String>;
    fn execute(&self, request_json: &str) -> Option<String>;
}

/// Dynamically loaded handle to `libtdjson.so` exposing TDLib's modern C JSON symbols.
pub struct DynamicTdlib {
    // Kept alive for the full lifetime of resolved function pointers.
    _lib: Library,
    create_client_id_fn: TdCreateClientIdFn,
    send_fn: TdSendFn,
    receive_fn: TdReceiveFn,
    execute_fn: TdExecuteFn,
}

// SAFETY: Per TDLib's `td_json_client.h`:
// - `td_create_client_id`, `td_send`, and `td_execute` may be called from any thread.
// - `td_receive` must not be called simultaneously from two threads (enforced by our single
//   dedicated OS receive thread in `client.rs`).
unsafe impl Send for DynamicTdlib {}
unsafe impl Sync for DynamicTdlib {}

impl DynamicTdlib {
    /// Dynamically load `libtdjson.so` from an explicit path, environment variable,
    /// or standard platform search locations.
    pub fn load(explicit_path: Option<&str>) -> Result<Arc<Self>, MiligramError> {
        let mut candidates: Vec<PathBuf> = Vec::new();

        if let Some(path) = explicit_path.map(str::trim).filter(|s| !s.is_empty()) {
            candidates.push(PathBuf::from(path));
        }
        if let Ok(env_path) = std::env::var("MILIGRAM_TDJSON_PATH") {
            let trimmed = env_path.trim();
            if !trimmed.is_empty() {
                candidates.push(PathBuf::from(trimmed));
            }
        }

        // Standard dynamic loader names (works on Android jniLibs and Linux LD_LIBRARY_PATH)
        candidates.push(PathBuf::from("libtdjson.so"));
        candidates.push(PathBuf::from("libtdjson.so.1.8"));

        // Common local build-from-source and system installation paths on Linux
        candidates.push(PathBuf::from("third_party/tdlib/install/linux/lib/libtdjson.so"));
        candidates.push(PathBuf::from("/usr/local/lib/libtdjson.so"));
        candidates.push(PathBuf::from("/usr/lib/libtdjson.so"));
        candidates.push(PathBuf::from("/usr/lib/x86_64-linux-gnu/libtdjson.so"));

        let mut errors = Vec::new();
        for candidate in &candidates {
            // SAFETY: Loading a C shared library expected to export TDLib's C JSON ABI.
            match unsafe { Library::new(candidate) } {
                Ok(lib) => {
                    return Self::from_library(lib).map(Arc::new);
                }
                Err(err) => {
                    errors.push(format!("{}: {}", candidate.display(), err));
                }
            }
        }

        Err(MiligramError::TdlibUnavailable {
            detail: format!(
                "Could not load libtdjson.so. Build TDLib from source using scripts/build-tdlib-linux.sh \
                 or scripts/build-tdlib-android.sh, or set MILIGRAM_TDJSON_PATH. Attempted: {}",
                errors.join("; ")
            ),
        })
    }

    fn from_library(lib: Library) -> Result<Self, MiligramError> {
        // SAFETY: Resolving exact C function signatures verified against `tdlib/td` `td_json_client.h`.
        let create_client_id_fn = unsafe {
            *lib.get::<TdCreateClientIdFn>(b"td_create_client_id\0")
                .map_err(|e| MiligramError::TdlibUnavailable {
                    detail: format!("Missing symbol td_create_client_id: {e}"),
                })?
        };
        let send_fn = unsafe {
            *lib.get::<TdSendFn>(b"td_send\0")
                .map_err(|e| MiligramError::TdlibUnavailable {
                    detail: format!("Missing symbol td_send: {e}"),
                })?
        };
        let receive_fn = unsafe {
            *lib.get::<TdReceiveFn>(b"td_receive\0")
                .map_err(|e| MiligramError::TdlibUnavailable {
                    detail: format!("Missing symbol td_receive: {e}"),
                })?
        };
        let execute_fn = unsafe {
            *lib.get::<TdExecuteFn>(b"td_execute\0")
                .map_err(|e| MiligramError::TdlibUnavailable {
                    detail: format!("Missing symbol td_execute: {e}"),
                })?
        };

        Ok(Self {
            _lib: lib,
            create_client_id_fn,
            send_fn,
            receive_fn,
            execute_fn,
        })
    }
}

impl TdTransport for DynamicTdlib {
    fn create_client_id(&self) -> i32 {
        // SAFETY: `td_create_client_id` takes no arguments and returns an opaque int client ID.
        unsafe { (self.create_client_id_fn)() }
    }

    fn send(&self, client_id: i32, request_json: &str) {
        if let Ok(c_req) = CString::new(request_json) {
            // SAFETY: `c_req` is a valid null-terminated UTF-8 C string for the duration of the call.
            unsafe { (self.send_fn)(client_id, c_req.as_ptr()) };
        }
    }

    fn receive(&self, timeout_secs: f64) -> Option<String> {
        // SAFETY: Returned pointer is valid until the next `td_receive`/`td_execute` call on
        // this thread; we immediately copy it into an owned Rust `String`.
        let ptr = unsafe { (self.receive_fn)(timeout_secs) };
        if ptr.is_null() {
            return None;
        }
        let c_str = unsafe { CStr::from_ptr(ptr) };
        Some(c_str.to_string_lossy().into_owned())
    }

    fn execute(&self, request_json: &str) -> Option<String> {
        let c_req = CString::new(request_json).ok()?;
        // SAFETY: `c_req` is null-terminated; result pointer is copied immediately into an owned String.
        let ptr = unsafe { (self.execute_fn)(c_req.as_ptr()) };
        if ptr.is_null() {
            return None;
        }
        let c_str = unsafe { CStr::from_ptr(ptr) };
        Some(c_str.to_string_lossy().into_owned())
    }
}
