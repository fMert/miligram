// SPDX-License-Identifier: GPL-3.0-or-later

//! In-memory reactive UI projection, optimistic message queue, Forkgram sorting,
//! user/file caches, local timestamp/date/size formatting, media sizing, and entity rendering.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::UserPreferences;
use crate::models::{
    AuthState, ChatFolderSummary, ChatKind, ChatSortMode, ChatSummary, CoreSnapshot, FormattedSpan,
    MediaBounds, MediaKind, MessageDeliveryState, MessageItem, MessageReactionItem, RenderedText,
    TextSpanKind, UserProfile,
};
use crate::tdlib_json::single_line_preview;

pub struct CoreState {
    pub auth_state: AuthState,
    pub connection_state: String,
    pub tdlib_available: bool,
    pub me: Option<UserProfile>,
    pub folders: Vec<ChatFolderSummary>,
    pub preferences: UserPreferences,
    pub chats: HashMap<i64, ChatSummary>,
    pub users: HashMap<i64, UserProfile>,
    pub requested_users: HashSet<i64>,
    pub files: HashMap<i32, String>,
    pub requested_files: HashSet<i32>,
    pub manual_downloads: HashSet<i32>,
    pub messages_by_chat: HashMap<i64, Vec<MessageItem>>,
    /// Chats whose history was fetched (i.e. open in a UI); others keep only a capped tail.
    pub history_chats: HashSet<i64>,
    /// user_id -> chats holding messages still labelled "User #id". May be stale; check-before-write.
    pending_sender: HashMap<i64, HashSet<i64>>,
    /// file_id -> chats whose avatar or stored messages reference it. May be stale.
    file_chats: HashMap<i32, HashSet<i64>>,
    /// file_id -> users whose avatar references it. May be stale.
    file_users: HashMap<i32, HashSet<i64>>,
    /// Chats whose notification settings say `use_default_mute_for`.
    pub default_mute_chats: HashSet<i64>,
    /// Scope `mute_for > 0` flags: [private/secret, groups, channels].
    pub scope_muted: [bool; 3],
    next_temp_id: i64,
}

impl CoreState {
    pub fn new(tdlib_available: bool) -> Self {
        Self {
            auth_state: AuthState::Uninitialized,
            connection_state: "Disconnected".to_string(),
            tdlib_available,
            me: None,
            folders: Vec::new(),
            preferences: UserPreferences::default(),
            chats: HashMap::new(),
            users: HashMap::new(),
            requested_users: HashSet::new(),
            files: HashMap::new(),
            requested_files: HashSet::new(),
            manual_downloads: HashSet::new(),
            messages_by_chat: HashMap::new(),
            history_chats: HashSet::new(),
            pending_sender: HashMap::new(),
            file_chats: HashMap::new(),
            file_users: HashMap::new(),
            default_mute_chats: HashSet::new(),
            scope_muted: [false; 3],
            next_temp_id: -1,
        }
    }

    pub fn snapshot(&self) -> CoreSnapshot {
        CoreSnapshot {
            auth_state: self.auth_state.clone(),
            connection_state: self.connection_state.clone(),
            me: self.me.clone(),
            folders: self.folders.clone(),
            chats: self.chats_for_folder(None, false),
            archived_chats: self.chats_for_folder(None, true),
            preferences: self.preferences.clone(),
            tdlib_available: self.tdlib_available,
        }
    }

    pub fn upsert_chat(&mut self, mut chat: ChatSummary) -> Option<i32> {
        if let Some(fid) = chat.avatar_file_id {
            self.track_file_chat(fid, chat.id);
            if let Some(path) = &chat.avatar_path {
                self.cache_file(fid, path.clone());
            } else if let Some(cached) = self.files.get(&fid) {
                chat.avatar_path = Some(cached.clone());
            }
        }
        if let ChatKind::Private { user_id } | ChatKind::Secret { user_id } = chat.kind {
            if let Some(user) = self.users.get(&user_id) {
                if !user.status_text.is_empty() {
                    chat.status_subtitle = user.status_text.clone();
                }
            }
        }
        let need_avatar = if chat.avatar_path.is_none() {
            chat.avatar_file_id
                .filter(|fid| self.mark_file_requested(*fid))
        } else {
            None
        };
        if self.default_mute_chats.contains(&chat.id) {
            chat.is_muted = self.scope_muted[scope_index(&chat.kind)];
        }
        if let Some(prev) = self.chats.get(&chat.id) {
            if chat.typing_status.is_none() {
                chat.typing_status = prev.typing_status.clone();
            }
        }
        self.chats.insert(chat.id, chat);
        need_avatar
    }

    /// Main and Archive are mutually exclusive in TDLib, so `order`/`is_pinned` hold the position
    /// in whichever of the two lists `is_archived` names; order 0 means "not in that list".
    pub fn update_chat_position(
        &mut self,
        chat_id: i64,
        list_type: &str,
        folder_id: Option<i32>,
        order: u64,
        is_pinned: bool,
    ) {
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            match list_type {
                "chatListMain" | "chatListArchive" => {
                    let archive = list_type == "chatListArchive";
                    // A removal from the list the chat is not currently in is stale; ignore it.
                    if order > 0 || chat.is_archived == archive {
                        chat.is_archived = archive && order > 0;
                        chat.order = order;
                        chat.is_pinned = is_pinned && order > 0;
                    }
                }
                "chatListFolder" => {
                    if let Some(fid) = folder_id {
                        if order > 0 {
                            if !chat.folder_ids.contains(&fid) {
                                chat.folder_ids.push(fid);
                            }
                        } else {
                            chat.folder_ids.retain(|&x| x != fid);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub fn update_chat_last_message(&mut self, chat_id: i64, preview: String, timestamp: i64) {
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            chat.last_message_preview = single_line_preview(&preview);
            chat.last_message_timestamp = timestamp;
        }
    }

    pub fn update_chat_unread_count(&mut self, chat_id: i64, unread_count: u32) {
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            chat.unread_count = unread_count;
        }
    }

    pub fn update_chat_read_outbox(&mut self, chat_id: i64, last_read_id: i64) -> bool {
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            chat.last_read_outbox_message_id = last_read_id;
        }
        if let Some(msgs) = self.messages_by_chat.get_mut(&chat_id) {
            let mut changed = false;
            for m in msgs.iter_mut() {
                if m.is_outgoing && m.id > 0 && m.id <= last_read_id && !m.is_read {
                    m.is_read = true;
                    changed = true;
                }
            }
            return changed;
        }
        false
    }

    /// Store a chat's raw notification flags and recompute its effective mute state.
    pub fn set_chat_mute(&mut self, chat_id: i64, use_default: bool, own_muted: bool) {
        if use_default {
            self.default_mute_chats.insert(chat_id);
        } else {
            self.default_mute_chats.remove(&chat_id);
        }
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            chat.is_muted = if use_default {
                self.scope_muted[scope_index(&chat.kind)]
            } else {
                own_muted
            };
        }
    }

    /// Apply `updateScopeNotificationSettings`; returns true when any chat's mute state changed.
    pub fn set_scope_mute(&mut self, scope: usize, muted: bool) -> bool {
        self.scope_muted[scope] = muted;
        let mut changed = false;
        for chat in self.chats.values_mut() {
            if self.default_mute_chats.contains(&chat.id)
                && scope_index(&chat.kind) == scope
                && chat.is_muted != muted
            {
                chat.is_muted = muted;
                changed = true;
            }
        }
        changed
    }

    pub fn update_chat_draft(&mut self, chat_id: i64, draft_text: Option<String>) {
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            chat.draft_text = draft_text;
        }
    }

    pub fn update_chat_typing(&mut self, chat_id: i64, status: Option<String>) {
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            chat.typing_status = status;
        }
    }

    pub fn update_user_full_info(&mut self, user_id: i64, bio: String, birthday: Option<String>) -> Option<UserProfile> {
        if let Some(u) = self.users.get_mut(&user_id) {
            u.bio = bio.clone();
            u.birthday = birthday.clone();
        }
        if let Some(me) = &mut self.me {
            if me.id == user_id {
                me.bio = bio;
                me.birthday = birthday;
                return Some(me.clone());
            }
        }
        None
    }

    pub fn upsert_user(&mut self, mut user: UserProfile) -> (Vec<i64>, bool, Option<i32>) {
        let uid = user.id;
        self.requested_users.remove(&uid);
        // Preserve previously fetched bio/birthday when a plain `updateUser` arrives.
        if let Some(existing) = self.users.get(&uid) {
            if user.bio.is_empty() && !existing.bio.is_empty() {
                user.bio = existing.bio.clone();
            }
            if user.birthday.is_none() && existing.birthday.is_some() {
                user.birthday = existing.birthday.clone();
            }
        }
        if self.users.len() >= MAX_CACHED_USERS && !self.users.contains_key(&uid) {
            // shortcut: arbitrary hash-order eviction over cap (preserves `me`);
            // upgrade to LRU if user cache thrashing appears in long sessions.
            let me_id = self.me.as_ref().map(|m| m.id);
            let mut keep_budget =
                (MAX_CACHED_USERS / 2).saturating_sub(usize::from(me_id.is_some()));
            self.users.retain(|&id, _| {
                if me_id == Some(id) {
                    return true;
                }
                if keep_budget > 0 {
                    keep_budget -= 1;
                    true
                } else {
                    false
                }
            });
            self.prune_dead_file_users();
        }
        if let Some(fid) = user.avatar_file_id {
            if self.file_users.len() >= MAX_CACHED_FILES && !self.file_users.contains_key(&fid) {
                self.prune_dead_file_users();
            }
            self.file_users.entry(fid).or_default().insert(uid);
            if let Some(path) = &user.avatar_path {
                self.cache_file(fid, path.clone());
            } else if let Some(cached) = self.files.get(&fid) {
                user.avatar_path = Some(cached.clone());
            }
        }
        let need_avatar = if user.avatar_path.is_none() {
            user.avatar_file_id
                .filter(|fid| self.mark_file_requested(*fid))
        } else {
            None
        };
        let display_name = user.display_name.clone();
        let status_text = user.status_text.clone();
        self.users.insert(uid, user.clone());
        if self.me.as_ref().is_some_and(|m| m.id == uid) {
            self.me = Some(user);
        }

        let mut chat_changed = false;
        if !status_text.is_empty() {
            for chat in self.chats.values_mut() {
                if matches!(chat.kind, ChatKind::Private { user_id } | ChatKind::Secret { user_id } if user_id == uid)
                {
                    if chat.status_subtitle != status_text {
                        chat.status_subtitle = status_text.clone();
                        chat_changed = true;
                    }
                }
            }
        }

        let placeholder = format!("User #{uid}");
        let mut affected = Vec::new();
        for chat_id in self.pending_sender.remove(&uid).unwrap_or_default() {
            let Some(msgs) = self.messages_by_chat.get_mut(&chat_id) else { continue };
            let mut changed = false;
            for msg in msgs.iter_mut() {
                if msg.sender_name == placeholder {
                    msg.sender_name = display_name.clone();
                    changed = true;
                }
            }
            if changed {
                affected.push(chat_id);
            }
        }
        (affected, chat_changed, need_avatar)
    }

    pub fn update_user_status(&mut self, user_id: i64, status_text: String) -> bool {
        if let Some(u) = self.users.get_mut(&user_id) {
            u.status_text = status_text.clone();
        }
        let mut changed = false;
        for chat in self.chats.values_mut() {
            if matches!(chat.kind, ChatKind::Private { user_id: uid } | ChatKind::Secret { user_id: uid } if uid == user_id)
            {
                if chat.status_subtitle != status_text {
                    chat.status_subtitle = status_text.clone();
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn update_file_path(&mut self, file_id: i32, local_path: String) -> (bool, Vec<i64>, bool) {
        self.cache_file(file_id, local_path.clone());
        self.manual_downloads.remove(&file_id);
        let mut chats_changed = false;
        for uid in self.file_users.get(&file_id).into_iter().flatten() {
            if let Some(u) = self.users.get_mut(uid).filter(|u| u.avatar_file_id == Some(file_id)) {
                u.avatar_path = Some(local_path.clone());
            }
        }
        let mut me_changed = false;
        if let Some(me) = &mut self.me {
            if me.avatar_file_id == Some(file_id) && me.avatar_path.as_deref() != Some(&local_path) {
                me.avatar_path = Some(local_path.clone());
                me_changed = true;
            }
        }
        let mut affected = Vec::new();
        for &chat_id in self.file_chats.get(&file_id).into_iter().flatten() {
            if let Some(chat) = self.chats.get_mut(&chat_id) {
                if chat.avatar_file_id == Some(file_id) && chat.avatar_path.as_deref() != Some(&local_path) {
                    chat.avatar_path = Some(local_path.clone());
                    chats_changed = true;
                }
            }
            let Some(msgs) = self.messages_by_chat.get_mut(&chat_id) else { continue };
            let mut changed = false;
            for m in msgs.iter_mut() {
                if m.media_file_id == Some(file_id) && m.media_path.as_deref() != Some(&local_path) {
                    m.media_path = Some(local_path.clone());
                    changed = true;
                }
                if m.download_file_id == Some(file_id) && m.download_path.as_deref() != Some(&local_path) {
                    m.download_path = Some(local_path.clone());
                    changed = true;
                }
            }
            if changed {
                affected.push(chat_id);
            }
        }
        (chats_changed, affected, me_changed)
    }

    /// Resolve sender names, cached media paths, read checkmarks, and reply previews.
    /// `allow_auto_download` caps background thumbnail/photo fetches on big media chats.
    pub fn enrich_message(
        &mut self,
        msg: &mut MessageItem,
        allow_auto_download: bool,
    ) -> (Option<i64>, Option<i32>) {
        let mut missing_uid = None;
        if let Some(raw_id) = msg.sender_name.strip_prefix("User #") {
            if let Ok(uid) = raw_id.parse::<i64>() {
                if let Some(user) = self.users.get(&uid) {
                    msg.sender_name = user.display_name.clone();
                } else {
                    self.pending_sender.entry(uid).or_default().insert(msg.chat_id);
                    if self.mark_user_requested(uid) {
                        missing_uid = Some(uid);
                    }
                }
            }
        } else if let Some(raw_id) = msg.sender_name.strip_prefix("Chat #") {
            if let Ok(cid) = raw_id.parse::<i64>() {
                if let Some(chat) = self.chats.get(&cid) {
                    msg.sender_name = chat.title.clone();
                }
            }
        }

        if msg.is_outgoing && msg.id > 0 {
            if let Some(chat) = self.chats.get(&msg.chat_id) {
                if msg.id <= chat.last_read_outbox_message_id {
                    msg.is_read = true;
                }
            }
        }

        if msg.reply_preview.is_none() {
            if let Some(rid) = msg.reply_to_message_id {
                if let Some(msgs) = self.messages_by_chat.get(&msg.chat_id) {
                    if let Some(orig) = msgs.iter().find(|m| m.id == rid) {
                        msg.reply_preview = Some(format!(
                            "{}: {}",
                            orig.sender_name,
                            reply_snippet(orig)
                        ));
                    }
                }
            }
        }

        for fid in [msg.download_file_id, msg.media_file_id].into_iter().flatten() {
            self.track_file_chat(fid, msg.chat_id);
        }
        if let Some(dl_fid) = msg.download_file_id {
            if let Some(path) = &msg.download_path {
                self.cache_file(dl_fid, path.clone());
            } else if let Some(cached) = self.files.get(&dl_fid) {
                msg.download_path = Some(cached.clone());
            }
        }

        let mut auto_dl_fid = None;
        if let Some(fid) = msg.media_file_id {
            if let Some(path) = &msg.media_path {
                self.cache_file(fid, path.clone());
            } else if let Some(cached) = self.files.get(&fid) {
                msg.media_path = Some(cached.clone());
            } else if allow_auto_download
                && matches!(
                    msg.media_kind,
                    MediaKind::Photo | MediaKind::Sticker | MediaKind::Animation | MediaKind::Video | MediaKind::VideoNote
                )
                && self.mark_file_requested(fid)
            {
                auto_dl_fid = Some(fid);
            }
        }

        (missing_uid, auto_dl_fid)
    }

    // ponytail: full filter+sort+clone per (100ms-coalesced) emission; send deltas if lists grow large.
    pub fn sorted_chats(&self) -> Vec<ChatSummary> {
        self.chats_for_folder(None, false)
    }

    pub fn chats_for_folder(&self, folder_id: Option<i32>, archived: bool) -> Vec<ChatSummary> {
        let mut list: Vec<ChatSummary> = self
            .chats
            .values()
            .filter(|c| {
                if archived {
                    c.is_archived && c.order > 0
                } else if let Some(fid) = folder_id {
                    c.folder_ids.contains(&fid)
                } else {
                    !c.is_archived && c.order > 0
                }
            })
            .cloned()
            .collect();
        let mode = self.preferences.chat_sort_mode;
        list.sort_by(|a, b| compare_chats(a, b, mode));
        list
    }

    pub fn insert_optimistic_message(
        &mut self,
        chat_id: i64,
        topic_id: Option<i32>,
        text: String,
        reply_to_message_id: Option<i64>,
        now_secs: i64,
    ) -> MessageItem {
        let temp_id = self.next_temp_id;
        self.next_temp_id -= 1;
        let local_id = format!("local-{}", -temp_id);
        let reply_preview = reply_to_message_id.and_then(|rid| {
            self.messages_by_chat.get(&chat_id).and_then(|msgs| {
                msgs.iter()
                    .find(|m| m.id == rid)
                    .map(|m| format!("{}: {}", m.sender_name, reply_snippet(m)))
            })
        });

        let item = MessageItem {
            id: temp_id,
            local_id: Some(local_id),
            chat_id,
            topic_id,
            sender_name: "You".to_string(),
            is_outgoing: true,
            text: text.clone(),
            entities: Vec::new(),
            timestamp: now_secs,
            delivery_state: MessageDeliveryState::Sending,
            is_read: false,
            is_edited: false,
            reply_to_message_id,
            reply_preview,
            media_kind: MediaKind::None,
            media_file_id: None,
            media_path: None,
            media_width: 0,
            media_height: 0,
            media_file_name: None,
            media_size_bytes: 0,
            download_file_id: None,
            download_path: None,
            reactions: Vec::new(),
            media_minithumbnail: None,
        };

        let entry = self.messages_by_chat.entry(chat_id).or_default();
        entry.push(item.clone());
        sort_messages(entry);
        self.update_chat_last_message(chat_id, text, now_secs);
        item
    }

    pub fn reconcile_optimistic_message(
        &mut self,
        local_id: &str,
        mut confirmed: MessageItem,
    ) -> Vec<MessageItem> {
        let _ = self.enrich_message(&mut confirmed, true);
        let entry = self.messages_by_chat.entry(confirmed.chat_id).or_default();
        entry.retain(|m| m.local_id.as_deref() != Some(local_id) && m.id != confirmed.id);
        entry.push(confirmed.clone());
        sort_messages(entry);
        let list = entry.clone();
        self.update_chat_last_message(confirmed.chat_id, reply_snippet(&confirmed), confirmed.timestamp);
        list
    }

    pub fn fail_optimistic_message(
        &mut self,
        chat_id: i64,
        local_id: &str,
        reason: String,
    ) -> Vec<MessageItem> {
        let entry = self.messages_by_chat.entry(chat_id).or_default();
        if let Some(msg) = entry
            .iter_mut()
            .find(|m| m.local_id.as_deref() == Some(local_id))
        {
            msg.delivery_state = MessageDeliveryState::Failed { reason };
        }
        entry.clone()
    }

    pub fn reconcile_send_succeeded(
        &mut self,
        old_message_id: i64,
        mut message: MessageItem,
    ) -> Vec<MessageItem> {
        let _ = self.enrich_message(&mut message, true);
        let entry = self.messages_by_chat.entry(message.chat_id).or_default();
        entry.retain(|m| m.id != old_message_id && m.id != message.id);
        entry.push(message.clone());
        sort_messages(entry);
        let list = entry.clone();
        self.update_chat_last_message(message.chat_id, reply_snippet(&message), message.timestamp);
        list
    }

    pub fn upsert_message(
        &mut self,
        mut message: MessageItem,
    ) -> (Vec<MessageItem>, Option<i64>, Option<i32>) {
        let (missing_uid, auto_dl) = self.enrich_message(&mut message, true);
        let chat_id = message.chat_id;
        let entry = self.messages_by_chat.entry(chat_id).or_default();
        if let Some(existing) = entry.iter_mut().find(|m| m.id == message.id) {
            *existing = message.clone();
        } else {
            entry.push(message.clone());
        }
        sort_messages(entry);
        let trimmed = !self.history_chats.contains(&chat_id) && entry.len() > MESSAGE_TAIL_CAP;
        if trimmed {
            trim_to_newest(entry, MESSAGE_TAIL_CAP);
        }
        let out = entry.clone();
        if trimmed {
            self.prune_chat_indexes(chat_id);
        }
        (out, missing_uid, auto_dl)
    }

    /// Drop a closed chat's scrolled-in history, keeping the newest tail for previews,
    /// and prune dead `file_chats` / `pending_sender` references for that chat.
    pub fn trim_chat_messages(&mut self, chat_id: i64) {
        self.history_chats.remove(&chat_id);
        if let Some(entry) = self.messages_by_chat.get_mut(&chat_id) {
            trim_to_newest(entry, MESSAGE_TAIL_CAP);
        }
        self.prune_chat_indexes(chat_id);
    }

    pub fn merge_messages(
        &mut self,
        chat_id: i64,
        mut incoming: Vec<MessageItem>,
    ) -> (Vec<MessageItem>, Vec<i64>, Vec<i32>) {
        // Sort newest-first momentarily so we only auto-download thumbnails/photos for the newest 12 items,
        // avoiding a download + UI-redraw storm when opening large media-heavy chats.
        incoming.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| b.id.cmp(&a.id)));
        let mut missing_uids = Vec::new();
        let mut auto_dl_fids = Vec::new();
        let mut resolved = Vec::with_capacity(incoming.len());
        for (idx, mut msg) in incoming.into_iter().enumerate() {
            let (uid, fid) = self.enrich_message(&mut msg, idx < 12);
            if let Some(u) = uid {
                missing_uids.push(u);
            }
            if let Some(f) = fid {
                auto_dl_fids.push(f);
            }
            resolved.push(msg);
        }
        self.history_chats.insert(chat_id);
        let entry = self.messages_by_chat.entry(chat_id).or_default();
        let mut index_by_id: HashMap<i64, usize> =
            entry.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
        for msg in resolved {
            if let Some(&idx) = index_by_id.get(&msg.id) {
                entry[idx] = msg;
            } else {
                index_by_id.insert(msg.id, entry.len());
                entry.push(msg);
            }
        }
        sort_messages(entry);
        let previews: HashMap<i64, String> = entry
            .iter()
            .map(|m| (m.id, format!("{}: {}", m.sender_name, reply_snippet(m))))
            .collect();
        for msg in entry.iter_mut() {
            if msg.reply_preview.is_none() {
                if let Some(rid) = msg.reply_to_message_id {
                    if let Some(p) = previews.get(&rid) {
                        msg.reply_preview = Some(p.clone());
                    }
                }
            }
        }
        (entry.clone(), missing_uids, auto_dl_fids)
    }

    pub fn update_message_content(
        &mut self,
        chat_id: i64,
        message_id: i64,
        new_text: String,
        new_entities: Vec<FormattedSpan>,
        edited: bool,
    ) -> Option<Vec<MessageItem>> {
        let entry = self.messages_by_chat.get_mut(&chat_id)?;
        let msg = entry.iter_mut().find(|m| m.id == message_id)?;
        msg.text = new_text;
        msg.entities = new_entities;
        if edited {
            msg.is_edited = true;
        }
        Some(entry.clone())
    }

    pub fn update_message_reactions(
        &mut self,
        chat_id: i64,
        message_id: i64,
        reactions: Vec<MessageReactionItem>,
    ) -> Option<Vec<MessageItem>> {
        let entry = self.messages_by_chat.get_mut(&chat_id)?;
        let msg = entry.iter_mut().find(|m| m.id == message_id)?;
        msg.reactions = reactions;
        Some(entry.clone())
    }

    pub fn remove_messages(&mut self, chat_id: i64, message_ids: &[i64]) -> Vec<MessageItem> {
        let entry = self.messages_by_chat.entry(chat_id).or_default();
        entry.retain(|m| !message_ids.contains(&m.id));
        entry.clone()
    }

    pub fn messages_for_chat(&self, chat_id: i64) -> Vec<MessageItem> {
        self.messages_by_chat
            .get(&chat_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn messages_for_topic(&self, chat_id: i64, topic_id: i32) -> Vec<MessageItem> {
        self.messages_by_chat
            .get(&chat_id)
            .map(|msgs| {
                msgs.iter()
                    .filter(|m| m.topic_id == Some(topic_id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn pinned_file_ids(&self) -> HashSet<i32> {
        let mut pinned: HashSet<i32> = self
            .chats
            .values()
            .filter_map(|c| c.avatar_file_id)
            .collect();
        if let Some(fid) = self.me.as_ref().and_then(|m| m.avatar_file_id) {
            pinned.insert(fid);
        }
        pinned
    }

    fn cache_file(&mut self, fid: i32, path: String) {
        self.requested_files.remove(&fid);
        if self.files.len() >= MAX_CACHED_FILES && !self.files.contains_key(&fid) {
            let pinned = self.pinned_file_ids();
            cap_file_map(&mut self.files, fid, &pinned);
        }
        self.files.insert(fid, path);
    }

    fn track_file_chat(&mut self, fid: i32, chat_id: i64) {
        if self.file_chats.len() >= MAX_CACHED_FILES && !self.file_chats.contains_key(&fid) {
            let pinned = self.pinned_file_ids();
            cap_file_map(&mut self.file_chats, fid, &pinned);
        }
        self.file_chats.entry(fid).or_default().insert(chat_id);
    }

    fn mark_file_requested(&mut self, fid: i32) -> bool {
        cap_set_before_insert(&mut self.requested_files, &fid, MAX_CACHED_FILES);
        self.requested_files.insert(fid)
    }

    fn mark_user_requested(&mut self, uid: i64) -> bool {
        cap_set_before_insert(&mut self.requested_users, &uid, MAX_CACHED_USERS);
        self.requested_users.insert(uid)
    }

    fn prune_dead_file_users(&mut self) {
        let users = &self.users;
        self.file_users.retain(|&fid, uids| {
            uids.retain(|u| users.get(u).and_then(|p| p.avatar_file_id) == Some(fid));
            !uids.is_empty()
        });
    }

    fn prune_chat_indexes(&mut self, chat_id: i64) {
        let mut live_files: HashSet<i32> = self
            .chats
            .get(&chat_id)
            .and_then(|c| c.avatar_file_id)
            .into_iter()
            .collect();
        let mut live_pending: HashSet<i64> = HashSet::new();
        if let Some(msgs) = self.messages_by_chat.get(&chat_id) {
            for m in msgs {
                live_files.extend([m.media_file_id, m.download_file_id].into_iter().flatten());
                if let Some(uid) = m
                    .sender_name
                    .strip_prefix("User #")
                    .and_then(|s| s.parse().ok())
                {
                    live_pending.insert(uid);
                }
            }
        }
        self.file_chats.retain(|fid, chats| {
            if !live_files.contains(fid) {
                chats.remove(&chat_id);
            }
            !chats.is_empty()
        });
        self.pending_sender.retain(|uid, chats| {
            if !live_pending.contains(uid) {
                chats.remove(&chat_id);
            }
            !chats.is_empty()
        });
    }
}

/// Index into `CoreState::scope_muted` for TDLib's notification scope of this chat kind.
pub fn scope_index(kind: &ChatKind) -> usize {
    match kind {
        ChatKind::Private { .. } | ChatKind::Secret { .. } => 0,
        ChatKind::BasicGroup { .. } | ChatKind::Supergroup { .. } => 1,
        ChatKind::Channel { .. } => 2,
    }
}

fn reply_snippet(msg: &MessageItem) -> String {
    if !msg.text.is_empty() {
        return single_line_preview(&msg.text);
    }
    if let Some(name) = &msg.media_file_name {
        return name.clone();
    }
    match msg.media_kind {
        MediaKind::Photo => "Photo".to_string(),
        MediaKind::Video => "Video".to_string(),
        MediaKind::Document => "File".to_string(),
        MediaKind::Audio => "Audio".to_string(),
        MediaKind::Voice => "Voice message".to_string(),
        MediaKind::Sticker => "Sticker".to_string(),
        MediaKind::Animation => "GIF".to_string(),
        MediaKind::VideoNote => "Video message".to_string(),
        MediaKind::None => String::new(),
    }
}

fn compare_chats(a: &ChatSummary, b: &ChatSummary, mode: ChatSortMode) -> Ordering {
    match mode {
        ChatSortMode::Default => b
            .is_pinned
            .cmp(&a.is_pinned)
            .then_with(|| b.order.cmp(&a.order))
            .then_with(|| b.last_message_timestamp.cmp(&a.last_message_timestamp))
            .then_with(|| a.id.cmp(&b.id)),
        ChatSortMode::UnreadFirst => (b.unread_count > 0)
            .cmp(&(a.unread_count > 0))
            .then_with(|| b.unread_count.cmp(&a.unread_count))
            .then_with(|| b.order.cmp(&a.order))
            .then_with(|| b.last_message_timestamp.cmp(&a.last_message_timestamp)),
        ChatSortMode::Alphabetical => a
            .title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.id.cmp(&b.id)),
        ChatSortMode::PinnedThenUnread => b
            .is_pinned
            .cmp(&a.is_pinned)
            .then_with(|| (b.unread_count > 0).cmp(&(a.unread_count > 0)))
            .then_with(|| b.order.cmp(&a.order))
            .then_with(|| b.last_message_timestamp.cmp(&a.last_message_timestamp)),
    }
}

// ponytail: closed/never-opened chats keep only the newest 50 messages (plus optimistic ones);
// UIs refetch history on open. Raise or make it per-chat if previews need more.
const MESSAGE_TAIL_CAP: usize = 50;
const MAX_CACHED_USERS: usize = 2_000;
const MAX_CACHED_FILES: usize = 4_000;

// shortcut: arbitrary hash-order eviction over cap (preserves `me` and active chat avatars);
// upgrade to LRU if cache thrashing shows up in long sessions.
fn cap_file_map<V>(map: &mut HashMap<i32, V>, incoming_fid: i32, pinned: &HashSet<i32>) {
    if map.len() < MAX_CACHED_FILES || map.contains_key(&incoming_fid) {
        return;
    }
    let mut keep_budget = (MAX_CACHED_FILES / 2).saturating_sub(pinned.len());
    map.retain(|fid, _| {
        if pinned.contains(fid) {
            return true;
        }
        if keep_budget > 0 {
            keep_budget -= 1;
            true
        } else {
            false
        }
    });
}

fn cap_set_before_insert<T: Eq + std::hash::Hash>(set: &mut HashSet<T>, key: &T, max: usize) {
    if set.len() >= max && !set.contains(key) {
        let mut keep = max / 2;
        set.retain(|_| {
            if keep > 0 {
                keep -= 1;
                true
            } else {
                false
            }
        });
    }
}

/// `messages` is sorted oldest-first; keeps the newest `cap` plus unsent optimistic messages.
fn trim_to_newest(messages: &mut Vec<MessageItem>, cap: usize) {
    let cut = messages.len().saturating_sub(cap);
    let mut idx = 0;
    messages.retain(|m| {
        idx += 1;
        idx > cut || m.id < 0 || m.local_id.is_some()
    });
}

fn sort_messages(messages: &mut [MessageItem]) {
    messages.sort_by(|a, b| a.timestamp.cmp(&b.timestamp).then_with(|| a.id.cmp(&b.id)));
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct LocalDateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

pub(crate) fn local_datetime(unix_secs: i64) -> LocalDateTime {
    #[cfg(unix)]
    {
        let t = unix_secs as libc::time_t;
        let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
        // SAFETY: `localtime_r` is thread-safe and writes into `tm` when returning non-null.
        let ptr = unsafe { libc::localtime_r(&t, tm.as_mut_ptr()) };
        if !ptr.is_null() {
            let tm = unsafe { tm.assume_init() };
            return LocalDateTime {
                year: tm.tm_year + 1900,
                month: (tm.tm_mon + 1) as u32,
                day: tm.tm_mday as u32,
                hour: tm.tm_hour as u32,
                minute: tm.tm_min as u32,
                second: tm.tm_sec as u32,
            };
        }
    }
    let secs_of_day = unix_secs.rem_euclid(86_400);
    LocalDateTime {
        year: 1970,
        month: 1,
        day: 1,
        hour: (secs_of_day / 3_600) as u32,
        minute: ((secs_of_day % 3_600) / 60) as u32,
        second: (secs_of_day % 60) as u32,
    }
}

pub(crate) fn current_local_date() -> (i32, u32, u32) {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let dt = local_datetime(now_secs);
    (dt.year, dt.month, dt.day)
}

#[uniffi::export]
pub fn format_timestamp(unix_secs: i64, exact: bool) -> String {
    if unix_secs <= 0 {
        return String::new();
    }
    let dt = local_datetime(unix_secs);
    if exact {
        format!("{:02}:{:02}:{:02}", dt.hour, dt.minute, dt.second)
    } else {
        format!("{:02}:{:02}", dt.hour, dt.minute)
    }
}

#[uniffi::export]
pub fn format_date_label(unix_secs: i64) -> String {
    if unix_secs <= 0 {
        return String::new();
    }
    let dt = local_datetime(unix_secs);
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let today = local_datetime(now_secs);
    let yesterday = local_datetime(now_secs.saturating_sub(86_400));

    if (dt.year, dt.month, dt.day) == (today.year, today.month, today.day) {
        return "Today".to_string();
    }
    if (dt.year, dt.month, dt.day) == (yesterday.year, yesterday.month, yesterday.day) {
        return "Yesterday".to_string();
    }
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mon = MONTHS
        .get(dt.month.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("???");
    if dt.year == today.year {
        format!("{} {mon}", dt.day)
    } else {
        format!("{} {mon} {}", dt.day, dt.year)
    }
}

#[uniffi::export]
pub fn format_file_size(bytes: i64) -> String {
    if bytes <= 0 {
        return String::new();
    }
    let b = bytes as f64;
    if b < 1024.0 {
        format!("{bytes} B")
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", b / (1024.0 * 1024.0 * 1024.0))
    }
}

/// Fit media `(width, height)` proportionally inside `(max_w, max_h)` so images never overflow
/// message bubbles and never cause layout shifts while decoding.
#[uniffi::export]
pub fn fit_media_bounds(width: u32, height: u32, max_w: u32, max_h: u32) -> MediaBounds {
    if width == 0 || height == 0 {
        return MediaBounds {
            width: max_w.min(280),
            height: max_h.min(200),
        };
    }
    let scale = (max_w as f32 / width as f32)
        .min(max_h as f32 / height as f32)
        .min(1.0);
    MediaBounds {
        width: ((width as f32 * scale).round() as u32).clamp(64, max_w),
        height: ((height as f32 * scale).round() as u32).clamp(64, max_h),
    }
}

#[uniffi::export]
pub fn extract_urls(text: String) -> Vec<String> {
    text.split_whitespace()
        .filter_map(|tok| {
            let trimmed = tok.trim_matches(|c: char| {
                matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | ',' | ';')
            });
            if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
                Some(trimmed.trim_end_matches('.').to_string())
            } else {
                None
            }
        })
        .collect()
}

/// Render TDLib `formattedText` entities as-is (received text is never rewritten) plus
/// auto-linked bare `https://...` URLs into UTF-8 byte-range spans.
#[uniffi::export]
pub fn render_rich_text(text: String, tdlib_entities: Vec<FormattedSpan>) -> RenderedText {
    let mut spans = tdlib_entities;
    // Auto-link any bare http(s):// URLs not already covered by a Link span.
    append_bare_url_spans(&text, &mut spans);
    spans.sort_by_key(|s| (s.start, s.end));
    RenderedText {
        plain_text: text,
        spans,
    }
}

fn append_bare_url_spans(plain: &str, spans: &mut Vec<FormattedSpan>) {
    let mut search_from = 0usize;
    while search_from < plain.len() {
        let next_https = plain[search_from..].find("https://");
        let next_http = plain[search_from..].find("http://");
        let rel = match (next_https, next_http) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => break,
        };
        let start = search_from + rel;
        let mut end = plain[start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
            .map(|off| start + off)
            .unwrap_or(plain.len());
        while end > start
            && matches!(
                plain.as_bytes()[end - 1],
                b'.' | b',' | b';' | b')' | b']'
            )
        {
            end -= 1;
        }
        let s = start as u32;
        let e = end as u32;
        let overlaps_link = spans
            .iter()
            .any(|sp| sp.kind == TextSpanKind::Link && sp.start < e && sp.end > s);
        if s < e && !overlaps_link {
            spans.push(FormattedSpan {
                start: s,
                end: e,
                kind: TextSpanKind::Link,
                url: Some(plain[start..end].to_string()),
            });
        }
        search_from = end.max(start + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_msg(chat_id: i64, id: i64, ts: i64, sender: &str, text: &str) -> MessageItem {
        MessageItem {
            id,
            local_id: None,
            chat_id,
            topic_id: None,
            sender_name: sender.to_string(),
            is_outgoing: false,
            text: text.to_string(),
            entities: Vec::new(),
            timestamp: ts,
            delivery_state: MessageDeliveryState::Sent,
            is_read: false,
            is_edited: false,
            reply_to_message_id: None,
            reply_preview: None,
            media_kind: MediaKind::None,
            media_file_id: None,
            media_path: None,
            media_width: 0,
            media_height: 0,
            media_file_name: None,
            media_size_bytes: 0,
            download_file_id: None,
            download_path: None,
            reactions: Vec::new(),
            media_minithumbnail: None,
        }
    }

    fn mk_user(id: i64, avatar_fid: Option<i32>, avatar_path: Option<&str>) -> UserProfile {
        UserProfile {
            id,
            first_name: format!("U{id}"),
            last_name: String::new(),
            display_name: format!("U{id}"),
            username: String::new(),
            phone_number: String::new(),
            bio: String::new(),
            birthday: None,
            status_text: String::new(),
            avatar_file_id: avatar_fid,
            avatar_path: avatar_path.map(str::to_string),
        }
    }

    fn mk_chat(id: i64, avatar_fid: Option<i32>, avatar_path: Option<&str>) -> ChatSummary {
        ChatSummary {
            id,
            title: format!("Chat {id}"),
            kind: ChatKind::Private { user_id: id },
            is_forum: false,
            last_message_preview: String::new(),
            last_message_timestamp: 0,
            unread_count: 0,
            is_pinned: false,
            is_muted: false,
            is_archived: false,
            folder_ids: Vec::new(),
            order: 1,
            last_read_outbox_message_id: 0,
            avatar_file_id: avatar_fid,
            avatar_path: avatar_path.map(str::to_string),
            typing_status: None,
            status_subtitle: String::new(),
            draft_text: None,
        }
    }

    #[test]
    fn merge_messages_updates_in_place_without_duplicates_and_orders_chronologically() {
        let mut st = CoreState::new(true);
        st.merge_messages(
            1,
            vec![
                mk_msg(1, 30, 300, "Bob", "third"),
                mk_msg(1, 10, 100, "Ann", "first"),
            ],
        );

        let mut reply = mk_msg(1, 25, 250, "Bob", "reply");
        reply.reply_to_message_id = Some(5);
        let (merged, _, _) = st.merge_messages(
            1,
            vec![
                mk_msg(1, 10, 100, "Ann", "first-edited"),
                mk_msg(1, 5, 50, "Ann", "zero"),
                mk_msg(1, 20, 200, "Bob", "second"),
                mk_msg(1, 20, 200, "Bob", "second-dup"),
                reply,
            ],
        );

        let ids: Vec<i64> = merged.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec![5, 10, 20, 25, 30]);
        assert_eq!(merged[1].text, "first-edited");
        assert_eq!(merged[2].text, "second-dup");
        assert_eq!(merged[3].reply_preview.as_deref(), Some("Ann: zero"));
    }

    #[test]
    fn trim_chat_messages_cleans_stale_indexes_and_caches_stay_bounded() {
        let mut st = CoreState::new(true);
        st.upsert_chat(mk_chat(1, Some(999), Some("/a/chat1.jpg")));

        let incoming: Vec<MessageItem> = (1..=70)
            .map(|i| {
                let mut m = mk_msg(1, i, i * 10, &format!("User #{}", 1000 + i), "hi");
                m.media_kind = MediaKind::Photo;
                m.media_file_id = Some(5000 + i as i32);
                m
            })
            .collect();
        st.merge_messages(1, incoming);
        assert_eq!(st.messages_for_chat(1).len(), 70);

        st.trim_chat_messages(1);
        assert_eq!(st.messages_for_chat(1).len(), MESSAGE_TAIL_CAP);
        // Chat avatar and newest tail remain tracked; dropped older messages are pruned.
        assert!(st.file_chats.contains_key(&999));
        assert!(st.file_chats.contains_key(&5070));
        assert!(!st.file_chats.contains_key(&5001));
        assert!(st.pending_sender.contains_key(&1070));
        assert!(!st.pending_sender.contains_key(&1001));

        // Pin `me` and active chat avatar, then flood all caches past their caps.
        let me = mk_user(1, Some(777), Some("/a/me.jpg"));
        st.me = Some(me.clone());
        st.upsert_user(me);

        for uid in 2..=(MAX_CACHED_USERS as i64 + 300) {
            let fid = 10_000 + uid as i32;
            st.upsert_user(mk_user(uid, Some(fid), None));
            let mut m = mk_msg(2, uid, uid, &format!("User #{}", 50_000 + uid), "x");
            m.media_kind = MediaKind::Photo;
            m.media_file_id = Some(fid);
            st.enrich_message(&mut m, true);
        }
        for fid in 100_000..(100_000 + MAX_CACHED_FILES as i32 + 300) {
            st.update_file_path(fid, format!("/f/{fid}"));
            st.track_file_chat(fid, 2);
            st.mark_file_requested(fid + 50_000);
        }

        assert!(st.users.len() <= MAX_CACHED_USERS);
        assert!(st.requested_users.len() <= MAX_CACHED_USERS);
        assert!(st.files.len() <= MAX_CACHED_FILES);
        assert!(st.requested_files.len() <= MAX_CACHED_FILES);
        assert!(st.file_users.len() <= MAX_CACHED_FILES);
        assert!(st.file_chats.len() <= MAX_CACHED_FILES);
        // `me` and pinned chat/me avatars survive eviction.
        assert!(st.users.contains_key(&1));
        assert!(st.files.contains_key(&777));
        assert!(st.files.contains_key(&999));
        assert!(st.file_chats.contains_key(&999));
    }
}
