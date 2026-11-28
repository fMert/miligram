// SPDX-License-Identifier: GPL-3.0-or-later

use serde::{Deserialize, Serialize};

use crate::error::MiligramError;
use crate::models::ChatSortMode;

/// Configuration required to initialize TDLib.
///
/// Credentials are validated strictly before TDLib initialization so placeholder
/// or missing values are never passed to TDLib.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ClientConfig {
    pub api_id: i32,
    pub api_hash: String,
    pub database_directory: String,
    pub files_directory: String,
    /// Optional passphrase/key passed as base64 bytes to TDLib's encrypted SQLite DB.
    pub database_encryption_key: String,
    /// Defaults to `true` in debug builds and `false` in release builds.
    pub use_test_dc: bool,
    pub system_language_code: String,
    pub device_model: String,
    pub system_version: String,
    pub application_version: String,
    /// Optional explicit path to `libtdjson.so`.
    pub tdjson_library_path: Option<String>,
}

impl ClientConfig {
    /// Validate credentials and required paths before touching TDLib.
    pub fn validate(&self) -> Result<(), MiligramError> {
        if self.api_id <= 0 {
            return Err(MiligramError::MissingCredentials {
                reason: "api_id must be a positive integer obtained from https://my.telegram.org"
                    .to_string(),
            });
        }

        let trimmed_hash = self.api_hash.trim();
        if trimmed_hash.is_empty()
            || trimmed_hash.eq_ignore_ascii_case("placeholder")
            || trimmed_hash.eq_ignore_ascii_case("your_api_hash")
            || trimmed_hash.eq_ignore_ascii_case("changeme")
            || trimmed_hash.len() < 16
        {
            return Err(MiligramError::MissingCredentials {
                reason: "api_hash must be a valid non-placeholder string obtained from https://my.telegram.org"
                    .to_string(),
            });
        }

        if self.database_directory.trim().is_empty() {
            return Err(MiligramError::Io {
                detail: "database_directory must not be empty".to_string(),
            });
        }

        if self.files_directory.trim().is_empty() {
            return Err(MiligramError::Io {
                detail: "files_directory must not be empty".to_string(),
            });
        }

        Ok(())
    }
}

/// Forkgram-inspired user preferences managed in `miligram-core`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct UserPreferences {
    /// Default to deleting messages for everyone (`revoke = true`).
    pub default_delete_for_everyone: bool,
    /// Default to forwarding messages as copies without original sender attribution (`send_copy = true`).
    pub forward_without_sender: bool,
    /// Render exact timestamps (`HH:MM:SS`) instead of coarse relative times.
    pub show_exact_timestamps: bool,
    /// Custom chat list sorting mode.
    pub chat_sort_mode: ChatSortMode,
    /// True `#000000` AMOLED black theme preference (Android / Desktop).
    pub amoled_black_theme: bool,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            default_delete_for_everyone: true,
            forward_without_sender: true,
            show_exact_timestamps: true,
            chat_sort_mode: ChatSortMode::Default,
            amoled_black_theme: false,
        }
    }
}

/// Optional credentials loaded from `.env` or environment variables during development.
/// Never panics if unset; callers may supply credentials interactively at runtime.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EnvCredentials {
    pub api_id: Option<i32>,
    pub api_hash: Option<String>,
    pub use_test_dc: bool,
    pub tdjson_library_path: Option<String>,
}

/// Returns `true` in debug builds and `false` in release builds.
#[uniffi::export]
pub fn default_use_test_dc() -> bool {
    cfg!(debug_assertions)
}

/// Returns the default Forkgram-inspired user preferences.
#[uniffi::export]
pub fn default_preferences() -> UserPreferences {
    UserPreferences::default()
}

/// Load development credentials from `.env` (if present) and environment variables.
/// Never panics when variables are absent or malformed.
#[uniffi::export]
pub fn load_env_credentials() -> EnvCredentials {
    // CWD (and parents) first, then the repo-root `.env` this crate was built from, so the
    // desktop app finds credentials no matter where it is launched from.
    if dotenvy::dotenv().is_err() {
        let _ = dotenvy::from_path(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.env"));
    }

    let api_id = std::env::var("MILIGRAM_API_ID")
        .or_else(|_| std::env::var("API_ID"))
        .ok()
        .and_then(|v| v.trim().parse::<i32>().ok())
        .filter(|&id| id > 0);

    let api_hash = std::env::var("MILIGRAM_API_HASH")
        .or_else(|_| std::env::var("API_HASH"))
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());

    let use_test_dc = std::env::var("MILIGRAM_USE_TEST_DC")
        .ok()
        .and_then(|v| match v.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => Some(true),
            "0" | "false" | "no" => Some(false),
            _ => None,
        })
        .unwrap_or_else(default_use_test_dc);

    let tdjson_library_path = std::env::var("MILIGRAM_TDJSON_PATH")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());

    EnvCredentials {
        api_id,
        api_hash,
        use_test_dc,
        tdjson_library_path,
    }
}
