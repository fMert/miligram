// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared headless Rust core for Miligram.

pub mod client;
pub mod config;
pub mod error;
pub mod models;
pub mod state;
pub mod tdlib_ffi;
pub mod tdlib_json;

pub use client::{CoreEventListener, MiligramClient};
pub use config::{
    default_preferences, default_use_test_dc, load_env_credentials, ClientConfig, EnvCredentials,
    UserPreferences,
};
pub use error::MiligramError;
pub use models::{
    AuthState, ChatDetails, ChatFolderSummary, ChatKind, ChatSortMode, ChatSummary, CoreEvent,
    CoreSnapshot, FormattedSpan, ForumTopicSummary, GroupMemberItem, MediaBounds, MediaKind,
    MessageDeliveryState, MessageItem, MessageReactionItem, RenderedText, TextSpanKind,
    UserProfile,
};
pub use state::{
    extract_urls, fit_media_bounds, format_date_label, format_file_size, format_timestamp,
    render_rich_text,
};
pub use tdlib_ffi::{DynamicTdlib, TdTransport};

uniffi::setup_scaffolding!();
