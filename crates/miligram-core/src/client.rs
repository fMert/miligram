// SPDX-License-Identifier: GPL-3.0-or-later

//! Headless Miligram client orchestrator.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tokio::runtime::{Handle, Runtime};
use tokio::sync::{broadcast, mpsc, oneshot, Notify};
use tracing::{debug, warn};

use crate::config::{ClientConfig, UserPreferences};
use crate::error::MiligramError;
use crate::models::{
    AuthState, ChatDetails, ChatKind, ChatSummary, CoreEvent, CoreSnapshot, ForumTopicSummary,
    GroupMemberItem, MessageDeliveryState, MessageItem, UserProfile,
};
use crate::state::{current_local_date, CoreState};
use crate::tdlib_ffi::{DynamicTdlib, TdTransport};
use crate::tdlib_json;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const SHUTDOWN_WAIT_TIMEOUT: Duration = Duration::from_secs(3);
const CHAT_LIST_COALESCE: Duration = Duration::from_millis(100);
const FETCH_CONCURRENCY: usize = 8;
/// Fixed `@extra` tags for fire-and-forget requests whose responses need special handling.
const EXTRA_GET_ME: &str = "mg-get-me";
const EXTRA_ME_FULL_INFO: &str = "mg-me-full-info";
const EXTRA_TDLIB_PARAMS: &str = "mg-tdlib-params";
const EXTRA_SCOPE_PRIVATE: &str = "mg-scope-private";
const EXTRA_SCOPE_GROUP: &str = "mg-scope-group";
const EXTRA_SCOPE_CHANNEL: &str = "mg-scope-channel";

fn tagged(mut payload: Value, tag: &str) -> Value {
    payload["@extra"] = Value::String(tag.to_string());
    payload
}

#[uniffi::export(callback_interface)]
pub trait CoreEventListener: Send + Sync {
    fn on_event(&self, event: CoreEvent);
}

enum RuntimeOwner {
    Owned(Runtime),
    Ambient(Handle),
}

impl RuntimeOwner {
    fn handle(&self) -> Handle {
        match self {
            Self::Owned(rt) => rt.handle().clone(),
            Self::Ambient(h) => h.clone(),
        }
    }
}

struct Inner {
    config: ClientConfig,
    transport: Arc<dyn TdTransport>,
    state: RwLock<CoreState>,
    events_tx: broadcast::Sender<CoreEvent>,
    listeners: RwLock<Vec<Arc<dyn CoreEventListener>>>,
    pending: Mutex<HashMap<String, oneshot::Sender<Value>>>,
    client_id: AtomicI32,
    next_extra: AtomicU64,
    started: AtomicBool,
    shutdown_flag: AtomicBool,
    closed_notify: Notify,
    chats_dirty: AtomicBool,
    chats_notify: Notify,
}

impl Inner {
    /// Request a coalesced `ChatListUpdated`; the emitter task spawned in `start()` sends it.
    fn mark_chats_dirty(&self) {
        if !self.chats_dirty.swap(true, Ordering::SeqCst) {
            self.chats_notify.notify_one();
        }
    }

    fn emit(&self, event: CoreEvent) {
        let _ = self.events_tx.send(event.clone());
        let listeners = self.listeners.read().expect("listeners lock").clone();
        for listener in listeners {
            listener.on_event(event.clone());
        }
    }

    fn send_raw(&self, mut payload: Value) -> Result<(String, oneshot::Receiver<Value>), MiligramError> {
        let client_id = self.client_id.load(Ordering::SeqCst);
        if client_id == 0 {
            return Err(MiligramError::NotStarted);
        }
        let extra = format!("mg-{}", self.next_extra.fetch_add(1, Ordering::Relaxed));
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("@extra".to_string(), Value::String(extra.clone()));
        }
        let (tx, rx) = oneshot::channel();
        let serialized = serde_json::to_string(&payload).map_err(|e| MiligramError::Serialization {
            detail: e.to_string(),
        })?;
        self.pending
            .lock()
            .expect("pending lock")
            .insert(extra.clone(), tx);
        self.transport.send(client_id, &serialized);
        Ok((extra, rx))
    }

    /// Turn user-typed Markdown into a TDLib `formattedText` via synchronous `parseMarkdown`;
    /// falls back to plain text when TDLib can't parse it.
    fn formatted_text(&self, text: &str) -> Value {
        serde_json::to_string(&tdlib_json::build_parse_markdown(text))
            .ok()
            .and_then(|req| self.transport.execute(&req))
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .filter(|v| v.get("@type").and_then(Value::as_str) == Some("formattedText"))
            .unwrap_or_else(|| tdlib_json::plain_formatted_text(text))
    }

    fn send_fire_and_forget(&self, payload: Value) -> Result<(), MiligramError> {
        let client_id = self.client_id.load(Ordering::SeqCst);
        if client_id == 0 {
            return Err(MiligramError::NotStarted);
        }
        let serialized = serde_json::to_string(&payload).map_err(|e| MiligramError::Serialization {
            detail: e.to_string(),
        })?;
        self.transport.send(client_id, &serialized);
        Ok(())
    }

    async fn request(&self, payload: Value) -> Result<Value, MiligramError> {
        if self.shutdown_flag.load(Ordering::SeqCst) {
            return Err(MiligramError::Shutdown);
        }
        let (extra, rx) = self.send_raw(payload)?;
        let resp = match tokio::time::timeout(REQUEST_TIMEOUT, rx).await {
            Ok(r) => r.map_err(|_| MiligramError::Shutdown)?,
            Err(_) => {
                self.pending.lock().expect("pending lock").remove(&extra);
                return Err(MiligramError::TdlibError {
                    code: 408,
                    message: "Timed out waiting for TDLib response".to_string(),
                });
            }
        };

        if resp.get("@type").and_then(Value::as_str) == Some("error") {
            let code = resp.get("code").and_then(Value::as_i64).unwrap_or(-1) as i32;
            let message = resp
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Unknown TDLib error")
                .to_string();
            return Err(MiligramError::TdlibError { code, message });
        }
        Ok(resp)
    }

    async fn fetch_user(&self, user_id: i64) -> Option<UserProfile> {
        let val = self
            .request(tdlib_json::build_get_user(user_id))
            .await
            .ok()?;
        let profile = tdlib_json::parse_user_profile(&val)?;
        let (_, _, fid) = self
            .state
            .write()
            .expect("state lock")
            .upsert_user(profile.clone());
        if let Some(fid) = fid {
            let _ = self.send_fire_and_forget(tdlib_json::build_download_file(fid, 1));
        }
        Some(profile)
    }

    fn handle_incoming_json(&self, raw: &str) {
        let val: Value = match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(err) => {
                warn!("Failed to parse TDLib JSON: {err}");
                return;
            }
        };

        let extra = val.get("@extra").and_then(Value::as_str);
        if let Some(extra) = extra {
            if let Some(tx) = self.pending.lock().expect("pending lock").remove(extra) {
                let _ = tx.send(val.clone());
                return;
            }
        }

        let Some(ty) = val.get("@type").and_then(Value::as_str) else {
            return;
        };

        match ty {
            "updateAuthorizationState" => {
                if let Some(auth_obj) = val.get("authorization_state") {
                    if let Some(new_state) = tdlib_json::parse_auth_state(auth_obj) {
                        debug!("TDLib auth state -> {:?}", new_state);
                        let should_send_params = new_state == AuthState::WaitTdlibParameters;
                        let is_ready = new_state == AuthState::Ready;
                        let is_closed = new_state == AuthState::Closed;

                        {
                            let mut st = self.state.write().expect("state lock");
                            st.auth_state = new_state.clone();
                        }
                        self.emit(CoreEvent::AuthStateChanged { state: new_state });

                        if should_send_params {
                            let params = tagged(
                                tdlib_json::build_set_tdlib_parameters(&self.config),
                                EXTRA_TDLIB_PARAMS,
                            );
                            if let Err(err) = self.send_fire_and_forget(params) {
                                self.emit(CoreEvent::ErrorOccurred {
                                    message: err.to_string(),
                                });
                            }
                            let _ = self.send_fire_and_forget(
                                tdlib_json::build_set_option_integer("notification_group_count_max", 25),
                            );
                            let _ = self.send_fire_and_forget(
                                tdlib_json::build_set_option_integer("notification_group_size_max", 10),
                            );
                        }
                        if is_ready {
                            let _ = self
                                .send_fire_and_forget(tagged(tdlib_json::build_get_me(), EXTRA_GET_ME));
                            for (scope_ty, tag) in [
                                ("notificationSettingsScopePrivateChats", EXTRA_SCOPE_PRIVATE),
                                ("notificationSettingsScopeGroupChats", EXTRA_SCOPE_GROUP),
                                ("notificationSettingsScopeChannelChats", EXTRA_SCOPE_CHANNEL),
                            ] {
                                let _ = self.send_fire_and_forget(tagged(
                                    tdlib_json::build_get_scope_notification_settings(scope_ty),
                                    tag,
                                ));
                            }
                        }
                        if is_closed {
                            self.closed_notify.notify_waiters();
                        }
                    }
                }
            }
            "updateConnectionState" => {
                let state = val
                    .get("state")
                    .and_then(|s| s.get("@type"))
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown")
                    .trim_start_matches("connectionState")
                    .to_string();
                {
                    let mut st = self.state.write().expect("state lock");
                    st.connection_state = state.clone();
                }
                self.emit(CoreEvent::ConnectionStateChanged { state });
            }
            "updateChatFolders" => {
                let folders = tdlib_json::parse_chat_folders(&val);
                {
                    let mut st = self.state.write().expect("state lock");
                    st.folders = folders.clone();
                }
                self.emit(CoreEvent::FoldersUpdated { folders });
            }
            "updateNewChat" | "chat" => {
                let chat_obj = if ty == "updateNewChat" {
                    val.get("chat")
                } else {
                    Some(&val)
                };
                if let Some(chat) = chat_obj.and_then(tdlib_json::parse_chat) {
                    let (use_default, own_muted) = tdlib_json::parse_chat_mute(
                        chat_obj.and_then(|c| c.get("notification_settings")),
                    );
                    let need_avatar = {
                        let mut st = self.state.write().expect("state lock");
                        let chat_id = chat.id;
                        let fid = st.upsert_chat(chat);
                        st.set_chat_mute(chat_id, use_default, own_muted);
                        fid
                    };
                    if let Some(fid) = need_avatar {
                        let _ = self.send_fire_and_forget(tdlib_json::build_download_file(fid, 1));
                    }
                    self.mark_chats_dirty();
                }
            }
            "updateChatPosition" => {
                if let (Some(chat_id), Some(pos)) = (
                    val.get("chat_id").and_then(tdlib_json::json_i64),
                    val.get("position"),
                ) {
                    if let Some(list) = pos.get("list") {
                        let list_ty = list.get("@type").and_then(Value::as_str).unwrap_or("");
                        let folder_id = list.get("chat_folder_id").and_then(tdlib_json::json_i32);
                        let order = pos.get("order").and_then(tdlib_json::json_u64).unwrap_or(0);
                        let is_pinned = pos
                            .get("is_pinned")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        self.state
                            .write()
                            .expect("state lock")
                            .update_chat_position(chat_id, list_ty, folder_id, order, is_pinned);
                        self.mark_chats_dirty();
                    }
                }
            }
            "updateChatLastMessage" => {
                if let Some(chat_id) = val.get("chat_id").and_then(tdlib_json::json_i64) {
                    let last_msg = val.get("last_message");
                    let preview = last_msg
                        .and_then(|m| m.get("content"))
                        .map(tdlib_json::extract_chat_preview_text);
                    let ts = last_msg
                        .and_then(|m| m.get("date"))
                        .and_then(tdlib_json::json_i64)
                        .unwrap_or(0);
                    let positions = val.get("positions").and_then(Value::as_array);
                    {
                        let mut st = self.state.write().expect("state lock");
                        if let Some(arr) = positions {
                            for pos in arr {
                                if let Some(list) = pos.get("list") {
                                    let list_ty =
                                        list.get("@type").and_then(Value::as_str).unwrap_or("");
                                    let folder_id =
                                        list.get("chat_folder_id").and_then(tdlib_json::json_i32);
                                    let order =
                                        pos.get("order").and_then(tdlib_json::json_u64).unwrap_or(0);
                                    let is_pinned = pos
                                        .get("is_pinned")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false);
                                    st.update_chat_position(
                                        chat_id, list_ty, folder_id, order, is_pinned,
                                    );
                                }
                            }
                        }
                        if let Some(p) = preview {
                            st.update_chat_last_message(chat_id, p, ts);
                        }
                    }
                    self.mark_chats_dirty();
                }
            }
            "updateChatReadInbox" => {
                if let Some(chat_id) = val.get("chat_id").and_then(tdlib_json::json_i64) {
                    let unread_count = val
                        .get("unread_count")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as u32;
                    self.state
                        .write()
                        .expect("state lock")
                        .update_chat_unread_count(chat_id, unread_count);
                    self.mark_chats_dirty();
                }
            }
            "updateChatReadOutbox" => {
                if let (Some(chat_id), Some(last_read)) = (
                    val.get("chat_id").and_then(tdlib_json::json_i64),
                    val.get("last_read_outbox_message_id")
                        .and_then(tdlib_json::json_i64),
                ) {
                    let updated_msgs = {
                        let mut st = self.state.write().expect("state lock");
                        if st.update_chat_read_outbox(chat_id, last_read) {
                            Some(st.messages_for_chat(chat_id))
                        } else {
                            None
                        }
                    };
                    if let Some(messages) = updated_msgs {
                        self.emit(CoreEvent::MessagesUpdated { chat_id, messages });
                    }
                }
            }
            "updateChatNotificationSettings" => {
                if let Some(chat_id) = val.get("chat_id").and_then(tdlib_json::json_i64) {
                    let (use_default, own_muted) =
                        tdlib_json::parse_chat_mute(val.get("notification_settings"));
                    self.state
                        .write()
                        .expect("state lock")
                        .set_chat_mute(chat_id, use_default, own_muted);
                    self.mark_chats_dirty();
                }
            }
            "updateScopeNotificationSettings" => {
                let scope = match val
                    .get("scope")
                    .and_then(|s| s.get("@type"))
                    .and_then(Value::as_str)
                {
                    Some("notificationSettingsScopePrivateChats") => 0,
                    Some("notificationSettingsScopeGroupChats") => 1,
                    Some("notificationSettingsScopeChannelChats") => 2,
                    _ => return,
                };
                let muted = val
                    .get("notification_settings")
                    .and_then(|n| n.get("mute_for"))
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    > 0;
                if self.state.write().expect("state lock").set_scope_mute(scope, muted) {
                    self.mark_chats_dirty();
                }
            }
            "scopeNotificationSettings" => {
                let scope = match extra {
                    Some(EXTRA_SCOPE_PRIVATE) => 0,
                    Some(EXTRA_SCOPE_GROUP) => 1,
                    Some(EXTRA_SCOPE_CHANNEL) => 2,
                    _ => return,
                };
                let muted = val
                    .get("mute_for")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    > 0;
                if self.state.write().expect("state lock").set_scope_mute(scope, muted) {
                    self.mark_chats_dirty();
                }
            }
            "updateNotificationGroup" => {
                let Some(chat_id) = val.get("chat_id").and_then(tdlib_json::json_i64) else {
                    return;
                };
                let total_count = val.get("total_count").and_then(Value::as_i64).unwrap_or(0);
                if total_count <= 0 {
                    self.emit(CoreEvent::NotificationCleared { chat_id });
                    return;
                }
                let group_type = val
                    .get("type")
                    .and_then(|t| t.get("@type"))
                    .and_then(Value::as_str);
                let Some(added) = val.get("added_notifications").and_then(Value::as_array) else {
                    return;
                };
                // Pick the latest non-silent notification in the batch; TDLib already filters
                // muted chats, muted scopes, archived chats, and muted forum topics.
                let latest = added.iter().rev().find(|n| {
                    !n.get("is_silent").and_then(Value::as_bool).unwrap_or(false)
                });
                let Some(notif) = latest else {
                    return;
                };
                let Some(ntype) = notif.get("type") else {
                    return;
                };
                let ntype_tag = ntype.get("@type").and_then(Value::as_str).unwrap_or("");
                let (chat_title, chat_is_muted, sender_name, preview) = {
                    let st = self.state.read().expect("state lock");
                    let chat = st.chats.get(&chat_id);
                    let chat_title = chat.map(|c| c.title.clone()).unwrap_or_default();
                    let chat_is_muted = chat.is_some_and(|c| c.is_muted);
                    match ntype_tag {
                        "notificationTypeNewMessage" => {
                            let Some(msg_obj) = ntype.get("message") else {
                                return;
                            };
                            if msg_obj
                                .get("is_outgoing")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                            {
                                return;
                            }
                            let show_preview = ntype
                                .get("show_preview")
                                .and_then(Value::as_bool)
                                .unwrap_or(true);
                            let raw_sender =
                                tdlib_json::parse_sender_label(msg_obj.get("sender_id"), false);
                            let sender = if let Some(uid) = raw_sender
                                .strip_prefix("User #")
                                .and_then(|s| s.parse::<i64>().ok())
                            {
                                st.users
                                    .get(&uid)
                                    .map(|u| u.display_name.clone())
                                    .unwrap_or(raw_sender)
                            } else if let Some(cid) = raw_sender
                                .strip_prefix("Chat #")
                                .and_then(|s| s.parse::<i64>().ok())
                            {
                                st.chats
                                    .get(&cid)
                                    .map(|c| c.title.clone())
                                    .unwrap_or(raw_sender)
                            } else {
                                raw_sender
                            };
                            let preview = if show_preview {
                                msg_obj
                                    .get("content")
                                    .map(tdlib_json::extract_chat_preview_text)
                                    .unwrap_or_default()
                            } else {
                                String::new()
                            };
                            (chat_title, chat_is_muted, sender, preview)
                        }
                        "notificationTypeNewPushMessage" => {
                            if ntype
                                .get("is_outgoing")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                            {
                                return;
                            }
                            let sender = ntype
                                .get("sender_name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let preview =
                                tdlib_json::parse_push_content_preview(ntype.get("content"));
                            (chat_title, chat_is_muted, sender, preview)
                        }
                        _ => return,
                    }
                };
                // Belt-and-suspenders: never alert for ordinary messages in a chat CoreState knows is muted
                // (mentions/replies arrive in `notificationGroupTypeMentions` and remain allowed).
                if group_type == Some("notificationGroupTypeMessages") && chat_is_muted {
                    return;
                }
                let title = if chat_title.is_empty() {
                    sender_name.clone()
                } else {
                    chat_title
                };
                let body = if !preview.is_empty()
                    && !sender_name.is_empty()
                    && sender_name != title
                {
                    format!("{sender_name}: {preview}")
                } else {
                    preview
                };
                self.emit(CoreEvent::NotificationReceived {
                    chat_id,
                    title,
                    body,
                });
            }
            "updateChatDraftMessage" => {
                if let Some(chat_id) = val.get("chat_id").and_then(tdlib_json::json_i64) {
                    let draft = tdlib_json::parse_draft_text(val.get("draft_message"));
                    self.state
                        .write()
                        .expect("state lock")
                        .update_chat_draft(chat_id, draft);
                    self.mark_chats_dirty();
                }
            }
            "updateChatAction" => {
                if let (Some(chat_id), Some(action)) = (
                    val.get("chat_id").and_then(tdlib_json::json_i64),
                    val.get("action"),
                ) {
                    let status = tdlib_json::parse_chat_action(action).map(|act| {
                        let sender_uid = val
                            .get("sender_id")
                            .and_then(|s| s.get("user_id"))
                            .and_then(tdlib_json::json_i64);
                        let st = self.state.read().expect("state lock");
                        if let Some(name) = sender_uid
                            .and_then(|u| st.users.get(&u))
                            .map(|u| &u.first_name)
                        {
                            if !name.is_empty() {
                                return format!("{name} {act}");
                            }
                        }
                        act.to_string()
                    });
                    self.state
                        .write()
                        .expect("state lock")
                        .update_chat_typing(chat_id, status.clone());
                    self.emit(CoreEvent::TypingUpdated { chat_id, status });
                    self.mark_chats_dirty();
                }
            }
            "updateUserStatus" => {
                if let Some(uid) = val.get("user_id").and_then(tdlib_json::json_i64) {
                    let status_text = tdlib_json::parse_user_status(val.get("status"));
                    let changed = self
                        .state
                        .write()
                        .expect("state lock")
                        .update_user_status(uid, status_text);
                    if changed {
                        self.mark_chats_dirty();
                    }
                }
            }
            "updateUserFullInfo" => {
                if let (Some(uid), Some(info)) = (
                    val.get("user_id").and_then(tdlib_json::json_i64),
                    val.get("user_full_info"),
                ) {
                    let bio = info
                        .get("bio")
                        .and_then(|b| b.get("text"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let (cy, cm, cd) = current_local_date();
                    let birthday = tdlib_json::parse_birthdate(info.get("birthdate"), cy, cm, cd);
                    let me_out = self
                        .state
                        .write()
                        .expect("state lock")
                        .update_user_full_info(uid, bio, birthday);
                    if let Some(profile) = me_out {
                        self.emit(CoreEvent::ProfileUpdated { profile });
                    }
                }
            }
            "updateUser" | "user" => {
                let user_obj = if ty == "updateUser" {
                    val.get("user")
                } else {
                    Some(&val)
                };
                if let Some(profile) = user_obj.and_then(tdlib_json::parse_user_profile) {
                    let is_me_response = ty == "user" && extra == Some(EXTRA_GET_ME);
                    let me_uid = profile.id;
                    let (updates, chat_changed, need_avatar, me_out) = {
                        let mut st = self.state.write().expect("state lock");
                        if is_me_response {
                            st.me = Some(profile.clone());
                        }
                        let (affected, chat_changed, fid) = st.upsert_user(profile);
                        let msg_updates: Vec<(i64, Vec<MessageItem>)> = affected
                            .into_iter()
                            .map(|cid| (cid, st.messages_for_chat(cid)))
                            .collect();
                        let me_out = if is_me_response { st.me.clone() } else { None };
                        (msg_updates, chat_changed, fid, me_out)
                    };
                    if is_me_response {
                        // Fetch full info immediately so `me.birthday` and `me.bio` are populated.
                        let _ = self.send_fire_and_forget(tagged(
                            tdlib_json::build_get_user_full_info(me_uid),
                            EXTRA_ME_FULL_INFO,
                        ));
                    }
                    if let Some(fid) = need_avatar {
                        let _ = self.send_fire_and_forget(tdlib_json::build_download_file(fid, 1));
                    }
                    if let Some(me) = me_out {
                        self.emit(CoreEvent::ProfileUpdated { profile: me });
                    }
                    if chat_changed {
                        self.mark_chats_dirty();
                    }
                    for (chat_id, messages) in updates {
                        self.emit(CoreEvent::MessagesUpdated { chat_id, messages });
                    }
                }
            }
            "userFullInfo" if extra == Some(EXTRA_ME_FULL_INFO) => {
                let me_id = self.state.read().expect("state lock").me.as_ref().map(|u| u.id);
                if let Some(uid) = me_id {
                    let bio = val
                        .get("bio")
                        .and_then(|b| b.get("text"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let (cy, cm, cd) = current_local_date();
                    let birthday = tdlib_json::parse_birthdate(val.get("birthdate"), cy, cm, cd);
                    let me_out = self
                        .state
                        .write()
                        .expect("state lock")
                        .update_user_full_info(uid, bio, birthday);
                    if let Some(profile) = me_out {
                        self.emit(CoreEvent::ProfileUpdated { profile });
                    }
                }
            }
            "updateFile" => {
                if let Some((file_id, local_path, is_downloading, downloaded_bytes, total_bytes)) =
                    val.get("file").and_then(tdlib_json::parse_file_info)
                {
                    // Avoid flooding frontends with intermediate chunk progress for background
                    // avatar/thumbnail downloads; emit when finished or for manual downloads.
                    let is_manual = self
                        .state
                        .read()
                        .expect("state lock")
                        .manual_downloads
                        .contains(&file_id);
                    if local_path.is_some() || is_manual {
                        self.emit(CoreEvent::FileUpdated {
                            file_id,
                            local_path: local_path.clone(),
                            is_downloading,
                            downloaded_bytes,
                            total_bytes,
                        });
                    }
                    if let Some(path) = local_path {
                        let (chats_changed, msg_updates, me_out) = {
                            let mut st = self.state.write().expect("state lock");
                            let (chats_changed, affected, me_changed) =
                                st.update_file_path(file_id, path);
                            let msg_updates: Vec<(i64, Vec<MessageItem>)> = affected
                                .into_iter()
                                .map(|cid| (cid, st.messages_for_chat(cid)))
                                .collect();
                            let me_out = if me_changed { st.me.clone() } else { None };
                            (chats_changed, msg_updates, me_out)
                        };
                        if let Some(profile) = me_out {
                            self.emit(CoreEvent::ProfileUpdated { profile });
                        }
                        if chats_changed {
                            self.mark_chats_dirty();
                        }
                        for (chat_id, messages) in msg_updates {
                            self.emit(CoreEvent::MessagesUpdated { chat_id, messages });
                        }
                    }
                }
            }
            "updateNewMessage" => {
                if let Some(message) = val.get("message").and_then(tdlib_json::parse_message) {
                    let chat_id = message.chat_id;
                    let preview = val
                        .get("message")
                        .and_then(|m| m.get("content"))
                        .map(tdlib_json::extract_chat_preview_text)
                        .unwrap_or_else(|| message.text.clone());
                    let (updated, missing_uid, auto_dl, resolved_msg) = {
                        let mut st = self.state.write().expect("state lock");
                        st.update_chat_last_message(chat_id, preview, message.timestamp);
                        st.update_chat_typing(chat_id, None);
                        let msg_id = message.id;
                        let (list, uid, fid) = st.upsert_message(message.clone());
                        let resolved = list
                            .iter()
                            .find(|m| m.id == msg_id)
                            .cloned()
                            .unwrap_or(message);
                        (list, uid, fid, resolved)
                    };
                    if let Some(uid) = missing_uid {
                        let _ = self.send_fire_and_forget(tdlib_json::build_get_user(uid));
                    }
                    if let Some(fid) = auto_dl {
                        let _ = self.send_fire_and_forget(tdlib_json::build_download_file(fid, 1));
                    }
                    self.emit(CoreEvent::MessageReceived {
                        message: resolved_msg,
                    });
                    self.emit(CoreEvent::MessagesUpdated {
                        chat_id,
                        messages: updated,
                    });
                }
            }
            "updateMessageContent" => {
                if let (Some(chat_id), Some(msg_id), Some(content)) = (
                    val.get("chat_id").and_then(tdlib_json::json_i64),
                    val.get("message_id").and_then(tdlib_json::json_i64),
                    val.get("new_content"),
                ) {
                    let (new_text, new_entities) =
                        tdlib_json::extract_message_body_and_entities(content);
                    let updated = {
                        let mut st = self.state.write().expect("state lock");
                        st.update_message_content(chat_id, msg_id, new_text, new_entities, false)
                    };
                    if let Some(messages) = updated {
                        self.emit(CoreEvent::MessagesUpdated { chat_id, messages });
                    }
                }
            }
            "updateMessageEdited" => {
                if let (Some(chat_id), Some(msg_id)) = (
                    val.get("chat_id").and_then(tdlib_json::json_i64),
                    val.get("message_id").and_then(tdlib_json::json_i64),
                ) {
                    let updated = {
                        let mut st = self.state.write().expect("state lock");
                        if let Some(msgs) = st.messages_by_chat.get_mut(&chat_id) {
                            if let Some(m) = msgs.iter_mut().find(|m| m.id == msg_id) {
                                m.is_edited = true;
                                Some(msgs.clone())
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    };
                    if let Some(messages) = updated {
                        self.emit(CoreEvent::MessagesUpdated { chat_id, messages });
                    }
                }
            }
            "updateMessageInteractionInfo" => {
                if let (Some(chat_id), Some(msg_id)) = (
                    val.get("chat_id").and_then(tdlib_json::json_i64),
                    val.get("message_id").and_then(tdlib_json::json_i64),
                ) {
                    let reactions = tdlib_json::parse_reactions(val.get("interaction_info"));
                    let updated = {
                        let mut st = self.state.write().expect("state lock");
                        st.update_message_reactions(chat_id, msg_id, reactions)
                    };
                    if let Some(messages) = updated {
                        self.emit(CoreEvent::MessagesUpdated { chat_id, messages });
                    }
                }
            }
            "updateMessageSendSucceeded" => {
                if let (Some(old_id), Some(message)) = (
                    val.get("old_message_id").and_then(tdlib_json::json_i64),
                    val.get("message").and_then(tdlib_json::parse_message),
                ) {
                    let chat_id = message.chat_id;
                    let updated = {
                        let mut st = self.state.write().expect("state lock");
                        st.reconcile_send_succeeded(old_id, message)
                    };
                    self.emit(CoreEvent::MessagesUpdated {
                        chat_id,
                        messages: updated,
                    });
                }
            }
            "updateMessageSendFailed" => {
                if let (Some(old_id), Some(mut message)) = (
                    val.get("old_message_id").and_then(tdlib_json::json_i64),
                    val.get("message").and_then(tdlib_json::parse_message),
                ) {
                    if let Some(reason) = val
                        .get("error")
                        .and_then(|e| e.get("message"))
                        .and_then(Value::as_str)
                    {
                        message.delivery_state = MessageDeliveryState::Failed {
                            reason: reason.to_string(),
                        };
                    }
                    let chat_id = message.chat_id;
                    let updated = {
                        let mut st = self.state.write().expect("state lock");
                        st.reconcile_send_succeeded(old_id, message)
                    };
                    self.emit(CoreEvent::MessagesUpdated {
                        chat_id,
                        messages: updated,
                    });
                }
            }
            "updateDeleteMessages" => {
                // `from_cache` = TDLib merely unloaded them from memory; keep them in the UI.
                let flag = |k: &str| val.get(k).and_then(Value::as_bool).unwrap_or(false);
                if flag("from_cache") || !flag("is_permanent") {
                    return;
                }
                if let Some(chat_id) = val.get("chat_id").and_then(tdlib_json::json_i64) {
                    let ids: Vec<i64> = val
                        .get("message_ids")
                        .and_then(Value::as_array)
                        .map(|arr| arr.iter().filter_map(tdlib_json::json_i64).collect())
                        .unwrap_or_default();
                    if !ids.is_empty() {
                        let updated = {
                            let mut st = self.state.write().expect("state lock");
                            st.remove_messages(chat_id, &ids)
                        };
                        self.emit(CoreEvent::MessagesUpdated {
                            chat_id,
                            messages: updated,
                        });
                    }
                }
            }
            "error" => {
                let msg = val
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("TDLib error")
                    .to_string();
                // Errors of untracked fire-and-forget calls (getUser, downloadFile, ...) aren't
                // user-actionable; only surface the ones we tagged as important.
                if extra == Some(EXTRA_TDLIB_PARAMS) {
                    self.emit(CoreEvent::ErrorOccurred { message: msg });
                } else {
                    warn!("TDLib error for {:?}: {msg}", extra);
                }
            }
            _ => {}
        }
    }
}

#[derive(uniffi::Object)]
pub struct MiligramClient {
    inner: Arc<Inner>,
    runtime: RuntimeOwner,
    receive_thread: Mutex<Option<JoinHandle<()>>>,
}

impl MiligramClient {
    pub fn with_transport(
        config: ClientConfig,
        transport: Arc<dyn TdTransport>,
    ) -> Result<Arc<Self>, MiligramError> {
        config.validate()?;

        let runtime = match Handle::try_current() {
            Ok(h) => RuntimeOwner::Ambient(h),
            Err(_) => {
                let rt = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .thread_name("miligram-tokio")
                    .build()
                    .map_err(|e| MiligramError::Io {
                        detail: format!("Failed to build tokio runtime: {e}"),
                    })?;
                RuntimeOwner::Owned(rt)
            }
        };

        let (events_tx, _) = broadcast::channel(512);
        let inner = Arc::new(Inner {
            config,
            transport,
            state: RwLock::new(CoreState::new(true)),
            events_tx,
            listeners: RwLock::new(Vec::new()),
            pending: Mutex::new(HashMap::new()),
            client_id: AtomicI32::new(0),
            next_extra: AtomicU64::new(1),
            started: AtomicBool::new(false),
            shutdown_flag: AtomicBool::new(false),
            closed_notify: Notify::new(),
            chats_dirty: AtomicBool::new(false),
            chats_notify: Notify::new(),
        });

        Ok(Arc::new(Self {
            inner,
            runtime,
            receive_thread: Mutex::new(None),
        }))
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<CoreEvent> {
        self.inner.events_tx.subscribe()
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl MiligramClient {
    #[uniffi::constructor]
    pub fn new(config: ClientConfig) -> Result<Arc<Self>, MiligramError> {
        config.validate()?;
        let tdlib = DynamicTdlib::load(config.tdjson_library_path.as_deref())?;
        Self::with_transport(config, tdlib)
    }

    pub fn start(&self) -> Result<(), MiligramError> {
        if self
            .inner
            .started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Ok(());
        }

        if let Ok(log_req) = serde_json::to_string(&tdlib_json::build_set_log_verbosity_level(1)) {
            let _ = self.inner.transport.execute(&log_req);
        }

        let client_id = self.inner.transport.create_client_id();
        self.inner.client_id.store(client_id, Ordering::SeqCst);

        let (raw_tx, mut raw_rx) = mpsc::unbounded_channel::<String>();

        let inner_dispatch = Arc::clone(&self.inner);
        self.runtime.handle().spawn(async move {
            while let Some(raw) = raw_rx.recv().await {
                inner_dispatch.handle_incoming_json(&raw);
            }
        });

        let inner_chats = Arc::clone(&self.inner);
        self.runtime.handle().spawn(async move {
            loop {
                inner_chats.chats_notify.notified().await;
                // ponytail: trailing-edge coalescing, at most one full ChatListUpdated per 100ms;
                // send per-chat deltas if even that is too heavy for huge lists.
                tokio::time::sleep(CHAT_LIST_COALESCE).await;
                if inner_chats.shutdown_flag.load(Ordering::SeqCst) {
                    break;
                }
                // Clear before reading state so a concurrent update re-arms the next flush.
                inner_chats.chats_dirty.store(false, Ordering::SeqCst);
                let chats = inner_chats.state.read().expect("state lock").sorted_chats();
                inner_chats.emit(CoreEvent::ChatListUpdated { chats });
            }
        });

        let inner_recv = Arc::clone(&self.inner);
        let handle = std::thread::Builder::new()
            .name("miligram-td-receive".to_string())
            .spawn(move || loop {
                if let Some(raw) = inner_recv.transport.receive(0.25) {
                    if raw_tx.send(raw).is_err() {
                        break;
                    }
                }
                if inner_recv.shutdown_flag.load(Ordering::SeqCst) {
                    let is_closed = inner_recv
                        .state
                        .read()
                        .expect("state lock")
                        .auth_state
                        == AuthState::Closed;
                    if is_closed {
                        break;
                    }
                }
            })
            .map_err(|e| MiligramError::Io {
                detail: format!("Failed to spawn TDLib receive thread: {e}"),
            })?;

        *self.receive_thread.lock().expect("thread lock") = Some(handle);

        // Enable TDLib's built-in notification engine before auth completes so TDLib
        // evaluates per-chat/scope/topic/archive mute rules and silent flags natively.
        let _ = self.inner.send_fire_and_forget(
            tdlib_json::build_set_option_integer("notification_group_count_max", 25),
        );
        let _ = self.inner.send_fire_and_forget(
            tdlib_json::build_set_option_integer("notification_group_size_max", 10),
        );
        self.inner
            .send_fire_and_forget(tdlib_json::build_get_authorization_state())?;
        Ok(())
    }

    pub fn snapshot(&self) -> CoreSnapshot {
        self.inner.state.read().expect("state lock").snapshot()
    }

    pub fn chats_for_folder(&self, folder_id: Option<i32>, archived: bool) -> Vec<ChatSummary> {
        self.inner
            .state
            .read()
            .expect("state lock")
            .chats_for_folder(folder_id, archived)
    }

    pub fn messages_for_chat(&self, chat_id: i64) -> Vec<MessageItem> {
        self.inner
            .state
            .read()
            .expect("state lock")
            .messages_for_chat(chat_id)
    }

    pub fn messages_for_topic(&self, chat_id: i64, topic_id: i32) -> Vec<MessageItem> {
        self.inner
            .state
            .read()
            .expect("state lock")
            .messages_for_topic(chat_id, topic_id)
    }

    pub fn preferences(&self) -> UserPreferences {
        self.inner
            .state
            .read()
            .expect("state lock")
            .preferences
            .clone()
    }

    pub fn update_preferences(&self, prefs: UserPreferences) {
        self.inner.state.write().expect("state lock").preferences = prefs;
        self.inner.mark_chats_dirty();
    }

    pub fn register_event_listener(&self, listener: Box<dyn CoreEventListener>) {
        self.inner
            .listeners
            .write()
            .expect("listeners lock")
            .push(Arc::from(listener));
    }

    // ---- Auth ----

    pub async fn submit_phone_number(&self, phone_number: String) -> Result<(), MiligramError> {
        let trimmed = phone_number.trim();
        if trimmed.is_empty() {
            return Err(MiligramError::TdlibError {
                code: 400,
                message: "Phone number must not be empty".to_string(),
            });
        }
        self.inner
            .request(tdlib_json::build_set_authentication_phone_number(trimmed))
            .await?;
        Ok(())
    }

    pub async fn request_qr_code_authentication(&self) -> Result<(), MiligramError> {
        let current = self
            .inner
            .state
            .read()
            .expect("state lock")
            .auth_state
            .clone();
        if current != AuthState::WaitPhoneNumber {
            return Err(MiligramError::InvalidState {
                expected: AuthState::WaitPhoneNumber.as_label().to_string(),
                actual: current.as_label().to_string(),
            });
        }
        self.inner
            .request(tdlib_json::build_request_qr_code_authentication())
            .await?;
        Ok(())
    }

    pub async fn submit_auth_code(&self, code: String) -> Result<(), MiligramError> {
        let trimmed = code.trim();
        if trimmed.is_empty() {
            return Err(MiligramError::TdlibError {
                code: 400,
                message: "Authentication code must not be empty".to_string(),
            });
        }
        self.inner
            .request(tdlib_json::build_check_authentication_code(trimmed))
            .await?;
        Ok(())
    }

    pub async fn submit_password(&self, password: String) -> Result<(), MiligramError> {
        self.inner
            .request(tdlib_json::build_check_authentication_password(&password))
            .await?;
        Ok(())
    }

    // ---- Profile, Chat Details (Members, Birthday, Media Counts), Forum Topics ----

    pub async fn get_me(&self) -> Result<UserProfile, MiligramError> {
        let resp = self.inner.request(tdlib_json::build_get_me()).await?;
        let mut profile =
            tdlib_json::parse_user_profile(&resp).ok_or_else(|| MiligramError::Serialization {
                detail: "Unexpected getMe response".to_string(),
            })?;
        if let Ok(full) = self
            .inner
            .request(tdlib_json::build_get_user_full_info(profile.id))
            .await
        {
            profile.bio = full
                .get("bio")
                .and_then(|b| b.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let (cy, cm, cd) = current_local_date();
            profile.birthday = tdlib_json::parse_birthdate(full.get("birthdate"), cy, cm, cd);
        }
        let need_avatar = {
            let mut st = self.inner.state.write().expect("state lock");
            st.me = Some(profile.clone());
            let (_, _, fid) = st.upsert_user(profile.clone());
            fid
        };
        if let Some(fid) = need_avatar {
            let _ = self
                .inner
                .send_fire_and_forget(tdlib_json::build_download_file(fid, 1));
        }
        self.inner.emit(CoreEvent::ProfileUpdated {
            profile: profile.clone(),
        });
        Ok(profile)
    }

    /// Load rich info for a chat: bio/birthday (private chats), member list & roles
    /// (basic groups / supergroups), description, invite link, and shared media counts.
    pub async fn get_chat_details(&self, chat_id: i64) -> Result<ChatDetails, MiligramError> {
        let chat = self
            .inner
            .state
            .read()
            .expect("state lock")
            .chats
            .get(&chat_id)
            .cloned()
            .ok_or(MiligramError::TdlibError {
                code: 404,
                message: "Chat not found".to_string(),
            })?;

        let mut details = ChatDetails {
            chat_id,
            title: chat.title.clone(),
            subtitle: chat.status_subtitle.clone(),
            description: String::new(),
            bio: String::new(),
            birthday: None,
            username: String::new(),
            phone_number: String::new(),
            invite_link: String::new(),
            member_count: 0,
            photo_count: 0,
            video_count: 0,
            file_count: 0,
            audio_count: 0,
            link_count: 0,
            poll_count: 0,
            members: Vec::new(),
        };

        match chat.kind {
            ChatKind::Private { user_id } | ChatKind::Secret { user_id } if user_id > 0 => {
                if let Some(u) = self.fetch_or_cached_user(user_id).await {
                    details.username = u.username;
                    details.phone_number = u.phone_number;
                    if !u.status_text.is_empty() {
                        details.subtitle = u.status_text;
                    }
                }
                if let Ok(full) = self
                    .inner
                    .request(tdlib_json::build_get_user_full_info(user_id))
                    .await
                {
                    details.bio = full
                        .get("bio")
                        .and_then(|b| b.get("text"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let (cy, cm, cd) = current_local_date();
                    details.birthday =
                        tdlib_json::parse_birthdate(full.get("birthdate"), cy, cm, cd);
                    let _ = self
                        .inner
                        .state
                        .write()
                        .expect("state lock")
                        .update_user_full_info(
                            user_id,
                            details.bio.clone(),
                            details.birthday.clone(),
                        );
                }
            }
            ChatKind::BasicGroup { basic_group_id } if basic_group_id > 0 => {
                if let Ok(full) = self
                    .inner
                    .request(tdlib_json::build_get_basic_group_full_info(basic_group_id))
                    .await
                {
                    details.description = full
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    details.invite_link = full
                        .get("invite_link")
                        .and_then(|l| l.get("invite_link"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let raw_members = full
                        .get("members")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    details.member_count = raw_members.len() as u32;
                    details.subtitle = format!("{} members", details.member_count);
                    details.members = self.resolve_members(&raw_members).await;
                }
            }
            ChatKind::Supergroup { supergroup_id } | ChatKind::Channel { supergroup_id }
                if supergroup_id > 0 =>
            {
                if let Ok(full) = self
                    .inner
                    .request(tdlib_json::build_get_supergroup_full_info(supergroup_id))
                    .await
                {
                    details.description = full
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    details.member_count = full
                        .get("member_count")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as u32;
                    details.invite_link = full
                        .get("invite_link")
                        .and_then(|l| l.get("invite_link"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if details.member_count > 0 {
                        let unit = if matches!(chat.kind, ChatKind::Channel { .. }) {
                            "subscribers"
                        } else {
                            "members"
                        };
                        details.subtitle = format!("{} {unit}", details.member_count);
                    }
                    let can_get = full
                        .get("can_get_members")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    if can_get {
                        if let Ok(mem_resp) = self
                            .inner
                            .request(tdlib_json::build_get_supergroup_members(supergroup_id, 60))
                            .await
                        {
                            let raw_members = mem_resp
                                .get("members")
                                .and_then(Value::as_array)
                                .cloned()
                                .unwrap_or_default();
                            details.members = self.resolve_members(&raw_members).await;
                        }
                    }
                }
            }
            _ => {}
        }

        // Fetch shared media counts concurrently.
        let (photos, videos, files, audio, links, polls) = tokio::join!(
            self.fetch_count(chat_id, "searchMessagesFilterPhoto"),
            self.fetch_count(chat_id, "searchMessagesFilterVideo"),
            self.fetch_count(chat_id, "searchMessagesFilterDocument"),
            self.fetch_count(chat_id, "searchMessagesFilterAudio"),
            self.fetch_count(chat_id, "searchMessagesFilterUrl"),
            self.fetch_count(chat_id, "searchMessagesFilterPoll"),
        );
        details.photo_count = photos;
        details.video_count = videos;
        details.file_count = files;
        details.audio_count = audio;
        details.link_count = links;
        details.poll_count = polls;

        Ok(details)
    }

    pub async fn get_forum_topics(
        &self,
        chat_id: i64,
        limit: u32,
    ) -> Result<Vec<ForumTopicSummary>, MiligramError> {
        let resp = self
            .inner
            .request(tdlib_json::build_get_forum_topics(chat_id, limit))
            .await?;
        let mut topics: Vec<ForumTopicSummary> = resp
            .get("topics")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(tdlib_json::parse_forum_topic).collect())
            .unwrap_or_default();
        topics.sort_by(|a, b| {
            b.is_pinned
                .cmp(&a.is_pinned)
                .then_with(|| b.last_message_timestamp.cmp(&a.last_message_timestamp))
        });
        Ok(topics)
    }

    pub async fn get_forum_topic_history(
        &self,
        chat_id: i64,
        topic_id: i32,
        from_message_id: i64,
        limit: u32,
    ) -> Result<Vec<MessageItem>, MiligramError> {
        let clamped = limit.clamp(1, 100);
        let resp = self
            .inner
            .request(tdlib_json::build_get_forum_topic_history(
                chat_id,
                topic_id,
                from_message_id,
                clamped,
            ))
            .await?;

        let mut parsed: Vec<MessageItem> = resp
            .get("messages")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(tdlib_json::parse_message)
                    .map(|mut m| {
                        if m.topic_id.is_none() {
                            m.topic_id = Some(topic_id);
                        }
                        m
                    })
                    .collect()
            })
            .unwrap_or_default();

        if from_message_id == 0 && !parsed.is_empty() && (parsed.len() as u32) < clamped.min(12) {
            if let Some(oldest_id) = parsed.iter().map(|m| m.id).min() {
                if let Ok(more) = self
                    .inner
                    .request(tdlib_json::build_get_forum_topic_history(
                        chat_id, topic_id, oldest_id, clamped,
                    ))
                    .await
                {
                    if let Some(arr) = more.get("messages").and_then(Value::as_array) {
                        parsed.extend(arr.iter().filter_map(tdlib_json::parse_message).map(
                            |mut m| {
                                if m.topic_id.is_none() {
                                    m.topic_id = Some(topic_id);
                                }
                                m
                            },
                        ));
                    }
                }
            }
        }

        let (merged, missing_uids, auto_dl_fids) = {
            let mut st = self.inner.state.write().expect("state lock");
            st.merge_messages(chat_id, parsed)
        };
        for uid in missing_uids {
            let _ = self
                .inner
                .send_fire_and_forget(tdlib_json::build_get_user(uid));
        }
        for fid in auto_dl_fids {
            let _ = self
                .inner
                .send_fire_and_forget(tdlib_json::build_download_file(fid, 1));
        }
        let topic_msgs: Vec<MessageItem> = merged
            .into_iter()
            .filter(|m| m.topic_id == Some(topic_id))
            .collect();
        Ok(topic_msgs)
    }

    pub async fn open_saved_messages(&self) -> Result<ChatSummary, MiligramError> {
        let cached_id = self
            .inner
            .state
            .read()
            .expect("state lock")
            .me
            .as_ref()
            .map(|u| u.id);
        let me_id = match cached_id {
            Some(id) => id,
            None => self.get_me().await?.id,
        };
        self.create_private_chat(me_id).await
    }

    pub async fn get_contacts(&self) -> Result<Vec<UserProfile>, MiligramError> {
        let resp = self.inner.request(tdlib_json::build_get_contacts()).await?;
        let user_ids: Vec<i64> = resp
            .get("user_ids")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(tdlib_json::json_i64).take(100).collect())
            .unwrap_or_default();

        let users = self.fetch_users_map(&user_ids).await;
        let mut contacts: Vec<UserProfile> = user_ids
            .into_iter()
            .filter_map(|uid| users.get(&uid).cloned())
            .collect();
        contacts.sort_by(|a, b| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()));
        Ok(contacts)
    }

    pub async fn create_private_chat(&self, user_id: i64) -> Result<ChatSummary, MiligramError> {
        let resp = self
            .inner
            .request(tdlib_json::build_create_private_chat(user_id))
            .await?;
        let chat = tdlib_json::parse_chat(&resp).ok_or_else(|| MiligramError::Serialization {
            detail: "Unexpected createPrivateChat response".to_string(),
        })?;
        let (use_default, own_muted) =
            tdlib_json::parse_chat_mute(resp.get("notification_settings"));
        let fid = {
            let mut st = self.inner.state.write().expect("state lock");
            let cid = chat.id;
            let fid = st.upsert_chat(chat.clone());
            st.set_chat_mute(cid, use_default, own_muted);
            fid
        };
        if let Some(fid) = fid {
            let _ = self
                .inner
                .send_fire_and_forget(tdlib_json::build_download_file(fid, 1));
        }
        self.inner.mark_chats_dirty();
        Ok(chat)
    }

    pub async fn create_group(
        &self,
        title: String,
        user_ids: Vec<i64>,
    ) -> Result<i64, MiligramError> {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return Err(MiligramError::TdlibError {
                code: 400,
                message: "Group title must not be empty".to_string(),
            });
        }
        let resp = self
            .inner
            .request(tdlib_json::build_create_group(trimmed, &user_ids))
            .await?;
        let chat_id = resp
            .get("chat_id")
            .and_then(tdlib_json::json_i64)
            .ok_or_else(|| MiligramError::Serialization {
                detail: "Missing chat_id in createNewBasicGroupChat response".to_string(),
            })?;
        Ok(chat_id)
    }

    pub async fn create_channel(
        &self,
        title: String,
        description: String,
    ) -> Result<ChatSummary, MiligramError> {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return Err(MiligramError::TdlibError {
                code: 400,
                message: "Channel title must not be empty".to_string(),
            });
        }
        let resp = self
            .inner
            .request(tdlib_json::build_create_channel(trimmed, description.trim()))
            .await?;
        let chat = tdlib_json::parse_chat(&resp).ok_or_else(|| MiligramError::Serialization {
            detail: "Unexpected createNewSupergroupChat response".to_string(),
        })?;
        let (use_default, own_muted) =
            tdlib_json::parse_chat_mute(resp.get("notification_settings"));
        let fid = {
            let mut st = self.inner.state.write().expect("state lock");
            let cid = chat.id;
            let fid = st.upsert_chat(chat.clone());
            st.set_chat_mute(cid, use_default, own_muted);
            fid
        };
        if let Some(fid) = fid {
            let _ = self
                .inner
                .send_fire_and_forget(tdlib_json::build_download_file(fid, 1));
        }
        self.inner.mark_chats_dirty();
        Ok(chat)
    }

    // ---- Chat List, Folders, Archive & Search ----

    pub async fn load_chats(&self, limit: u32) -> Result<Vec<ChatSummary>, MiligramError> {
        self.load_chat_list(None, false, limit).await
    }

    pub async fn load_archived_chats(&self, limit: u32) -> Result<Vec<ChatSummary>, MiligramError> {
        self.load_chat_list(None, true, limit).await
    }

    pub async fn load_folder_chats(
        &self,
        folder_id: i32,
        limit: u32,
    ) -> Result<Vec<ChatSummary>, MiligramError> {
        self.load_chat_list(Some(folder_id), false, limit).await
    }

    pub async fn search_chats(
        &self,
        query: String,
        limit: u32,
    ) -> Result<Vec<ChatSummary>, MiligramError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(self.inner.state.read().expect("state lock").sorted_chats());
        }
        let effective_limit = limit.clamp(1, 50);
        let mut ids = Vec::new();
        if let Ok(local) = self
            .inner
            .request(tdlib_json::build_search_chats(trimmed, effective_limit))
            .await
        {
            if let Some(arr) = local.get("chat_ids").and_then(Value::as_array) {
                ids.extend(arr.iter().filter_map(tdlib_json::json_i64));
            }
        }
        if trimmed.len() >= 3 {
            if let Ok(public) = self
                .inner
                .request(tdlib_json::build_search_public_chats(trimmed))
                .await
            {
                if let Some(arr) = public.get("chat_ids").and_then(Value::as_array) {
                    for id in arr.iter().filter_map(tdlib_json::json_i64) {
                        if !ids.contains(&id) {
                            ids.push(id);
                        }
                    }
                }
            }
        }
        ids.truncate(effective_limit as usize);
        let mut found = HashMap::with_capacity(ids.len());
        let mut missing = Vec::new();
        {
            let st = self.inner.state.read().expect("state lock");
            for &cid in &ids {
                if found.contains_key(&cid) {
                    continue;
                }
                if let Some(c) = st.chats.get(&cid) {
                    found.insert(cid, c.clone());
                } else if !missing.contains(&cid) {
                    missing.push(cid);
                }
            }
        }
        if !missing.is_empty() {
            found.extend(
                fetch_bounded(missing, &self.inner, |inner, cid| async move {
                    let chat_val = inner.request(tdlib_json::build_get_chat(cid)).await.ok()?;
                    let chat = tdlib_json::parse_chat(&chat_val)?;
                    let (use_default, own_muted) =
                        tdlib_json::parse_chat_mute(chat_val.get("notification_settings"));
                    {
                        let mut st = inner.state.write().expect("state lock");
                        let _ = st.upsert_chat(chat.clone());
                        st.set_chat_mute(cid, use_default, own_muted);
                    }
                    Some(chat)
                })
                .await,
            );
        }
        let results = ids
            .into_iter()
            .filter_map(|cid| found.get(&cid).cloned())
            .collect();
        Ok(results)
    }

    pub async fn search_chat_messages(
        &self,
        chat_id: i64,
        query: String,
        limit: u32,
    ) -> Result<Vec<MessageItem>, MiligramError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(self.messages_for_chat(chat_id));
        }
        let resp = self
            .inner
            .request(tdlib_json::build_search_chat_messages(
                chat_id,
                None,
                trimmed,
                None,
                limit.clamp(1, 50),
            ))
            .await?;
        let mut out: Vec<MessageItem> = resp
            .get("messages")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(tdlib_json::parse_message).collect())
            .unwrap_or_default();
        {
            let mut st = self.inner.state.write().expect("state lock");
            for m in &mut out {
                let _ = st.enrich_message(m, false);
            }
        }
        Ok(out)
    }

    /// Messages pinned in a chat, newest first (TDLib `searchMessagesFilterPinned`).
    pub async fn get_pinned_messages(
        &self,
        chat_id: i64,
        limit: u32,
    ) -> Result<Vec<MessageItem>, MiligramError> {
        let resp = self
            .inner
            .request(tdlib_json::build_search_chat_messages(
                chat_id,
                None,
                "",
                Some("searchMessagesFilterPinned"),
                limit.clamp(1, 100),
            ))
            .await?;
        let mut out: Vec<MessageItem> = resp
            .get("messages")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(tdlib_json::parse_message).collect())
            .unwrap_or_default();
        let missing: Vec<(Option<i64>, Option<i32>)> = {
            let mut st = self.inner.state.write().expect("state lock");
            out.iter_mut().map(|m| st.enrich_message(m, true)).collect()
        };
        for (uid, fid) in missing {
            if let Some(uid) = uid {
                let _ = self.inner.send_fire_and_forget(tdlib_json::build_get_user(uid));
            }
            if let Some(fid) = fid {
                let _ = self.inner.send_fire_and_forget(tdlib_json::build_download_file(fid, 1));
            }
        }
        Ok(out)
    }

    pub async fn toggle_chat_pinned(
        &self,
        chat_id: i64,
        is_pinned: bool,
    ) -> Result<(), MiligramError> {
        self.inner
            .request(tdlib_json::build_toggle_chat_pinned(chat_id, is_pinned))
            .await?;
        Ok(())
    }

    pub async fn toggle_chat_muted(&self, chat_id: i64, muted: bool) -> Result<(), MiligramError> {
        self.inner
            .request(tdlib_json::build_set_chat_muted(chat_id, muted))
            .await?;
        self.inner
            .state
            .write()
            .expect("state lock")
            .set_chat_mute(chat_id, false, muted);
        self.inner.mark_chats_dirty();
        Ok(())
    }

    pub async fn toggle_chat_archived(
        &self,
        chat_id: i64,
        archived: bool,
    ) -> Result<(), MiligramError> {
        self.inner
            .request(tdlib_json::build_set_chat_archived(chat_id, archived))
            .await?;
        Ok(())
    }

    pub async fn set_draft(&self, chat_id: i64, text: String) -> Result<(), MiligramError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i32)
            .unwrap_or(0);
        self.inner
            .request(tdlib_json::build_set_draft(chat_id, None, &text, now))
            .await?;
        Ok(())
    }

    // ---- Messages, Media, Reactions & Actions ----

    pub async fn get_chat_history(
        &self,
        chat_id: i64,
        from_message_id: i64,
        limit: u32,
    ) -> Result<Vec<MessageItem>, MiligramError> {
        let clamped = limit.clamp(1, 50);
        let resp = self
            .inner
            .request(tdlib_json::build_get_chat_history(
                chat_id,
                from_message_id,
                clamped,
            ))
            .await?;

        let mut parsed: Vec<MessageItem> = resp
            .get("messages")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(tdlib_json::parse_message).collect())
            .unwrap_or_default();

        if from_message_id == 0 && !parsed.is_empty() && (parsed.len() as u32) < clamped.min(12) {
            if let Some(oldest_id) = parsed.iter().map(|m| m.id).min() {
                if let Ok(more) = self
                    .inner
                    .request(tdlib_json::build_get_chat_history(
                        chat_id,
                        oldest_id,
                        clamped.min(30),
                    ))
                    .await
                {
                    if let Some(arr) = more.get("messages").and_then(Value::as_array) {
                        parsed.extend(arr.iter().filter_map(tdlib_json::parse_message));
                    }
                }
            }
        }

        let (merged, missing_uids, auto_dl_fids) = {
            let mut st = self.inner.state.write().expect("state lock");
            st.merge_messages(chat_id, parsed)
        };
        for uid in missing_uids {
            let _ = self
                .inner
                .send_fire_and_forget(tdlib_json::build_get_user(uid));
        }
        for fid in auto_dl_fids {
            let _ = self
                .inner
                .send_fire_and_forget(tdlib_json::build_download_file(fid, 1));
        }
        self.inner.emit(CoreEvent::MessagesUpdated {
            chat_id,
            messages: merged.clone(),
        });
        Ok(merged)
    }

    pub async fn open_chat(&self, chat_id: i64) -> Result<(), MiligramError> {
        self.inner
            .request(tdlib_json::build_open_chat(chat_id))
            .await?;
        Ok(())
    }

    pub async fn close_chat(&self, chat_id: i64) -> Result<(), MiligramError> {
        self.inner
            .state
            .write()
            .expect("state lock")
            .trim_chat_messages(chat_id);
        self.inner
            .request(tdlib_json::build_close_chat(chat_id))
            .await?;
        Ok(())
    }

    pub async fn mark_messages_read(
        &self,
        chat_id: i64,
        message_ids: Vec<i64>,
    ) -> Result<(), MiligramError> {
        let valid_ids: Vec<i64> = message_ids.into_iter().filter(|&id| id > 0).collect();
        if valid_ids.is_empty() {
            return Ok(());
        }
        self.inner
            .request(tdlib_json::build_view_messages(chat_id, &valid_ids))
            .await?;
        Ok(())
    }

    pub async fn send_text_message(
        &self,
        chat_id: i64,
        text: String,
    ) -> Result<MessageItem, MiligramError> {
        self.send_text_internal(chat_id, None, text, None).await
    }

    pub async fn send_reply_message(
        &self,
        chat_id: i64,
        reply_to_message_id: i64,
        text: String,
    ) -> Result<MessageItem, MiligramError> {
        self.send_text_internal(chat_id, None, text, Some(reply_to_message_id))
            .await
    }

    pub async fn send_topic_text_message(
        &self,
        chat_id: i64,
        topic_id: Option<i32>,
        reply_to_message_id: Option<i64>,
        text: String,
    ) -> Result<MessageItem, MiligramError> {
        self.send_text_internal(chat_id, topic_id, text, reply_to_message_id)
            .await
    }

    pub async fn edit_text_message(
        &self,
        chat_id: i64,
        message_id: i64,
        text: String,
    ) -> Result<MessageItem, MiligramError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(MiligramError::TdlibError {
                code: 400,
                message: "Edited text must not be empty".to_string(),
            });
        }
        let formatted = self.inner.formatted_text(trimmed);
        let resp = self
            .inner
            .request(tdlib_json::build_edit_message_text(
                chat_id,
                message_id,
                formatted.clone(),
            ))
            .await?;
        if let Some(msg) = tdlib_json::parse_message(&resp) {
            let (updated, _, _) = self
                .inner
                .state
                .write()
                .expect("state lock")
                .upsert_message(msg.clone());
            self.inner.emit(CoreEvent::MessagesUpdated {
                chat_id,
                messages: updated,
            });
            Ok(msg)
        } else {
            let plain = formatted
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or(trimmed)
                .to_string();
            let entities = tdlib_json::parse_formatted_entities(Some(&formatted), &plain);
            if let Some(updated) = self
                .inner
                .state
                .write()
                .expect("state lock")
                .update_message_content(chat_id, message_id, plain, entities, true)
            {
                self.inner.emit(CoreEvent::MessagesUpdated {
                    chat_id,
                    messages: updated.clone(),
                });
                if let Some(m) = updated.into_iter().find(|m| m.id == message_id) {
                    return Ok(m);
                }
            }
            Err(MiligramError::Serialization {
                detail: "Unexpected editMessageText response".to_string(),
            })
        }
    }

    pub async fn send_photo(
        &self,
        chat_id: i64,
        file_path: String,
        caption: String,
    ) -> Result<MessageItem, MiligramError> {
        self.send_topic_photo(chat_id, None, file_path, caption).await
    }

    pub async fn send_topic_photo(
        &self,
        chat_id: i64,
        topic_id: Option<i32>,
        file_path: String,
        caption: String,
    ) -> Result<MessageItem, MiligramError> {
        let resp = self
            .inner
            .request(tdlib_json::build_send_photo(
                chat_id,
                topic_id,
                file_path.trim(),
                self.inner.formatted_text(caption.trim()),
            ))
            .await?;
        let msg = tdlib_json::parse_message(&resp).ok_or_else(|| MiligramError::Serialization {
            detail: "Unexpected sendPhoto response".to_string(),
        })?;
        let (updated, _, _) = self
            .inner
            .state
            .write()
            .expect("state lock")
            .upsert_message(msg.clone());
        self.inner.emit(CoreEvent::MessagesUpdated {
            chat_id,
            messages: updated,
        });
        Ok(msg)
    }

    pub async fn send_document(
        &self,
        chat_id: i64,
        file_path: String,
        caption: String,
    ) -> Result<MessageItem, MiligramError> {
        self.send_topic_document(chat_id, None, file_path, caption)
            .await
    }

    pub async fn send_topic_document(
        &self,
        chat_id: i64,
        topic_id: Option<i32>,
        file_path: String,
        caption: String,
    ) -> Result<MessageItem, MiligramError> {
        let resp = self
            .inner
            .request(tdlib_json::build_send_document(
                chat_id,
                topic_id,
                file_path.trim(),
                self.inner.formatted_text(caption.trim()),
            ))
            .await?;
        let msg = tdlib_json::parse_message(&resp).ok_or_else(|| MiligramError::Serialization {
            detail: "Unexpected sendDocument response".to_string(),
        })?;
        let (updated, _, _) = self
            .inner
            .state
            .write()
            .expect("state lock")
            .upsert_message(msg.clone());
        self.inner.emit(CoreEvent::MessagesUpdated {
            chat_id,
            messages: updated,
        });
        Ok(msg)
    }

    pub async fn download_file(
        &self,
        file_id: i32,
        priority: i32,
    ) -> Result<Option<String>, MiligramError> {
        if let Some(path) = self
            .inner
            .state
            .read()
            .expect("state lock")
            .files
            .get(&file_id)
            .cloned()
        {
            return Ok(Some(path));
        }
        self.inner
            .state
            .write()
            .expect("state lock")
            .manual_downloads
            .insert(file_id);
        let resp = self
            .inner
            .request(tdlib_json::build_download_file(file_id, priority))
            .await?;
        let path = tdlib_json::parse_file_info(&resp).and_then(|(_, p, _, _, _)| p);
        if let Some(p) = &path {
            let _ = self
                .inner
                .state
                .write()
                .expect("state lock")
                .update_file_path(file_id, p.clone());
        }
        Ok(path)
    }

    pub async fn toggle_reaction(
        &self,
        chat_id: i64,
        message_id: i64,
        emoji: String,
        add: bool,
    ) -> Result<(), MiligramError> {
        self.inner
            .request(tdlib_json::build_toggle_reaction(
                chat_id, message_id, &emoji, add,
            ))
            .await?;
        Ok(())
    }

    pub async fn pin_message(&self, chat_id: i64, message_id: i64) -> Result<(), MiligramError> {
        self.inner
            .request(tdlib_json::build_pin_message(chat_id, message_id))
            .await?;
        Ok(())
    }

    pub async fn unpin_message(&self, chat_id: i64, message_id: i64) -> Result<(), MiligramError> {
        self.inner
            .request(tdlib_json::build_unpin_message(chat_id, message_id))
            .await?;
        Ok(())
    }

    pub async fn send_typing(&self, chat_id: i64) -> Result<(), MiligramError> {
        self.inner
            .send_fire_and_forget(tdlib_json::build_send_typing(chat_id, None))
    }

    pub async fn delete_messages(
        &self,
        chat_id: i64,
        message_ids: Vec<i64>,
        revoke: Option<bool>,
    ) -> Result<(), MiligramError> {
        let should_revoke = revoke.unwrap_or_else(|| {
            self.inner
                .state
                .read()
                .expect("state lock")
                .preferences
                .default_delete_for_everyone
        });

        self.inner
            .request(tdlib_json::build_delete_messages(
                chat_id,
                &message_ids,
                should_revoke,
            ))
            .await?;

        let updated = {
            let mut st = self.inner.state.write().expect("state lock");
            st.remove_messages(chat_id, &message_ids)
        };
        self.inner.emit(CoreEvent::MessagesUpdated {
            chat_id,
            messages: updated,
        });
        Ok(())
    }

    pub async fn forward_messages(
        &self,
        to_chat_id: i64,
        from_chat_id: i64,
        message_ids: Vec<i64>,
        without_sender: Option<bool>,
    ) -> Result<(), MiligramError> {
        let send_copy = without_sender.unwrap_or_else(|| {
            self.inner
                .state
                .read()
                .expect("state lock")
                .preferences
                .forward_without_sender
        });

        self.inner
            .request(tdlib_json::build_forward_messages(
                to_chat_id,
                from_chat_id,
                &message_ids,
                send_copy,
            ))
            .await?;
        Ok(())
    }

    pub async fn register_web_push(
        &self,
        endpoint: String,
        p256dh_base64url: String,
        auth_base64url: String,
    ) -> Result<String, MiligramError> {
        let resp = self
            .inner
            .request(tdlib_json::build_register_web_push(
                &endpoint,
                &p256dh_base64url,
                &auth_base64url,
            ))
            .await?;
        let receiver_id = resp
            .get("id")
            .and_then(tdlib_json::json_i64)
            .map(|id| id.to_string())
            .unwrap_or_else(|| "registered".to_string());
        self.inner.emit(CoreEvent::PushRegistered {
            receiver_id: receiver_id.clone(),
        });
        Ok(receiver_id)
    }

    /// Hand a raw push payload (e.g. FCM data JSON) to TDLib's `processPushNotification`.
    pub async fn process_push_notification(&self, payload: String) -> Result<(), MiligramError> {
        self.inner
            .request(tdlib_json::build_process_push_notification(&payload))
            .await?;
        Ok(())
    }

    pub async fn log_out(&self) -> Result<(), MiligramError> {
        self.inner.request(tdlib_json::build_log_out()).await?;
        Ok(())
    }

    pub async fn shutdown(&self) -> Result<(), MiligramError> {
        if self.inner.shutdown_flag.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.inner.chats_notify.notify_one(); // wake the chat-list emitter so it exits

        if self.inner.started.load(Ordering::SeqCst) {
            let already_closed = self.inner.state.read().expect("state lock").auth_state
                == AuthState::Closed;
            if !already_closed {
                // Register for the Closed notification before sending `close`, so a fast
                // `notify_waiters()` can't slip in before we start waiting.
                let closed = self.inner.closed_notify.notified();
                tokio::pin!(closed);
                closed.as_mut().enable();
                let _ = self.inner.send_fire_and_forget(tdlib_json::build_close());
                let _ = tokio::time::timeout(SHUTDOWN_WAIT_TIMEOUT, closed).await;
            }
            {
                let mut st = self.inner.state.write().expect("state lock");
                st.auth_state = AuthState::Closed;
            }
        }

        self.inner.pending.lock().expect("pending lock").clear();

        let handle = self.receive_thread.lock().expect("thread lock").take();
        if let Some(h) = handle {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = h.join();
            })
            .await;
        }

        Ok(())
    }
}

impl MiligramClient {
    async fn fetch_or_cached_user(&self, user_id: i64) -> Option<UserProfile> {
        if let Some(u) = self
            .inner
            .state
            .read()
            .expect("state lock")
            .users
            .get(&user_id)
            .cloned()
        {
            return Some(u);
        }
        self.inner.fetch_user(user_id).await
    }

    async fn fetch_users_map(&self, user_ids: &[i64]) -> HashMap<i64, UserProfile> {
        let mut found = HashMap::with_capacity(user_ids.len());
        let mut missing = Vec::new();
        {
            let st = self.inner.state.read().expect("state lock");
            for &uid in user_ids {
                if found.contains_key(&uid) {
                    continue;
                }
                if let Some(u) = st.users.get(&uid) {
                    found.insert(uid, u.clone());
                } else if !missing.contains(&uid) {
                    missing.push(uid);
                }
            }
        }
        if !missing.is_empty() {
            found.extend(
                fetch_bounded(missing, &self.inner, |inner, uid| async move {
                    inner.fetch_user(uid).await
                })
                .await,
            );
        }
        found
    }

    async fn resolve_members(&self, raw_members: &[Value]) -> Vec<GroupMemberItem> {
        let entries: Vec<(i64, String)> = raw_members
            .iter()
            .take(60)
            .filter_map(|m| {
                let uid = m
                    .get("member_id")
                    .and_then(|s| s.get("user_id"))
                    .and_then(tdlib_json::json_i64)?;
                Some((uid, tdlib_json::parse_chat_member_role(m.get("status"))))
            })
            .collect();
        let uids: Vec<i64> = entries.iter().map(|(uid, _)| *uid).collect();
        let users = self.fetch_users_map(&uids).await;
        let mut out: Vec<GroupMemberItem> = entries
            .into_iter()
            .filter_map(|(uid, role)| {
                users
                    .get(&uid)
                    .cloned()
                    .map(|user| GroupMemberItem { user, role })
            })
            .collect();
        out.sort_by(|a, b| {
            let rank = |r: &str| match r {
                "owner" => 0,
                "admin" => 1,
                _ => 2,
            };
            let online = |s: &str| if s == "online" { 0 } else { 1 };
            rank(&a.role)
                .cmp(&rank(&b.role))
                .then_with(|| online(&a.user.status_text).cmp(&online(&b.user.status_text)))
                .then_with(|| {
                    a.user
                        .display_name
                        .to_lowercase()
                        .cmp(&b.user.display_name.to_lowercase())
                })
        });
        out
    }

    async fn fetch_count(&self, chat_id: i64, filter_type: &str) -> u32 {
        self.inner
            .request(tdlib_json::build_get_chat_message_count(chat_id, filter_type))
            .await
            .ok()
            .and_then(|v| v.get("count").and_then(Value::as_u64))
            .unwrap_or(0) as u32
    }

    async fn load_chat_list(
        &self,
        folder_id: Option<i32>,
        archived: bool,
        limit: u32,
    ) -> Result<Vec<ChatSummary>, MiligramError> {
        let effective_limit = limit.clamp(1, 200);
        match self
            .inner
            .request(tdlib_json::build_load_chats(
                folder_id,
                archived,
                effective_limit,
            ))
            .await
        {
            Ok(_) => {}
            Err(MiligramError::TdlibError { code: 404, .. }) => {}
            Err(err) => return Err(err),
        }
        let _ = self
            .inner
            .request(tdlib_json::build_get_chats(
                folder_id,
                archived,
                effective_limit,
            ))
            .await;

        let chats = self
            .inner
            .state
            .read()
            .expect("state lock")
            .chats_for_folder(folder_id, archived);
        if folder_id.is_none() && !archived {
            self.inner.mark_chats_dirty();
        }
        Ok(chats)
    }

    async fn send_text_internal(
        &self,
        chat_id: i64,
        topic_id: Option<i32>,
        text: String,
        reply_to_message_id: Option<i64>,
    ) -> Result<MessageItem, MiligramError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(MiligramError::TdlibError {
                code: 400,
                message: "Message text must not be empty".to_string(),
            });
        }

        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let formatted = self.inner.formatted_text(trimmed);
        let plain = formatted
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or(trimmed)
            .to_string();
        let (optimistic, snapshot_msgs) = {
            let mut st = self.inner.state.write().expect("state lock");
            let item = st.insert_optimistic_message(
                chat_id,
                topic_id,
                plain,
                reply_to_message_id,
                now_secs,
            );
            let list = st.messages_for_chat(chat_id);
            (item, list)
        };
        let local_id = optimistic.local_id.clone().unwrap_or_default();
        self.inner.emit(CoreEvent::MessagesUpdated {
            chat_id,
            messages: snapshot_msgs,
        });

        match self
            .inner
            .request(tdlib_json::build_send_text_message(
                chat_id,
                topic_id,
                formatted,
                reply_to_message_id,
            ))
            .await
        {
            Ok(resp) => {
                if let Some(confirmed) = tdlib_json::parse_message(&resp) {
                    let updated = {
                        let mut st = self.inner.state.write().expect("state lock");
                        st.reconcile_optimistic_message(&local_id, confirmed.clone())
                    };
                    self.inner.emit(CoreEvent::MessagesUpdated {
                        chat_id,
                        messages: updated,
                    });
                    Ok(confirmed)
                } else {
                    Ok(optimistic)
                }
            }
            Err(err) => {
                let updated = {
                    let mut st = self.inner.state.write().expect("state lock");
                    st.fail_optimistic_message(chat_id, &local_id, err.to_string())
                };
                self.inner.emit(CoreEvent::MessagesUpdated {
                    chat_id,
                    messages: updated,
                });
                Err(err)
            }
        }
    }
}

/// Run up to `FETCH_CONCURRENCY` TDLib fetches in parallel without blocking on stragglers.
async fn fetch_bounded<K, V, F, Fut>(
    keys: Vec<K>,
    inner: &Arc<Inner>,
    mut f: F,
) -> HashMap<K, V>
where
    K: Copy + Eq + std::hash::Hash + Send + 'static,
    V: Send + 'static,
    F: FnMut(Arc<Inner>, K) -> Fut,
    Fut: std::future::Future<Output = Option<V>> + Send + 'static,
{
    let mut out = HashMap::with_capacity(keys.len());
    let mut iter = keys.into_iter();
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..FETCH_CONCURRENCY {
        let Some(k) = iter.next() else { break };
        let fut = f(Arc::clone(inner), k);
        set.spawn(async move { (k, fut.await) });
    }
    while let Some(res) = set.join_next().await {
        if let Ok((k, Some(v))) = res {
            out.insert(k, v);
        }
        if let Some(k) = iter.next() {
            let fut = f(Arc::clone(inner), k);
            set.spawn(async move { (k, fut.await) });
        }
    }
    out
}

impl Drop for MiligramClient {
    fn drop(&mut self) {
        self.inner.shutdown_flag.store(true, Ordering::SeqCst);
        self.inner.chats_notify.notify_one();
        if self.inner.started.load(Ordering::SeqCst) {
            let _ = self.inner.send_fire_and_forget(tdlib_json::build_close());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{FormattedSpan, MediaKind, TextSpanKind};
    use crate::state::{fit_media_bounds, format_file_size, render_rich_text};
    use serde_json::json;
    use std::collections::VecDeque;

    struct MockTdTransport {
        incoming: Mutex<VecDeque<String>>,
        sent: Mutex<Vec<Value>>,
    }

    impl MockTdTransport {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                incoming: Mutex::new(VecDeque::new()),
                sent: Mutex::new(Vec::new()),
            })
        }

        fn push_incoming(&self, v: Value) {
            self.incoming.lock().unwrap().push_back(v.to_string());
        }

        fn sent_types(&self) -> Vec<String> {
            self.sent
                .lock()
                .unwrap()
                .iter()
                .filter_map(|v| v.get("@type").and_then(Value::as_str).map(String::from))
                .collect()
        }
    }

    impl TdTransport for MockTdTransport {
        fn create_client_id(&self) -> i32 {
            1
        }

        fn send(&self, _client_id: i32, request_json: &str) {
            let val: Value = serde_json::from_str(request_json).unwrap();
            let ty = val
                .get("@type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let extra = val.get("@extra").cloned();
            self.sent.lock().unwrap().push(val.clone());

            match ty.as_str() {
                "getAuthorizationState" => {
                    self.push_incoming(json!({
                        "@type": "updateAuthorizationState",
                        "authorization_state": { "@type": "authorizationStateWaitTdlibParameters" }
                    }));
                }
                "setTdlibParameters" => {
                    self.push_incoming(json!({
                        "@type": "updateAuthorizationState",
                        "authorization_state": { "@type": "authorizationStateWaitPhoneNumber" }
                    }));
                }
                "setAuthenticationPhoneNumber" => {
                    if let Some(ex) = extra {
                        self.push_incoming(json!({ "@type": "ok", "@extra": ex }));
                    }
                    self.push_incoming(json!({
                        "@type": "updateAuthorizationState",
                        "authorization_state": {
                            "@type": "authorizationStateWaitCode",
                            "code_info": { "type": { "@type": "authenticationCodeTypeTelegramMessage" } }
                        }
                    }));
                }
                "requestQrCodeAuthentication" => {
                    if let Some(ex) = extra {
                        self.push_incoming(json!({ "@type": "ok", "@extra": ex }));
                    }
                    self.push_incoming(json!({
                        "@type": "updateAuthorizationState",
                        "authorization_state": {
                            "@type": "authorizationStateWaitOtherDeviceConfirmation",
                            "link": "tg://login?token=initial-qr-token"
                        }
                    }));
                }
                "checkAuthenticationCode" | "checkAuthenticationPassword" => {
                    if let Some(ex) = extra {
                        self.push_incoming(json!({ "@type": "ok", "@extra": ex }));
                    }
                    self.push_incoming(json!({
                        "@type": "updateAuthorizationState",
                        "authorization_state": { "@type": "authorizationStateReady" }
                    }));
                }
                "getMe" => {
                    let mut resp = json!({
                        "@type": "user",
                        "id": 999,
                        "first_name": "Furkan",
                        "last_name": "Mert",
                        "phone_number": "905551234567"
                    });
                    if let Some(ex) = extra {
                        resp["@extra"] = ex;
                    }
                    self.push_incoming(resp);
                }
                "getUserFullInfo" => {
                    let mut resp = json!({
                        "@type": "userFullInfo",
                        "bio": { "text": "Rust dev" },
                        "birthdate": { "day": 16, "month": 7, "year": 1875 }
                    });
                    if let Some(ex) = extra {
                        resp["@extra"] = ex;
                    }
                    self.push_incoming(resp);
                }
                "sendMessage" => {
                    if let Some(ex) = extra {
                        let chat_id = val["chat_id"].as_i64().unwrap();
                        let text = val["input_message_content"]["text"]["text"]
                            .as_str()
                            .unwrap_or("")
                            .to_string();
                        self.push_incoming(json!({
                            "@type": "message",
                            "@extra": ex,
                            "id": 9001,
                            "chat_id": chat_id,
                            "is_outgoing": true,
                            "date": 1_700_000_000,
                            "content": {
                                "@type": "messageText",
                                "text": { "@type": "formattedText", "text": text }
                            }
                        }));
                    }
                }
                "getContacts" => {
                    if let Some(ex) = extra {
                        let ids: Vec<i64> = (1..=12).rev().collect();
                        self.push_incoming(json!({ "@type": "users", "@extra": ex, "user_ids": ids }));
                    }
                }
                "getUser" => {
                    if let Some(ex) = extra {
                        let uid = val["user_id"].as_i64().unwrap();
                        self.push_incoming(json!({
                            "@type": "user",
                            "@extra": ex,
                            "id": uid,
                            "first_name": format!("Name{:02}", 20 - uid),
                            "status": if uid == 2 {
                                json!({ "@type": "userStatusOnline" })
                            } else {
                                json!({ "@type": "userStatusOffline" })
                            }
                        }));
                    }
                }
                "searchChats" => {
                    if let Some(ex) = extra {
                        let ids: Vec<i64> = (101..=112).rev().collect();
                        self.push_incoming(json!({ "@type": "chats", "@extra": ex, "chat_ids": ids }));
                    }
                }
                "getChat" => {
                    if let Some(ex) = extra {
                        let cid = val["chat_id"].as_i64().unwrap();
                        self.push_incoming(json!({
                            "@type": "chat",
                            "@extra": ex,
                            "id": cid,
                            "title": format!("Chat {cid}"),
                            "type": { "@type": "chatTypePrivate", "user_id": cid },
                            "positions": []
                        }));
                    }
                }
                "close" => {
                    self.push_incoming(json!({
                        "@type": "updateAuthorizationState",
                        "authorization_state": { "@type": "authorizationStateClosed" }
                    }));
                }
                _ => {
                    if let Some(ex) = extra {
                        self.push_incoming(json!({ "@type": "ok", "@extra": ex }));
                    }
                }
            }
        }

        fn receive(&self, _timeout_secs: f64) -> Option<String> {
            if let Some(next) = self.incoming.lock().unwrap().pop_front() {
                return Some(next);
            }
            std::thread::sleep(Duration::from_millis(10));
            None
        }

        fn execute(&self, _request_json: &str) -> Option<String> {
            Some(json!({ "@type": "ok" }).to_string())
        }
    }

    fn valid_config() -> ClientConfig {
        ClientConfig {
            api_id: 123456,
            api_hash: "0123456789abcdef0123456789abcdef".to_string(),
            database_directory: "/tmp/miligram-test-db".to_string(),
            files_directory: "/tmp/miligram-test-files".to_string(),
            database_encryption_key: String::new(),
            use_test_dc: true,
            system_language_code: "en".to_string(),
            device_model: "Test".to_string(),
            system_version: "Linux".to_string(),
            application_version: "0.1.0".to_string(),
            tdjson_library_path: None,
        }
    }

    #[test]
    fn missing_credentials_rejected_before_tdlib_init() {
        let mut cfg = valid_config();
        cfg.api_id = 0;
        assert!(matches!(
            MiligramClient::new(cfg).err().unwrap(),
            MiligramError::MissingCredentials { .. }
        ));
    }

    #[tokio::test]
    async fn smoke_auth_transitions_optimistic_send_and_clean_shutdown() {
        let mock = MockTdTransport::new();
        let client = MiligramClient::with_transport(valid_config(), mock.clone()).unwrap();
        let mut rx = client.subscribe_events();
        client.start().unwrap();

        loop {
            if let Ok(CoreEvent::AuthStateChanged {
                state: AuthState::WaitPhoneNumber,
            }) = tokio::time::timeout(Duration::from_secs(2), rx.recv())
                .await
                .unwrap()
            {
                break;
            }
        }

        client.submit_phone_number("+15551234567".into()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        client.submit_auth_code("12345".into()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(client.snapshot().auth_state, AuthState::Ready);

        let me = client.get_me().await.unwrap();
        assert!(me.birthday.as_deref().unwrap_or("").starts_with("Jul 16, 1875"));

        let sent = client.send_text_message(42, "Hello Miligram!".into()).await.unwrap();
        assert_eq!(sent.id, 9001);

        client.shutdown().await.unwrap();
        assert_eq!(client.snapshot().auth_state, AuthState::Closed);
        assert!(mock.sent_types().contains(&"close".to_string()));
    }

    #[test]
    fn markdown_links_media_bounds_and_clean_photo_body() {
        // Received text is never rewritten: no homemade Markdown parsing.
        for raw in ["2*3*4 = 24", "# 1 numara", "**not bold** `x`"] {
            let r = render_rich_text(raw.into(), vec![]);
            assert_eq!(r.plain_text, raw);
            assert!(r.spans.is_empty());
        }
        // A hidden text_url link that is the only entity survives; bare URLs elsewhere autolink.
        let hidden = FormattedSpan {
            start: 0,
            end: 4,
            kind: TextSpanKind::Link,
            url: Some("https://hidden.example".into()),
        };
        let r = render_rich_text("here https://example.com/a.".into(), vec![hidden.clone()]);
        assert_eq!(r.spans[0], hidden);
        assert!(r.spans.iter().any(|s| s.kind == TextSpanKind::Link
            && s.url.as_deref() == Some("https://example.com/a")));

        let msg = tdlib_json::parse_message(&json!({
            "id": 10,
            "chat_id": 100,
            "is_outgoing": true,
            "date": 1_700_000_000,
            "content": {
                "@type": "messagePhoto",
                "photo": { "minithumbnail": { "width": 20, "height": 40, "data": "/9j/AA==" }, "sizes": [{ "width": 600, "height": 1200, "photo": { "id": 55, "size": 204800, "local": { "is_downloading_completed": false, "path": "" } } }] },
                "caption": { "text": "" }
            }
        }))
        .unwrap();
        assert_eq!(msg.media_kind, MediaKind::Photo);
        assert_eq!(msg.media_minithumbnail.as_deref(), Some(&[0xFF, 0xD8, 0xFF, 0x00][..]));
        assert_eq!(msg.text, ""); // No ugly "[Photo]" in message bubble!
        let bounds = fit_media_bounds(msg.media_width, msg.media_height, 320, 280);
        assert_eq!(bounds.width, 140);
        assert_eq!(bounds.height, 280);
        assert_eq!(format_file_size(msg.media_size_bytes), "200.0 KB");
    }

    fn chat_json(id: i64, ty: Value, positions: Value, notif: Value) -> Value {
        json!({
            "@type": "updateNewChat",
            "chat": { "id": id, "title": format!("c{id}"), "type": ty, "positions": positions,
                      "notification_settings": notif }
        })
    }

    fn feed(client: &MiligramClient, v: Value) {
        client.inner.handle_incoming_json(&v.to_string());
    }

    #[test]
    fn main_list_requires_positive_order_and_archive_moves_cleanly() {
        let mock = MockTdTransport::new();
        let client = MiligramClient::with_transport(valid_config(), mock).unwrap();
        let private = json!({ "@type": "chatTypePrivate", "user_id": 5 });
        let main_pos = json!([{ "list": { "@type": "chatListMain" }, "order": "100" }]);
        feed(&client, chat_json(1, private.clone(), main_pos, json!({})));
        // e.g. a searchPublicChats result: known to TDLib but in no list.
        feed(&client, chat_json(2, private.clone(), json!([]), json!({})));
        let ids = |c: Vec<ChatSummary>| c.into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids(client.chats_for_folder(None, false)), vec![1]);

        let pos = |list: &str, order: u64| {
            json!({ "@type": "updateChatPosition", "chat_id": 1,
                    "position": { "list": { "@type": list }, "order": order.to_string(), "is_pinned": false } })
        };
        // Main -> Archive (main removal first), then Archive removal (e.g. left the group).
        feed(&client, pos("chatListMain", 0));
        feed(&client, pos("chatListArchive", 50));
        assert!(ids(client.chats_for_folder(None, false)).is_empty());
        assert_eq!(ids(client.chats_for_folder(None, true)), vec![1]);
        feed(&client, pos("chatListArchive", 0));
        assert!(ids(client.chats_for_folder(None, true)).is_empty());
        assert!(ids(client.chats_for_folder(None, false)).is_empty());
        // Archive -> Main with main added first: the stale archive removal must not clobber it.
        feed(&client, pos("chatListArchive", 50));
        feed(&client, pos("chatListMain", 70));
        feed(&client, pos("chatListArchive", 0));
        assert_eq!(ids(client.chats_for_folder(None, false)), vec![1]);
        assert_eq!(client.chats_for_folder(None, false)[0].order, 70);
    }

    #[test]
    fn scope_mute_applies_to_default_chats_only() {
        let mock = MockTdTransport::new();
        let client = MiligramClient::with_transport(valid_config(), mock).unwrap();
        let group = json!({ "@type": "chatTypeBasicGroup", "basic_group_id": 7 });
        let main_pos = json!([{ "list": { "@type": "chatListMain" }, "order": "100" }]);
        feed(&client, chat_json(1, group.clone(), main_pos.clone(),
            json!({ "use_default_mute_for": true, "mute_for": 0 })));
        feed(&client, chat_json(2, group, main_pos,
            json!({ "use_default_mute_for": false, "mute_for": 0 })));
        feed(&client, json!({
            "@type": "updateScopeNotificationSettings",
            "scope": { "@type": "notificationSettingsScopeGroupChats" },
            "notification_settings": { "mute_for": 3600 }
        }));
        let muted = |id: i64| client.inner.state.read().unwrap().chats[&id].is_muted;
        assert!(muted(1));
        assert!(!muted(2));
    }

    #[test]
    fn cache_deletes_ignored_send_failure_marked_and_untagged_user_not_me() {
        let mock = MockTdTransport::new();
        let client = MiligramClient::with_transport(valid_config(), mock).unwrap();
        let msg = |id: i64, state: Value| json!({
            "id": id, "chat_id": 42, "is_outgoing": true, "date": 1, "sending_state": state,
            "content": { "@type": "messageText", "text": { "text": "hi" } }
        });
        feed(&client, json!({ "@type": "updateNewMessage", "message": msg(5, Value::Null) }));
        feed(&client, json!({ "@type": "updateDeleteMessages", "chat_id": 42,
            "message_ids": [5], "is_permanent": false, "from_cache": true }));
        assert_eq!(client.messages_for_chat(42).len(), 1);

        feed(&client, json!({ "@type": "updateMessageSendFailed", "old_message_id": 5,
            "message": msg(6, json!({ "@type": "messageSendingStateFailed" })),
            "error": { "code": 400, "message": "CHAT_WRITE_FORBIDDEN" } }));
        let msgs = client.messages_for_chat(42);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].delivery_state,
            MessageDeliveryState::Failed { reason: "CHAT_WRITE_FORBIDDEN".into() });

        feed(&client, json!({ "@type": "updateDeleteMessages", "chat_id": 42,
            "message_ids": [6], "is_permanent": true, "from_cache": false }));
        assert!(client.messages_for_chat(42).is_empty());

        // A stray getUser response must not be mistaken for getMe.
        feed(&client, json!({ "@type": "user", "id": 77, "first_name": "Other" }));
        assert!(client.snapshot().me.is_none());
        feed(&client, json!({ "@type": "user", "@extra": EXTRA_GET_ME, "id": 999, "first_name": "Me" }));
        assert_eq!(client.snapshot().me.map(|m| m.id), Some(999));
    }

    #[tokio::test]
    async fn chat_list_updates_are_coalesced_with_final_state() {
        let mock = MockTdTransport::new();
        let client = MiligramClient::with_transport(valid_config(), mock).unwrap();
        let mut rx = client.subscribe_events();
        client.start().unwrap();
        let private = json!({ "@type": "chatTypePrivate", "user_id": 5 });
        let main_pos = json!([{ "list": { "@type": "chatListMain" }, "order": "100" }]);
        for id in 1..=30 {
            feed(&client, chat_json(id, private.clone(), main_pos.clone(), json!({})));
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
        let mut lists = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if let CoreEvent::ChatListUpdated { chats } = ev {
                lists.push(chats.len());
            }
        }
        assert!(!lists.is_empty() && lists.len() <= 2, "{lists:?}");
        assert_eq!(lists.last(), Some(&30));
        client.shutdown().await.unwrap();
    }

    #[test]
    fn indexed_sender_and_file_resolution_and_tail_cap() {
        let mock = MockTdTransport::new();
        let client = MiligramClient::with_transport(valid_config(), mock).unwrap();
        let photo = |id: i64| json!({ "@type": "updateNewMessage", "message": {
            "id": id, "chat_id": 42, "is_outgoing": false, "date": id,
            "sender_id": { "@type": "messageSenderUser", "user_id": 5 },
            "content": { "@type": "messagePhoto", "caption": { "text": "" },
                "photo": { "sizes": [{ "width": 10, "height": 10,
                    "photo": { "id": 55, "size": 1, "local": { "path": "" } } }] } } } });
        feed(&client, photo(1));
        assert_eq!(client.messages_for_chat(42)[0].sender_name, "User #5");
        feed(&client, json!({ "@type": "updateUser", "user": { "id": 5, "first_name": "Ann" } }));
        feed(&client, json!({ "@type": "updateFile", "file": { "id": 55,
            "local": { "path": "/tmp/p.jpg", "is_downloading_completed": true } } }));
        let m = &client.messages_for_chat(42)[0];
        assert_eq!(m.sender_name, "Ann");
        assert_eq!(m.media_path.as_deref(), Some("/tmp/p.jpg"));

        // Never-opened chat: updateNewMessage keeps only the newest 50.
        for id in 2..=80 {
            feed(&client, photo(id));
        }
        let msgs = client.messages_for_chat(42);
        assert_eq!(msgs.len(), 50);
        assert_eq!(msgs.last().map(|m| m.id), Some(80));
    }

    #[test]
    fn parse_markdown_falls_back_to_plain_text() {
        let mock = MockTdTransport::new();
        let client = MiligramClient::with_transport(valid_config(), mock).unwrap();
        // Mock `execute` answers `{"@type":"ok"}`, not a formattedText.
        let ft = client.inner.formatted_text("**hi** 2*3");
        assert_eq!(ft, tdlib_json::plain_formatted_text("**hi** 2*3"));
    }

    #[tokio::test]
    async fn bounded_concurrent_fetches_preserve_order() {
        let mock = MockTdTransport::new();
        let client = MiligramClient::with_transport(valid_config(), mock).unwrap();
        client.start().unwrap();

        // 12 uncached contacts (> FETCH_CONCURRENCY=8) come back sorted alphabetically by display_name.
        let contacts = client.get_contacts().await.unwrap();
        assert_eq!(contacts.len(), 12);
        let names: Vec<&str> = contacts.iter().map(|u| u.display_name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);

        // 12 uncached chats preserve TDLib's exact search order (112 down to 101).
        let found = client.search_chats("ab".into(), 20).await.unwrap();
        let found_ids: Vec<i64> = found.iter().map(|c| c.id).collect();
        let expected_ids: Vec<i64> = (101..=112).rev().collect();
        assert_eq!(found_ids, expected_ids);

        // resolve_members sorts owner -> admin -> online -> name.
        let raw_members = vec![
            json!({ "member_id": { "user_id": 1 }, "status": { "@type": "chatMemberStatusMember" } }),
            json!({ "member_id": { "user_id": 2 }, "status": { "@type": "chatMemberStatusMember" } }),
            json!({ "member_id": { "user_id": 3 }, "status": { "@type": "chatMemberStatusAdministrator" } }),
            json!({ "member_id": { "user_id": 4 }, "status": { "@type": "chatMemberStatusCreator" } }),
        ];
        let members = client.resolve_members(&raw_members).await;
        let member_ids: Vec<i64> = members.iter().map(|m| m.user.id).collect();
        assert_eq!(member_ids, vec![4, 3, 2, 1]);

        client.shutdown().await.unwrap();
    }

    #[test]
    fn notification_groups_respect_mute_silent_preview_and_clear() {
        let mock = MockTdTransport::new();
        let client = MiligramClient::with_transport(valid_config(), mock).unwrap();
        let mut rx = client.subscribe_events();

        let group = json!({ "@type": "chatTypeBasicGroup", "basic_group_id": 9 });
        // Chat 10: unmuted archived group (not in chatListMain at all!)
        let archive_pos = json!([{ "list": { "@type": "chatListArchive" }, "order": "100" }]);
        feed(&client, json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 10, "title": "Archived Team", "type": group, "positions": archive_pos,
                "notification_settings": { "use_default_mute_for": false, "mute_for": 0 }
            }
        }));
        // Chat 11: muted group via scope default
        feed(&client, json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 11, "title": "Noisy Group", "type": group, "positions": [],
                "notification_settings": { "use_default_mute_for": true, "mute_for": 0 }
            }
        }));
        feed(&client, json!({
            "@type": "scopeNotificationSettings",
            "@extra": EXTRA_SCOPE_GROUP,
            "mute_for": 2_147_483_647
        }));
        assert!(client.inner.state.read().unwrap().chats[&11].is_muted);

        feed(&client, json!({ "@type": "updateUser", "user": { "id": 5, "first_name": "Ada" } }));

        let drain = |rx: &mut broadcast::Receiver<CoreEvent>| -> Vec<CoreEvent> {
            let mut out = Vec::new();
            while let Ok(ev) = rx.try_recv() {
                if matches!(ev, CoreEvent::NotificationReceived { .. } | CoreEvent::NotificationCleared { .. }) {
                    out.push(ev);
                }
            }
            out
        };
        let _ = drain(&mut rx);

        let notif_group = |chat_id: i64, gtype: &str, silent: bool, show_preview: bool, text: &str| json!({
            "@type": "updateNotificationGroup",
            "notification_group_id": 1,
            "type": { "@type": gtype },
            "chat_id": chat_id,
            "total_count": 1,
            "added_notifications": [{
                "id": 100,
                "date": 1_700_000_000,
                "is_silent": silent,
                "type": {
                    "@type": "notificationTypeNewMessage",
                    "show_preview": show_preview,
                    "message": {
                        "id": 1, "chat_id": chat_id, "is_outgoing": false, "date": 1_700_000_000,
                        "sender_id": { "@type": "messageSenderUser", "user_id": 5 },
                        "content": { "@type": "messageText", "text": { "text": text } }
                    }
                }
            }],
            "removed_notification_ids": []
        });

        // 1. Unmuted archived chat gets proper group title + sender prefix.
        feed(&client, notif_group(10, "notificationGroupTypeMessages", false, true, "hello"));
        assert_eq!(
            drain(&mut rx),
            vec![CoreEvent::NotificationReceived {
                chat_id: 10,
                title: "Archived Team".into(),
                body: "Ada: hello".into(),
            }]
        );

        // 2. Silent notification emits nothing.
        feed(&client, notif_group(10, "notificationGroupTypeMessages", true, true, "shh"));
        assert!(drain(&mut rx).is_empty());

        // 3. Muted chat ordinary messages are suppressed, while mentions still pass through.
        feed(&client, notif_group(11, "notificationGroupTypeMessages", false, true, "spam"));
        assert!(drain(&mut rx).is_empty());
        feed(&client, notif_group(11, "notificationGroupTypeMentions", false, true, "@you ping"));
        assert_eq!(
            drain(&mut rx),
            vec![CoreEvent::NotificationReceived {
                chat_id: 11,
                title: "Noisy Group".into(),
                body: "Ada: @you ping".into(),
            }]
        );

        // 4. Hidden preview emits empty body.
        feed(&client, notif_group(10, "notificationGroupTypeMessages", false, false, "secret"));
        assert_eq!(
            drain(&mut rx),
            vec![CoreEvent::NotificationReceived {
                chat_id: 10,
                title: "Archived Team".into(),
                body: String::new(),
            }]
        );

        // 5. total_count == 0 clears the notification.
        feed(&client, json!({
            "@type": "updateNotificationGroup",
            "notification_group_id": 1,
            "type": { "@type": "notificationGroupTypeMessages" },
            "chat_id": 10,
            "total_count": 0,
            "added_notifications": [],
            "removed_notification_ids": [100]
        }));
        assert_eq!(drain(&mut rx), vec![CoreEvent::NotificationCleared { chat_id: 10 }]);
    }
}
