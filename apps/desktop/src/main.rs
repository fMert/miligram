// SPDX-License-Identifier: GPL-3.0-or-later

//! Miligram Linux desktop client built with GPUI on top of `miligram-core`.

mod theme;
mod ui;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, FocusHandle, KeyDownEvent, ListAlignment, ListState, ScrollDelta,
    ScrollEvent, ScrollHandle, Task, Window, WindowBounds, WindowOptions, div, point, prelude::*,
    px, size,
};
use gpui_platform::application;
use miligram_core::{
    AuthState, ChatDetails, ChatFolderSummary, ChatSortMode, ChatSummary, ClientConfig, CoreEvent,
    ForumTopicSummary, MessageItem, MiligramClient, MiligramError, UserPreferences, UserProfile,
    default_preferences, format_date_label, load_env_credentials,
};
use qrcode::{Color as QrColor, QrCode};
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, oneshot};

use crate::theme::{Palette, ThemeMode, is_photo_send_extension, pick_file_native};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoginField {
    ApiId,
    ApiHash,
    UseTestDc,
}

impl LoginField {
    fn next(self) -> Self {
        match self {
            Self::ApiId => Self::ApiHash,
            Self::ApiHash => Self::UseTestDc,
            Self::UseTestDc => Self::ApiId,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::ApiId => Self::UseTestDc,
            Self::ApiHash => Self::ApiId,
            Self::UseTestDc => Self::ApiHash,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ChatTab {
    All,
    Archive,
    Folder(i32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InputTarget {
    Composer,
    GlobalSearch,
    ChatSearch,
    ContactSearch,
    GroupTitle,
    ChannelTitle,
    ChannelDesc,
    ForwardFilter,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Overlay {
    Profile,
    Contacts,
    NewGroup,
    NewChannel,
    Settings,
    Forward {
        from_chat_id: i64,
        message_id: i64,
        without_sender: bool,
    },
}

pub(crate) struct SmoothScroller {
    pub handle: ScrollHandle,
    target_y: f32,
    animating: bool,
    last_frame: Option<Instant>,
}

impl SmoothScroller {
    fn new() -> Self {
        Self {
            handle: ScrollHandle::new(),
            target_y: 0.0,
            animating: false,
            last_frame: None,
        }
    }

    fn max_y(&self) -> f32 {
        f32::from(self.handle.max_offset().y).max(0.0)
    }

    fn current_y(&self) -> f32 {
        f32::from(self.handle.offset().y)
    }

    fn scroll_to_top(&mut self) {
        self.animating = false;
        self.last_frame = None;
        self.target_y = 0.0;
        self.handle.set_offset(point(px(0.0), px(0.0)));
    }

    /// Apply a scroll event. Touchpad pixel deltas apply 1:1 immediately; discrete X11 mouse wheel
    /// line ticks glide smoothly with frame-rate-independent exponential ease-out.
    /// Returns `true` if a frame animation needs to be scheduled.
    fn apply_event(&mut self, delta: ScrollDelta) -> bool {
        let max_y = self.max_y();
        if max_y <= 0.0 {
            return false;
        }
        match delta {
            ScrollDelta::Pixels(p) => {
                let next_y = (self.current_y() + f32::from(p.y)).clamp(-max_y, 0.0);
                self.target_y = next_y;
                self.animating = false;
                self.last_frame = None;
                self.handle.set_offset(point(px(0.0), px(next_y)));
                false
            }
            ScrollDelta::Lines(lines) => {
                let base = if self.animating {
                    self.target_y
                } else {
                    self.current_y()
                };
                self.target_y = (base + lines.y * 28.0).clamp(-max_y, 0.0);
                if (self.target_y - self.current_y()).abs() < 0.5 {
                    self.handle.set_offset(point(px(0.0), px(self.target_y)));
                    return false;
                }
                let need_schedule = !self.animating;
                self.animating = true;
                if self.last_frame.is_none() {
                    self.last_frame = Some(Instant::now());
                }
                need_schedule
            }
        }
    }

    /// Advance the smooth scroll animation by one frame. Returns `true` if still animating.
    fn tick(&mut self) -> bool {
        if !self.animating {
            return false;
        }
        let max_y = self.max_y();
        self.target_y = self.target_y.clamp(-max_y, 0.0);

        let now = Instant::now();
        let dt = self
            .last_frame
            .map(|prev| now.duration_since(prev).as_secs_f32())
            .unwrap_or(1.0 / 60.0)
            .clamp(0.001, 0.05);
        self.last_frame = Some(now);

        let cur = self.current_y();
        let diff = self.target_y - cur;
        if diff.abs() < 0.5 {
            self.handle.set_offset(point(px(0.0), px(self.target_y)));
            self.animating = false;
            self.last_frame = None;
            return false;
        }

        // Frame-rate-independent exponential ease-out (~90% settled in ~125ms).
        let alpha = 1.0 - (-dt * 18.0).exp();
        let next = (cur + diff * alpha).clamp(-max_y, 0.0);
        self.handle.set_offset(point(px(0.0), px(next)));
        true
    }

    /// Compute `(top_px, height_px)` for a subtle vertical scrollbar thumb when content overflows.
    pub(crate) fn scrollbar_thumb(&self) -> Option<(f32, f32)> {
        let max_y = self.max_y();
        let view_h = f32::from(self.handle.bounds().size.height);
        if max_y <= 1.0 || view_h <= 24.0 {
            return None;
        }
        let content_h = view_h + max_y;
        let thumb_h = ((view_h / content_h) * view_h).clamp(28.0, view_h - 8.0);
        let progress = (-self.current_y() / max_y).clamp(0.0, 1.0);
        let top = progress * (view_h - thumb_h - 4.0) + 2.0;
        Some((top, thumb_h))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum MessageRow {
    DateSeparator(String),
    Message(MessageItem),
}

pub(crate) fn build_message_rows(messages: &[MessageItem]) -> Vec<MessageRow> {
    let mut rows = Vec::with_capacity(messages.len() + 4);
    let mut last_date = String::new();
    for msg in messages {
        let date_label = format_date_label(msg.timestamp);
        if !date_label.is_empty() && date_label != last_date {
            last_date = date_label.clone();
            rows.push(MessageRow::DateSeparator(date_label));
        }
        rows.push(MessageRow::Message(msg.clone()));
    }
    rows
}

pub(crate) struct SmoothListScroller {
    pub state: ListState,
    remaining_px: f32,
    animating: bool,
    last_frame: Option<Instant>,
}

impl SmoothListScroller {
    fn new() -> Self {
        Self {
            state: ListState::new(0, ListAlignment::Bottom, px(280.0)),
            remaining_px: 0.0,
            animating: false,
            last_frame: None,
        }
    }

    fn max_y(&self) -> f32 {
        f32::from(self.state.max_offset_for_scrollbar().y).max(0.0)
    }

    fn current_y(&self) -> f32 {
        f32::from(self.state.scroll_px_offset_for_scrollbar().y)
    }

    fn is_near_bottom(&self) -> bool {
        let max_y = self.max_y();
        max_y <= 1.0 || (self.current_y() + max_y).abs() <= 96.0
    }

    fn is_near_top(&self) -> bool {
        self.state.item_count() > 0 && self.state.logical_scroll_top().item_ix <= 2
    }

    fn scroll_to_bottom(&mut self) {
        self.animating = false;
        self.remaining_px = 0.0;
        self.last_frame = None;
        self.state.scroll_to_end();
    }

    fn cancel_animation(&mut self) {
        self.animating = false;
        self.remaining_px = 0.0;
        self.last_frame = None;
    }

    /// Queue smooth vertical scroll delta for discrete mouse wheel ticks (positive = up, negative = down).
    fn apply_lines(&mut self, lines_y: f32) -> bool {
        let max_y = self.max_y();
        if max_y <= 0.0 {
            return false;
        }
        self.remaining_px += lines_y * 34.0;
        if self.remaining_px.abs() < 0.5 {
            self.remaining_px = 0.0;
            return false;
        }
        let need_schedule = !self.animating;
        self.animating = true;
        if self.last_frame.is_none() {
            self.last_frame = Some(Instant::now());
        }
        need_schedule
    }

    fn tick(&mut self) -> bool {
        if !self.animating {
            return false;
        }
        let max_y = self.max_y();
        if max_y <= 0.0 {
            self.cancel_animation();
            return false;
        }

        let now = Instant::now();
        let dt = self
            .last_frame
            .map(|prev| now.duration_since(prev).as_secs_f32())
            .unwrap_or(1.0 / 60.0)
            .clamp(0.001, 0.05);
        self.last_frame = Some(now);

        let cur = self.current_y();
        let step = if self.remaining_px.abs() < 0.5 {
            let s = self.remaining_px;
            self.remaining_px = 0.0;
            s
        } else {
            let alpha = 1.0 - (-dt * 18.0).exp();
            let s = self.remaining_px * alpha;
            self.remaining_px -= s;
            s
        };

        let next = (cur + step).clamp(-max_y, 0.0);
        if (next - cur).abs() < 0.05 {
            self.cancel_animation();
            return false;
        }
        self.state.set_offset_from_scrollbar(point(px(0.0), px(next)));
        if self.remaining_px.abs() < 0.5 {
            self.cancel_animation();
            return false;
        }
        true
    }

    pub(crate) fn scrollbar_thumb(&self) -> Option<(f32, f32)> {
        let max_y = self.max_y();
        let view_h = f32::from(self.state.viewport_bounds().size.height);
        if max_y <= 1.0 || view_h <= 24.0 {
            return None;
        }
        let content_h = view_h + max_y;
        let thumb_h = ((view_h / content_h) * view_h).clamp(28.0, view_h - 8.0);
        let progress = (-self.current_y() / max_y).clamp(0.0, 1.0);
        let top = progress * (view_h - thumb_h - 4.0) + 2.0;
        Some((top, thumb_h))
    }
}

pub(crate) struct QrRenderData {
    pub width: usize,
    pub rows: Vec<Vec<(bool, usize)>>,
}

fn encode_qr_runs(link: &str) -> Result<QrRenderData, String> {
    let code = QrCode::new(link.as_bytes()).map_err(|e| format!("QR encode error: {e}"))?;
    let width = code.width();
    let colors = code.to_colors();
    let mut rows = Vec::with_capacity(width);
    for y in 0..width {
        let mut runs: Vec<(bool, usize)> = Vec::new();
        for x in 0..width {
            let dark = colors[y * width + x] == QrColor::Dark;
            if let Some((last_dark, count)) = runs.last_mut().filter(|(d, _)| *d == dark) {
                *count += 1;
                let _ = last_dark;
            } else {
                runs.push((dark, 1));
            }
        }
        rows.push(runs);
    }
    Ok(QrRenderData { width, rows })
}

pub(crate) struct DesktopApp {
    rt: Arc<Runtime>,
    active_client_slot: Arc<Mutex<Option<Arc<MiligramClient>>>>,
    client: Option<Arc<MiligramClient>>,
    focus_handle: FocusHandle,
    _event_task: Option<Task<()>>,

    // Login & auth form state
    pub(crate) api_id_input: String,
    pub(crate) api_hash_input: String,
    pub(crate) use_test_dc: bool,
    tdjson_library_path: Option<String>,
    pub(crate) login_field: LoginField,
    pub(crate) qr_login_preferred: bool,
    qr_requested: bool,
    pub(crate) qr_cache: Option<(String, QrRenderData)>,
    pub(crate) phone_input: String,
    pub(crate) code_input: String,
    pub(crate) password_input: String,

    // Reactive core projection
    pub(crate) auth_state: AuthState,
    pub(crate) connection_state: String,
    pub(crate) prefs: UserPreferences,
    pub(crate) theme_mode: ThemeMode,
    pub(crate) me: Option<UserProfile>,
    pub(crate) folders: Vec<ChatFolderSummary>,
    pub(crate) active_tab: ChatTab,
    pub(crate) chats: Vec<ChatSummary>,
    pub(crate) folder_chats: Vec<ChatSummary>,
    pub(crate) chat_scroll: SmoothScroller,
    pub(crate) selected_chat_id: Option<i64>,
    pub(crate) forum_chat_id: Option<i64>,
    pub(crate) forum_topics: Vec<ForumTopicSummary>,
    pub(crate) active_topic_id: Option<i32>,
    pub(crate) topic_scroll: SmoothScroller,
    pub(crate) messages: Vec<MessageItem>,
    pub(crate) msg_rows: Vec<MessageRow>,
    pub(crate) msg_list: SmoothListScroller,
    loading_older: bool,

    // Search, drawer, info panel & modals
    pub(crate) active_input: InputTarget,
    pub(crate) global_search_input: String,
    pub(crate) search_results: Vec<ChatSummary>,
    pub(crate) chat_search_open: bool,
    pub(crate) chat_search_input: String,
    pub(crate) chat_search_results: Vec<MessageItem>,
    pub(crate) chat_info_open: bool,
    pub(crate) chat_details: Option<ChatDetails>,
    pub(crate) chat_details_loading: bool,
    pub(crate) info_scroll: SmoothScroller,
    pub(crate) drawer_open: bool,
    pub(crate) overlay: Option<Overlay>,
    pub(crate) contacts: Vec<UserProfile>,
    pub(crate) contact_search_input: String,
    pub(crate) group_title_input: String,
    pub(crate) selected_group_members: Vec<i64>,
    pub(crate) channel_title_input: String,
    pub(crate) channel_desc_input: String,
    pub(crate) forward_filter_input: String,

    // Composer & message actions
    pub(crate) pending_delete: Option<(i64, i64)>,
    pub(crate) reacting_to: Option<(i64, i64)>,
    pub(crate) downloading_files: HashSet<i32>,
    pub(crate) reply_to: Option<(i64, String, String)>,
    pub(crate) editing_msg: Option<(i64, String)>,
    pub(crate) composer_input: String,
    last_typing_sent: Option<(i64, Instant)>,

    // UI status
    pub(crate) error_banner: Option<String>,
    pub(crate) busy: bool,
}

impl DesktopApp {
    fn new(
        rt: Arc<Runtime>,
        active_client_slot: Arc<Mutex<Option<Arc<MiligramClient>>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let env = load_env_credentials();
        let has_env_creds =
            env.api_id.is_some() && env.api_hash.as_deref().is_some_and(|h| !h.is_empty());
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        let prefs = default_preferences();
        let theme_mode = if prefs.amoled_black_theme {
            ThemeMode::Amoled
        } else {
            ThemeMode::Dark
        };

        let mut app = Self {
            rt,
            active_client_slot,
            client: None,
            focus_handle,
            _event_task: None,
            api_id_input: env.api_id.map(|id| id.to_string()).unwrap_or_default(),
            api_hash_input: env.api_hash.unwrap_or_default(),
            use_test_dc: env.use_test_dc,
            tdjson_library_path: env.tdjson_library_path,
            login_field: LoginField::ApiId,
            qr_login_preferred: true,
            qr_requested: false,
            qr_cache: None,
            phone_input: String::new(),
            code_input: String::new(),
            password_input: String::new(),
            auth_state: AuthState::Uninitialized,
            connection_state: "Disconnected".to_string(),
            prefs,
            theme_mode,
            me: None,
            folders: Vec::new(),
            active_tab: ChatTab::All,
            chats: Vec::new(),
            folder_chats: Vec::new(),
            chat_scroll: SmoothScroller::new(),
            selected_chat_id: None,
            forum_chat_id: None,
            forum_topics: Vec::new(),
            active_topic_id: None,
            topic_scroll: SmoothScroller::new(),
            messages: Vec::new(),
            msg_rows: Vec::new(),
            msg_list: SmoothListScroller::new(),
            loading_older: false,
            active_input: InputTarget::Composer,
            global_search_input: String::new(),
            search_results: Vec::new(),
            chat_search_open: false,
            chat_search_input: String::new(),
            chat_search_results: Vec::new(),
            chat_info_open: false,
            chat_details: None,
            chat_details_loading: false,
            info_scroll: SmoothScroller::new(),
            drawer_open: false,
            overlay: None,
            contacts: Vec::new(),
            contact_search_input: String::new(),
            group_title_input: String::new(),
            selected_group_members: Vec::new(),
            channel_title_input: String::new(),
            channel_desc_input: String::new(),
            forward_filter_input: String::new(),
            pending_delete: None,
            reacting_to: None,
            downloading_files: HashSet::new(),
            reply_to: None,
            editing_msg: None,
            composer_input: String::new(),
            last_typing_sent: None,
            error_banner: None,
            busy: false,
        };
        if has_env_creds {
            app.connect(cx);
        }
        app
    }

    pub(crate) fn is_in_setup(&self) -> bool {
        self.client.is_none() || self.auth_state == AuthState::Closed
    }

    pub(crate) fn displayed_chats(&self) -> &[ChatSummary] {
        match self.active_tab {
            ChatTab::All => &self.chats,
            ChatTab::Archive | ChatTab::Folder(_) => &self.folder_chats,
        }
    }

    pub(crate) fn selected_chat(&self) -> Option<&ChatSummary> {
        let id = self.selected_chat_id?;
        self.chats
            .iter()
            .find(|c| c.id == id)
            .or_else(|| self.folder_chats.iter().find(|c| c.id == id))
            .or_else(|| self.search_results.iter().find(|c| c.id == id))
    }

    pub(crate) fn forum_chat(&self) -> Option<&ChatSummary> {
        let id = self.forum_chat_id?;
        self.chats
            .iter()
            .find(|c| c.id == id)
            .or_else(|| self.folder_chats.iter().find(|c| c.id == id))
            .or_else(|| self.search_results.iter().find(|c| c.id == id))
    }

    pub(crate) fn active_topic(&self) -> Option<&ForumTopicSummary> {
        let tid = self.active_topic_id?;
        self.forum_topics.iter().find(|t| t.forum_topic_id == tid)
    }

    pub(crate) fn sync_msg_rows(&mut self, force_bottom: bool) {
        let showing_search =
            self.chat_search_open && !self.chat_search_input.trim().is_empty();
        let src: &[MessageItem] = if showing_search {
            &self.chat_search_results
        } else {
            &self.messages
        };
        let new_rows = build_message_rows(src);

        if new_rows == self.msg_rows {
            if force_bottom {
                self.msg_list.scroll_to_bottom();
            }
            return;
        }

        if force_bottom || self.msg_rows.is_empty() || new_rows.is_empty() {
            self.msg_rows = new_rows;
            self.msg_list.cancel_animation();
            self.msg_list.state.reset(self.msg_rows.len());
            return;
        }

        let old_len = self.msg_rows.len();
        let new_len = new_rows.len();

        // In-place update (image loaded, reaction toggled, read receipt, edit): keep scroll anchor.
        if old_len == new_len {
            let mut first_diff = None;
            let mut last_diff = 0;
            for (i, (a, b)) in self.msg_rows.iter().zip(new_rows.iter()).enumerate() {
                if a != b {
                    if first_diff.is_none() {
                        first_diff = Some(i);
                    }
                    last_diff = i;
                }
            }
            self.msg_rows = new_rows;
            if let Some(start) = first_diff {
                self.msg_list.state.remeasure_items(start..last_diff + 1);
            }
            return;
        }

        // Prepending older history at the top: splice preserves the current viewport anchor cleanly.
        if new_len > old_len && new_rows[new_len - old_len..] == self.msg_rows[..] {
            let added = new_len - old_len;
            self.msg_rows = new_rows;
            self.msg_list.state.splice(0..0, added);
            return;
        }

        // Appending new message(s) at the bottom.
        if new_len > old_len && new_rows[..old_len] == self.msg_rows[..] {
            let at_bottom = self.msg_list.is_near_bottom();
            let added = new_len - old_len;
            self.msg_rows = new_rows;
            self.msg_list.state.splice(old_len..old_len, added);
            if at_bottom {
                self.msg_list.scroll_to_bottom();
            }
            return;
        }

        self.msg_rows = new_rows;
        self.msg_list.cancel_animation();
        self.msg_list.state.reset(self.msg_rows.len());
    }

    fn remeasure_message_row(&self, chat_id: i64, msg_id: i64) {
        if let Some(ix) = self.msg_rows.iter().position(|row| {
            matches!(row, MessageRow::Message(m) if m.chat_id == chat_id && m.id == msg_id)
        }) {
            self.msg_list.state.remeasure_items(ix..ix + 1);
        }
    }

    fn refresh_selected_messages_from_cache(&mut self) {
        let (Some(client), Some(cid)) = (&self.client, self.selected_chat_id) else {
            return;
        };
        self.messages = if let Some(tid) = self.active_topic_id {
            client.messages_for_topic(cid, tid)
        } else {
            client.messages_for_chat(cid)
        };
    }

    pub(crate) fn connect(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let api_id = match self.api_id_input.trim().parse::<i32>() {
            Ok(id) if id > 0 => id,
            _ => {
                self.error_banner = Some(format_error_message(&MiligramError::MissingCredentials {
                    reason: "api_id must be a positive integer obtained from https://my.telegram.org"
                        .to_string(),
                }));
                cx.notify();
                return;
            }
        };

        let (db_dir, files_dir) = data_dirs_for_mode(self.use_test_dc);
        if let Err(err) =
            std::fs::create_dir_all(&db_dir).and_then(|_| std::fs::create_dir_all(&files_dir))
        {
            self.error_banner = Some(format!("Failed to prepare data directories: {err}"));
            cx.notify();
            return;
        }

        let config = ClientConfig {
            api_id,
            api_hash: self.api_hash_input.trim().to_string(),
            database_directory: db_dir.to_string_lossy().into_owned(),
            files_directory: files_dir.to_string_lossy().into_owned(),
            database_encryption_key: String::new(),
            use_test_dc: self.use_test_dc,
            system_language_code: "en".to_string(),
            device_model: "Linux Desktop".to_string(),
            system_version: std::env::consts::OS.to_string(),
            application_version: env!("CARGO_PKG_VERSION").to_string(),
            tdjson_library_path: self.tdjson_library_path.clone(),
        };

        // Enter Tokio runtime so MiligramClient shares our runtime instead of spawning a second one.
        let created = {
            let _guard = self.rt.enter();
            MiligramClient::new(config).and_then(|client| {
                client.start()?;
                Ok(client)
            })
        };

        match created {
            Ok(client) => {
                client.update_preferences(self.prefs.clone());
                let snap = client.snapshot();
                self.auth_state = snap.auth_state;
                self.connection_state = snap.connection_state;
                self.me = snap.me;
                self.folders = snap.folders;
                self.chats = snap.chats;
                self.error_banner = None;

                if let Ok(mut slot) = self.active_client_slot.lock() {
                    *slot = Some(Arc::clone(&client));
                }

                self.start_event_bridge(Arc::clone(&client), cx);
                self.client = Some(client);
                self.qr_requested = false;
                self.maybe_request_qr(cx);
            }
            Err(err) => {
                self.error_banner = Some(format_error_message(&err));
            }
        }
        cx.notify();
    }

    fn update_qr_cache(&mut self, link: &str) {
        if self.qr_cache.as_ref().is_some_and(|(cached, _)| cached == link) {
            return;
        }
        match encode_qr_runs(link) {
            Ok(data) => self.qr_cache = Some((link.to_string(), data)),
            Err(err) => self.error_banner = Some(err),
        }
    }

    fn maybe_request_qr(&mut self, cx: &mut Context<Self>) {
        if !self.qr_login_preferred
            || self.qr_requested
            || self.auth_state != AuthState::WaitPhoneNumber
        {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.qr_requested = true;
        self.spawn_core(
            cx,
            async move { client.request_qr_code_authentication().await },
            |_, _, _| {},
        );
    }

    pub(crate) fn switch_to_phone_login(&mut self, cx: &mut Context<Self>) {
        self.qr_login_preferred = false;
        self.error_banner = None;
        cx.notify();
    }

    pub(crate) fn switch_to_qr_login(&mut self, cx: &mut Context<Self>) {
        self.qr_login_preferred = true;
        self.error_banner = None;
        self.maybe_request_qr(cx);
        cx.notify();
    }

    fn start_event_bridge(&mut self, client: Arc<MiligramClient>, cx: &mut Context<Self>) {
        // Bridge TDLib broadcast events via a Tokio task into a GPUI foreground task so
        // Tokio timers/channels never run outside a Tokio reactor.
        let (tx, mut rx) = mpsc::unbounded_channel::<CoreEvent>();
        let mut sub = client.subscribe_events();
        let client_for_resync = Arc::clone(&client);
        self.rt.spawn(async move {
            loop {
                match sub.recv().await {
                    Ok(ev) => {
                        if tx.send(ev).is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let snap = client_for_resync.snapshot();
                        let _ = tx.send(CoreEvent::AuthStateChanged {
                            state: snap.auth_state,
                        });
                        if let Some(profile) = snap.me {
                            let _ = tx.send(CoreEvent::ProfileUpdated { profile });
                        }
                        let _ = tx.send(CoreEvent::FoldersUpdated {
                            folders: snap.folders,
                        });
                        let _ = tx.send(CoreEvent::ChatListUpdated { chats: snap.chats });
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        self._event_task = Some(cx.spawn(async move |this, cx| {
            while let Some(event) = rx.recv().await {
                let alive = this.update(cx, |app, cx| app.apply_core_event(event, cx));
                if alive.is_err() {
                    break;
                }
            }
        }));
    }

    fn sync_folder_chats_from_cache(&mut self) {
        let Some(client) = &self.client else {
            return;
        };
        match self.active_tab {
            ChatTab::All => {}
            ChatTab::Archive => {
                self.folder_chats = client.chats_for_folder(None, true);
            }
            ChatTab::Folder(fid) => {
                self.folder_chats = client.chats_for_folder(Some(fid), false);
            }
        }
    }

    fn apply_core_event(&mut self, event: CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::AuthStateChanged { state } => {
                let became_ready =
                    state == AuthState::Ready && self.auth_state != AuthState::Ready;
                if let AuthState::WaitOtherDeviceConfirmation { link } = &state {
                    self.qr_requested = false;
                    self.update_qr_cache(link);
                } else if !matches!(state, AuthState::WaitPhoneNumber) {
                    self.qr_requested = false;
                    self.qr_cache = None;
                }
                self.auth_state = state;
                self.error_banner = None;
                self.busy = false;
                if self.auth_state == AuthState::WaitPhoneNumber {
                    self.reset_session_ui();
                    self.maybe_request_qr(cx);
                } else if self.auth_state == AuthState::Closed {
                    self.reset_session_ui();
                } else if became_ready {
                    self.password_input.clear();
                    self.code_input.clear();
                    if let Some(client) = &self.client {
                        let snap = client.snapshot();
                        self.me = snap.me;
                        self.folders = snap.folders;
                    }
                    self.request_get_me(cx);
                    self.request_load_chats(cx);
                }
            }
            CoreEvent::ProfileUpdated { profile } => {
                self.me = Some(profile);
            }
            CoreEvent::FoldersUpdated { folders } => {
                self.folders = folders;
            }
            CoreEvent::ChatListUpdated { chats } => {
                self.chats = chats;
                self.sync_folder_chats_from_cache();
                if self.selected_chat_id.is_none() {
                    if let Some(first) = self.chats.first() {
                        let id = first.id;
                        self.select_chat(id, cx);
                    }
                }
            }
            CoreEvent::MessagesUpdated { chat_id, messages } => {
                if self.selected_chat_id == Some(chat_id) {
                    self.messages = if let Some(tid) = self.active_topic_id {
                        messages
                            .into_iter()
                            .filter(|m| m.topic_id == Some(tid))
                            .collect()
                    } else {
                        messages
                    };
                    self.sync_msg_rows(false);
                }
            }
            CoreEvent::MessageReceived { message } => {
                if self.selected_chat_id == Some(message.chat_id) {
                    if let Some(tid) = self.active_topic_id {
                        if message.topic_id != Some(tid) {
                            return;
                        }
                    }
                    if let Some(client) = &self.client {
                        let stick_to_bottom = self.msg_list.is_near_bottom();
                        let c = Arc::clone(client);
                        let cid = message.chat_id;
                        let mid = message.id;
                        self.refresh_selected_messages_from_cache();
                        self.sync_msg_rows(stick_to_bottom);
                        self.rt.spawn(async move {
                            let _ = c.mark_messages_read(cid, vec![mid]).await;
                        });
                    }
                }
            }
            CoreEvent::FileUpdated {
                file_id,
                local_path,
                ..
            } => {
                let is_manual = self.downloading_files.contains(&file_id);
                let Some(path) = local_path else {
                    if !is_manual {
                        // Skip redraws for background thumbnail/avatar chunk progress.
                        return;
                    }
                    cx.notify();
                    return;
                };
                self.downloading_files.remove(&file_id);
                if let Some(details) = &mut self.chat_details {
                    for member in &mut details.members {
                        if member.user.avatar_file_id == Some(file_id) {
                            member.user.avatar_path = Some(path.clone());
                        }
                    }
                }
                self.refresh_selected_messages_from_cache();
                self.sync_msg_rows(false);
            }
            CoreEvent::TypingUpdated { chat_id, status } => {
                for list in [&mut self.chats, &mut self.folder_chats, &mut self.search_results] {
                    if let Some(c) = list.iter_mut().find(|c| c.id == chat_id) {
                        c.typing_status = status.clone();
                    }
                }
            }
            CoreEvent::ConnectionStateChanged { state } => {
                self.connection_state = state;
            }
            CoreEvent::ErrorOccurred { message } => {
                self.error_banner = Some(message);
                self.busy = false;
            }
            CoreEvent::PushRegistered { .. } => {}
        }
        cx.notify();
    }

    fn reset_session_ui(&mut self) {
        self.me = None;
        self.folders.clear();
        self.chats.clear();
        self.folder_chats.clear();
        self.search_results.clear();
        self.messages.clear();
        self.msg_rows.clear();
        self.msg_list.cancel_animation();
        self.msg_list.state.reset(0);
        self.selected_chat_id = None;
        self.forum_chat_id = None;
        self.forum_topics.clear();
        self.active_topic_id = None;
        self.drawer_open = false;
        self.chat_info_open = false;
        self.chat_details = None;
        self.chat_details_loading = false;
        self.overlay = None;
        self.chat_search_open = false;
        self.chat_search_input.clear();
        self.chat_search_results.clear();
        self.global_search_input.clear();
        self.pending_delete = None;
        self.reacting_to = None;
        self.downloading_files.clear();
        self.reply_to = None;
        self.editing_msg = None;
        self.composer_input.clear();
        self.active_tab = ChatTab::All;
        self.active_input = InputTarget::Composer;
    }

    fn spawn_core<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        fut: impl std::future::Future<Output = Result<T, MiligramError>> + Send + 'static,
        on_ok: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let (tx, rx) = oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(fut.await);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    app.busy = false;
                    match result {
                        Ok(val) => {
                            app.error_banner = None;
                            on_ok(app, val, cx);
                        }
                        Err(err) => {
                            app.qr_requested = false;
                            app.error_banner = Some(format_error_message(&err));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn submit_auth_step(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(client) = self.client.clone() else {
            self.connect(cx);
            return;
        };

        match &self.auth_state {
            AuthState::WaitPhoneNumber | AuthState::WaitOtherDeviceConfirmation { .. }
                if !self.qr_login_preferred =>
            {
                let phone = self.phone_input.clone();
                self.busy = true;
                self.spawn_core(
                    cx,
                    async move { client.submit_phone_number(phone).await },
                    |_, _, _| {},
                );
            }
            AuthState::WaitCode { .. } => {
                let code = self.code_input.clone();
                self.busy = true;
                self.spawn_core(
                    cx,
                    async move { client.submit_auth_code(code).await },
                    |_, _, _| {},
                );
            }
            AuthState::WaitPassword { .. } => {
                let password = self.password_input.clone();
                self.busy = true;
                self.spawn_core(
                    cx,
                    async move { client.submit_password(password).await },
                    |_, _, _| {},
                );
            }
            _ => {}
        }
        cx.notify();
    }

    fn request_get_me(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.spawn_core(cx, async move { client.get_me().await }, |app, me, _| {
            app.me = Some(me);
        });
    }

    fn request_load_chats(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.spawn_core(
            cx,
            async move { client.load_chats(50).await },
            |app, chats, _| {
                app.chats = chats;
            },
        );
    }

    pub(crate) fn select_tab(&mut self, tab: ChatTab, cx: &mut Context<Self>) {
        self.active_tab = tab;
        self.sync_folder_chats_from_cache();
        self.refresh_active_tab(cx);
        cx.notify();
    }

    pub(crate) fn refresh_active_tab(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        match self.active_tab {
            ChatTab::All => self.request_load_chats(cx),
            ChatTab::Archive => {
                self.spawn_core(
                    cx,
                    async move { client.load_archived_chats(50).await },
                    |app, chats, _| {
                        if app.active_tab == ChatTab::Archive {
                            app.folder_chats = chats;
                        }
                    },
                );
            }
            ChatTab::Folder(fid) => {
                self.spawn_core(
                    cx,
                    async move { client.load_folder_chats(fid, 50).await },
                    move |app, chats, _| {
                        if app.active_tab == ChatTab::Folder(fid) {
                            app.folder_chats = chats;
                        }
                    },
                );
            }
        }
    }

    pub(crate) fn select_chat(&mut self, chat_id: i64, cx: &mut Context<Self>) {
        let prev_chat_id = self.selected_chat_id;
        // Persist draft from previous chat before switching (unless we were editing a message).
        if let (Some(prev), Some(client)) = (
            prev_chat_id.filter(|&p| p != chat_id),
            self.client.clone(),
        ) {
            if self.editing_msg.is_none() {
                let prev_draft = self
                    .chats
                    .iter()
                    .find(|c| c.id == prev)
                    .and_then(|c| c.draft_text.clone())
                    .unwrap_or_default();
                let current_text = self.composer_input.clone();
                if current_text != prev_draft && (!current_text.is_empty() || !prev_draft.is_empty())
                {
                    let draft_to_save = current_text.clone();
                    self.rt.spawn(async move {
                        let _ = client.set_draft(prev, draft_to_save).await;
                    });
                }
            }
        }

        self.selected_chat_id = Some(chat_id);
        self.pending_delete = None;
        self.reacting_to = None;
        self.reply_to = None;
        self.editing_msg = None;
        self.loading_older = false;
        self.chat_search_open = false;
        self.chat_search_input.clear();
        self.chat_search_results.clear();
        self.active_input = InputTarget::Composer;

        let is_forum = self.selected_chat().is_some_and(|c| c.is_forum);
        let restored_draft = self
            .selected_chat()
            .and_then(|c| c.draft_text.clone())
            .unwrap_or_default();
        self.composer_input = restored_draft;

        if self.chat_details.as_ref().is_some_and(|d| d.chat_id != chat_id) {
            self.chat_details = None;
        }
        if self.chat_info_open {
            self.info_scroll.scroll_to_top();
            self.request_chat_details(chat_id, cx);
        }

        let Some(client) = self.client.clone() else {
            cx.notify();
            return;
        };

        let client_open = Arc::clone(&client);
        self.rt.spawn(async move {
            if let Some(prev) = prev_chat_id.filter(|&p| p != chat_id) {
                let _ = client_open.close_chat(prev).await;
            }
            let _ = client_open.open_chat(chat_id).await;
        });

        if is_forum {
            self.forum_chat_id = Some(chat_id);
            self.forum_topics.clear();
            self.active_topic_id = None;
            self.topic_scroll.scroll_to_top();
            self.messages.clear();
            self.sync_msg_rows(true);

            let client_fallback = Arc::clone(&client);
            self.spawn_core(
                cx,
                async move { client.get_forum_topics(chat_id, 50).await },
                move |app, topics, cx| {
                    if app.selected_chat_id != Some(chat_id) {
                        return;
                    }
                    app.forum_topics = topics;
                    let initial_tid = app
                        .forum_topics
                        .iter()
                        .find(|t| t.is_general)
                        .or_else(|| app.forum_topics.first())
                        .map(|t| t.forum_topic_id);
                    if let Some(tid) = initial_tid {
                        app.select_forum_topic(chat_id, tid, cx);
                    } else {
                        // Forum group without visible topics: fall back to chat history.
                        app.spawn_core(
                            cx,
                            async move { client_fallback.get_chat_history(chat_id, 0, 50).await },
                            move |app, msgs, _| {
                                if app.selected_chat_id == Some(chat_id)
                                    && app.active_topic_id.is_none()
                                {
                                    app.messages = msgs;
                                    app.sync_msg_rows(true);
                                }
                            },
                        );
                    }
                },
            );
            cx.notify();
            return;
        }

        self.forum_chat_id = None;
        self.forum_topics.clear();
        self.active_topic_id = None;
        self.messages = client.messages_for_chat(chat_id);
        self.sync_msg_rows(true);

        let client_read = Arc::clone(&client);
        self.spawn_core(
            cx,
            async move { client.get_chat_history(chat_id, 0, 50).await },
            move |app, msgs, _| {
                if app.selected_chat_id == Some(chat_id) && app.active_topic_id.is_none() {
                    let ids: Vec<i64> = msgs.iter().map(|m| m.id).collect();
                    app.messages = msgs;
                    app.sync_msg_rows(true);
                    app.rt.spawn(async move {
                        let _ = client_read.mark_messages_read(chat_id, ids).await;
                    });
                }
            },
        );
        cx.notify();
    }

    pub(crate) fn select_forum_topic(
        &mut self,
        chat_id: i64,
        topic_id: i32,
        cx: &mut Context<Self>,
    ) {
        self.selected_chat_id = Some(chat_id);
        self.forum_chat_id = Some(chat_id);
        self.active_topic_id = Some(topic_id);
        self.pending_delete = None;
        self.reacting_to = None;
        self.reply_to = None;
        self.editing_msg = None;
        self.loading_older = false;
        self.chat_search_open = false;
        self.chat_search_input.clear();
        self.chat_search_results.clear();
        self.active_input = InputTarget::Composer;

        let Some(client) = self.client.clone() else {
            cx.notify();
            return;
        };
        self.messages = client.messages_for_topic(chat_id, topic_id);
        self.sync_msg_rows(true);

        let client_read = Arc::clone(&client);
        self.spawn_core(
            cx,
            async move { client.get_forum_topic_history(chat_id, topic_id, 0, 40).await },
            move |app, msgs, _| {
                if app.selected_chat_id == Some(chat_id) && app.active_topic_id == Some(topic_id) {
                    let ids: Vec<i64> = msgs.iter().map(|m| m.id).collect();
                    app.messages = msgs;
                    app.sync_msg_rows(true);
                    app.rt.spawn(async move {
                        let _ = client_read.mark_messages_read(chat_id, ids).await;
                    });
                }
            },
        );
        cx.notify();
    }

    pub(crate) fn exit_forum_topics(&mut self, cx: &mut Context<Self>) {
        self.forum_chat_id = None;
        cx.notify();
    }

    pub(crate) fn toggle_chat_info(&mut self, cx: &mut Context<Self>) {
        self.chat_info_open = !self.chat_info_open;
        if self.chat_info_open {
            self.info_scroll.scroll_to_top();
            if let Some(cid) = self.selected_chat_id {
                self.request_chat_details(cid, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn request_chat_details(&mut self, chat_id: i64, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.chat_details_loading = true;
        self.spawn_core(
            cx,
            async move { client.get_chat_details(chat_id).await },
            move |app, details, _| {
                app.chat_details_loading = false;
                if app.selected_chat_id == Some(chat_id) {
                    app.chat_details = Some(details);
                }
            },
        );
    }

    fn maybe_load_older_messages(&mut self, cx: &mut Context<Self>) {
        if self.loading_older || self.chat_search_open || !self.msg_list.is_near_top() {
            return;
        }
        let (Some(client), Some(chat_id)) = (self.client.clone(), self.selected_chat_id) else {
            return;
        };
        let Some(oldest_id) = self.messages.iter().map(|m| m.id).filter(|&id| id > 0).min() else {
            return;
        };
        self.loading_older = true;
        let prev_count = self.messages.len();
        let topic_id = self.active_topic_id;
        self.spawn_core(
            cx,
            async move {
                if let Some(tid) = topic_id {
                    client.get_forum_topic_history(chat_id, tid, oldest_id, 40).await
                } else {
                    client.get_chat_history(chat_id, oldest_id, 50).await
                }
            },
            move |app, msgs, _| {
                app.loading_older = false;
                if app.selected_chat_id == Some(chat_id)
                    && app.active_topic_id == topic_id
                    && msgs.len() > prev_count
                {
                    app.messages = msgs;
                    app.sync_msg_rows(false);
                }
            },
        );
    }

    pub(crate) fn handle_chat_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_scroll.apply_event(event.delta) {
            self.schedule_chat_scroll_frame(window, cx);
        }
        cx.notify();
    }

    fn schedule_chat_scroll_frame(&self, window: &mut Window, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            let _ = entity.update(cx, |app, cx| {
                if app.chat_scroll.tick() {
                    app.schedule_chat_scroll_frame(window, cx);
                }
                cx.notify();
            });
        });
    }

    pub(crate) fn handle_topic_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.topic_scroll.apply_event(event.delta) {
            self.schedule_topic_scroll_frame(window, cx);
        }
        cx.notify();
    }

    fn schedule_topic_scroll_frame(&self, window: &mut Window, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            let _ = entity.update(cx, |app, cx| {
                if app.topic_scroll.tick() {
                    app.schedule_topic_scroll_frame(window, cx);
                }
                cx.notify();
            });
        });
    }

    pub(crate) fn handle_info_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.info_scroll.apply_event(event.delta) {
            self.schedule_info_scroll_frame(window, cx);
        }
        cx.notify();
    }

    fn schedule_info_scroll_frame(&self, window: &mut Window, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            let _ = entity.update(cx, |app, cx| {
                if app.info_scroll.tick() {
                    app.schedule_info_scroll_frame(window, cx);
                }
                cx.notify();
            });
        });
    }

    pub(crate) fn handle_msg_list_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.delta {
            ScrollDelta::Lines(lines) => {
                // Smoothly glide discrete mouse-wheel ticks into ListState without double-scrolling.
                cx.stop_propagation();
                if self.msg_list.apply_lines(lines.y) {
                    self.schedule_msg_list_scroll_frame(window, cx);
                }
                self.maybe_load_older_messages(cx);
                cx.notify();
            }
            ScrollDelta::Pixels(_) => {
                // Touchpad pixel deltas bubble directly to GPUI's native List scroll handler.
                self.msg_list.cancel_animation();
                self.maybe_load_older_messages(cx);
            }
        }
    }

    fn schedule_msg_list_scroll_frame(&self, window: &mut Window, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            let _ = entity.update(cx, |app, cx| {
                let still_going = app.msg_list.tick();
                app.maybe_load_older_messages(cx);
                if still_going {
                    app.schedule_msg_list_scroll_frame(window, cx);
                }
                cx.notify();
            });
        });
    }

    // ---- Search ----

    pub(crate) fn clear_global_search(&mut self, cx: &mut Context<Self>) {
        self.global_search_input.clear();
        self.search_results.clear();
        self.active_input = InputTarget::Composer;
        cx.notify();
    }

    fn run_global_search(&mut self, cx: &mut Context<Self>) {
        let query = self.global_search_input.trim().to_string();
        if query.is_empty() {
            self.search_results.clear();
            cx.notify();
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let expected_query = query.clone();
        self.spawn_core(
            cx,
            async move { client.search_chats(query, 30).await },
            move |app, results, _| {
                if app.global_search_input.trim() == expected_query {
                    app.search_results = results;
                }
            },
        );
    }

    pub(crate) fn toggle_chat_search(&mut self, cx: &mut Context<Self>) {
        if self.chat_search_open {
            self.close_chat_search(cx);
        } else {
            self.chat_search_open = true;
            self.active_input = InputTarget::ChatSearch;
            cx.notify();
        }
    }

    pub(crate) fn close_chat_search(&mut self, cx: &mut Context<Self>) {
        self.chat_search_open = false;
        self.chat_search_input.clear();
        self.chat_search_results.clear();
        self.active_input = InputTarget::Composer;
        self.sync_msg_rows(true);
        cx.notify();
    }

    fn run_chat_search(&mut self, cx: &mut Context<Self>) {
        let (Some(client), Some(chat_id)) = (self.client.clone(), self.selected_chat_id) else {
            return;
        };
        let query = self.chat_search_input.trim().to_string();
        if query.is_empty() {
            self.chat_search_results.clear();
            self.sync_msg_rows(true);
            cx.notify();
            return;
        }
        let expected_query = query.clone();
        self.spawn_core(
            cx,
            async move { client.search_chat_messages(chat_id, query, 50).await },
            move |app, results, _| {
                if app.selected_chat_id == Some(chat_id)
                    && app.chat_search_input.trim() == expected_query
                {
                    app.chat_search_results = results;
                    app.sync_msg_rows(true);
                }
            },
        );
    }

    // ---- Drawer & Overlays ----

    pub(crate) fn open_drawer(&mut self, cx: &mut Context<Self>) {
        self.drawer_open = true;
        if self.me.is_none() {
            self.request_get_me(cx);
        }
        cx.notify();
    }

    pub(crate) fn open_overlay(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        self.drawer_open = false;
        self.overlay = Some(overlay);
        cx.notify();
    }

    pub(crate) fn close_overlay(&mut self, cx: &mut Context<Self>) {
        self.overlay = None;
        self.active_input = InputTarget::Composer;
        cx.notify();
    }

    pub(crate) fn open_saved_messages(&mut self, cx: &mut Context<Self>) {
        self.drawer_open = false;
        self.overlay = None;
        let Some(client) = self.client.clone() else {
            return;
        };
        self.spawn_core(
            cx,
            async move { client.open_saved_messages().await },
            |app, chat, cx| {
                app.select_chat(chat.id, cx);
            },
        );
    }

    fn load_contacts(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.spawn_core(
            cx,
            async move { client.get_contacts().await },
            |app, contacts, _| {
                app.contacts = contacts;
            },
        );
    }

    pub(crate) fn open_contacts(&mut self, cx: &mut Context<Self>) {
        self.contact_search_input.clear();
        self.active_input = InputTarget::ContactSearch;
        self.open_overlay(Overlay::Contacts, cx);
        self.load_contacts(cx);
    }

    pub(crate) fn open_contact_chat(&mut self, user_id: i64, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.close_overlay(cx);
        self.spawn_core(
            cx,
            async move { client.create_private_chat(user_id).await },
            |app, chat, cx| {
                app.select_chat(chat.id, cx);
            },
        );
    }

    pub(crate) fn open_new_group(&mut self, cx: &mut Context<Self>) {
        self.group_title_input.clear();
        self.selected_group_members.clear();
        self.active_input = InputTarget::GroupTitle;
        self.open_overlay(Overlay::NewGroup, cx);
        self.load_contacts(cx);
    }

    pub(crate) fn toggle_group_member(&mut self, user_id: i64, cx: &mut Context<Self>) {
        if let Some(pos) = self
            .selected_group_members
            .iter()
            .position(|&id| id == user_id)
        {
            self.selected_group_members.remove(pos);
        } else {
            self.selected_group_members.push(user_id);
        }
        cx.notify();
    }

    pub(crate) fn submit_new_group(&mut self, cx: &mut Context<Self>) {
        let title = self.group_title_input.trim().to_string();
        if title.is_empty() {
            self.error_banner = Some("Group title must not be empty.".to_string());
            cx.notify();
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let members = self.selected_group_members.clone();
        self.close_overlay(cx);
        self.spawn_core(
            cx,
            async move { client.create_group(title, members).await },
            |app, chat_id, cx| {
                app.request_load_chats(cx);
                app.select_chat(chat_id, cx);
            },
        );
    }

    pub(crate) fn open_new_channel(&mut self, cx: &mut Context<Self>) {
        self.channel_title_input.clear();
        self.channel_desc_input.clear();
        self.active_input = InputTarget::ChannelTitle;
        self.open_overlay(Overlay::NewChannel, cx);
    }

    pub(crate) fn submit_new_channel(&mut self, cx: &mut Context<Self>) {
        let title = self.channel_title_input.trim().to_string();
        if title.is_empty() {
            self.error_banner = Some("Channel title must not be empty.".to_string());
            cx.notify();
            return;
        }
        let desc = self.channel_desc_input.trim().to_string();
        let Some(client) = self.client.clone() else {
            return;
        };
        self.close_overlay(cx);
        self.spawn_core(
            cx,
            async move { client.create_channel(title, desc).await },
            |app, chat, cx| {
                app.select_chat(chat.id, cx);
            },
        );
    }

    pub(crate) fn open_forward_picker(
        &mut self,
        from_chat_id: i64,
        message_id: i64,
        cx: &mut Context<Self>,
    ) {
        self.forward_filter_input.clear();
        self.active_input = InputTarget::ForwardFilter;
        self.open_overlay(
            Overlay::Forward {
                from_chat_id,
                message_id,
                without_sender: self.prefs.forward_without_sender,
            },
            cx,
        );
    }

    pub(crate) fn execute_forward(
        &mut self,
        to_chat_id: i64,
        from_chat_id: i64,
        message_id: i64,
        without_sender: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.close_overlay(cx);
        self.spawn_core(
            cx,
            async move {
                client
                    .forward_messages(
                        to_chat_id,
                        from_chat_id,
                        vec![message_id],
                        Some(without_sender),
                    )
                    .await
            },
            move |app, _, cx| {
                app.select_chat(to_chat_id, cx);
            },
        );
    }

    // ---- Chat Info & Message Actions ----

    pub(crate) fn toggle_chat_muted(
        &mut self,
        chat_id: i64,
        muted: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.spawn_core(
            cx,
            async move { client.toggle_chat_muted(chat_id, muted).await },
            |_, _, _| {},
        );
    }

    pub(crate) fn toggle_chat_pinned(
        &mut self,
        chat_id: i64,
        pinned: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.spawn_core(
            cx,
            async move { client.toggle_chat_pinned(chat_id, pinned).await },
            |app, _, cx| app.refresh_active_tab(cx),
        );
    }

    pub(crate) fn toggle_chat_archived(
        &mut self,
        chat_id: i64,
        archived: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.spawn_core(
            cx,
            async move { client.toggle_chat_archived(chat_id, archived).await },
            |app, _, cx| app.refresh_active_tab(cx),
        );
    }

    pub(crate) fn download_file(&mut self, file_id: i32, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.downloading_files.insert(file_id);
        cx.notify();
        self.spawn_core(
            cx,
            async move { client.download_file(file_id, 16).await },
            move |app, path, _| {
                if path.is_some() {
                    app.downloading_files.remove(&file_id);
                }
                app.refresh_selected_messages_from_cache();
                app.sync_msg_rows(false);
            },
        );
    }

    pub(crate) fn toggle_reaction_picker(
        &mut self,
        chat_id: i64,
        message_id: i64,
        cx: &mut Context<Self>,
    ) {
        let prev = self.reacting_to;
        let target = Some((chat_id, message_id));
        self.reacting_to = if prev == target { None } else { target };
        if let Some((pc, pm)) = prev {
            self.remeasure_message_row(pc, pm);
        }
        self.remeasure_message_row(chat_id, message_id);
        cx.notify();
    }

    pub(crate) fn toggle_reaction(
        &mut self,
        chat_id: i64,
        message_id: i64,
        emoji: String,
        add: bool,
        cx: &mut Context<Self>,
    ) {
        if self.reacting_to == Some((chat_id, message_id)) {
            self.reacting_to = None;
            self.remeasure_message_row(chat_id, message_id);
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.spawn_core(
            cx,
            async move { client.toggle_reaction(chat_id, message_id, emoji, add).await },
            |_, _, _| {},
        );
    }

    pub(crate) fn pin_message(&mut self, chat_id: i64, message_id: i64, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.spawn_core(
            cx,
            async move { client.pin_message(chat_id, message_id).await },
            |_, _, _| {},
        );
    }

    pub(crate) fn start_reply(
        &mut self,
        message_id: i64,
        sender: String,
        preview: String,
        cx: &mut Context<Self>,
    ) {
        self.editing_msg = None;
        self.reply_to = Some((message_id, sender, preview));
        self.active_input = InputTarget::Composer;
        cx.notify();
    }

    pub(crate) fn start_edit(&mut self, message_id: i64, text: String, cx: &mut Context<Self>) {
        self.reply_to = None;
        self.editing_msg = Some((message_id, text.clone()));
        self.composer_input = text;
        self.active_input = InputTarget::Composer;
        cx.notify();
    }

    pub(crate) fn cancel_composer_mode(&mut self, cx: &mut Context<Self>) {
        if self.editing_msg.take().is_some() {
            self.composer_input.clear();
        }
        self.reply_to = None;
        cx.notify();
    }

    pub(crate) fn pick_and_send_attachment(&mut self, cx: &mut Context<Self>) {
        let (Some(client), Some(chat_id)) = (self.client.clone(), self.selected_chat_id) else {
            return;
        };
        let topic_id = self.active_topic_id;
        let caption = self.composer_input.trim().to_string();
        let (tx, rx) = oneshot::channel::<Option<PathBuf>>();
        std::thread::spawn(move || {
            let _ = tx.send(pick_file_native());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(path)) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    if !caption.is_empty() {
                        app.composer_input.clear();
                    }
                    let path_str = path.to_string_lossy().into_owned();
                    let send_as_photo = is_photo_send_extension(&path);
                    let c = Arc::clone(&client);
                    app.spawn_core(
                        cx,
                        async move {
                            if send_as_photo {
                                c.send_topic_photo(chat_id, topic_id, path_str, caption).await
                            } else {
                                c.send_topic_document(chat_id, topic_id, path_str, caption)
                                    .await
                            }
                        },
                        |app, _, _| app.msg_list.scroll_to_bottom(),
                    );
                });
            }
        })
        .detach();
    }

    fn maybe_send_typing(&mut self) {
        let (Some(client), Some(chat_id)) = (self.client.clone(), self.selected_chat_id) else {
            return;
        };
        if self.editing_msg.is_some() {
            return;
        }
        let now = Instant::now();
        let should_send = match self.last_typing_sent {
            Some((prev_cid, prev_at)) if prev_cid == chat_id => {
                now.duration_since(prev_at) >= Duration::from_secs(4)
            }
            _ => true,
        };
        if should_send {
            self.last_typing_sent = Some((chat_id, now));
            self.rt.spawn(async move {
                let _ = client.send_typing(chat_id).await;
            });
        }
    }

    pub(crate) fn send_composer(&mut self, cx: &mut Context<Self>) {
        let text = self.composer_input.trim().to_string();
        if text.is_empty() {
            return;
        }
        let (Some(client), Some(chat_id)) = (self.client.clone(), self.selected_chat_id) else {
            return;
        };
        self.composer_input.clear();

        if let Some((msg_id, _)) = self.editing_msg.take() {
            self.spawn_core(
                cx,
                async move { client.edit_text_message(chat_id, msg_id, text).await },
                |_, _, _| {},
            );
            cx.notify();
            return;
        }

        let reply_id = self.reply_to.take().map(|(id, _, _)| id);
        let topic_id = self.active_topic_id;
        if self
            .selected_chat()
            .and_then(|c| c.draft_text.as_deref())
            .is_some_and(|d| !d.is_empty())
        {
            let c_draft = Arc::clone(&client);
            self.rt.spawn(async move {
                let _ = c_draft.set_draft(chat_id, String::new()).await;
            });
        }

        self.msg_list.scroll_to_bottom();
        self.spawn_core(
            cx,
            async move {
                client
                    .send_topic_text_message(chat_id, topic_id, reply_id, text)
                    .await
            },
            |app, _, _| app.msg_list.scroll_to_bottom(),
        );
        cx.notify();
    }

    pub(crate) fn request_delete_message(
        &mut self,
        chat_id: i64,
        message_id: i64,
        cx: &mut Context<Self>,
    ) {
        if self.pending_delete != Some((chat_id, message_id)) {
            let prev = self.pending_delete;
            self.pending_delete = Some((chat_id, message_id));
            if let Some((pc, pm)) = prev {
                self.remeasure_message_row(pc, pm);
            }
            self.remeasure_message_row(chat_id, message_id);
            cx.notify();
            return;
        }
        self.pending_delete = None;
        self.remeasure_message_row(chat_id, message_id);
        let Some(client) = self.client.clone() else {
            return;
        };
        // Passing `None` honors `prefs.default_delete_for_everyone` inside `miligram-core`.
        self.spawn_core(
            cx,
            async move { client.delete_messages(chat_id, vec![message_id], None).await },
            |_, _, _| {},
        );
    }

    // ---- Preferences & Theme ----

    pub(crate) fn cycle_sort_mode(&mut self, cx: &mut Context<Self>) {
        self.prefs.chat_sort_mode = next_sort_mode(self.prefs.chat_sort_mode);
        self.sync_preferences(cx);
    }

    pub(crate) fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        self.theme_mode = mode;
        self.prefs.amoled_black_theme = mode == ThemeMode::Amoled;
        self.sync_preferences(cx);
    }

    pub(crate) fn cycle_theme(&mut self, cx: &mut Context<Self>) {
        let next = match self.theme_mode {
            ThemeMode::Dark => ThemeMode::Amoled,
            ThemeMode::Amoled => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        };
        self.set_theme_mode(next, cx);
    }

    pub(crate) fn toggle_delete_for_everyone(&mut self, cx: &mut Context<Self>) {
        self.prefs.default_delete_for_everyone = !self.prefs.default_delete_for_everyone;
        self.sync_preferences(cx);
    }

    pub(crate) fn toggle_forward_without_sender(&mut self, cx: &mut Context<Self>) {
        self.prefs.forward_without_sender = !self.prefs.forward_without_sender;
        self.sync_preferences(cx);
    }

    pub(crate) fn toggle_exact_timestamps(&mut self, cx: &mut Context<Self>) {
        self.prefs.show_exact_timestamps = !self.prefs.show_exact_timestamps;
        self.sync_preferences(cx);
    }

    pub(crate) fn log_out(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.close_overlay(cx);
        self.spawn_core(cx, async move { client.log_out().await }, |app, _, _| {
            app.reset_session_ui();
        });
    }

    fn sync_preferences(&mut self, cx: &mut Context<Self>) {
        if let Some(client) = &self.client {
            client.update_preferences(self.prefs.clone());
        }
        cx.notify();
    }

    fn active_input_mut(&mut self) -> Option<&mut String> {
        if self.is_in_setup() {
            return match self.login_field {
                LoginField::ApiId => Some(&mut self.api_id_input),
                LoginField::ApiHash => Some(&mut self.api_hash_input),
                LoginField::UseTestDc => None,
            };
        }
        match self.auth_state {
            AuthState::WaitPhoneNumber | AuthState::WaitOtherDeviceConfirmation { .. }
                if !self.qr_login_preferred =>
            {
                Some(&mut self.phone_input)
            }
            AuthState::WaitCode { .. } => Some(&mut self.code_input),
            AuthState::WaitPassword { .. } => Some(&mut self.password_input),
            AuthState::Ready => match self.active_input {
                InputTarget::Composer => Some(&mut self.composer_input),
                InputTarget::GlobalSearch => Some(&mut self.global_search_input),
                InputTarget::ChatSearch => Some(&mut self.chat_search_input),
                InputTarget::ContactSearch => Some(&mut self.contact_search_input),
                InputTarget::GroupTitle => Some(&mut self.group_title_input),
                InputTarget::ChannelTitle => Some(&mut self.channel_title_input),
                InputTarget::ChannelDesc => Some(&mut self.channel_desc_input),
                InputTarget::ForwardFilter => Some(&mut self.forward_filter_input),
            },
            _ => None,
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let cmd = ks.modifiers.control || ks.modifiers.platform;

        if ks.key == "escape" {
            if let Some((rc, rm)) = self.reacting_to.take() {
                self.remeasure_message_row(rc, rm);
            } else if let Some((dc, dm)) = self.pending_delete.take() {
                self.remeasure_message_row(dc, dm);
            } else if self.overlay.is_some() {
                self.close_overlay(cx);
                return;
            } else if self.drawer_open {
                self.drawer_open = false;
            } else if self.chat_search_open {
                self.close_chat_search(cx);
                return;
            } else if self.active_input == InputTarget::GlobalSearch
                || !self.global_search_input.is_empty()
            {
                self.clear_global_search(cx);
                return;
            } else if self.reply_to.is_some() || self.editing_msg.is_some() {
                self.cancel_composer_mode(cx);
                return;
            }
            cx.notify();
            return;
        }

        // Ctrl+F toggles in-chat search when a chat is open.
        if cmd
            && ks.key.eq_ignore_ascii_case("f")
            && self.auth_state == AuthState::Ready
            && self.overlay.is_none()
            && self.selected_chat_id.is_some()
        {
            self.toggle_chat_search(cx);
            return;
        }

        // Shortcuts to switch between QR code and phone number login.
        if cmd
            && matches!(
                self.auth_state,
                AuthState::WaitPhoneNumber | AuthState::WaitOtherDeviceConfirmation { .. }
            )
        {
            if ks.key.eq_ignore_ascii_case("p") && self.qr_login_preferred {
                self.switch_to_phone_login(cx);
                return;
            }
            if ks.key.eq_ignore_ascii_case("q") && !self.qr_login_preferred {
                self.switch_to_qr_login(cx);
                return;
            }
        }

        // Clipboard paste into active input (Ctrl+V / Cmd+V).
        if cmd && ks.key.eq_ignore_ascii_case("v") {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                let single_line: String = text.chars().filter(|c| !c.is_control()).collect();
                if let Some(buf) = self.active_input_mut() {
                    buf.push_str(&single_line);
                    self.on_active_input_changed(cx);
                    cx.notify();
                }
            }
            return;
        }

        if ks.key == "tab" {
            if self.is_in_setup() {
                self.login_field = if ks.modifiers.shift {
                    self.login_field.prev()
                } else {
                    self.login_field.next()
                };
                cx.notify();
                return;
            }
            if matches!(self.overlay, Some(Overlay::NewChannel)) {
                self.active_input = if self.active_input == InputTarget::ChannelTitle {
                    InputTarget::ChannelDesc
                } else {
                    InputTarget::ChannelTitle
                };
                cx.notify();
                return;
            }
        }

        if ks.key == "enter" {
            if self.is_in_setup() {
                self.connect(cx);
            } else if self.auth_state == AuthState::Ready {
                match self.active_input {
                    InputTarget::Composer => self.send_composer(cx),
                    InputTarget::GlobalSearch => self.run_global_search(cx),
                    InputTarget::ChatSearch => self.run_chat_search(cx),
                    InputTarget::GroupTitle => self.submit_new_group(cx),
                    InputTarget::ChannelTitle | InputTarget::ChannelDesc => {
                        self.submit_new_channel(cx)
                    }
                    InputTarget::ContactSearch | InputTarget::ForwardFilter => {}
                }
            } else {
                self.submit_auth_step(cx);
            }
            return;
        }

        if ks.key == "space" && self.is_in_setup() && self.login_field == LoginField::UseTestDc {
            self.use_test_dc = !self.use_test_dc;
            cx.notify();
            return;
        }

        if let Some(buf) = self.active_input_mut() {
            if apply_text_keystroke(
                buf,
                &ks.key,
                ks.key_char.as_deref(),
                cmd || ks.modifiers.alt,
            ) {
                self.on_active_input_changed(cx);
                cx.notify();
            }
        }
    }

    fn on_active_input_changed(&mut self, cx: &mut Context<Self>) {
        if self.auth_state != AuthState::Ready {
            return;
        }
        match self.active_input {
            InputTarget::Composer => {
                if !self.composer_input.is_empty() {
                    self.maybe_send_typing();
                }
            }
            InputTarget::GlobalSearch => self.run_global_search(cx),
            InputTarget::ChatSearch => self.run_chat_search(cx),
            _ => {}
        }
    }
}

impl Render for DesktopApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::for_theme(self.theme_mode);
        let root = div()
            .size_full()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down));

        if self.auth_state == AuthState::Ready {
            root.child(self.render_main(palette, cx))
        } else {
            root.child(self.render_login(palette, cx))
        }
    }
}

fn format_error_message(err: &MiligramError) -> String {
    match err {
        MiligramError::MissingCredentials { reason } => {
            format!("Missing Telegram API credentials: {reason}")
        }
        MiligramError::TdlibUnavailable { detail } => {
            format!(
                "TDLib unavailable: {detail}\nHint: build libtdjson.so with ./scripts/build-tdlib-linux.sh or set MILIGRAM_TDJSON_PATH."
            )
        }
        other => other.to_string(),
    }
}

fn next_sort_mode(mode: ChatSortMode) -> ChatSortMode {
    match mode {
        ChatSortMode::Default => ChatSortMode::UnreadFirst,
        ChatSortMode::UnreadFirst => ChatSortMode::Alphabetical,
        ChatSortMode::Alphabetical => ChatSortMode::PinnedThenUnread,
        ChatSortMode::PinnedThenUnread => ChatSortMode::Default,
    }
}

pub(crate) fn sort_mode_label(mode: ChatSortMode) -> &'static str {
    match mode {
        ChatSortMode::Default => "Default",
        ChatSortMode::UnreadFirst => "Unread",
        ChatSortMode::Alphabetical => "A-Z",
        ChatSortMode::PinnedThenUnread => "Pin+Unread",
    }
}

pub(crate) fn field_display(value: &str, placeholder: &str, masked: bool) -> String {
    if value.is_empty() {
        placeholder.to_string()
    } else if masked {
        "•".repeat(value.chars().count())
    } else {
        value.to_string()
    }
}

// shortcut: single-cursor end-of-buffer editing (no inline caret/selection); upgrade to GPUI EntityInputHandler when IME or mid-string cursor editing is needed.
fn apply_text_keystroke(
    buf: &mut String,
    key: &str,
    key_char: Option<&str>,
    has_command_modifier: bool,
) -> bool {
    if key == "backspace" {
        if has_command_modifier {
            if buf.is_empty() {
                return false;
            }
            buf.clear();
            return true;
        }
        return buf.pop().is_some();
    }
    if has_command_modifier {
        if key.eq_ignore_ascii_case("u") && !buf.is_empty() {
            buf.clear();
            return true;
        }
        return false;
    }
    if let Some(ch) = key_char {
        if !ch.is_empty() && !ch.chars().all(char::is_control) {
            buf.push_str(ch);
            return true;
        }
    } else if key == "space" {
        buf.push(' ');
        return true;
    }
    false
}

fn data_dirs_for_mode(use_test_dc: bool) -> (PathBuf, PathBuf) {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let dc_dir = if use_test_dc { "test_dc" } else { "prod_dc" };
    let root = base.join("miligram").join(dc_dir);
    (root.join("tdlib_db"), root.join("tdlib_files"))
}

fn main() {
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("miligram-desktop-rt")
            .build()
            .expect("failed to start tokio runtime"),
    );
    let active_client: Arc<Mutex<Option<Arc<MiligramClient>>>> = Arc::new(Mutex::new(None));
    let rt_for_quit = Arc::clone(&rt);
    let client_for_quit = Arc::clone(&active_client);

    application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        cx.on_app_quit({
            let rt_for_quit = Arc::clone(&rt_for_quit);
            let client_for_quit = Arc::clone(&client_for_quit);
            move |_cx| {
                let rt = Arc::clone(&rt_for_quit);
                let client = client_for_quit.lock().ok().and_then(|mut g| g.take());
                async move {
                    if let Some(client) = client {
                        let _ = rt.block_on(client.shutdown());
                    }
                }
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1160.0), px(740.0)), cx);
        let rt_for_view = Arc::clone(&rt);
        let client_for_view = Arc::clone(&active_client);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| DesktopApp::new(rt_for_view, client_for_view, window, cx)),
        )
        .expect("failed to open Miligram desktop window");
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{initials_for, is_gpui_image_path};
    use std::path::Path;

    #[test]
    fn amoled_palette_uses_true_black() {
        assert_eq!(Palette::for_amoled(true).bg, 0x000000);
        assert_eq!(Palette::for_amoled(true).sidebar, 0x000000);
        assert_ne!(Palette::for_amoled(false).bg, 0x000000);
        assert_eq!(Palette::for_theme(ThemeMode::Light).sidebar, 0xffffff);
    }

    #[test]
    fn sort_mode_cycles_all_modes() {
        let mut m = ChatSortMode::Default;
        m = next_sort_mode(m);
        assert_eq!(m, ChatSortMode::UnreadFirst);
        m = next_sort_mode(m);
        assert_eq!(m, ChatSortMode::Alphabetical);
        m = next_sort_mode(m);
        assert_eq!(m, ChatSortMode::PinnedThenUnread);
        m = next_sort_mode(m);
        assert_eq!(m, ChatSortMode::Default);
    }

    #[test]
    fn tdlib_unavailable_error_includes_build_hint() {
        let msg = format_error_message(&MiligramError::TdlibUnavailable {
            detail: "libtdjson.so not found".to_string(),
        });
        assert!(msg.contains("build-tdlib-linux.sh"));
        assert!(msg.contains("MILIGRAM_TDJSON_PATH"));
    }

    #[test]
    fn text_keystroke_handles_typing_backspace_and_modifiers() {
        let mut s = String::new();
        assert!(apply_text_keystroke(&mut s, "a", Some("a"), false));
        assert!(apply_text_keystroke(&mut s, "b", Some("B"), false));
        assert!(!apply_text_keystroke(&mut s, "c", Some("c"), true));
        assert_eq!(s, "aB");
        assert!(apply_text_keystroke(&mut s, "backspace", None, false));
        assert_eq!(s, "a");
        assert!(apply_text_keystroke(&mut s, "u", None, true));
        assert!(s.is_empty());
    }

    #[test]
    fn data_dirs_separate_test_and_prod_dc() {
        let (test_db, _) = data_dirs_for_mode(true);
        let (prod_db, _) = data_dirs_for_mode(false);
        assert_ne!(test_db, prod_db);
        assert!(test_db.to_string_lossy().contains("test_dc"));
        assert!(prod_db.to_string_lossy().contains("prod_dc"));
    }

    #[test]
    fn qr_encoder_produces_square_run_length_rows() {
        let qr = encode_qr_runs("tg://login?token=AQIDBAUGBwgJCgsMDQ4PEA").unwrap();
        assert!(qr.width >= 21);
        assert_eq!(qr.rows.len(), qr.width);
        for row in &qr.rows {
            let sum: usize = row.iter().map(|(_, len)| *len).sum();
            assert_eq!(sum, qr.width);
        }
    }

    #[test]
    fn initials_and_image_extension_classification() {
        assert_eq!(initials_for("Ada Lovelace"), "AL");
        assert_eq!(initials_for("Telegram"), "T");
        assert_eq!(initials_for("   "), "?");
        assert!(is_photo_send_extension(Path::new("/tmp/pic.PNG")));
        assert!(is_photo_send_extension(Path::new("/tmp/photo.webp")));
        assert!(!is_photo_send_extension(Path::new("/tmp/archive.pdf")));
        assert!(is_gpui_image_path(Path::new("/tmp/anim.gif")));
        assert!(!is_gpui_image_path(Path::new("/tmp/video.mp4")));
    }

    #[test]
    fn styled_runs_merge_overlapping_spans_on_utf8_boundaries() {
        use crate::ui::build_styled_runs;
        use gpui::{FontStyle, FontWeight};
        use miligram_core::{render_rich_text};

        let rendered = render_rich_text(
            "## Arı **SİHA** Takımı\n*İtalik* ve [Site](https://example.com) + https://t.me/test"
                .into(),
            vec![],
        );
        let p = Palette::for_theme(ThemeMode::Dark);
        let (highlights, link_ranges, link_urls) =
            build_styled_runs(&rendered.plain_text, &rendered.spans, p);

        // Highlights must be strictly sorted, non-overlapping, and on UTF-8 char boundaries.
        let mut prev_end = 0;
        for (range, _) in &highlights {
            assert!(range.start >= prev_end);
            assert!(range.start < range.end);
            assert!(rendered.plain_text.is_char_boundary(range.start));
            assert!(rendered.plain_text.is_char_boundary(range.end));
            prev_end = range.end;
        }
        assert!(highlights.iter().any(|(_, s)| s.font_weight == Some(FontWeight::BOLD)));
        assert!(highlights.iter().any(|(_, s)| s.font_style == Some(FontStyle::Italic)));
        assert_eq!(link_ranges.len(), 2);
        assert_eq!(
            link_urls,
            vec![
                "https://example.com".to_string(),
                "https://t.me/test".to_string()
            ]
        );
    }

    #[test]
    fn build_message_rows_inserts_date_separators_once_per_day() {
        use miligram_core::{MediaKind, MessageDeliveryState};

        let mk = |id: i64, ts: i64| MessageItem {
            id,
            local_id: None,
            chat_id: 1,
            topic_id: None,
            sender_name: "Ada".into(),
            is_outgoing: false,
            text: format!("msg {id}"),
            entities: vec![],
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
            reactions: vec![],
        };
        let rows = build_message_rows(&[mk(1, 1_700_000_000), mk(2, 1_700_000_060), mk(3, 1_700_100_000)]);
        let sep_count = rows
            .iter()
            .filter(|r| matches!(r, MessageRow::DateSeparator(_)))
            .count();
        assert_eq!(sep_count, 2);
        assert_eq!(rows.len(), 5);
    }
}
