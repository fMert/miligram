// SPDX-License-Identifier: GPL-3.0-or-later

//! In-memory reactive UI projection, optimistic message queue, Forkgram sorting,
//! user/file caches, local timestamp/date/size formatting, media sizing, and rich Markdown/entity rendering.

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
            if let Some(path) = &chat.avatar_path {
                self.files.insert(fid, path.clone());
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
                .filter(|fid| self.requested_files.insert(*fid))
        } else {
            None
        };
        if let Some(prev) = self.chats.get(&chat.id) {
            if chat.typing_status.is_none() {
                chat.typing_status = prev.typing_status.clone();
            }
        }
        self.chats.insert(chat.id, chat);
        need_avatar
    }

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
                "chatListMain" => {
                    chat.order = order;
                    chat.is_pinned = is_pinned;
                    if order > 0 {
                        chat.is_archived = false;
                    }
                }
                "chatListArchive" => {
                    chat.is_archived = order > 0;
                    if order > 0 {
                        chat.order = order;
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

    pub fn update_chat_muted(&mut self, chat_id: i64, is_muted: bool) {
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            chat.is_muted = is_muted;
        }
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
        // Preserve previously fetched bio/birthday when a plain `updateUser` arrives.
        if let Some(existing) = self.users.get(&user.id) {
            if user.bio.is_empty() && !existing.bio.is_empty() {
                user.bio = existing.bio.clone();
            }
            if user.birthday.is_none() && existing.birthday.is_some() {
                user.birthday = existing.birthday.clone();
            }
        }
        if let Some(fid) = user.avatar_file_id {
            if let Some(path) = &user.avatar_path {
                self.files.insert(fid, path.clone());
            } else if let Some(cached) = self.files.get(&fid) {
                user.avatar_path = Some(cached.clone());
            }
        }
        let need_avatar = if user.avatar_path.is_none() {
            user.avatar_file_id
                .filter(|fid| self.requested_files.insert(*fid))
        } else {
            None
        };
        let uid = user.id;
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
        for (&chat_id, msgs) in &mut self.messages_by_chat {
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
        self.files.insert(file_id, local_path.clone());
        self.manual_downloads.remove(&file_id);
        let mut chats_changed = false;
        for chat in self.chats.values_mut() {
            if chat.avatar_file_id == Some(file_id) && chat.avatar_path.as_deref() != Some(&local_path) {
                chat.avatar_path = Some(local_path.clone());
                chats_changed = true;
            }
        }
        for u in self.users.values_mut() {
            if u.avatar_file_id == Some(file_id) {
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
        for (&chat_id, msgs) in &mut self.messages_by_chat {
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
                } else if self.requested_users.insert(uid) {
                    missing_uid = Some(uid);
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

        if let Some(dl_fid) = msg.download_file_id {
            if let Some(path) = &msg.download_path {
                self.files.insert(dl_fid, path.clone());
            } else if let Some(cached) = self.files.get(&dl_fid) {
                msg.download_path = Some(cached.clone());
            }
        }

        let mut auto_dl_fid = None;
        if let Some(fid) = msg.media_file_id {
            if let Some(path) = &msg.media_path {
                self.files.insert(fid, path.clone());
            } else if let Some(cached) = self.files.get(&fid) {
                msg.media_path = Some(cached.clone());
            } else if allow_auto_download
                && matches!(
                    msg.media_kind,
                    MediaKind::Photo | MediaKind::Sticker | MediaKind::Animation | MediaKind::Video | MediaKind::VideoNote
                )
                && self.requested_files.insert(fid)
            {
                auto_dl_fid = Some(fid);
            }
        }

        (missing_uid, auto_dl_fid)
    }

    pub fn sorted_chats(&self) -> Vec<ChatSummary> {
        self.chats_for_folder(None, false)
    }

    pub fn chats_for_folder(&self, folder_id: Option<i32>, archived: bool) -> Vec<ChatSummary> {
        let mut list: Vec<ChatSummary> = self
            .chats
            .values()
            .filter(|c| {
                if archived {
                    c.is_archived
                } else if let Some(fid) = folder_id {
                    c.folder_ids.contains(&fid)
                } else {
                    !c.is_archived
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
        let entry = self.messages_by_chat.entry(message.chat_id).or_default();
        if let Some(existing) = entry.iter_mut().find(|m| m.id == message.id) {
            *existing = message.clone();
        } else {
            entry.push(message.clone());
        }
        sort_messages(entry);
        (entry.clone(), missing_uid, auto_dl)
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
        let entry = self.messages_by_chat.entry(chat_id).or_default();
        for msg in resolved {
            if let Some(existing) = entry.iter_mut().find(|m| m.id == msg.id) {
                *existing = msg;
            } else {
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

/// Render both TDLib `formattedText` entities AND pasted Markdown (`**bold**`, `*italic*`,
/// `` `code` ``, `~~strike~~`, `# / ## / ### headings`, `---` rules, `[label](url)`, and bare
/// `https://...` URLs) into clean stripped text + UTF-8 byte-range spans.
#[uniffi::export]
pub fn render_rich_text(text: String, tdlib_entities: Vec<FormattedSpan>) -> RenderedText {
    let has_non_url_entity = tdlib_entities
        .iter()
        .any(|e| e.kind != TextSpanKind::Link);

    let (plain, mut spans) = if has_non_url_entity {
        (text, tdlib_entities)
    } else {
        parse_markdown(&text)
    };

    // Auto-link any bare http(s):// URLs not already covered by a Link span.
    append_bare_url_spans(&plain, &mut spans);
    spans.sort_by_key(|s| (s.start, s.end));
    RenderedText {
        plain_text: plain,
        spans,
    }
}

fn parse_markdown(input: &str) -> (String, Vec<FormattedSpan>) {
    let mut out = String::with_capacity(input.len());
    let mut spans = Vec::new();
    let lines: Vec<&str> = input.split('\n').collect();

    for (line_idx, raw_line) in lines.iter().enumerate() {
        if line_idx > 0 {
            out.push('\n');
        }
        let trimmed = raw_line.trim();
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            let start = out.len() as u32;
            out.push_str("────────────────────────");
            spans.push(FormattedSpan {
                start,
                end: out.len() as u32,
                kind: TextSpanKind::Code,
                url: None,
            });
            continue;
        }
        if let Some(heading_body) = strip_heading_prefix(trimmed) {
            let start = out.len() as u32;
            parse_inline_markdown(heading_body, &mut out, &mut spans);
            let end = out.len() as u32;
            if start < end {
                spans.push(FormattedSpan {
                    start,
                    end,
                    kind: TextSpanKind::Heading,
                    url: None,
                });
            }
            continue;
        }
        parse_inline_markdown(raw_line, &mut out, &mut spans);
    }

    (out, spans)
}

fn strip_heading_prefix(trimmed: &str) -> Option<&str> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if let Some(after_space) = rest.strip_prefix(' ') {
            if !after_space.trim().is_empty() {
                return Some(after_space.trim());
            }
        }
    }
    None
}

fn parse_inline_markdown(line: &str, out: &mut String, spans: &mut Vec<FormattedSpan>) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        // Inline code `...`
        if bytes[i] == b'`' {
            if let Some(rel_end) = line[i + 1..].find('`') {
                let content = &line[i + 1..i + 1 + rel_end];
                if !content.is_empty() {
                    let start = out.len() as u32;
                    out.push_str(content);
                    spans.push(FormattedSpan {
                        start,
                        end: out.len() as u32,
                        kind: TextSpanKind::Code,
                        url: None,
                    });
                    i = i + 2 + rel_end;
                    continue;
                }
            }
        }
        // Bold **...**
        if line[i..].starts_with("**") {
            if let Some(rel_end) = line[i + 2..].find("**") {
                let content = &line[i + 2..i + 2 + rel_end];
                if !content.is_empty() {
                    let start = out.len() as u32;
                    out.push_str(content);
                    spans.push(FormattedSpan {
                        start,
                        end: out.len() as u32,
                        kind: TextSpanKind::Bold,
                        url: None,
                    });
                    i = i + 4 + rel_end;
                    continue;
                }
            }
        }
        // Strikethrough ~~...~~
        if line[i..].starts_with("~~") {
            if let Some(rel_end) = line[i + 2..].find("~~") {
                let content = &line[i + 2..i + 2 + rel_end];
                if !content.is_empty() {
                    let start = out.len() as u32;
                    out.push_str(content);
                    spans.push(FormattedSpan {
                        start,
                        end: out.len() as u32,
                        kind: TextSpanKind::Strikethrough,
                        url: None,
                    });
                    i = i + 4 + rel_end;
                    continue;
                }
            }
        }
        // Markdown link [label](https://...)
        if bytes[i] == b'[' {
            if let Some(close_bracket) = line[i + 1..].find("](") {
                let label = &line[i + 1..i + 1 + close_bracket];
                let url_start = i + 3 + close_bracket;
                if let Some(close_paren) = line[url_start..].find(')') {
                    let url = &line[url_start..url_start + close_paren];
                    if !label.is_empty()
                        && (url.starts_with("https://") || url.starts_with("http://"))
                    {
                        let start = out.len() as u32;
                        out.push_str(label);
                        spans.push(FormattedSpan {
                            start,
                            end: out.len() as u32,
                            kind: TextSpanKind::Link,
                            url: Some(url.to_string()),
                        });
                        i = url_start + close_paren + 1;
                        continue;
                    }
                }
            }
        }
        // Italic *...* (not followed by space or another *)
        if bytes[i] == b'*' && !line[i..].starts_with("**") {
            if let Some(rel_end) = line[i + 1..].find('*') {
                let content = &line[i + 1..i + 1 + rel_end];
                if !content.is_empty()
                    && !content.starts_with(' ')
                    && !content.ends_with(' ')
                {
                    let start = out.len() as u32;
                    out.push_str(content);
                    spans.push(FormattedSpan {
                        start,
                        end: out.len() as u32,
                        kind: TextSpanKind::Italic,
                        url: None,
                    });
                    i = i + 2 + rel_end;
                    continue;
                }
            }
        }

        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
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
