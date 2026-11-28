// SPDX-License-Identifier: GPL-3.0-or-later

//! TDLib JSON protocol builders and parsers verified against `tdlib/td@e7ac61dd` (`td_api.tl`).

use base64::Engine;
use serde_json::{json, Value};

use crate::config::ClientConfig;
use crate::models::{
    AuthState, ChatFolderSummary, ChatKind, ChatSummary, FormattedSpan, ForumTopicSummary,
    MediaKind, MessageDeliveryState, MessageItem, MessageReactionItem, TextSpanKind, UserProfile,
};

pub fn json_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.parse::<i64>().ok()))
}

pub fn json_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.parse::<u64>().ok()))
}

pub fn json_i32(value: &Value) -> Option<i32> {
    json_i64(value).and_then(|n| i32::try_from(n).ok())
}

fn topic_json(topic_id: Option<i32>) -> Value {
    match topic_id {
        Some(id) if id > 0 => json!({ "@type": "messageTopicForum", "forum_topic_id": id }),
        _ => Value::Null,
    }
}

// ---- Request Builders ----

pub fn build_set_log_verbosity_level(level: i32) -> Value {
    json!({ "@type": "setLogVerbosityLevel", "new_verbosity_level": level })
}

pub fn build_set_option_integer(name: &str, value: i64) -> Value {
    json!({
        "@type": "setOption",
        "name": name,
        "value": { "@type": "optionValueInteger", "value": value },
    })
}

pub fn build_get_scope_notification_settings(scope_type: &str) -> Value {
    json!({
        "@type": "getScopeNotificationSettings",
        "scope": { "@type": scope_type },
    })
}

pub fn build_set_tdlib_parameters(config: &ClientConfig) -> Value {
    let key_b64 = if config.database_encryption_key.is_empty() {
        String::new()
    } else {
        base64::engine::general_purpose::STANDARD.encode(config.database_encryption_key.as_bytes())
    };

    json!({
        "@type": "setTdlibParameters",
        "use_test_dc": config.use_test_dc,
        "database_directory": config.database_directory,
        "files_directory": config.files_directory,
        "database_encryption_key": key_b64,
        "use_file_database": true,
        "use_chat_info_database": true,
        "use_message_database": true,
        "use_secret_chats": true,
        "api_id": config.api_id,
        "api_hash": config.api_hash,
        "system_language_code": config.system_language_code,
        "device_model": config.device_model,
        "system_version": config.system_version,
        "application_version": config.application_version,
    })
}

pub fn build_get_authorization_state() -> Value {
    json!({ "@type": "getAuthorizationState" })
}

pub fn build_get_me() -> Value {
    json!({ "@type": "getMe" })
}

pub fn build_get_user_full_info(user_id: i64) -> Value {
    json!({ "@type": "getUserFullInfo", "user_id": user_id })
}

pub fn build_get_basic_group_full_info(basic_group_id: i64) -> Value {
    json!({ "@type": "getBasicGroupFullInfo", "basic_group_id": basic_group_id })
}

pub fn build_get_supergroup_full_info(supergroup_id: i64) -> Value {
    json!({ "@type": "getSupergroupFullInfo", "supergroup_id": supergroup_id })
}

pub fn build_get_supergroup_members(supergroup_id: i64, limit: u32) -> Value {
    json!({
        "@type": "getSupergroupMembers",
        "supergroup_id": supergroup_id,
        "filter": Value::Null,
        "offset": 0,
        "limit": limit.clamp(1, 200) as i32,
    })
}

pub fn build_get_chat_message_count(chat_id: i64, filter_type: &str) -> Value {
    json!({
        "@type": "getChatMessageCount",
        "chat_id": chat_id,
        "topic_id": Value::Null,
        "filter": { "@type": filter_type },
        "return_local": false,
    })
}

pub fn build_get_forum_topics(chat_id: i64, limit: u32) -> Value {
    json!({
        "@type": "getForumTopics",
        "chat_id": chat_id,
        "query": "",
        "icon_custom_emoji_id": "0",
        "exclude_open": false,
        "exclude_closed": false,
        "offset_date": 0,
        "offset_message_id": 0,
        "offset_forum_topic_id": 0,
        "limit": limit.clamp(1, 100) as i32,
    })
}

pub fn build_get_forum_topic_history(
    chat_id: i64,
    forum_topic_id: i32,
    from_message_id: i64,
    limit: u32,
) -> Value {
    json!({
        "@type": "getForumTopicHistory",
        "chat_id": chat_id,
        "forum_topic_id": forum_topic_id,
        "from_message_id": from_message_id,
        "offset": 0,
        "limit": limit.clamp(1, 100) as i32,
    })
}

pub fn build_set_authentication_phone_number(phone_number: &str) -> Value {
    json!({
        "@type": "setAuthenticationPhoneNumber",
        "phone_number": phone_number,
        "settings": Value::Null,
    })
}

pub fn build_request_qr_code_authentication() -> Value {
    json!({ "@type": "requestQrCodeAuthentication", "other_user_ids": [] })
}

pub fn build_check_authentication_code(code: &str) -> Value {
    json!({ "@type": "checkAuthenticationCode", "code": code })
}

pub fn build_check_authentication_password(password: &str) -> Value {
    json!({ "@type": "checkAuthenticationPassword", "password": password })
}

pub fn build_chat_list_json(folder_id: Option<i32>, archived: bool) -> Value {
    if archived {
        json!({ "@type": "chatListArchive" })
    } else if let Some(id) = folder_id {
        json!({ "@type": "chatListFolder", "chat_folder_id": id })
    } else {
        json!({ "@type": "chatListMain" })
    }
}

pub fn build_load_chats(folder_id: Option<i32>, archived: bool, limit: u32) -> Value {
    json!({
        "@type": "loadChats",
        "chat_list": build_chat_list_json(folder_id, archived),
        "limit": limit as i32,
    })
}

pub fn build_get_chats(folder_id: Option<i32>, archived: bool, limit: u32) -> Value {
    json!({
        "@type": "getChats",
        "chat_list": build_chat_list_json(folder_id, archived),
        "limit": limit as i32,
    })
}

pub fn build_get_chat(chat_id: i64) -> Value {
    json!({ "@type": "getChat", "chat_id": chat_id })
}

pub fn build_get_chat_history(chat_id: i64, from_message_id: i64, limit: u32) -> Value {
    json!({
        "@type": "getChatHistory",
        "chat_id": chat_id,
        "from_message_id": from_message_id,
        "offset": 0,
        "limit": limit as i32,
        "only_local": false,
    })
}

pub fn build_open_chat(chat_id: i64) -> Value {
    json!({ "@type": "openChat", "chat_id": chat_id })
}

pub fn build_close_chat(chat_id: i64) -> Value {
    json!({ "@type": "closeChat", "chat_id": chat_id })
}

pub fn build_view_messages(chat_id: i64, message_ids: &[i64]) -> Value {
    json!({
        "@type": "viewMessages",
        "chat_id": chat_id,
        "message_ids": message_ids,
        "source": { "@type": "messageSourceChatHistory" },
        "force_read": true,
    })
}

pub fn build_get_user(user_id: i64) -> Value {
    json!({ "@type": "getUser", "user_id": user_id })
}

pub fn build_get_contacts() -> Value {
    json!({ "@type": "getContacts" })
}

pub fn build_create_private_chat(user_id: i64) -> Value {
    json!({ "@type": "createPrivateChat", "user_id": user_id, "force": false })
}

pub fn build_create_group(title: &str, user_ids: &[i64]) -> Value {
    json!({
        "@type": "createNewBasicGroupChat",
        "user_ids": user_ids,
        "title": title,
        "message_auto_delete_time": 0,
    })
}

pub fn build_create_channel(title: &str, description: &str) -> Value {
    json!({
        "@type": "createNewSupergroupChat",
        "title": title,
        "is_forum": false,
        "is_channel": true,
        "description": description,
        "location": Value::Null,
        "message_auto_delete_time": 0,
        "for_import": false,
    })
}

/// Plain `formattedText` with no entities.
pub fn plain_formatted_text(text: &str) -> Value {
    json!({ "@type": "formattedText", "text": text, "entities": [] })
}

pub fn build_parse_markdown(text: &str) -> Value {
    json!({ "@type": "parseMarkdown", "text": plain_formatted_text(text) })
}

pub fn build_process_push_notification(payload: &str) -> Value {
    json!({ "@type": "processPushNotification", "payload": payload })
}

pub fn build_send_text_message(
    chat_id: i64,
    topic_id: Option<i32>,
    text: Value,
    reply_to_message_id: Option<i64>,
) -> Value {
    let reply_to = reply_to_message_id.map(|id| {
        json!({
            "@type": "inputMessageReplyToMessage",
            "message_id": id,
            "quote": Value::Null,
            "checklist_task_id": 0,
            "poll_option_id": "",
        })
    });
    json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "topic_id": topic_json(topic_id),
        "reply_to": reply_to,
        "input_message_content": {
            "@type": "inputMessageText",
            "text": text,
            "clear_draft": true,
        }
    })
}

pub fn build_edit_message_text(chat_id: i64, message_id: i64, text: Value) -> Value {
    json!({
        "@type": "editMessageText",
        "chat_id": chat_id,
        "message_id": message_id,
        "input_message_content": {
            "@type": "inputMessageText",
            "text": text,
            "clear_draft": false,
        }
    })
}

pub fn build_send_photo(chat_id: i64, topic_id: Option<i32>, file_path: &str, caption: Value) -> Value {
    json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "topic_id": topic_json(topic_id),
        "input_message_content": {
            "@type": "inputMessagePhoto",
            "photo": {
                "@type": "inputPhoto",
                "photo": { "@type": "inputFileLocal", "path": file_path },
                "thumbnail": Value::Null,
                "video": Value::Null,
                "added_sticker_file_ids": [],
                "width": 0,
                "height": 0,
            },
            "caption": caption,
            "show_caption_above_media": false,
            "has_spoiler": false,
        }
    })
}

pub fn build_send_document(
    chat_id: i64,
    topic_id: Option<i32>,
    file_path: &str,
    caption: Value,
) -> Value {
    json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "topic_id": topic_json(topic_id),
        "input_message_content": {
            "@type": "inputMessageDocument",
            "document": {
                "@type": "inputDocument",
                "document": { "@type": "inputFileLocal", "path": file_path },
                "thumbnail": Value::Null,
                "disable_content_type_detection": false,
            },
            "caption": caption,
        }
    })
}

pub fn build_download_file(file_id: i32, priority: i32) -> Value {
    json!({
        "@type": "downloadFile",
        "file_id": file_id,
        "priority": priority.clamp(1, 32),
        "offset": 0,
        "limit": 0,
        "synchronous": false,
    })
}

pub fn build_delete_messages(chat_id: i64, message_ids: &[i64], revoke: bool) -> Value {
    json!({
        "@type": "deleteMessages",
        "chat_id": chat_id,
        "message_ids": message_ids,
        "revoke": revoke,
    })
}

pub fn build_forward_messages(
    to_chat_id: i64,
    from_chat_id: i64,
    message_ids: &[i64],
    send_copy: bool,
) -> Value {
    json!({
        "@type": "forwardMessages",
        "chat_id": to_chat_id,
        "from_chat_id": from_chat_id,
        "message_ids": message_ids,
        "send_copy": send_copy,
        "remove_caption": false,
    })
}

pub fn build_toggle_reaction(chat_id: i64, message_id: i64, emoji: &str, add: bool) -> Value {
    if add {
        json!({
            "@type": "addMessageReaction",
            "chat_id": chat_id,
            "message_id": message_id,
            "reaction_type": { "@type": "reactionTypeEmoji", "emoji": emoji },
            "is_big": false,
            "update_recent_reactions": true,
        })
    } else {
        json!({
            "@type": "removeMessageReaction",
            "chat_id": chat_id,
            "message_id": message_id,
            "reaction_type": { "@type": "reactionTypeEmoji", "emoji": emoji },
        })
    }
}

pub fn build_pin_message(chat_id: i64, message_id: i64) -> Value {
    json!({
        "@type": "pinChatMessage",
        "chat_id": chat_id,
        "message_id": message_id,
        "disable_notification": false,
        "only_for_self": false,
    })
}

pub fn build_unpin_message(chat_id: i64, message_id: i64) -> Value {
    json!({ "@type": "unpinChatMessage", "chat_id": chat_id, "message_id": message_id })
}

pub fn build_send_typing(chat_id: i64, topic_id: Option<i32>) -> Value {
    json!({
        "@type": "sendChatAction",
        "chat_id": chat_id,
        "topic_id": topic_json(topic_id),
        "business_connection_id": "",
        "action": { "@type": "chatActionTyping" },
    })
}

pub fn build_search_chats(query: &str, limit: u32) -> Value {
    json!({
        "@type": "searchChats",
        "query": query,
        "type_filter": Value::Null,
        "limit": limit as i32,
    })
}

pub fn build_search_public_chats(query: &str) -> Value {
    json!({
        "@type": "searchPublicChats",
        "query": query,
        "type_filter": Value::Null,
    })
}

pub fn build_search_chat_messages(
    chat_id: i64,
    topic_id: Option<i32>,
    query: &str,
    filter: Option<&str>,
    limit: u32,
) -> Value {
    json!({
        "@type": "searchChatMessages",
        "chat_id": chat_id,
        "topic_id": topic_json(topic_id),
        "query": query,
        "from_message_id": 0,
        "offset": 0,
        "limit": limit as i32,
        "filter": filter.map(|f| json!({ "@type": f })),
    })
}

pub fn build_toggle_chat_pinned(chat_id: i64, is_pinned: bool) -> Value {
    json!({
        "@type": "toggleChatIsPinned",
        "chat_list": { "@type": "chatListMain" },
        "chat_id": chat_id,
        "is_pinned": is_pinned,
    })
}

pub fn build_set_chat_muted(chat_id: i64, muted: bool) -> Value {
    json!({
        "@type": "setChatNotificationSettings",
        "chat_id": chat_id,
        "notification_settings": {
            "@type": "chatNotificationSettings",
            "use_default_mute_for": false,
            "mute_for": if muted { 2_147_483_647 } else { 0 },
            "use_default_sound": true,
            "sound_id": "0",
            "use_default_show_preview": true,
            "show_preview": true,
            "use_default_mute_stories": true,
            "mute_stories": false,
            "use_default_story_sound": true,
            "story_sound_id": "0",
            "use_default_show_story_poster": true,
            "show_story_poster": true,
            "use_default_disable_pinned_message_notifications": true,
            "disable_pinned_message_notifications": false,
            "use_default_disable_mention_notifications": true,
            "disable_mention_notifications": false,
        }
    })
}

pub fn build_set_chat_archived(chat_id: i64, archived: bool) -> Value {
    json!({
        "@type": "addChatToList",
        "chat_id": chat_id,
        "chat_list": if archived {
            json!({ "@type": "chatListArchive" })
        } else {
            json!({ "@type": "chatListMain" })
        }
    })
}

pub fn build_set_draft(chat_id: i64, topic_id: Option<i32>, text: &str, now_secs: i32) -> Value {
    let draft = if text.trim().is_empty() {
        Value::Null
    } else {
        json!({
            "@type": "draftMessage",
            "date": now_secs,
            "content": {
                "@type": "draftMessageContentText",
                "text": { "@type": "formattedText", "text": text, "entities": [] },
            },
            "effect_id": "0",
        })
    };
    json!({
        "@type": "setChatDraftMessage",
        "chat_id": chat_id,
        "topic_id": topic_json(topic_id),
        "draft_message": draft,
    })
}

pub fn build_register_web_push(
    endpoint: &str,
    p256dh_base64url: &str,
    auth_base64url: &str,
) -> Value {
    json!({
        "@type": "registerDevice",
        "device_token": {
            "@type": "deviceTokenWebPush",
            "endpoint": endpoint,
            "p256dh_base64url": p256dh_base64url,
            "auth_base64url": auth_base64url,
        },
        "other_user_ids": [],
    })
}

pub fn build_log_out() -> Value {
    json!({ "@type": "logOut" })
}

pub fn build_close() -> Value {
    json!({ "@type": "close" })
}

// ---- Parsers ----

pub fn single_line_preview(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse_auth_state(obj: &Value) -> Option<AuthState> {
    let ty = obj.get("@type")?.as_str()?;
    let state = match ty {
        "authorizationStateWaitTdlibParameters" => AuthState::WaitTdlibParameters,
        "authorizationStateWaitPhoneNumber" => AuthState::WaitPhoneNumber,
        "authorizationStateWaitOtherDeviceConfirmation" => AuthState::WaitOtherDeviceConfirmation {
            link: obj
                .get("link")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        },
        "authorizationStateWaitCode" => {
            let code_info = obj
                .get("code_info")
                .and_then(|c| c.get("type"))
                .and_then(|t| t.get("@type"))
                .and_then(Value::as_str)
                .unwrap_or("verification code")
                .to_string();
            AuthState::WaitCode { code_info }
        }
        "authorizationStateWaitPassword" => AuthState::WaitPassword {
            password_hint: obj
                .get("password_hint")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        },
        "authorizationStateWaitRegistration" => AuthState::WaitRegistration,
        "authorizationStateReady" => AuthState::Ready,
        "authorizationStateLoggingOut" => AuthState::LoggingOut,
        "authorizationStateClosing" => AuthState::Closing,
        "authorizationStateClosed" => AuthState::Closed,
        _ => return None,
    };
    Some(state)
}

pub fn parse_file_info(file: &Value) -> Option<(i32, Option<String>, bool, i64, i64)> {
    let id = file.get("id").and_then(json_i32)?;
    let local = file.get("local");
    let completed = local
        .and_then(|l| l.get("is_downloading_completed"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let is_downloading = local
        .and_then(|l| l.get("is_downloading_active"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let path = local
        .and_then(|l| l.get("path"))
        .and_then(Value::as_str)
        .filter(|p| completed && !p.is_empty())
        .map(String::from);
    let downloaded = local
        .and_then(|l| l.get("downloaded_size"))
        .and_then(json_i64)
        .unwrap_or(0);
    let total = file
        .get("size")
        .and_then(json_i64)
        .filter(|&s| s > 0)
        .or_else(|| file.get("expected_size").and_then(json_i64))
        .unwrap_or(0);
    Some((id, path, is_downloading, downloaded, total))
}

pub fn parse_birthdate(obj: Option<&Value>, current_year: i32, current_month: u32, current_day: u32) -> Option<String> {
    let b = obj?;
    let day = b.get("day").and_then(json_i32).unwrap_or(0);
    let month = b.get("month").and_then(json_i32).unwrap_or(0);
    let year = b.get("year").and_then(json_i32).unwrap_or(0);
    if day <= 0 || month <= 0 || month > 12 {
        return None;
    }
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mon = MONTHS[(month - 1) as usize];
    if year > 0 {
        let mut age = current_year - year;
        if (current_month as i32) < month || ((current_month as i32) == month && (current_day as i32) < day) {
            age -= 1;
        }
        if age >= 0 {
            Some(format!("{mon} {day}, {year} ({age} years old)"))
        } else {
            Some(format!("{mon} {day}, {year}"))
        }
    } else {
        Some(format!("{mon} {day}"))
    }
}

pub fn parse_user_status(status: Option<&Value>) -> String {
    let Some(s) = status else {
        return String::new();
    };
    match s.get("@type").and_then(Value::as_str).unwrap_or("") {
        "userStatusOnline" => "online".to_string(),
        "userStatusRecently" => "last seen recently".to_string(),
        "userStatusLastWeek" => "last seen within a week".to_string(),
        "userStatusLastMonth" => "last seen within a month".to_string(),
        "userStatusOffline" => "offline".to_string(),
        _ => String::new(),
    }
}

pub fn parse_user_profile(obj: &Value) -> Option<UserProfile> {
    let id = obj.get("id").and_then(json_i64)?;
    let first_name = obj
        .get("first_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let last_name = obj
        .get("last_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let username = obj
        .get("usernames")
        .and_then(|u| {
            u.get("editable_username")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    u.get("active_usernames")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.first())
                        .and_then(Value::as_str)
                })
        })
        .unwrap_or("")
        .to_string();
    let display_name = match (first_name.is_empty(), last_name.is_empty()) {
        (false, false) => format!("{first_name} {last_name}"),
        (false, true) => first_name.clone(),
        (true, false) => last_name.clone(),
        (true, true) => {
            if !username.is_empty() {
                format!("@{username}")
            } else {
                format!("User #{id}")
            }
        }
    };
    let phone_number = obj
        .get("phone_number")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let status_text = parse_user_status(obj.get("status"));
    let (avatar_file_id, avatar_path) = obj
        .get("profile_photo")
        .and_then(|p| p.get("small"))
        .and_then(parse_file_info)
        .map(|(fid, path, _, _, _)| (Some(fid), path))
        .unwrap_or((None, None));

    Some(UserProfile {
        id,
        first_name,
        last_name,
        display_name,
        username,
        phone_number,
        bio: String::new(),
        birthday: None,
        status_text,
        avatar_file_id,
        avatar_path,
    })
}

pub fn parse_chat_member_role(status: Option<&Value>) -> String {
    match status
        .and_then(|s| s.get("@type"))
        .and_then(Value::as_str)
        .unwrap_or("")
    {
        "chatMemberStatusCreator" => "owner".to_string(),
        "chatMemberStatusAdministrator" => "admin".to_string(),
        _ => String::new(),
    }
}

pub fn parse_chat_folders(val: &Value) -> Vec<ChatFolderSummary> {
    val.get("chat_folders")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|f| {
                    let id = f.get("id").and_then(json_i32)?;
                    let title = f
                        .get("name")
                        .and_then(|n| n.get("text"))
                        .and_then(|t| t.get("text"))
                        .and_then(Value::as_str)
                        .unwrap_or("Folder")
                        .to_string();
                    let icon_name = f
                        .get("icon")
                        .and_then(|i| i.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    Some(ChatFolderSummary {
                        id,
                        title,
                        icon_name,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_forum_topic(obj: &Value) -> Option<ForumTopicSummary> {
    let info = obj.get("info")?;
    let forum_topic_id = info.get("forum_topic_id").and_then(json_i32)?;
    let name = info
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("General")
        .to_string();
    let is_general = info
        .get("is_general")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let is_closed = info
        .get("is_closed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let icon_color = info
        .get("icon")
        .and_then(|i| i.get("color"))
        .and_then(json_i32)
        .unwrap_or(0);
    let is_pinned = obj
        .get("is_pinned")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let unread_count = obj
        .get("unread_count")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let (last_message_preview, last_message_timestamp) = obj
        .get("last_message")
        .map(|m| {
            let preview = m
                .get("content")
                .map(extract_chat_preview_text)
                .map(|s| single_line_preview(&s))
                .unwrap_or_default();
            let ts = m.get("date").and_then(json_i64).unwrap_or(0);
            (preview, ts)
        })
        .unwrap_or_default();

    Some(ForumTopicSummary {
        forum_topic_id,
        name,
        is_general,
        is_pinned,
        is_closed,
        unread_count,
        icon_color,
        last_message_preview,
        last_message_timestamp,
    })
}

pub fn parse_chat_action(action: &Value) -> Option<&'static str> {
    match action.get("@type").and_then(Value::as_str)? {
        "chatActionTyping" => Some("is typing..."),
        "chatActionRecordingVoiceNote" => Some("recording voice..."),
        "chatActionRecordingVideoNote" => Some("recording video..."),
        "chatActionUploadingPhoto" => Some("sending photo..."),
        "chatActionUploadingVideo" => Some("sending video..."),
        "chatActionUploadingDocument" => Some("sending file..."),
        "chatActionChoosingSticker" => Some("choosing sticker..."),
        "chatActionCancel" => None,
        _ => None,
    }
}

/// Convert TDLib UTF-16 code-unit `(offset, length)` into UTF-8 byte `(start, end)`.
fn utf16_range_to_utf8(text: &str, offset: usize, length: usize) -> Option<(u32, u32)> {
    let target_end = offset.checked_add(length)?;
    let mut u16_pos = 0usize;
    let mut start_byte = None;
    let mut end_byte = None;
    for (byte_idx, ch) in text.char_indices() {
        if u16_pos == offset && start_byte.is_none() {
            start_byte = Some(byte_idx);
        }
        u16_pos += ch.len_utf16();
        if u16_pos == target_end {
            end_byte = Some(byte_idx + ch.len_utf8());
            break;
        }
    }
    if start_byte.is_none() && u16_pos == offset {
        start_byte = Some(text.len());
    }
    if end_byte.is_none() && u16_pos == target_end {
        end_byte = Some(text.len());
    }
    let s = start_byte?;
    let e = end_byte?;
    if s < e && e <= text.len() {
        Some((s as u32, e as u32))
    } else {
        None
    }
}

pub fn parse_formatted_entities(ft: Option<&Value>, text: &str) -> Vec<FormattedSpan> {
    let Some(arr) = ft.and_then(|f| f.get("entities")).and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|ent| {
            let offset = ent.get("offset").and_then(Value::as_u64)? as usize;
            let length = ent.get("length").and_then(Value::as_u64)? as usize;
            let (start, end) = utf16_range_to_utf8(text, offset, length)?;
            let ty = ent.get("type")?;
            let (kind, url) = match ty.get("@type").and_then(Value::as_str)? {
                "textEntityTypeBold" => (TextSpanKind::Bold, None),
                "textEntityTypeItalic" => (TextSpanKind::Italic, None),
                "textEntityTypeCode" | "textEntityTypePre" | "textEntityTypePreCode" => {
                    (TextSpanKind::Code, None)
                }
                "textEntityTypeStrikethrough" => (TextSpanKind::Strikethrough, None),
                "textEntityTypeUnderline" => (TextSpanKind::Underline, None),
                "textEntityTypeTextUrl" => (
                    TextSpanKind::Link,
                    ty.get("url").and_then(Value::as_str).map(String::from),
                ),
                "textEntityTypeUrl" => (
                    TextSpanKind::Link,
                    Some(text[start as usize..end as usize].to_string()),
                ),
                _ => return None,
            };
            Some(FormattedSpan {
                start,
                end,
                kind,
                url,
            })
        })
        .collect()
}

pub struct ParsedMedia {
    pub kind: MediaKind,
    pub preview_file_id: Option<i32>,
    pub preview_path: Option<String>,
    pub width: u32,
    pub height: u32,
    pub file_name: Option<String>,
    pub size_bytes: i64,
    pub download_file_id: Option<i32>,
    pub download_path: Option<String>,
}

impl Default for ParsedMedia {
    fn default() -> Self {
        Self {
            kind: MediaKind::None,
            preview_file_id: None,
            preview_path: None,
            width: 0,
            height: 0,
            file_name: None,
            size_bytes: 0,
            download_file_id: None,
            download_path: None,
        }
    }
}

/// Decode the base64 `minithumbnail.data` of photo/video/animation/video-note content.
pub fn parse_minithumbnail(content: &Value) -> Option<Vec<u8>> {
    let b64 = ["photo", "video", "animation", "video_note"]
        .iter()
        .find_map(|k| content.get(*k)?.get("minithumbnail")?.get("data")?.as_str())?;
    base64::engine::general_purpose::STANDARD.decode(b64).ok()
}

pub fn extract_media_info(content: &Value) -> ParsedMedia {
    let ty = content.get("@type").and_then(Value::as_str).unwrap_or("");
    match ty {
        "messagePhoto" => {
            let sizes = content
                .get("photo")
                .and_then(|p| p.get("sizes"))
                .and_then(Value::as_array);
            let chosen = sizes.and_then(|arr| {
                // Bubbles are ~80% of a phone screen wide (~1100px), so take the first size whose long
                // side reaches 1000px (TDLib "y"), else the largest available.
                arr.iter()
                    .find(|s| {
                        let w = s.get("width").and_then(Value::as_i64).unwrap_or(0);
                        let h = s.get("height").and_then(Value::as_i64).unwrap_or(0);
                        w.max(h) >= 1000
                    })
                    .or_else(|| arr.last())
            });
            let w = chosen.and_then(|s| s.get("width")).and_then(Value::as_u64).unwrap_or(0) as u32;
            let h = chosen.and_then(|s| s.get("height")).and_then(Value::as_u64).unwrap_or(0) as u32;
            let (fid, path, size) = chosen
                .and_then(|s| s.get("photo"))
                .and_then(parse_file_info)
                .map(|(id, p, _, _, sz)| (Some(id), p, sz))
                .unwrap_or((None, None, 0));
            ParsedMedia {
                kind: MediaKind::Photo,
                preview_file_id: fid,
                preview_path: path.clone(),
                width: w,
                height: h,
                size_bytes: size,
                download_file_id: fid,
                download_path: path,
                ..Default::default()
            }
        }
        "messageDocument" => {
            let doc = content.get("document");
            let name = doc
                .and_then(|d| d.get("file_name"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(String::from);
            let (dl_fid, dl_path, size) = doc
                .and_then(|d| d.get("document"))
                .and_then(parse_file_info)
                .map(|(id, p, _, _, sz)| (Some(id), p, sz))
                .unwrap_or((None, None, 0));
            ParsedMedia {
                kind: MediaKind::Document,
                file_name: name,
                size_bytes: size,
                download_file_id: dl_fid,
                download_path: dl_path,
                ..Default::default()
            }
        }
        "messageVideo" => {
            let vid = content.get("video");
            let name = vid
                .and_then(|v| v.get("file_name"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(String::from);
            let w = vid.and_then(|v| v.get("width")).and_then(Value::as_u64).unwrap_or(0) as u32;
            let h = vid.and_then(|v| v.get("height")).and_then(Value::as_u64).unwrap_or(0) as u32;
            // Thumbnail ONLY for preview — never auto-download huge video files!
            let (thumb_fid, thumb_path) = vid
                .and_then(|v| v.get("thumbnail"))
                .and_then(|t| t.get("file"))
                .and_then(parse_file_info)
                .map(|(id, p, _, _, _)| (Some(id), p))
                .unwrap_or((None, None));
            let (dl_fid, dl_path, size) = vid
                .and_then(|v| v.get("video"))
                .and_then(parse_file_info)
                .map(|(id, p, _, _, sz)| (Some(id), p, sz))
                .unwrap_or((None, None, 0));
            ParsedMedia {
                kind: MediaKind::Video,
                preview_file_id: thumb_fid,
                preview_path: thumb_path,
                width: w,
                height: h,
                file_name: name,
                size_bytes: size,
                download_file_id: dl_fid,
                download_path: dl_path,
            }
        }
        "messageSticker" => {
            let st = content.get("sticker");
            let w = st.and_then(|s| s.get("width")).and_then(Value::as_u64).unwrap_or(160) as u32;
            let h = st.and_then(|s| s.get("height")).and_then(Value::as_u64).unwrap_or(160) as u32;
            let is_static = st
                .and_then(|s| s.get("format"))
                .and_then(|f| f.get("@type"))
                .and_then(Value::as_str)
                == Some("stickerFormatWebp");
            let file_val = if is_static {
                st.and_then(|s| s.get("sticker"))
            } else {
                st.and_then(|s| s.get("thumbnail")).and_then(|t| t.get("file"))
            };
            let (fid, path) = file_val
                .and_then(parse_file_info)
                .map(|(id, p, _, _, _)| (Some(id), p))
                .unwrap_or((None, None));
            ParsedMedia {
                kind: MediaKind::Sticker,
                preview_file_id: fid,
                preview_path: path,
                width: w,
                height: h,
                ..Default::default()
            }
        }
        "messageAnimation" => {
            let anim = content.get("animation");
            let w = anim.and_then(|a| a.get("width")).and_then(Value::as_u64).unwrap_or(0) as u32;
            let h = anim.and_then(|a| a.get("height")).and_then(Value::as_u64).unwrap_or(0) as u32;
            let (thumb_fid, thumb_path) = anim
                .and_then(|a| a.get("thumbnail"))
                .and_then(|t| t.get("file"))
                .and_then(parse_file_info)
                .map(|(id, p, _, _, _)| (Some(id), p))
                .unwrap_or((None, None));
            let (dl_fid, dl_path, size) = anim
                .and_then(|a| a.get("animation"))
                .and_then(parse_file_info)
                .map(|(id, p, _, _, sz)| (Some(id), p, sz))
                .unwrap_or((None, None, 0));
            ParsedMedia {
                kind: MediaKind::Animation,
                preview_file_id: thumb_fid,
                preview_path: thumb_path,
                width: w,
                height: h,
                size_bytes: size,
                download_file_id: dl_fid,
                download_path: dl_path,
                ..Default::default()
            }
        }
        "messageAudio" => {
            let audio = content.get("audio");
            let name = audio
                .and_then(|a| a.get("file_name"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(String::from);
            let (dl_fid, dl_path, size) = audio
                .and_then(|a| a.get("audio"))
                .and_then(parse_file_info)
                .map(|(id, p, _, _, sz)| (Some(id), p, sz))
                .unwrap_or((None, None, 0));
            ParsedMedia {
                kind: MediaKind::Audio,
                file_name: name,
                size_bytes: size,
                download_file_id: dl_fid,
                download_path: dl_path,
                ..Default::default()
            }
        }
        "messageVoiceNote" => {
            let (dl_fid, dl_path, size) = content
                .get("voice_note")
                .and_then(|v| v.get("voice"))
                .and_then(parse_file_info)
                .map(|(id, p, _, _, sz)| (Some(id), p, sz))
                .unwrap_or((None, None, 0));
            ParsedMedia {
                kind: MediaKind::Voice,
                size_bytes: size,
                download_file_id: dl_fid,
                download_path: dl_path,
                ..Default::default()
            }
        }
        "messageVideoNote" => {
            let vn = content.get("video_note");
            let len = vn.and_then(|v| v.get("length")).and_then(Value::as_u64).unwrap_or(200) as u32;
            let (thumb_fid, thumb_path) = vn
                .and_then(|v| v.get("thumbnail"))
                .and_then(|t| t.get("file"))
                .and_then(parse_file_info)
                .map(|(id, p, _, _, _)| (Some(id), p))
                .unwrap_or((None, None));
            let (dl_fid, dl_path, size) = vn
                .and_then(|v| v.get("video"))
                .and_then(parse_file_info)
                .map(|(id, p, _, _, sz)| (Some(id), p, sz))
                .unwrap_or((None, None, 0));
            ParsedMedia {
                kind: MediaKind::VideoNote,
                preview_file_id: thumb_fid,
                preview_path: thumb_path,
                width: len,
                height: len,
                size_bytes: size,
                download_file_id: dl_fid,
                download_path: dl_path,
                ..Default::default()
            }
        }
        _ => ParsedMedia::default(),
    }
}

/// Clean body/caption text rendered inside a message bubble (never duplicates `[Photo]` or
/// `[Document: filename]` labels when media widgets are rendered).
pub fn extract_message_body_and_entities(content: &Value) -> (String, Vec<FormattedSpan>) {
    let ty = content.get("@type").and_then(Value::as_str).unwrap_or("");
    match ty {
        "messageText" => {
            let ft = content.get("text");
            let text = ft
                .and_then(|t| t.get("text"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let entities = parse_formatted_entities(ft, &text);
            (text, entities)
        }
        "messagePhoto" | "messageVideo" | "messageDocument" | "messageAnimation" | "messageAudio" => {
            let ft = content.get("caption");
            let text = ft
                .and_then(|c| c.get("text"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let entities = parse_formatted_entities(ft, &text);
            (text, entities)
        }
        "messageSticker" | "messageVoiceNote" | "messageVideoNote" => (String::new(), Vec::new()),
        _ => (extract_chat_preview_text(content), Vec::new()),
    }
}

/// Clean single-line summary for chat list / topic list previews.
pub fn extract_chat_preview_text(content: &Value) -> String {
    let ty = content.get("@type").and_then(Value::as_str).unwrap_or("");
    match ty {
        "messageText" => content
            .get("text")
            .and_then(|t| t.get("text"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        "messagePhoto" => caption_or_clean(content, "Photo"),
        "messageVideo" => caption_or_clean(content, "Video"),
        "messageVideoNote" => "Video message".to_string(),
        "messageVoiceNote" => "Voice message".to_string(),
        "messageAnimation" => caption_or_clean(content, "GIF"),
        "messageAudio" => caption_or_clean(content, "Audio"),
        "messageDocument" => {
            let name = content
                .get("document")
                .and_then(|d| d.get("file_name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if name.is_empty() {
                caption_or_clean(content, "File")
            } else {
                caption_or_clean(content, name)
            }
        }
        "messageSticker" => {
            let emoji = content
                .get("sticker")
                .and_then(|s| s.get("emoji"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if emoji.is_empty() {
                "Sticker".to_string()
            } else {
                format!("{emoji} Sticker")
            }
        }
        "messageAnimatedEmoji" => content
            .get("emoji")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("Emoji")
            .to_string(),
        "messageCall" => {
            let is_video = content
                .get("is_video")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let dur = content.get("duration").and_then(Value::as_i64).unwrap_or(0);
            let kind = if is_video { "Video call" } else { "Call" };
            if dur > 0 {
                format!("{kind} ({}m {:02}s)", dur / 60, dur % 60)
            } else {
                kind.to_string()
            }
        }
        "messageContact" => {
            let first = content
                .get("contact")
                .and_then(|c| c.get("first_name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let last = content
                .get("contact")
                .and_then(|c| c.get("last_name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let full = [first, last]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if full.is_empty() {
                "Contact".to_string()
            } else {
                format!("Contact: {full}")
            }
        }
        "messageLocation" | "messageVenue" => "Location".to_string(),
        "messagePoll" => {
            let q = content
                .get("poll")
                .and_then(|p| p.get("question"))
                .and_then(|q| q.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if q.is_empty() {
                "Poll".to_string()
            } else {
                format!("Poll: {q}")
            }
        }
        "messageDice" => {
            let emoji = content.get("emoji").and_then(Value::as_str).unwrap_or("🎲");
            let val = content.get("value").and_then(Value::as_i64).unwrap_or(0);
            if val > 0 {
                format!("{emoji} ({val})")
            } else {
                emoji.to_string()
            }
        }
        "messageChatAddMembers" => "Added members".to_string(),
        "messageChatDeleteMember" => "Member left".to_string(),
        "messagePinMessage" => "Pinned a message".to_string(),
        "messageChatChangeTitle" => "Changed group title".to_string(),
        "messageChatChangePhoto" => "Changed group photo".to_string(),
        "messageChatJoinByLink" | "messageChatJoinByRequest" => "Joined via invite".to_string(),
        "" => String::new(),
        other => other.strip_prefix("message").unwrap_or(other).to_string(),
    }
}

fn caption_or_clean(content: &Value, label: &str) -> String {
    let caption = content
        .get("caption")
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if caption.is_empty() {
        label.to_string()
    } else {
        format!("{label} · {caption}")
    }
}

pub fn parse_reactions(interaction_info: Option<&Value>) -> Vec<MessageReactionItem> {
    let Some(arr) = interaction_info
        .and_then(|i| i.get("reactions"))
        .and_then(|r| r.get("reactions"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let emoji = item
                .get("type")
                .and_then(|t| {
                    if t.get("@type").and_then(Value::as_str) == Some("reactionTypeEmoji") {
                        t.get("emoji").and_then(Value::as_str)
                    } else {
                        None
                    }
                })?
                .to_string();
            let count = item.get("total_count").and_then(Value::as_u64).unwrap_or(1) as u32;
            let is_chosen = item
                .get("is_chosen")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Some(MessageReactionItem {
                emoji,
                count,
                is_chosen,
            })
        })
        .collect()
}

pub fn parse_message(obj: &Value) -> Option<MessageItem> {
    let id = obj.get("id").and_then(json_i64)?;
    let chat_id = obj.get("chat_id").and_then(json_i64)?;
    let topic_id = obj
        .get("topic_id")
        .and_then(|t| {
            if t.get("@type").and_then(Value::as_str) == Some("messageTopicForum") {
                t.get("forum_topic_id").and_then(json_i32)
            } else {
                None
            }
        });
    let is_outgoing = obj
        .get("is_outgoing")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let timestamp = obj.get("date").and_then(json_i64).unwrap_or(0);
    let is_edited = obj.get("edit_date").and_then(json_i64).unwrap_or(0) > 0;
    let content = obj.get("content");
    let (text, entities) = content
        .map(extract_message_body_and_entities)
        .unwrap_or_default();
    let media = content.map(extract_media_info).unwrap_or_default();

    let sender_name = parse_sender_label(obj.get("sender_id"), is_outgoing);
    let delivery_state = match obj
        .get("sending_state")
        .and_then(|s| s.get("@type"))
        .and_then(Value::as_str)
    {
        Some("messageSendingStatePending") => MessageDeliveryState::Sending,
        Some("messageSendingStateFailed") => {
            let reason = obj
                .get("sending_state")
                .and_then(|s| s.get("error"))
                .and_then(|e| e.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("Send failed")
                .to_string();
            MessageDeliveryState::Failed { reason }
        }
        _ => MessageDeliveryState::Sent,
    };

    let (reply_to_message_id, reply_preview) = match obj.get("reply_to") {
        Some(rt) if rt.get("@type").and_then(Value::as_str) == Some("messageReplyToMessage") => {
            let rid = rt.get("message_id").and_then(json_i64).filter(|&x| x > 0);
            let quote = rt
                .get("quote")
                .and_then(|q| q.get("text"))
                .and_then(|t| t.get("text"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(single_line_preview);
            (rid, quote)
        }
        _ => (None, None),
    };

    let reactions = parse_reactions(obj.get("interaction_info"));

    Some(MessageItem {
        id,
        local_id: None,
        chat_id,
        topic_id,
        sender_name,
        is_outgoing,
        text,
        entities,
        timestamp,
        delivery_state,
        is_read: false,
        is_edited,
        reply_to_message_id,
        reply_preview,
        media_kind: media.kind,
        media_file_id: media.preview_file_id,
        media_path: media.preview_path,
        media_width: media.width,
        media_height: media.height,
        media_file_name: media.file_name,
        media_size_bytes: media.size_bytes,
        download_file_id: media.download_file_id,
        download_path: media.download_path,
        reactions,
        media_minithumbnail: content.and_then(parse_minithumbnail),
    })
}

pub fn parse_sender_label(sender_id: Option<&Value>, is_outgoing: bool) -> String {
    if is_outgoing {
        return "You".to_string();
    }
    let Some(sender) = sender_id else {
        return "Unknown".to_string();
    };
    match sender.get("@type").and_then(Value::as_str) {
        Some("messageSenderUser") => sender
            .get("user_id")
            .and_then(json_i64)
            .map(|id| format!("User #{id}"))
            .unwrap_or_else(|| "User".to_string()),
        Some("messageSenderChat") => sender
            .get("chat_id")
            .and_then(json_i64)
            .map(|id| format!("Chat #{id}"))
            .unwrap_or_else(|| "Channel".to_string()),
        _ => "Unknown".to_string(),
    }
}

/// Returns `(order, is_pinned, is_archived, folder_ids)` where order/pinned belong to the Main
/// list, or to the Archive list when `is_archived` (TDLib keeps the two mutually exclusive).
pub fn extract_chat_positions(positions: Option<&Value>) -> (u64, bool, bool, Vec<i32>) {
    let (mut main_order, mut main_pinned) = (0u64, false);
    let (mut archive_order, mut archive_pinned) = (0u64, false);
    let mut folder_ids = Vec::new();
    let Some(arr) = positions.and_then(Value::as_array) else {
        return (0, false, false, folder_ids);
    };
    for pos in arr {
        let Some(list) = pos.get("list") else {
            continue;
        };
        let order = pos.get("order").and_then(json_u64).unwrap_or(0);
        let pinned = pos
            .get("is_pinned")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        match list.get("@type").and_then(Value::as_str) {
            Some("chatListMain") => {
                main_order = order;
                main_pinned = pinned;
            }
            Some("chatListArchive") => {
                archive_order = order;
                archive_pinned = pinned;
            }
            Some("chatListFolder") if order > 0 => {
                if let Some(fid) = list.get("chat_folder_id").and_then(json_i32) {
                    if !folder_ids.contains(&fid) {
                        folder_ids.push(fid);
                    }
                }
            }
            _ => {}
        }
    }
    if main_order == 0 && archive_order > 0 {
        (archive_order, archive_pinned, true, folder_ids)
    } else {
        (main_order, main_pinned && main_order > 0, false, folder_ids)
    }
}

/// `(use_default_mute_for, mute_for > 0)` from a `chatNotificationSettings` object.
pub fn parse_chat_mute(settings: Option<&Value>) -> (bool, bool) {
    let use_default = settings
        .and_then(|n| n.get("use_default_mute_for"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let muted = settings
        .and_then(|n| n.get("mute_for"))
        .and_then(Value::as_i64)
        .unwrap_or(0)
        > 0;
    (use_default, muted)
}

/// Short notification body from TDLib `PushMessageContent`; empty string means hidden preview.
pub fn parse_push_content_preview(content: Option<&Value>) -> String {
    let Some(c) = content else {
        return String::new();
    };
    match c.get("@type").and_then(Value::as_str).unwrap_or("") {
        "pushMessageContentHidden" => String::new(),
        "pushMessageContentText" => c
            .get("text")
            .and_then(Value::as_str)
            .map(single_line_preview)
            .unwrap_or_default(),
        "pushMessageContentPhoto" => "Photo".to_string(),
        "pushMessageContentVideo" => "Video".to_string(),
        "pushMessageContentAnimation" => "GIF".to_string(),
        "pushMessageContentVoiceNote" => "Voice message".to_string(),
        "pushMessageContentVideoNote" => "Video message".to_string(),
        "pushMessageContentAudio" => "Audio".to_string(),
        "pushMessageContentDocument" => "File".to_string(),
        "pushMessageContentSticker" => "Sticker".to_string(),
        _ => String::new(),
    }
}

pub fn parse_draft_text(draft: Option<&Value>) -> Option<String> {
    let content = draft?.get("content")?;
    if content.get("@type").and_then(Value::as_str) == Some("draftMessageContentText") {
        content
            .get("text")
            .and_then(|t| t.get("text"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from)
    } else {
        None
    }
}

pub fn parse_chat(obj: &Value) -> Option<ChatSummary> {
    let id = obj.get("id").and_then(json_i64)?;
    let title = obj
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Untitled")
        .to_string();
    let kind = match obj
        .get("type")
        .and_then(|t| t.get("@type"))
        .and_then(Value::as_str)
    {
        Some("chatTypePrivate") => ChatKind::Private {
            user_id: obj["type"].get("user_id").and_then(json_i64).unwrap_or(0),
        },
        Some("chatTypeBasicGroup") => ChatKind::BasicGroup {
            basic_group_id: obj["type"]
                .get("basic_group_id")
                .and_then(json_i64)
                .unwrap_or(0),
        },
        Some("chatTypeSupergroup") => {
            let sg_id = obj["type"]
                .get("supergroup_id")
                .and_then(json_i64)
                .unwrap_or(0);
            if obj["type"]
                .get("is_channel")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                ChatKind::Channel {
                    supergroup_id: sg_id,
                }
            } else {
                ChatKind::Supergroup {
                    supergroup_id: sg_id,
                }
            }
        }
        Some("chatTypeSecret") => ChatKind::Secret {
            user_id: obj["type"].get("user_id").and_then(json_i64).unwrap_or(0),
        },
        _ => ChatKind::Private { user_id: 0 },
    };
    let is_forum = obj
        .get("view_as_topics")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let unread_count = obj
        .get("unread_count")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let last_read_outbox_message_id = obj
        .get("last_read_outbox_message_id")
        .and_then(json_i64)
        .unwrap_or(0);
    // Scope default is resolved by `CoreState` (see `set_chat_mute`).
    let (use_default_mute, own_muted) = parse_chat_mute(obj.get("notification_settings"));
    let is_muted = !use_default_mute && own_muted;
    let (order, is_pinned, is_archived, folder_ids) =
        extract_chat_positions(obj.get("positions"));
    let (last_message_preview, last_message_timestamp) = obj
        .get("last_message")
        .map(|m| {
            let preview = m
                .get("content")
                .map(extract_chat_preview_text)
                .map(|s| single_line_preview(&s))
                .unwrap_or_default();
            let ts = m.get("date").and_then(json_i64).unwrap_or(0);
            (preview, ts)
        })
        .unwrap_or_default();
    let (avatar_file_id, avatar_path) = obj
        .get("photo")
        .and_then(|p| p.get("small"))
        .and_then(parse_file_info)
        .map(|(fid, path, _, _, _)| (Some(fid), path))
        .unwrap_or((None, None));
    let draft_text = parse_draft_text(obj.get("draft_message"));
    let status_subtitle = match &kind {
        ChatKind::Channel { .. } => "Channel".to_string(),
        ChatKind::BasicGroup { .. } | ChatKind::Supergroup { .. } => {
            if is_forum {
                "Forum group".to_string()
            } else {
                "Group".to_string()
            }
        }
        ChatKind::Secret { .. } => "Secret chat".to_string(),
        ChatKind::Private { .. } => String::new(),
    };

    Some(ChatSummary {
        id,
        title,
        kind,
        is_forum,
        last_message_preview,
        last_message_timestamp,
        unread_count,
        is_pinned,
        is_muted,
        is_archived,
        folder_ids,
        order,
        last_read_outbox_message_id,
        avatar_file_id,
        avatar_path,
        typing_status: None,
        status_subtitle,
        draft_text,
    })
}
