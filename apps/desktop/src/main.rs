// SPDX-License-Identifier: GPL-3.0-or-later

//! Miligram Linux desktop client built with GPUI on top of `miligram-core`.

mod theme;
mod ui;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClipboardItem, Context, FocusHandle, HighlightStyle, Hsla, KeyDownEvent,
    ListAlignment, ListState, ScrollDelta, ScrollEvent, ScrollHandle, StyledText, Task,
    UniformListScrollHandle, Window, WindowBounds, WindowOptions, div, point, prelude::*, px, size,
};
use gpui_platform::application;
use miligram_core::{
    AuthState, ChatDetails, ChatFolderSummary, ChatSortMode, ChatSummary, ClientConfig, CoreEvent,
    ForumTopicSummary, MessageItem, MiligramClient, MiligramError, UserPreferences, UserProfile,
    default_preferences, format_date_label, load_env_credentials,
};
use qrcode::{Color as QrColor, QrCode};
use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, oneshot};

use crate::theme::{Palette, ThemeMode, is_photo_send_extension, pick_file_native};
use crate::ui::{CachedRichText, RichTextCacheKey};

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

#[derive(Clone, Copy)]
pub(crate) enum ScrollTarget {
    Chats,
    Topics,
    Info,
    Messages,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum MessageRow {
    DateSeparator(String),
    Message(Arc<MessageItem>),
}

fn wrap_messages(messages: Vec<MessageItem>) -> Vec<Arc<MessageItem>> {
    messages.into_iter().map(Arc::new).collect()
}

pub(crate) fn build_message_rows(messages: &[Arc<MessageItem>]) -> Vec<MessageRow> {
    let mut rows = Vec::with_capacity(messages.len() + 4);
    let mut last_date = String::new();
    for msg in messages {
        let date_label = format_date_label(msg.timestamp);
        if !date_label.is_empty() && date_label != last_date {
            last_date = date_label.clone();
            rows.push(MessageRow::DateSeparator(date_label));
        }
        rows.push(MessageRow::Message(Arc::clone(msg)));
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
    pub(crate) editing_phone: bool,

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
    /// Wraps `chat_scroll.handle` so the virtualized chat list shares the smooth scroller's offset.
    pub(crate) chat_list_handle: UniformListScrollHandle,
    loading_chats: bool,
    chats_exhausted: bool,
    pub(crate) selected_chat_id: Option<i64>,
    pub(crate) forum_chat_id: Option<i64>,
    pub(crate) forum_topics: Vec<ForumTopicSummary>,
    pub(crate) active_topic_id: Option<i32>,
    pub(crate) topic_scroll: SmoothScroller,
    pub(crate) messages: Vec<Arc<MessageItem>>,
    pub(crate) msg_rows: Vec<MessageRow>,
    pub(crate) msg_list: SmoothListScroller,
    pub(crate) rich_text_cache: HashMap<RichTextCacheKey, Arc<CachedRichText>>,
    loading_older: bool,

    // Search, drawer, info panel & modals
    pub(crate) active_input: InputTarget,
    pub(crate) caret: Caret,
    search_generation: u64,
    pub(crate) global_search_input: String,
    pub(crate) search_results: Vec<ChatSummary>,
    pub(crate) chat_search_open: bool,
    pub(crate) chat_search_input: String,
    pub(crate) chat_search_results: Vec<Arc<MessageItem>>,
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
        let (theme_mode, prefs) = prefs_file_path()
            .as_deref()
            .map(load_stored_prefs)
            .unwrap_or_else(default_theme_and_prefs);

        let chat_scroll = SmoothScroller::new();
        let chat_list_handle = UniformListScrollHandle::new();
        chat_list_handle.0.borrow_mut().base_handle = chat_scroll.handle.clone();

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
            editing_phone: false,
            auth_state: AuthState::Uninitialized,
            connection_state: "Disconnected".to_string(),
            prefs,
            theme_mode,
            me: None,
            folders: Vec::new(),
            active_tab: ChatTab::All,
            chats: Vec::new(),
            folder_chats: Vec::new(),
            chat_scroll,
            chat_list_handle,
            loading_chats: false,
            chats_exhausted: false,
            selected_chat_id: None,
            forum_chat_id: None,
            forum_topics: Vec::new(),
            active_topic_id: None,
            topic_scroll: SmoothScroller::new(),
            messages: Vec::new(),
            msg_rows: Vec::new(),
            msg_list: SmoothListScroller::new(),
            rich_text_cache: HashMap::new(),
            loading_older: false,
            active_input: InputTarget::Composer,
            caret: Caret::default(),
            search_generation: 0,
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

    /// Returns `false` when the rows were already up to date and nothing visible changed.
    pub(crate) fn sync_msg_rows(&mut self, force_bottom: bool) -> bool {
        let showing_search =
            self.chat_search_open && !self.chat_search_input.trim().is_empty();
        let src: &[Arc<MessageItem>] = if showing_search {
            &self.chat_search_results
        } else {
            &self.messages
        };
        let new_rows = build_message_rows(src);

        if new_rows == self.msg_rows {
            if force_bottom {
                self.msg_list.scroll_to_bottom();
            }
            return force_bottom;
        }

        if force_bottom || self.msg_rows.is_empty() || new_rows.is_empty() {
            self.msg_rows = new_rows;
            self.msg_list.cancel_animation();
            self.msg_list.state.reset(self.msg_rows.len());
            return true;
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
            return true;
        }

        // Prepending older history at the top: splice preserves the current viewport anchor cleanly.
        if new_len > old_len && new_rows[new_len - old_len..] == self.msg_rows[..] {
            let added = new_len - old_len;
            self.msg_rows = new_rows;
            self.msg_list.state.splice(0..0, added);
            return true;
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
            return true;
        }

        self.msg_rows = new_rows;
        self.msg_list.cancel_animation();
        self.msg_list.state.reset(self.msg_rows.len());
        true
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
        self.messages = wrap_messages(if let Some(tid) = self.active_topic_id {
            client.messages_for_topic(cid, tid)
        } else {
            client.messages_for_chat(cid)
        });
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
                self.editing_phone = false;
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
            }
            CoreEvent::MessagesUpdated { chat_id, messages } => {
                if self.selected_chat_id == Some(chat_id) {
                    self.messages = wrap_messages(if let Some(tid) = self.active_topic_id {
                        messages
                            .into_iter()
                            .filter(|m| m.topic_id == Some(tid))
                            .collect()
                    } else {
                        messages
                    });
                    if !self.sync_msg_rows(false) {
                        return;
                    }
                } else {
                    return;
                }
            }
            CoreEvent::MessageReceived { message } => {
                // Other chats' previews arrive separately via ChatListUpdated.
                if self.selected_chat_id != Some(message.chat_id)
                    || self.active_topic_id.is_some_and(|tid| message.topic_id != Some(tid))
                {
                    return;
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
                let mut changed = self.downloading_files.remove(&file_id);
                if let Some(details) = &mut self.chat_details {
                    for member in &mut details.members {
                        if member.user.avatar_file_id == Some(file_id) {
                            member.user.avatar_path = Some(path.clone());
                            changed = true;
                        }
                    }
                }
                self.refresh_selected_messages_from_cache();
                // Chat-list avatars arrive via ChatListUpdated, so only redraw for visible changes.
                if !self.sync_msg_rows(false) && !changed {
                    return;
                }
            }
            CoreEvent::TypingUpdated { chat_id, status } => {
                let mut found = false;
                for list in [&mut self.chats, &mut self.folder_chats, &mut self.search_results] {
                    if let Some(c) = list.iter_mut().find(|c| c.id == chat_id) {
                        found |= c.typing_status != status;
                        c.typing_status = status.clone();
                    }
                }
                if !found {
                    return;
                }
            }
            CoreEvent::ConnectionStateChanged { state } => {
                if self.connection_state == state {
                    return;
                }
                self.connection_state = state;
            }
            CoreEvent::ErrorOccurred { message } => {
                self.error_banner = Some(message);
                self.busy = false;
            }
            CoreEvent::PushRegistered { .. } => {}
            CoreEvent::NotificationReceived { .. } | CoreEvent::NotificationCleared { .. } => {
                return;
            }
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
        self.rich_text_cache.clear();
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
        self.chats_exhausted = false;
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
            AuthState::WaitCode { .. }
            | AuthState::WaitPassword { .. }
            | AuthState::WaitRegistration
                if self.editing_phone =>
            {
                let phone = self.phone_input.clone();
                self.busy = true;
                self.spawn_core(
                    cx,
                    async move { client.submit_phone_number(phone).await },
                    |app, _, _| {
                        app.editing_phone = false;
                        app.code_input.clear();
                    },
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

    pub(crate) fn toggle_edit_phone(&mut self, cx: &mut Context<Self>) {
        self.editing_phone = !self.editing_phone;
        self.error_banner = None;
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
        self.chats_exhausted = false;
        self.sync_folder_chats_from_cache();
        self.refresh_active_tab(cx);
        cx.notify();
    }

    /// Loads the next batch of the active tab (TDLib `loadChats` pages on every call).
    pub(crate) fn refresh_active_tab(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let tab = self.active_tab;
        let prev_len = self.displayed_chats().len();
        self.loading_chats = true;
        self.spawn_core(
            cx,
            async move {
                // Wrapped so `loading_chats` is reset on errors too.
                Ok::<_, MiligramError>(match tab {
                    ChatTab::All => client.load_chats(50).await,
                    ChatTab::Archive => client.load_archived_chats(50).await,
                    ChatTab::Folder(fid) => client.load_folder_chats(fid, 50).await,
                })
            },
            move |app, result, _| {
                app.loading_chats = false;
                match result {
                    Err(err) => app.error_banner = Some(format_error_message(&err)),
                    Ok(chats) if app.active_tab == tab => {
                        app.chats_exhausted = chats.len() <= prev_len;
                        if tab == ChatTab::All {
                            app.chats = chats;
                        } else {
                            app.folder_chats = chats;
                        }
                    }
                    Ok(_) => {}
                }
            },
        );
    }

    fn maybe_load_more_chats(&mut self, cx: &mut Context<Self>) {
        let s = &self.chat_scroll;
        let near_end = s.max_y() + s.current_y() < 400.0;
        if near_end
            && !self.loading_chats
            && !self.chats_exhausted
            && self.global_search_input.trim().is_empty()
        {
            self.refresh_active_tab(cx);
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
        self.rich_text_cache.clear();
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
                                    app.messages = wrap_messages(msgs);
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
        self.messages = wrap_messages(client.messages_for_chat(chat_id));
        self.sync_msg_rows(true);

        let client_read = Arc::clone(&client);
        self.spawn_core(
            cx,
            async move { client.get_chat_history(chat_id, 0, 50).await },
            move |app, msgs, _| {
                if app.selected_chat_id == Some(chat_id) && app.active_topic_id.is_none() {
                    let ids: Vec<i64> = msgs.iter().map(|m| m.id).collect();
                    app.messages = wrap_messages(msgs);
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
        self.rich_text_cache.clear();
        self.chat_search_open = false;
        self.chat_search_input.clear();
        self.chat_search_results.clear();
        self.active_input = InputTarget::Composer;

        let Some(client) = self.client.clone() else {
            cx.notify();
            return;
        };
        self.messages = wrap_messages(client.messages_for_topic(chat_id, topic_id));
        self.sync_msg_rows(true);

        let client_read = Arc::clone(&client);
        self.spawn_core(
            cx,
            async move { client.get_forum_topic_history(chat_id, topic_id, 0, 40).await },
            move |app, msgs, _| {
                if app.selected_chat_id == Some(chat_id) && app.active_topic_id == Some(topic_id) {
                    let ids: Vec<i64> = msgs.iter().map(|m| m.id).collect();
                    app.messages = wrap_messages(msgs);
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
        self.clear_pending_delete();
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
                    app.messages = wrap_messages(msgs);
                    app.sync_msg_rows(false);
                }
            },
        );
    }

    fn smooth_scroller_mut(&mut self, target: ScrollTarget) -> Option<&mut SmoothScroller> {
        match target {
            ScrollTarget::Chats => Some(&mut self.chat_scroll),
            ScrollTarget::Topics => Some(&mut self.topic_scroll),
            ScrollTarget::Info => Some(&mut self.info_scroll),
            ScrollTarget::Messages => None,
        }
    }

    pub(crate) fn handle_scroll(
        &mut self,
        target: ScrollTarget,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(scroller) = self.smooth_scroller_mut(target) {
            cx.stop_propagation();
            if scroller.apply_event(event.delta) {
                self.schedule_scroll_frame(target, window, cx);
            }
            if matches!(target, ScrollTarget::Chats) {
                self.maybe_load_more_chats(cx);
            }
            cx.notify();
            return;
        }
        match event.delta {
            ScrollDelta::Lines(lines) => {
                // Smoothly glide discrete mouse-wheel ticks into ListState without double-scrolling.
                cx.stop_propagation();
                if self.msg_list.apply_lines(lines.y) {
                    self.schedule_scroll_frame(ScrollTarget::Messages, window, cx);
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

    fn schedule_scroll_frame(
        &self,
        target: ScrollTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            let _ = entity.update(cx, |app, cx| {
                let still_going = if let Some(scroller) = app.smooth_scroller_mut(target) {
                    scroller.tick()
                } else {
                    app.msg_list.tick()
                };
                match target {
                    ScrollTarget::Chats => app.maybe_load_more_chats(cx),
                    ScrollTarget::Messages => app.maybe_load_older_messages(cx),
                    _ => {}
                }
                if still_going {
                    app.schedule_scroll_frame(target, window, cx);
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

    /// Runs `search` once typing pauses for 300ms; any newer keystroke or direct run supersedes it.
    fn debounce_search(&mut self, cx: &mut Context<Self>, search: fn(&mut Self, &mut Context<Self>)) {
        self.search_generation += 1;
        let generation = self.search_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.search_generation == generation {
                    search(app, cx);
                }
            });
        })
        .detach();
    }

    fn run_global_search(&mut self, cx: &mut Context<Self>) {
        self.search_generation += 1;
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
        self.clear_pending_delete();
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
        self.search_generation += 1;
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
                    app.chat_search_results = wrap_messages(results);
                    app.sync_msg_rows(true);
                }
            },
        );
    }

    // ---- Drawer & Overlays ----

    pub(crate) fn open_drawer(&mut self, cx: &mut Context<Self>) {
        self.clear_pending_delete();
        self.drawer_open = true;
        if self.me.is_none() {
            self.request_get_me(cx);
        }
        cx.notify();
    }

    pub(crate) fn open_overlay(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        self.clear_pending_delete();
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

    pub(crate) fn clear_pending_delete(&mut self) {
        if let Some((dc, dm)) = self.pending_delete.take() {
            self.remeasure_message_row(dc, dm);
        }
    }

    pub(crate) fn focus_input(&mut self, target: InputTarget, cx: &mut Context<Self>) {
        self.clear_pending_delete();
        self.active_input = target;
        cx.notify();
    }

    pub(crate) fn copy_message_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.clear_pending_delete();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        cx.notify();
    }

    pub(crate) fn toggle_reaction_picker(
        &mut self,
        chat_id: i64,
        message_id: i64,
        cx: &mut Context<Self>,
    ) {
        self.clear_pending_delete();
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
        self.clear_pending_delete();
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
        self.clear_pending_delete();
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
        self.clear_pending_delete();
        self.editing_msg = None;
        self.reply_to = Some((message_id, sender, preview));
        self.active_input = InputTarget::Composer;
        cx.notify();
    }

    pub(crate) fn start_edit(&mut self, message_id: i64, text: String, cx: &mut Context<Self>) {
        self.clear_pending_delete();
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
        if self.theme_mode != mode {
            self.rich_text_cache.clear();
        }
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
        if let Some(path) = prefs_file_path() {
            if let Err(err) = save_stored_prefs(&path, self.theme_mode, &self.prefs) {
                eprintln!("miligram-desktop: failed to save {}: {err}", path.display());
            }
        }
        cx.notify();
    }

    /// The focused text buffer plus its caret (re-synced if focus moved or the text was replaced).
    fn active_input_mut(&mut self) -> Option<(&mut String, &mut Caret)> {
        let buf = if self.is_in_setup() {
            match self.login_field {
                LoginField::ApiId => &mut self.api_id_input,
                LoginField::ApiHash => &mut self.api_hash_input,
                LoginField::UseTestDc => return None,
            }
        } else {
            match self.auth_state {
                AuthState::WaitPhoneNumber | AuthState::WaitOtherDeviceConfirmation { .. }
                    if !self.qr_login_preferred =>
                {
                    &mut self.phone_input
                }
                AuthState::WaitCode { .. }
                | AuthState::WaitPassword { .. }
                | AuthState::WaitRegistration
                    if self.editing_phone =>
                {
                    &mut self.phone_input
                }
                AuthState::WaitCode { .. } => &mut self.code_input,
                AuthState::WaitPassword { .. } => &mut self.password_input,
                AuthState::Ready => match self.active_input {
                    InputTarget::Composer => &mut self.composer_input,
                    InputTarget::GlobalSearch => &mut self.global_search_input,
                    InputTarget::ChatSearch => &mut self.chat_search_input,
                    InputTarget::ContactSearch => &mut self.contact_search_input,
                    InputTarget::GroupTitle => &mut self.group_title_input,
                    InputTarget::ChannelTitle => &mut self.channel_title_input,
                    InputTarget::ChannelDesc => &mut self.channel_desc_input,
                    InputTarget::ForwardFilter => &mut self.forward_filter_input,
                },
                _ => return None,
            }
        };
        self.caret = self.caret.synced(buf_owner(buf), buf);
        Some((buf, &mut self.caret))
    }

    /// Renders a text field's value (or placeholder) with a caret / selection when `focused`.
    pub(crate) fn field_display(
        &self,
        value: &String,
        placeholder: &str,
        masked: bool,
        focused: bool,
    ) -> StyledText {
        let shown = if masked {
            "•".repeat(value.chars().count())
        } else {
            value.clone()
        };
        if !focused {
            return StyledText::new(if value.is_empty() { placeholder.to_string() } else { shown });
        }
        let accent: Hsla = Palette::c(Palette::for_theme(self.theme_mode).accent).into();
        let caret_style = HighlightStyle {
            color: Some(accent),
            ..Default::default()
        };
        if value.is_empty() {
            return StyledText::new(format!("|{placeholder}")).with_highlights([(0..1, caret_style)]);
        }
        let caret = self.caret.synced(buf_owner(value), value);
        let to_shown = |i: usize| {
            if masked {
                value[..i].chars().count() * '•'.len_utf8()
            } else {
                i
            }
        };
        if let Some(sel) = caret.selection() {
            let background = Hsla { a: 0.35, ..accent };
            return StyledText::new(shown).with_highlights([(
                to_shown(sel.start)..to_shown(sel.end),
                HighlightStyle {
                    background_color: Some(background),
                    ..Default::default()
                },
            )]);
        }
        let at = to_shown(caret.pos);
        let mut text = shown;
        text.insert(at, '|');
        StyledText::new(text).with_highlights([(at..at + 1, caret_style)])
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
            if self.editing_phone {
                self.editing_phone = false;
                cx.notify();
                return;
            }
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

        // Only the composer is multi-line (Shift+Enter, pasted newlines).
        let multiline = !self.is_in_setup()
            && self.auth_state == AuthState::Ready
            && self.active_input == InputTarget::Composer;

        // Clipboard: Ctrl+V pastes at the caret, Ctrl+C / Ctrl+X copy / cut the selection.
        if cmd && ks.key.eq_ignore_ascii_case("v") {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                if let Some((buf, caret)) = self.active_input_mut() {
                    caret.insert(buf, &paste_text(&text, multiline));
                    self.on_active_input_changed(cx);
                    cx.notify();
                }
            }
            return;
        }
        if cmd && (ks.key.eq_ignore_ascii_case("c") || ks.key.eq_ignore_ascii_case("x")) {
            let cut = ks.key.eq_ignore_ascii_case("x");
            let masked = matches!(self.auth_state, AuthState::WaitPassword { .. });
            if let Some((buf, caret)) = self.active_input_mut().filter(|_| !masked) {
                if let Some(sel) = caret.selection() {
                    cx.write_to_clipboard(ClipboardItem::new_string(buf[sel].to_string()));
                    if cut {
                        caret.insert(buf, "");
                        self.on_active_input_changed(cx);
                        cx.notify();
                    }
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

        if ks.key == "enter" && ks.modifiers.shift && multiline {
            if let Some((buf, caret)) = self.active_input_mut() {
                caret.insert(buf, "\n");
                self.on_active_input_changed(cx);
                cx.notify();
            }
            return;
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

        if let Some((buf, caret)) = self.active_input_mut() {
            if let Some(changed) = caret.apply_key(
                buf,
                &ks.key,
                ks.key_char.as_deref(),
                cmd || ks.modifiers.alt,
                ks.modifiers.shift,
            ) {
                if changed {
                    self.on_active_input_changed(cx);
                }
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
            InputTarget::GlobalSearch => self.debounce_search(cx, Self::run_global_search),
            InputTarget::ChatSearch => self.debounce_search(cx, Self::run_chat_search),
            _ => {}
        }
    }
}

impl Render for DesktopApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::for_theme(self.theme_mode);
        let root = div()
            .size_full()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down));

        if self.auth_state == AuthState::Ready {
            let viewport_w = f32::from(window.viewport_size().width);
            root.child(self.render_main(palette, viewport_w, cx))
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

/// Human label for TDLib's `connectionState*` names (unknown names pass through).
pub(crate) fn connection_label(state: &str) -> &str {
    match state {
        "Ready" => "Connected",
        "ConnectingToProxy" => "Connecting to proxy…",
        "WaitingForNetwork" => "Waiting for network…",
        "Updating" => "Updating…",
        "Connecting" => "Connecting…",
        other => other,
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

/// Identity of a text buffer (its address inside `DesktopApp`) so the caret follows focus.
fn buf_owner(buf: &String) -> usize {
    buf as *const String as usize
}

// ponytail: caret/selection editing over plain Strings; no IME (dead keys, compose, CJK) and no
// mouse placement. Upgrade path: a text-field element implementing GPUI `EntityInputHandler`.
/// Caret and optional selection anchor (byte offsets) for the single focused text field.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct Caret {
    owner: usize,
    seen_len: usize,
    pos: usize,
    anchor: Option<usize>,
}

impl Caret {
    /// Snap to the end when focus moved to another buffer or the text changed outside the editor.
    fn synced(self, owner: usize, buf: &str) -> Self {
        let valid = self.owner == owner
            && self.seen_len == buf.len()
            && buf.is_char_boundary(self.pos)
            && self.anchor.is_none_or(|a| buf.is_char_boundary(a));
        if valid {
            self
        } else {
            Caret {
                owner,
                seen_len: buf.len(),
                pos: buf.len(),
                anchor: None,
            }
        }
    }

    fn selection(&self) -> Option<Range<usize>> {
        let a = self.anchor.filter(|&a| a != self.pos)?;
        Some(a.min(self.pos)..a.max(self.pos))
    }

    /// Replace the selection (or insert at the caret) with `text`.
    fn insert(&mut self, buf: &mut String, text: &str) {
        let range = self.selection().unwrap_or(self.pos..self.pos);
        buf.replace_range(range.clone(), text);
        self.pos = range.start + text.len();
        self.anchor = None;
        self.seen_len = buf.len();
    }

    /// Apply one keystroke. `None` = not an editing key, `Some(true)` = text changed,
    /// `Some(false)` = only the caret/selection moved.
    fn apply_key(
        &mut self,
        buf: &mut String,
        key: &str,
        key_char: Option<&str>,
        cmd: bool,
        shift: bool,
    ) -> Option<bool> {
        let (pos, len, sel) = (self.pos, buf.len(), self.selection());
        match key {
            "left" | "right" | "home" | "end" => {
                self.pos = match (key, &sel) {
                    ("left", Some(r)) if !shift => r.start,
                    ("right", Some(r)) if !shift => r.end,
                    ("left", _) if cmd => word_start_before(buf, pos),
                    ("left", _) => prev_char(buf, pos),
                    ("right", _) if cmd => word_end_after(buf, pos),
                    ("right", _) => next_char(buf, pos),
                    ("home", _) => buf[..pos].rfind('\n').map_or(0, |i| i + 1),
                    _ => buf[pos..].find('\n').map_or(len, |i| pos + i),
                };
                self.anchor = if shift { self.anchor.or(Some(pos)) } else { None };
                return Some(false);
            }
            "backspace" | "delete" => {
                let range = sel.unwrap_or_else(|| match (key, cmd) {
                    ("backspace", true) => word_start_before(buf, pos)..pos,
                    ("backspace", false) => prev_char(buf, pos)..pos,
                    (_, true) => pos..word_end_after(buf, pos),
                    _ => pos..next_char(buf, pos),
                });
                if range.is_empty() {
                    return Some(false);
                }
                self.pos = range.start;
                self.anchor = Some(range.end);
                self.insert(buf, "");
            }
            k if cmd && k.eq_ignore_ascii_case("a") => {
                self.anchor = Some(0);
                self.pos = len;
                return Some(false);
            }
            k if cmd && k.eq_ignore_ascii_case("u") => {
                if buf.is_empty() {
                    return Some(false);
                }
                self.anchor = Some(0);
                self.pos = len;
                self.insert(buf, "");
            }
            _ if cmd => return None,
            "space" if key_char.is_none() => self.insert(buf, " "),
            _ => {
                let ch = key_char.filter(|c| !c.is_empty() && !c.chars().all(char::is_control))?;
                self.insert(buf, ch);
            }
        }
        Some(true)
    }
}

fn prev_char(s: &str, i: usize) -> usize {
    s[..i].char_indices().next_back().map_or(0, |(j, _)| j)
}

fn next_char(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(i, |c| i + c.len_utf8())
}

/// Start of the word before `i` (skipping trailing whitespace first), like Ctrl+Backspace.
fn word_start_before(s: &str, i: usize) -> usize {
    s[..i]
        .trim_end()
        .trim_end_matches(|c: char| !c.is_whitespace())
        .len()
}

/// End of the word after `i` (skipping leading whitespace first), like Ctrl+Delete.
fn word_end_after(s: &str, i: usize) -> usize {
    let rest = s[i..].trim_start();
    s.len() - rest.trim_start_matches(|c: char| !c.is_whitespace()).len()
}

/// Clipboard text for an input: multi-line fields keep `\n`, single-line fields drop line breaks.
fn paste_text(text: &str, multiline: bool) -> String {
    text.chars()
        .filter(|&c| (multiline && c == '\n') || !c.is_control())
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct StoredPrefs {
    theme_mode: ThemeMode,
    #[serde(default = "default_preferences")]
    prefs: UserPreferences,
}

fn default_theme_and_prefs() -> (ThemeMode, UserPreferences) {
    let prefs = default_preferences();
    let theme_mode = if prefs.amoled_black_theme {
        ThemeMode::Amoled
    } else {
        ThemeMode::Dark
    };
    (theme_mode, prefs)
}

fn prefs_file_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("miligram").join("prefs.json"))
}

fn load_stored_prefs(path: &Path) -> (ThemeMode, UserPreferences) {
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                eprintln!("miligram-desktop: failed to read {}: {err}", path.display());
            }
            return default_theme_and_prefs();
        }
    };
    match serde_json::from_str::<StoredPrefs>(&raw) {
        Ok(mut stored) => {
            stored.prefs.amoled_black_theme = stored.theme_mode == ThemeMode::Amoled;
            (stored.theme_mode, stored.prefs)
        }
        Err(err) => {
            eprintln!("miligram-desktop: ignoring invalid {}: {err}", path.display());
            default_theme_and_prefs()
        }
    }
}

fn save_stored_prefs(
    path: &Path,
    theme_mode: ThemeMode,
    prefs: &UserPreferences,
) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let payload = serde_json::to_string_pretty(&StoredPrefs {
        theme_mode,
        prefs: prefs.clone(),
    })
    .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    std::fs::write(path, payload)
}

// INVARIANT: Never change these paths without migrating existing sessions — changing
// TDLib's `database_directory` logs users out across app updates.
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
    fn caret_editing_inserts_mid_string_and_deletes_words() {
        let mut s = String::from("hello world");
        let mut c = Caret::default().synced(1, &s);
        assert_eq!(c.pos, s.len());
        // Typing with Ctrl is not text input.
        assert_eq!(c.apply_key(&mut s, "c", Some("c"), true, false), None);
        // Move left 5 chars and insert mid-string.
        for _ in 0..5 {
            assert_eq!(c.apply_key(&mut s, "left", None, false, false), Some(false));
        }
        assert_eq!(c.apply_key(&mut s, "ğ", Some("ğ"), false, false), Some(true));
        assert_eq!(s, "hello ğworld");
        // Ctrl+Backspace deletes the previous word, not the whole buffer.
        c.apply_key(&mut s, "end", None, false, false);
        assert_eq!(c.apply_key(&mut s, "backspace", None, true, false), Some(true));
        assert_eq!(s, "hello ");
        assert_eq!(c.apply_key(&mut s, "backspace", None, true, false), Some(true));
        assert_eq!(s, "");
        // Select-all then typing replaces everything; Backspace on a multi-byte char is safe.
        s.push_str("aé");
        let mut c = c.synced(1, &s);
        c.apply_key(&mut s, "backspace", None, false, false);
        assert_eq!(s, "a");
        c.apply_key(&mut s, "a", None, true, false);
        assert_eq!(c.selection(), Some(0..1));
        c.apply_key(&mut s, "z", Some("z"), false, false);
        assert_eq!(s, "z");
        // Shift+Left selects, Delete removes the selection.
        c.apply_key(&mut s, "left", None, false, true);
        assert_eq!(c.apply_key(&mut s, "delete", None, false, false), Some(true));
        assert!(s.is_empty());
        // External rewrite (e.g. draft restore) snaps the caret to the end.
        let s2 = String::from("draft");
        assert_eq!(c.synced(1, &s2).pos, 5);
    }

    #[test]
    fn paste_keeps_newlines_only_for_multiline_fields() {
        assert_eq!(paste_text("a\r\nb\tc", true), "a\nbc");
        assert_eq!(paste_text("a\r\nb", false), "ab");
        let mut s = String::from("ac");
        let mut c = Caret::default().synced(1, &s);
        c.apply_key(&mut s, "left", None, false, false);
        c.insert(&mut s, &paste_text("1\n2", true));
        assert_eq!(s, "a1\n2c");
        c.apply_key(&mut s, "home", None, false, false);
        assert_eq!(c.pos, 3);
    }

    #[test]
    fn data_dirs_separate_test_and_prod_dc() {
        let (test_db, test_files) = data_dirs_for_mode(true);
        let (prod_db, prod_files) = data_dirs_for_mode(false);
        assert_ne!(test_db, prod_db);
        assert!(test_db.ends_with("miligram/test_dc/tdlib_db"));
        assert!(test_files.ends_with("miligram/test_dc/tdlib_files"));
        assert!(prod_db.ends_with("miligram/prod_dc/tdlib_db"));
        assert!(prod_files.ends_with("miligram/prod_dc/tdlib_files"));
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
        use miligram_core::{FormattedSpan, TextSpanKind, render_rich_text};

        // Markdown is parsed by TDLib now, so feed entity spans (overlapping bold/italic) directly.
        let text = "Arı SİHA Takımı\nİtalik ve Site + https://t.me/test";
        let at = |needle: &str| text.find(needle).unwrap() as u32;
        let span = |start: u32, end: u32, kind, url: Option<&str>| FormattedSpan {
            start,
            end,
            kind,
            url: url.map(str::to_string),
        };
        let entities = vec![
            span(at("SİHA"), at(" Takımı"), TextSpanKind::Bold, None),
            span(at("İHA"), at("\n"), TextSpanKind::Italic, None),
            span(at("İtalik"), at(" ve"), TextSpanKind::Italic, None),
            span(at("Site"), at(" +"), TextSpanKind::Link, Some("https://example.com")),
        ];
        let rendered = render_rich_text(text.into(), entities);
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
            media_minithumbnail: None,
        };
        let rows = build_message_rows(&[
            Arc::new(mk(1, 1_700_000_000)),
            Arc::new(mk(2, 1_700_000_060)),
            Arc::new(mk(3, 1_700_100_000)),
        ]);
        let sep_count = rows
            .iter()
            .filter(|r| matches!(r, MessageRow::DateSeparator(_)))
            .count();
        assert_eq!(sep_count, 2);
        assert_eq!(rows.len(), 5);
    }

    #[test]
    fn external_url_scheme_validation() {
        use crate::theme::is_allowed_external_url;

        assert!(is_allowed_external_url("https://t.me/miligram"));
        assert!(is_allowed_external_url("http://example.com/path?q=1"));
        assert!(is_allowed_external_url("HTTPS://EXAMPLE.COM"));
        assert!(is_allowed_external_url("mailto:user@example.com"));
        assert!(is_allowed_external_url("tg://resolve?domain=telegram"));

        assert!(!is_allowed_external_url("file:///etc/passwd"));
        assert!(!is_allowed_external_url("/etc/passwd"));
        assert!(!is_allowed_external_url("javascript:alert(1)"));
        assert!(!is_allowed_external_url("ftp://files.example.com/a"));
        assert!(!is_allowed_external_url(""));
        assert!(!is_allowed_external_url("   "));
        assert!(!is_allowed_external_url("https://example.com\n--evil"));
    }

    #[test]
    fn stored_prefs_round_trip_serialization() {
        let mut prefs = default_preferences();
        prefs.default_delete_for_everyone = !prefs.default_delete_for_everyone;
        prefs.forward_without_sender = !prefs.forward_without_sender;
        prefs.show_exact_timestamps = !prefs.show_exact_timestamps;
        prefs.chat_sort_mode = ChatSortMode::PinnedThenUnread;
        prefs.amoled_black_theme = false;

        let path = std::env::temp_dir().join(format!(
            "miligram-desktop-prefs-test-{}.json",
            std::process::id()
        ));
        save_stored_prefs(&path, ThemeMode::Light, &prefs).expect("save prefs");
        let (loaded_theme, loaded_prefs) = load_stored_prefs(&path);
        assert_eq!(loaded_theme, ThemeMode::Light);
        assert_eq!(loaded_prefs, prefs);

        // Corrupt JSON falls back gracefully to defaults.
        std::fs::write(&path, "{not valid json").expect("write corrupt");
        let (fallback_theme, fallback_prefs) = load_stored_prefs(&path);
        assert_eq!((fallback_theme, fallback_prefs), default_theme_and_prefs());

        let _ = std::fs::remove_file(&path);
    }
}
