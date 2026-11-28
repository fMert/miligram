// SPDX-License-Identifier: GPL-3.0-or-later

use thiserror::Error;

/// Structured error type shared across Rust frontends and UniFFI Kotlin bindings.
#[derive(Debug, Clone, Error, PartialEq, Eq, uniffi::Error)]
pub enum MiligramError {
    #[error("Missing Telegram API credentials: {reason}")]
    MissingCredentials { reason: String },

    #[error("TDLib shared library unavailable: {detail}")]
    TdlibUnavailable { detail: String },

    #[error("TDLib error ({code}): {message}")]
    TdlibError { code: i32, message: String },

    #[error("Invalid client state: expected {expected}, got {actual}")]
    InvalidState { expected: String, actual: String },

    #[error("Client is not started")]
    NotStarted,

    #[error("Client has shut down")]
    Shutdown,

    #[error("Serialization error: {detail}")]
    Serialization { detail: String },

    #[error("I/O error: {detail}")]
    Io { detail: String },
}
