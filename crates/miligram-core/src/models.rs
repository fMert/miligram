// SPDX-License-Identifier: GPL-3.0-or-later

use serde::{Deserialize, Serialize};

use crate::config::UserPreferences;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum AuthState {
    Uninitialized,
    WaitTdlibParameters,
    WaitPhoneNumber,
    WaitOtherDeviceConfirmation { link: String },
    WaitCode { code_info: String },
    WaitPassword { password_hint: String },
    WaitRegistration,
    Ready,
    LoggingOut,
    Closing,
    Closed,
}

impl AuthState {
    pub fn as_label(&self) -> &'static str {
        match self {
            Self::Uninitialized => "Uninitialized",
            Self::WaitTdlibParameters => "WaitTdlibParameters",
            Self::WaitPhoneNumber => "WaitPhoneNumber",
            Self::WaitOtherDeviceConfirmation { .. } => "WaitOtherDeviceConfirmation",
            Self::WaitCode { .. } => "WaitCode",
            Self::WaitPassword { .. } => "WaitPassword",
            Self::WaitRegistration => "WaitRegistration",
            Self::Ready => "Ready",
            Self::LoggingOut => "LoggingOut",
            Self::Closing => "Closing",
            Self::Closed => "Closed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct UserProfile {
    pub id: i64,
    pub first_name: String,
    pub last_name: String,
    pub display_name: String,
    pub username: String,
    pub phone_number: String,
    pub bio: String,
    pub birthday: Option<String>,
    pub status_text: String,
    pub avatar_file_id: Option<i32>,
    pub avatar_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ChatFolderSummary {
    pub id: i32,
    pub title: String,
    pub icon_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum ChatKind {
    Private { user_id: i64 },
    BasicGroup { basic_group_id: i64 },
    Supergroup { supergroup_id: i64 },
    Channel { supergroup_id: i64 },
    Secret { user_id: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum ChatSortMode {
    Default,
    UnreadFirst,
    Alphabetical,
    PinnedThenUnread,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ChatSummary {
    pub id: i64,
    pub title: String,
    pub kind: ChatKind,
    pub is_forum: bool,
    pub last_message_preview: String,
    pub last_message_timestamp: i64,
    pub unread_count: u32,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub is_archived: bool,
    pub folder_ids: Vec<i32>,
    pub order: u64,
    pub last_read_outbox_message_id: i64,
    pub avatar_file_id: Option<i32>,
    pub avatar_path: Option<String>,
    pub typing_status: Option<String>,
    pub status_subtitle: String,
    pub draft_text: Option<String>,
}

/// Topic inside a Telegram Forum group (`chat.is_forum == true`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ForumTopicSummary {
    pub forum_topic_id: i32,
    pub name: String,
    pub is_general: bool,
    pub is_pinned: bool,
    pub is_closed: bool,
    pub unread_count: u32,
    pub icon_color: i32,
    pub last_message_preview: String,
    pub last_message_timestamp: i64,
}

/// Member row inside Group / Supergroup Chat Info.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct GroupMemberItem {
    pub user: UserProfile,
    /// `"owner"`, `"admin"`, or `""`.
    pub role: String,
}

/// Full profile / group info hydrated on demand via `get_chat_details`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ChatDetails {
    pub chat_id: i64,
    pub title: String,
    pub subtitle: String,
    pub description: String,
    pub bio: String,
    pub birthday: Option<String>,
    pub username: String,
    pub phone_number: String,
    pub invite_link: String,
    pub member_count: u32,
    pub photo_count: u32,
    pub video_count: u32,
    pub file_count: u32,
    pub audio_count: u32,
    pub link_count: u32,
    pub poll_count: u32,
    pub members: Vec<GroupMemberItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum MessageDeliveryState {
    Sending,
    Sent,
    Failed { reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum MediaKind {
    None,
    Photo,
    Video,
    Document,
    Audio,
    Voice,
    Sticker,
    Animation,
    VideoNote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct MediaBounds {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum TextSpanKind {
    Bold,
    Italic,
    Code,
    Strikethrough,
    Underline,
    Link,
    Heading,
}

/// UTF-8 byte range formatting span on rendered message text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct FormattedSpan {
    pub start: u32,
    pub end: u32,
    pub kind: TextSpanKind,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct RenderedText {
    pub plain_text: String,
    pub spans: Vec<FormattedSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct MessageReactionItem {
    pub emoji: String,
    pub count: u32,
    pub is_chosen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct MessageItem {
    pub id: i64,
    pub local_id: Option<String>,
    pub chat_id: i64,
    pub topic_id: Option<i32>,
    pub sender_name: String,
    pub is_outgoing: bool,
    /// Clean body or caption text (empty when a photo/video/document has no caption).
    pub text: String,
    pub entities: Vec<FormattedSpan>,
    pub timestamp: i64,
    pub delivery_state: MessageDeliveryState,
    pub is_read: bool,
    pub is_edited: bool,
    pub reply_to_message_id: Option<i64>,
    pub reply_preview: Option<String>,
    pub media_kind: MediaKind,
    /// Small image / thumbnail file ID auto-downloaded for inline preview.
    pub media_file_id: Option<i32>,
    pub media_path: Option<String>,
    pub media_width: u32,
    pub media_height: u32,
    pub media_file_name: Option<String>,
    pub media_size_bytes: i64,
    /// Full downloadable file ID (documents, videos, audio, voice) downloaded only on click.
    pub download_file_id: Option<i32>,
    pub download_path: Option<String>,
    pub reactions: Vec<MessageReactionItem>,
    /// TDLib inline ~40px JPEG preview (photo/video/GIF/video note), shown blurred while the real
    /// thumbnail downloads — same trick the official apps use.
    #[uniffi(default = None)]
    pub media_minithumbnail: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreEvent {
    AuthStateChanged { state: AuthState },
    ProfileUpdated { profile: UserProfile },
    FoldersUpdated { folders: Vec<ChatFolderSummary> },
    ChatListUpdated { chats: Vec<ChatSummary> },
    MessagesUpdated { chat_id: i64, messages: Vec<MessageItem> },
    MessageReceived { message: MessageItem },
    FileUpdated {
        file_id: i32,
        local_path: Option<String>,
        is_downloading: bool,
        downloaded_bytes: i64,
        total_bytes: i64,
    },
    TypingUpdated { chat_id: i64, status: Option<String> },
    ConnectionStateChanged { state: String },
    ErrorOccurred { message: String },
    PushRegistered { receiver_id: String },
    NotificationReceived {
        chat_id: i64,
        title: String,
        body: String,
    },
    NotificationCleared {
        chat_id: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreSnapshot {
    pub auth_state: AuthState,
    pub connection_state: String,
    pub me: Option<UserProfile>,
    pub folders: Vec<ChatFolderSummary>,
    pub chats: Vec<ChatSummary>,
    pub archived_chats: Vec<ChatSummary>,
    pub preferences: UserPreferences,
    pub tdlib_available: bool,
}
