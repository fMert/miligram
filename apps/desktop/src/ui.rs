// SPDX-License-Identifier: GPL-3.0-or-later

//! GPUI view rendering for login, Telegram-style sidebar/drawer, rich messages, info panel, and modals.

use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::{
    App, ClickEvent, ClipboardItem, Context, FontStyle, FontWeight, HighlightStyle,
    InteractiveText, MouseButton, ObjectFit, SharedString, StrikethroughStyle, StyledText,
    UnderlineStyle, Window, div, img, list, prelude::*, px, relative, rgb, rgba, uniform_list,
};
use miligram_core::{
    AuthState, ChatKind, ChatSummary, FormattedSpan, MediaKind, MessageDeliveryState, MessageItem,
    TextSpanKind, default_use_test_dc, fit_media_bounds, format_file_size, format_timestamp,
    render_rich_text,
};

use crate::theme::{Palette, ThemeMode, is_gpui_image_path, open_external, render_avatar, ui};
use crate::{
    ChatTab, DesktopApp, InputTarget, LoginField, MessageRow, Overlay, connection_label,
    sort_mode_label,
};

const PICKER_REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "🔥", "👏", "🎉"];
const EMOJI_FONT: &str = "Noto Color Emoji";

fn media_kind_label(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::None => "Attachment",
        MediaKind::Photo => "Photo",
        MediaKind::Video => "Video",
        MediaKind::Document => "File",
        MediaKind::Audio => "Audio",
        MediaKind::Voice => "Voice message",
        MediaKind::Sticker => "Sticker",
        MediaKind::Animation => "GIF",
        MediaKind::VideoNote => "Video note",
    }
}

fn chat_kind_label(kind: &ChatKind) -> &'static str {
    match kind {
        ChatKind::Private { .. } => "Private Chat",
        ChatKind::BasicGroup { .. } => "Group",
        ChatKind::Supergroup { .. } => "Supergroup",
        ChatKind::Channel { .. } => "Channel",
        ChatKind::Secret { .. } => "Secret Chat",
    }
}

/// Convert potentially overlapping `FormattedSpan`s into sorted, non-overlapping GPUI
/// `HighlightStyle` segments plus clickable link ranges/URLs for `InteractiveText`.
pub(crate) fn build_styled_runs(
    plain_text: &str,
    spans: &[FormattedSpan],
    p: Palette,
) -> (
    Vec<(Range<usize>, HighlightStyle)>,
    Vec<Range<usize>>,
    Vec<String>,
) {
    let len = plain_text.len();
    let valid: Vec<(usize, usize, TextSpanKind, Option<&str>)> = spans
        .iter()
        .filter_map(|sp| {
            let s = (sp.start as usize).min(len);
            let e = (sp.end as usize).min(len);
            if s < e && plain_text.is_char_boundary(s) && plain_text.is_char_boundary(e) {
                Some((s, e, sp.kind, sp.url.as_deref()))
            } else {
                None
            }
        })
        .collect();

    let mut link_ranges = Vec::new();
    let mut link_urls = Vec::new();
    for &(s, e, kind, url) in &valid {
        if kind == TextSpanKind::Link {
            let target = url
                .filter(|u| !u.is_empty())
                .unwrap_or(&plain_text[s..e])
                .to_string();
            link_ranges.push(s..e);
            link_urls.push(target);
        }
    }

    if valid.is_empty() {
        return (Vec::new(), link_ranges, link_urls);
    }

    let mut boundaries = Vec::with_capacity(valid.len() * 2);
    for &(s, e, _, _) in &valid {
        boundaries.push(s);
        boundaries.push(e);
    }
    boundaries.sort_unstable();
    boundaries.dedup();

    let mut highlights = Vec::new();
    for pair in boundaries.windows(2) {
        let (seg_s, seg_e) = (pair[0], pair[1]);
        if seg_s >= seg_e {
            continue;
        }
        let mut style = HighlightStyle::default();
        let mut touched = false;
        for &(s, e, kind, _) in &valid {
            if s <= seg_s && e >= seg_e {
                touched = true;
                match kind {
                    TextSpanKind::Bold => {
                        style.font_weight = Some(FontWeight::BOLD);
                    }
                    TextSpanKind::Heading => {
                        style.font_weight = Some(FontWeight::BOLD);
                        style.color = Some(Palette::c(p.accent).into());
                    }
                    TextSpanKind::Italic => {
                        style.font_style = Some(FontStyle::Italic);
                    }
                    TextSpanKind::Code => {
                        style.background_color = Some(Palette::c(p.bg).into());
                    }
                    TextSpanKind::Strikethrough => {
                        style.strikethrough = Some(StrikethroughStyle {
                            thickness: px(1.0),
                            color: None,
                        });
                    }
                    TextSpanKind::Underline => {
                        style.underline = Some(UnderlineStyle {
                            thickness: px(1.0),
                            color: None,
                            wavy: false,
                        });
                    }
                    TextSpanKind::Link => {
                        let accent = Palette::c(p.accent).into();
                        style.color = Some(accent);
                        style.underline = Some(UnderlineStyle {
                            thickness: px(1.0),
                            color: Some(accent),
                            wavy: false,
                        });
                    }
                }
            }
        }
        if touched {
            highlights.push((seg_s..seg_e, style));
        }
    }

    (highlights, link_ranges, link_urls)
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}...")
    } else {
        collected
    }
}

impl DesktopApp {
    pub(crate) fn render_login(&mut self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let in_setup = self.is_in_setup();
        let active_field = self.login_field;

        let mut card = div()
            .w(px(460.0))
            .p_6()
            .rounded_xl()
            .bg(Palette::c(p.sidebar))
            .border_1()
            .border_color(Palette::c(p.border))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .text_color(Palette::c(p.text))
                            .child("Miligram"),
                    )
                    .child(
                        div()
                            .id("amoled-login-toggle")
                            .px_3()
                            .py_1()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .border_1()
                            .border_color(Palette::c(p.border))
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.cycle_theme(cx)),
                            )
                            .child(self.theme_mode.label()),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(Palette::c(p.muted))
                    .child("Unofficial Telegram API client powered by TDLib. Not affiliated with Telegram."),
            );

        if let Some(err) = &self.error_banner {
            card = card.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded_xl()
                    .bg(Palette::c(p.surface))
                    .border_1()
                    .border_color(Palette::c(p.danger))
                    .text_xs()
                    .text_color(Palette::c(p.danger))
                    .child(err.clone()),
            );
        }

        if in_setup {
            let api_id_display = self.field_display(
                &self.api_id_input,
                "e.g. 123456 (from my.telegram.org)",
                false,
                active_field == LoginField::ApiId,
            );
            let api_hash_display = self.field_display(
                &self.api_hash_input,
                "32-char API hash (Ctrl+V supported)",
                false,
                active_field == LoginField::ApiHash,
            );

            card = card
                .child(self.render_input_box(
                    "login-api-id",
                    "Telegram API ID",
                    api_id_display,
                    active_field == LoginField::ApiId,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.login_field = LoginField::ApiId;
                        cx.notify();
                    }),
                ))
                .child(self.render_input_box(
                    "login-api-hash",
                    "Telegram API Hash",
                    api_hash_display,
                    active_field == LoginField::ApiHash,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.login_field = LoginField::ApiHash;
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .id("login-test-dc")
                        .px_3()
                        .py_2()
                        .rounded_xl()
                        .bg(Palette::c(p.surface))
                        .border_1()
                        .border_color(Palette::c(if active_field == LoginField::UseTestDc {
                            p.accent
                        } else {
                            p.border
                        }))
                        .flex()
                        .justify_between()
                        .items_center()
                        .cursor_pointer()
                        .on_click(
                            cx.listener(|this, _, _, cx| {
                                this.login_field = LoginField::UseTestDc;
                                this.use_test_dc = !this.use_test_dc;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(Palette::c(p.text))
                                .child(format!(
                                    "Use Telegram Test DC (default: {})",
                                    if default_use_test_dc() { "ON" } else { "OFF" }
                                )),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(Palette::c(if self.use_test_dc {
                                    p.success
                                } else {
                                    p.muted
                                }))
                                .child(if self.use_test_dc { "ON" } else { "OFF" }),
                        ),
                )
                .child(
                    div()
                        .id("login-connect-btn")
                        .px_3()
                        .py_1()
                        .rounded_xl()
                        .bg(Palette::c(p.accent))
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xffffff))
                        .flex()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(
                            cx.listener(|this, _, _, cx| this.connect(cx)),
                        )
                        .child("Connect (Enter)"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(Palette::c(p.muted))
                        .child("Keys: Tab switches fields · Space toggles Test DC · Ctrl+V pastes · Enter connects"),
                );
        } else if self.qr_login_preferred
            && matches!(
                self.auth_state,
                AuthState::WaitPhoneNumber | AuthState::WaitOtherDeviceConfirmation { .. }
            )
        {
            card = card
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Palette::c(p.text))
                        .child("Log in by QR Code"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(Palette::c(p.muted))
                        .child("Open Telegram on your phone -> Settings -> Devices -> Link Desktop Device"),
                );

            let qr_box = if let Some((_, qr)) = &self.qr_cache {
                let cell_px = (220usize / qr.width.max(1)).clamp(4, 8) as f32;
                let mut grid = div().flex().flex_col();
                for row in &qr.rows {
                    let mut line = div().flex().flex_row();
                    for &(dark, run) in row {
                        line = line.child(
                            div()
                                .w(px(run as f32 * cell_px))
                                .h(px(cell_px))
                                .bg(rgb(if dark { 0x000000 } else { 0xffffff })),
                        );
                    }
                    grid = grid.child(line);
                }
                // Always render dark modules on a crisp white quiet-zone box, even in AMOLED #000 mode.
                div()
                    .w_full()
                    .py_2()
                    .flex()
                    .justify_center()
                    .child(div().p_4().rounded_xl().bg(rgb(0xffffff)).child(grid))
            } else {
                div()
                    .w_full()
                    .py_6()
                    .flex()
                    .justify_center()
                    .text_xs()
                    .text_color(Palette::c(p.muted))
                    .child("Requesting QR code from Telegram...")
            };

            card = card.child(qr_box).child(
                div()
                    .id("switch-to-phone-btn")
                    .px_3()
                    .py_1()
                    .rounded_xl()
                    .bg(Palette::c(p.surface))
                    .border_1()
                    .border_color(Palette::c(p.border))
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(Palette::c(p.accent))
                    .flex()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(
                        cx.listener(|this, _, _, cx| this.switch_to_phone_login(cx)),
                    )
                    .child("Log in by phone number (Ctrl+P)"),
            );
        } else {
            let can_switch_to_qr = matches!(
                self.auth_state,
                AuthState::WaitPhoneNumber | AuthState::WaitOtherDeviceConfirmation { .. }
            );
            let (title, hint, display_val, show_submit) = match &self.auth_state {
                AuthState::WaitPhoneNumber | AuthState::WaitOtherDeviceConfirmation { .. } => (
                    "Phone Number",
                    "Enter your Telegram phone number with country code (e.g. +15551234567)"
                        .to_string(),
                    self.field_display(&self.phone_input, "+15551234567", false, true),
                    true,
                ),
                AuthState::WaitCode { code_info } => (
                    "Authentication Code",
                    format!("Enter the code sent by Telegram ({code_info})"),
                    self.field_display(&self.code_input, "12345", false, true),
                    true,
                ),
                AuthState::WaitPassword { password_hint } => (
                    "2FA Cloud Password",
                    if password_hint.is_empty() {
                        "Enter your two-step verification password".to_string()
                    } else {
                        format!("Password hint: {password_hint}")
                    },
                    self.field_display(&self.password_input, "Enter 2FA password", true, true),
                    true,
                ),
                AuthState::WaitRegistration => (
                    "Registration Required",
                    "This phone number is not registered. Complete registration in an official Telegram app first."
                        .to_string(),
                    StyledText::new(""),
                    false,
                ),
                other => (
                    "Connecting to TDLib",
                    format!(
                        "State: {} ({})",
                        other.as_label(),
                        connection_label(&self.connection_state)
                    ),
                    StyledText::new(""),
                    false,
                ),
            };

            card = card
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Palette::c(p.text))
                        .child(title),
                )
                .child(div().text_xs().text_color(Palette::c(p.muted)).child(hint));

            if show_submit {
                card = card
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .border_1()
                            .border_color(Palette::c(p.accent))
                            .text_sm()
                            .text_color(Palette::c(p.text))
                            .child(display_val),
                    )
                    .child(
                        div()
                            .id("auth-submit-btn")
                            .px_3()
                            .py_1()
                            .rounded_xl()
                            .bg(Palette::c(p.accent))
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0xffffff))
                            .flex()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.submit_auth_step(cx)),
                            )
                            .child(if self.busy {
                                "Submitting..."
                            } else {
                                "Submit (Enter)"
                            }),
                    );
            }

            if can_switch_to_qr {
                card = card.child(
                    div()
                        .id("switch-to-qr-btn")
                        .px_3()
                        .py_1()
                        .rounded_xl()
                        .bg(Palette::c(p.surface))
                        .border_1()
                        .border_color(Palette::c(p.border))
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Palette::c(p.accent))
                        .flex()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(
                            cx.listener(|this, _, _, cx| this.switch_to_qr_login(cx)),
                        )
                        .child("Log in by QR code (Ctrl+Q)"),
                );
            }
        }

        div()
            .size_full()
            .bg(Palette::c(p.bg))
            .flex()
            .items_center()
            .justify_center()
            .child(card)
    }

    fn render_input_box(
        &self,
        id: &'static str,
        label: &'static str,
        value_display: StyledText,
        focused: bool,
        p: Palette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(Palette::c(p.muted)).child(label))
            .child(
                div()
                    .id(id)
                    .px_3()
                    .py_2()
                    .rounded_xl()
                    .bg(Palette::c(p.surface))
                    .border_1()
                    .border_color(Palette::c(if focused { p.accent } else { p.border }))
                    .text_sm()
                    .text_color(Palette::c(p.text))
                    .cursor_text()
                    .on_click(on_click)
                    .child(value_display),
            )
    }

    pub(crate) fn render_main(
        &mut self,
        p: Palette,
        viewport_w: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected_chat = self.selected_chat().cloned();
        let show_info = self.chat_info_open && selected_chat.is_some();
        // Narrow windows: shrink the sidebar and float the info panel over the chat.
        let sidebar_w = (viewport_w * 0.3).clamp(240.0, 320.0);
        let narrow = viewport_w < 900.0;

        let mut base = div()
            .relative()
            .size_full()
            .bg(Palette::c(p.bg))
            .flex()
            .flex_row()
            .child(self.render_sidebar(p, sidebar_w, cx))
            .child(self.render_chat_pane(selected_chat.as_ref(), p, cx));

        if show_info {
            if let Some(chat) = selected_chat.as_ref() {
                let panel = self.render_chat_info_panel(chat, p, cx);
                base = if narrow {
                    base.child(div().absolute().top_0().right_0().h_full().child(panel))
                } else {
                    base.child(panel)
                };
            }
        }

        if self.drawer_open {
            base = base.child(self.render_drawer_overlay(p, cx));
        }

        if self.overlay.is_some() {
            base = base.child(self.render_overlay_modal(p, cx));
        }

        base
    }

    fn render_sidebar(
        &mut self,
        p: Palette,
        sidebar_w: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let searching = !self.global_search_input.trim().is_empty();
        if !searching && self.forum_chat_id.is_some() {
            return self
                .render_forum_topics_sidebar(p, sidebar_w, cx)
                .into_any_element();
        }
        let chat_count = if searching {
            self.search_results.len()
        } else {
            self.displayed_chats().len()
        };

        // Top bar: hamburger menu + search input
        let search_focused = self.active_input == InputTarget::GlobalSearch;
        let search_display = self.field_display(
            &self.global_search_input,
            "Search chats or @user...",
            false,
            search_focused,
        );
        let search_is_empty = self.global_search_input.is_empty();

        let mut search_bar = div()
            .id("global-search-box")
            .flex_1()
            .min_w_0()
            .px_3()
            .py_2()
            .rounded_xl()
            .bg(Palette::c(p.surface))
            .border_1()
            .border_color(Palette::c(if search_focused { p.accent } else { p.border }))
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .cursor_text()
            .on_click(
                cx.listener(|this, _, _, cx| {
                    this.active_input = InputTarget::GlobalSearch;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(Palette::c(if search_is_empty { p.muted } else { p.text }))
                    .child(search_display),
            );

        if !search_is_empty {
            search_bar = search_bar.child(
                div()
                    .id("clear-global-search")
                    .px_1()
                    .text_xs()
                    .text_color(Palette::c(p.muted))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.clear_global_search(cx);
                        }),
                    )
                    .child("×"),
            );
        }

        // Chat folder tabs (All, Archive, user folders)
        let mut folder_tabs = div().flex().flex_wrap().gap_2();
        let tabs: Vec<(ChatTab, String)> = {
            let mut v = vec![
                (ChatTab::All, "All".to_string()),
                (ChatTab::Archive, "Archive".to_string()),
            ];
            for f in &self.folders {
                v.push((ChatTab::Folder(f.id), f.title.clone()));
            }
            v
        };
        for (idx, (tab, label)) in tabs.into_iter().enumerate() {
            let is_active = self.active_tab == tab;
            folder_tabs = folder_tabs.child(
                div()
                    .id(SharedString::from(format!("folder-tab-{idx}")))
                    .px_3()
                    .py_2()
                    .rounded_full()
                    .bg(Palette::c(if is_active { p.accent } else { p.surface }))
                    .text_xs()
                    .font_weight(if is_active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if is_active {
                        rgb(0xffffff)
                    } else {
                        Palette::c(p.muted)
                    })
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)),
                    )
                    .child(label),
            );
        }

        // Chat list rows: virtualized (rows have a fixed height), sharing chat_scroll's handle.
        let chat_content = if chat_count == 0 {
            div()
                .p_4()
                .text_xs()
                .text_color(Palette::c(p.muted))
                .child(if searching {
                    "No matching chats found."
                } else {
                    "No chats in this view yet."
                })
                .into_any_element()
        } else {
            uniform_list(
                "chat-list-scroll",
                chat_count,
                cx.processor(move |this, range: Range<usize>, _window, cx| {
                    let chats = if this.global_search_input.trim().is_empty() {
                        this.displayed_chats()
                    } else {
                        &this.search_results
                    };
                    chats
                        .get(range)
                        .unwrap_or_default()
                        .iter()
                        .map(|chat| this.render_chat_row(chat, p, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.chat_list_handle)
            .size_full()
            .into_any_element()
        };

        let chat_thumb = self.chat_scroll.scrollbar_thumb();
        let chat_rows = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(chat_content)
            .when_some(chat_thumb, |el, (top, h)| {
                el.child(
                    div()
                        .absolute()
                        .right(px(2.0))
                        .top(px(top))
                        .w(px(5.0))
                        .h(px(h))
                        .rounded_full()
                        .bg(Palette::c(p.border)),
                )
            });

        div()
            .w(px(sidebar_w))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .bg(Palette::c(p.sidebar))
            .border_r_1()
            .border_color(Palette::c(p.border))
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(Palette::c(p.border))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("open-drawer-btn")
                                    .px_3()
                                    .py_1()
                                    .rounded_xl()
                                    .bg(Palette::c(p.surface))
                                    .border_1()
                                    .border_color(Palette::c(p.border))
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(Palette::c(p.text))
                                    .cursor_pointer()
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.open_drawer(cx)),
                                    )
                                    .child("☰"),
                            )
                            .child(search_bar),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(Palette::c(p.muted))
                                    .child(connection_label(&self.connection_state).to_string()),
                            )
                            .child(
                                div()
                                    .id("refresh-chats-btn")
                                    .text_xs()
                                    .text_color(Palette::c(p.accent))
                                    .cursor_pointer()
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.refresh_active_tab(cx)),
                                    )
                                    .child("Refresh"),
                            ),
                    )
                    .child(folder_tabs),
            )
            .child(chat_rows)
            .into_any_element()
    }

    fn render_chat_row(
        &self,
        chat: &ChatSummary,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let chat_id = chat.id;
        let is_selected = self.selected_chat_id == Some(chat_id);
        let ts = format_timestamp(chat.last_message_timestamp, self.prefs.show_exact_timestamps);

        let (preview_text, preview_color) = if let Some(typing) = &chat.typing_status {
            (typing.clone(), p.accent)
        } else if let Some(draft) = chat.draft_text.as_deref().filter(|d| !d.is_empty()) {
            (format!("Draft: {draft}"), p.danger)
        } else if chat.last_message_preview.is_empty() {
            ("(no messages)".to_string(), p.muted)
        } else {
            (chat.last_message_preview.clone(), p.muted)
        };

        let mut meta_right = div()
            .flex()
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .child(div().text_xs().text_color(Palette::c(p.muted)).child(ts));

        if chat.is_muted {
            meta_right = meta_right.child(
                div()
                    .text_xs()
                    .text_color(Palette::c(p.muted))
                    .child("🔇"),
            );
        }

        if chat.unread_count > 0 {
            meta_right = meta_right.child(
                div()
                    .min_w_5()
                    .px_1()
                    .flex()
                    .justify_center()
                    .rounded_full()
                    .bg(Palette::c(if chat.is_muted { p.border } else { p.accent }))
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(if chat.is_muted {
                        Palette::c(p.text)
                    } else {
                        rgb(0xffffff)
                    })
                    .child(chat.unread_count.to_string()),
            );
        }

        let top_row = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(Palette::c(p.text))
                    .child(match (chat.is_pinned, chat.is_forum) {
                        (true, true) => format!("📌 # {}", chat.title),
                        (true, false) => format!("📌 {}", chat.title),
                        (false, true) => format!("# {}", chat.title),
                        (false, false) => chat.title.clone(),
                    }),
            )
            .child(meta_right);

        div()
            .id(SharedString::from(format!("chat-{chat_id}")))
            .flex_shrink_0()
            .w_full()
            .px_3()
            .py_3()
            .border_b_1()
            .border_color(Palette::c(p.border))
            .bg(Palette::c(if is_selected {
                p.surface_active
            } else {
                p.sidebar
            }))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.select_chat(chat_id, cx)))
            .on_scroll(cx.listener(|this, event, window, cx| {
                cx.stop_propagation();
                this.handle_chat_scroll(event, window, cx);
            }))
            .flex()
            .items_center()
            .gap_3()
            .child(render_avatar(
                chat.avatar_path.as_deref(),
                &chat.title,
                chat.id,
                48.0,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(top_row)
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_xs()
                            .text_color(Palette::c(preview_color))
                            .child(preview_text),
                    ),
            )
            .into_any_element()
    }

    fn render_forum_topics_sidebar(
        &self,
        p: Palette,
        sidebar_w: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let forum_chat_id = self.forum_chat_id.unwrap_or(0);
        let group_title = self
            .forum_chat()
            .map(|c| c.title.clone())
            .unwrap_or_else(|| "Forum Topics".to_string());
        let exact_ts = self.prefs.show_exact_timestamps;

        let mut topic_content = div()
            .w_full()
            .min_h_full()
            .on_scroll(cx.listener(|this, event, window, cx| {
                cx.stop_propagation();
                this.handle_topic_scroll(event, window, cx);
            }))
            .flex()
            .flex_col();

        if self.forum_topics.is_empty() {
            topic_content = topic_content.child(
                div()
                    .p_4()
                    .text_xs()
                    .text_color(Palette::c(p.muted))
                    .child("Loading topics..."),
            );
        } else {
            for topic in &self.forum_topics {
                let tid = topic.forum_topic_id;
                let is_selected = self.active_topic_id == Some(tid);
                let ts = format_timestamp(topic.last_message_timestamp, exact_ts);
                let badge_color = if topic.icon_color != 0 {
                    topic.icon_color as u32 & 0x00ff_ffff
                } else {
                    p.accent
                };
                let preview = if topic.last_message_preview.is_empty() {
                    "(no messages)".to_string()
                } else {
                    topic.last_message_preview.clone()
                };
                let title_label = match (topic.is_pinned, topic.is_closed) {
                    (true, true) => format!("📌 🔒 {}", topic.name),
                    (true, false) => format!("📌 {}", topic.name),
                    (false, true) => format!("🔒 {}", topic.name),
                    (false, false) => topic.name.clone(),
                };

                let mut right_meta = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(div().text_xs().text_color(Palette::c(p.muted)).child(ts));

                if topic.unread_count > 0 {
                    right_meta = right_meta.child(
                        div()
                            .min_w_5()
                            .px_1()
                            .flex()
                            .justify_center()
                            .rounded_full()
                            .bg(Palette::c(p.accent))
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xffffff))
                            .child(topic.unread_count.to_string()),
                    );
                }

                topic_content = topic_content.child(
                    div()
                        .id(SharedString::from(format!("forum-topic-{forum_chat_id}-{tid}")))
                        .flex_shrink_0()
                        .w_full()
                        .px_3()
                        .py_3()
                        .border_b_1()
                        .border_color(Palette::c(p.border))
                        .bg(Palette::c(if is_selected {
                            p.surface_active
                        } else {
                            p.sidebar
                        }))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.select_forum_topic(forum_chat_id, tid, cx);
                            }),
                        )
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w(px(48.0))
                                .h(px(48.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(Palette::c(badge_color))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xffffff))
                                .child("#"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(Palette::c(p.text))
                                                .child(title_label),
                                        )
                                        .child(right_meta),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_xs()
                                        .text_color(Palette::c(p.muted))
                                        .child(preview),
                                ),
                        ),
                );
            }
        }

        let topic_thumb = self.topic_scroll.scrollbar_thumb();
        let topic_rows = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("forum-topics-scroll")
                    .track_scroll(&self.topic_scroll.handle)
                    .size_full()
                    .overflow_y_scroll()
                    .child(topic_content),
            )
            .when_some(topic_thumb, |el, (top, h)| {
                el.child(
                    div()
                        .absolute()
                        .right(px(2.0))
                        .top(px(top))
                        .w(px(5.0))
                        .h(px(h))
                        .rounded_full()
                        .bg(Palette::c(p.border)),
                )
            });

        div()
            .w(px(sidebar_w))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .bg(Palette::c(p.sidebar))
            .border_r_1()
            .border_color(Palette::c(p.border))
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(Palette::c(p.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("exit-forum-topics-btn")
                            .px_3()
                            .py_1()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .border_1()
                            .border_color(Palette::c(p.border))
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(Palette::c(p.text))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.exit_forum_topics(cx)),
                            )
                            .child("←"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Palette::c(p.text))
                                    .child(group_title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(Palette::c(p.muted))
                                    .child(format!("{} topics", self.forum_topics.len())),
                            ),
                    ),
            )
            .child(topic_rows)
    }

    fn render_chat_pane(
        &mut self,
        selected_chat: Option<&ChatSummary>,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected_chat_id = self.selected_chat_id;
        let exact_ts = self.prefs.show_exact_timestamps;

        // Chat header
        let header_left = if let Some(chat) = selected_chat {
            let (subtitle, subtitle_color) = if let Some(typing) = &chat.typing_status {
                (typing.clone(), p.accent)
            } else if !chat.status_subtitle.is_empty() {
                let c = if chat.status_subtitle.eq_ignore_ascii_case("online") {
                    p.accent
                } else {
                    p.muted
                };
                (chat.status_subtitle.clone(), c)
            } else {
                (chat_kind_label(&chat.kind).to_string(), p.muted)
            };

            let header_title = if chat.is_forum {
                if let Some(topic) = self.active_topic() {
                    format!("{} · {}", chat.title, topic.name)
                } else {
                    chat.title.clone()
                }
            } else {
                chat.title.clone()
            };

            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(render_avatar(
                    chat.avatar_path.as_deref(),
                    &chat.title,
                    chat.id,
                    36.0,
                ))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(Palette::c(p.text))
                                .child(header_title),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(Palette::c(subtitle_color))
                                .child(subtitle),
                        ),
                )
        } else {
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Palette::c(p.muted))
                .child("Select a chat")
        };

        let mut header_actions = div().flex().items_center().gap_2().flex_shrink_0();
        if selected_chat_id.is_some() {
            header_actions = header_actions
                .child(
                    div()
                        .id("toggle-chat-search-btn")
                        .px_3()
                        .py_1()
                        .rounded_xl()
                        .bg(Palette::c(if self.chat_search_open {
                            p.surface_active
                        } else {
                            p.surface
                        }))
                        .border_1()
                        .border_color(Palette::c(if self.chat_search_open {
                            p.accent
                        } else {
                            p.border
                        }))
                        .text_xs()
                        .text_color(Palette::c(p.text))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(|this, _, _, cx| this.toggle_chat_search(cx)),
                        )
                        .child("🔍 Search"),
                )
                .child(
                    div()
                        .id("toggle-chat-info-btn")
                        .px_3()
                        .py_1()
                        .rounded_xl()
                        .bg(Palette::c(if self.chat_info_open {
                            p.surface_active
                        } else {
                            p.surface
                        }))
                        .border_1()
                        .border_color(Palette::c(if self.chat_info_open {
                            p.accent
                        } else {
                            p.border
                        }))
                        .text_xs()
                        .text_color(Palette::c(p.text))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(|this, _, _, cx| this.toggle_chat_info(cx)),
                        )
                        .child("Info"),
                );
        }

        let mut pane = div()
            .flex_1()
            .h_full()
            .min_w_0()
            .min_h_0()
            .bg(Palette::c(p.bg))
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(Palette::c(p.border))
                    .bg(Palette::c(p.sidebar))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(header_left)
                    .child(header_actions),
            );

        if let Some(err) = &self.error_banner {
            pane = pane.child(
                div()
                    .mx_3()
                    .my_2()
                    .px_3()
                    .py_2()
                    .rounded_xl()
                    .bg(Palette::c(p.surface))
                    .border_1()
                    .border_color(Palette::c(p.danger))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(Palette::c(p.danger))
                            .child(err.clone()),
                    )
                    .child(
                        div()
                            .id("dismiss-err-btn")
                            .px_1()
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.error_banner = None;
                                    cx.notify();
                                }),
                            )
                            .child("×"),
                    ),
            );
        }

        // Optional inline in-chat search bar
        if self.chat_search_open && selected_chat_id.is_some() {
            let focused = self.active_input == InputTarget::ChatSearch;
            let query_display = self.field_display(
                &self.chat_search_input,
                "Search messages in this chat (Enter)...",
                false,
                focused,
            );
            let result_summary = if self.chat_search_input.trim().is_empty() {
                String::new()
            } else {
                format!("{} found", self.chat_search_results.len())
            };

            pane = pane.child(
                div()
                    .px_3()
                    .py_2()
                    .bg(Palette::c(p.sidebar))
                    .border_b_1()
                    .border_color(Palette::c(p.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("chat-search-input")
                            .flex_1()
                            .px_3()
                            .py_2()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .border_1()
                            .border_color(Palette::c(if focused { p.accent } else { p.border }))
                            .text_xs()
                            .text_color(Palette::c(if self.chat_search_input.is_empty() {
                                p.muted
                            } else {
                                p.text
                            }))
                            .cursor_text()
                            .on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.active_input = InputTarget::ChatSearch;
                                    cx.notify();
                                }),
                            )
                            .child(query_display),
                    )
                    .when(!result_summary.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(Palette::c(p.muted))
                                .child(result_summary),
                        )
                    })
                    .child(
                        div()
                            .id("chat-search-close")
                            .px_3()
                            .py_1()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.close_chat_search(cx)),
                            )
                            .child("×"),
                    ),
            );
        }

        // Virtualized message list (in-chat search results or chat/topic history)
        let showing_search_results =
            self.chat_search_open && !self.chat_search_input.trim().is_empty();

        let msg_list = if selected_chat_id.is_none() || self.msg_rows.is_empty() {
            let empty_text = if selected_chat_id.is_none() {
                "Select a conversation on the left to view messages."
            } else if showing_search_results {
                "No matching messages in this chat."
            } else {
                "No messages yet. Type below and press Enter to send."
            };
            div()
                .flex_1()
                .min_h_0()
                .p_4()
                .text_sm()
                .text_color(Palette::c(p.muted))
                .child(empty_text)
        } else {
            let msg_thumb = self.msg_list.scrollbar_thumb();
            let virtual_list = list(
                self.msg_list.state.clone(),
                cx.processor(move |this, ix: usize, _window, cx| {
                    let Some(row) = this.msg_rows.get(ix) else {
                        return div().into_any_element();
                    };
                    let inner = match row {
                        MessageRow::DateSeparator(date_label) => div()
                            .w_full()
                            .py_2()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .px_3()
                                    .py_1()
                                    .rounded_full()
                                    .bg(Palette::c(p.surface))
                                    .text_xs()
                                    .text_color(Palette::c(p.muted))
                                    .child(date_label.clone()),
                            )
                            .into_any_element(),
                        MessageRow::Message(msg) => this
                            .render_message_bubble(
                                msg,
                                exact_ts,
                                this.pending_delete,
                                this.reacting_to,
                                p,
                                cx,
                            )
                            .into_any_element(),
                    };
                    // Android rhythm: 2px inside a same-sender run, S on sender change; date pills carry their own margin.
                    let prev = ix.checked_sub(1).and_then(|i| this.msg_rows.get(i));
                    let top = match (row, prev) {
                        (MessageRow::DateSeparator(_), _) | (_, Some(MessageRow::DateSeparator(_))) => px(0.0),
                        (MessageRow::Message(m), Some(MessageRow::Message(pm)))
                            if pm.is_outgoing == m.is_outgoing && pm.sender_name == m.sender_name =>
                        {
                            px(2.0)
                        }
                        _ => px(8.0),
                    };
                    div()
                        .w_full()
                        .px_3()
                        .pt(top)
                        .on_scroll(cx.listener(|this, event, window, cx| {
                            this.handle_msg_list_scroll(event, window, cx);
                        }))
                        .child(inner)
                        .into_any_element()
                }),
            )
            .size_full();

            div()
                .relative()
                .flex_1()
                .min_h_0()
                .py_2()
                .child(virtual_list)
                .when_some(msg_thumb, |el, (top, h)| {
                    el.child(
                        div()
                            .absolute()
                            .right(px(3.0))
                            .top(px(top))
                            .w(px(6.0))
                            .h(px(h))
                            .rounded_full()
                            .bg(Palette::c(p.border)),
                    )
                })
        };

        pane.child(msg_list).child(self.render_composer(p, cx))
    }

    fn render_message_bubble(
        &self,
        msg: &MessageItem,
        exact_ts: bool,
        pending_del: Option<(i64, i64)>,
        reacting_to: Option<(i64, i64)>,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let chat_id = msg.chat_id;
        let msg_id = msg.id;
        let ts = format_timestamp(msg.timestamp, exact_ts);
        let is_confirming_del = pending_del == Some((chat_id, msg_id));
        let is_reacting = reacting_to == Some((chat_id, msg_id));

        let mut meta = div().flex().items_center().gap_2();
        if msg.is_edited {
            meta = meta.child(
                div()
                    .text_xs()
                    .text_color(Palette::c(p.muted))
                    .child("(edited)"),
            );
        }
        meta = meta.child(div().text_xs().text_color(Palette::c(p.muted)).child(ts));

        if msg.is_outgoing {
            let (mark, color) = match &msg.delivery_state {
                MessageDeliveryState::Sending => ("…".to_string(), p.muted),
                MessageDeliveryState::Sent if msg.is_read => ("✓✓".to_string(), p.accent),
                MessageDeliveryState::Sent => ("✓".to_string(), p.success),
                MessageDeliveryState::Failed { reason } => (format!("! {reason}"), p.danger),
            };
            meta = meta.child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(Palette::c(color))
                    .child(mark),
            );
        }

        let mut bubble = div()
            .max_w(relative(0.75))
            .px_3()
            .py_2()
            .rounded(px(ui::R_LG))
            .bg(Palette::c(if msg.is_outgoing {
                p.bubble_out
            } else {
                p.surface
            }))
            .border_1()
            .border_color(Palette::c(p.border))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Palette::c(p.accent))
                            .child(msg.sender_name.clone()),
                    )
                    .child(meta),
            );

        // Reply quote bar
        if let Some(reply) = msg.reply_preview.as_deref().filter(|r| !r.is_empty()) {
            bubble = bubble.child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .bg(Palette::c(p.sidebar))
                    .border_l_2()
                    .border_color(Palette::c(p.accent))
                    .text_xs()
                    .text_color(Palette::c(p.muted))
                    .child(truncate_str(reply, 90)),
            );
        }

        // Inline media or attachment controls
        if msg.media_kind != MediaKind::None {
            bubble = bubble.child(self.render_media_block(msg, p, cx));
        }

        // Rich Markdown + TDLib entity text with inline clickable links
        if !msg.text.trim().is_empty() {
            let rendered = render_rich_text(msg.text.clone(), msg.entities.clone());
            let (highlights, link_ranges, link_urls) =
                build_styled_runs(&rendered.plain_text, &rendered.spans, p);
            let styled = StyledText::new(rendered.plain_text).with_highlights(highlights);
            let text_el = if !link_ranges.is_empty() {
                InteractiveText::new(
                    SharedString::from(format!("msg-txt-{chat_id}-{msg_id}")),
                    styled,
                )
                .on_click(link_ranges, move |ix, _, _| {
                    if let Some(u) = link_urls.get(ix) {
                        open_external(u);
                    }
                })
                .into_any_element()
            } else {
                styled.into_any_element()
            };
            bubble = bubble.child(
                div()
                    .text_sm()
                    .text_color(Palette::c(p.text))
                    .child(text_el),
            );
        }

        // Existing reactions only (color emoji + normal count, never permanent monochrome icons)
        if msg_id > 0 && !msg.reactions.is_empty() {
            let mut react_row = div().flex().flex_wrap().items_center().gap_1().pt_1();
            for (r_idx, reaction) in msg.reactions.iter().enumerate() {
                let emoji = reaction.emoji.clone();
                let add = !reaction.is_chosen;
                react_row = react_row.child(
                    div()
                        .id(SharedString::from(format!("react-{chat_id}-{msg_id}-{r_idx}")))
                        .px_2()
                        .py_1()
                        .rounded_full()
                        .bg(Palette::c(if reaction.is_chosen {
                            p.surface_active
                        } else {
                            p.surface
                        }))
                        .border_1()
                        .border_color(Palette::c(if reaction.is_chosen {
                            p.accent
                        } else {
                            p.border
                        }))
                        .flex()
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.toggle_reaction(chat_id, msg_id, emoji.clone(), add, cx);
                            }),
                        )
                        .child(
                            div()
                                .font_family(EMOJI_FONT)
                                .text_xs()
                                .child(reaction.emoji.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(if reaction.is_chosen {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(Palette::c(if reaction.is_chosen {
                                    p.accent
                                } else {
                                    p.text
                                }))
                                .child(reaction.count.to_string()),
                        ),
                );
            }
            bubble = bubble.child(react_row);
        }

        // On-demand reaction picker strip for the active message only
        if msg_id > 0 && is_reacting {
            let mut picker = div()
                .flex()
                .items_center()
                .gap_1()
                .pt_1()
                .px_2()
                .py_1()
                .rounded_full()
                .bg(Palette::c(p.sidebar))
                .border_1()
                .border_color(Palette::c(p.border));
            for (q_idx, emoji) in PICKER_REACTIONS.iter().enumerate() {
                let already_chosen = msg
                    .reactions
                    .iter()
                    .any(|r| r.emoji == *emoji && r.is_chosen);
                let emoji_owned = (*emoji).to_string();
                picker = picker.child(
                    div()
                        .id(SharedString::from(format!("qreact-{chat_id}-{msg_id}-{q_idx}")))
                        .px_2()
                        .py_1()
                        .rounded_full()
                        .bg(Palette::c(if already_chosen {
                            p.surface_active
                        } else {
                            p.sidebar
                        }))
                        .font_family(EMOJI_FONT)
                        .text_sm()
                        .cursor_pointer()
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.toggle_reaction(
                                    chat_id,
                                    msg_id,
                                    emoji_owned.clone(),
                                    !already_chosen,
                                    cx,
                                );
                            }),
                        )
                        .child(*emoji),
                );
            }
            bubble = bubble.child(picker);
        }

        // Message actions bar
        if msg_id > 0 {
            let reply_sender = msg.sender_name.clone();
            let reply_snippet = if msg.text.trim().is_empty() {
                msg.media_file_name
                    .clone()
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| media_kind_label(msg.media_kind).to_string())
            } else {
                truncate_str(&msg.text, 60)
            };
            let edit_text = msg.text.clone();

            let mut actions = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .pt_1()
                .child(
                    div()
                        .id(SharedString::from(format!("reply-{chat_id}-{msg_id}")))
                        .text_xs()
                        .text_color(Palette::c(p.muted))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.start_reply(
                                    msg_id,
                                    reply_sender.clone(),
                                    reply_snippet.clone(),
                                    cx,
                                );
                            }),
                        )
                        .child("Reply"),
                );

            if !msg.text.trim().is_empty() {
                let copy_text = msg.text.clone();
                actions = actions.child(
                    div()
                        .id(SharedString::from(format!("copy-{chat_id}-{msg_id}")))
                        .text_xs()
                        .text_color(Palette::c(p.muted))
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                        })
                        .child("Copy"),
                );
            }

            if msg.is_outgoing && !msg.text.trim().is_empty() {
                actions = actions.child(
                    div()
                        .id(SharedString::from(format!("edit-{chat_id}-{msg_id}")))
                        .text_xs()
                        .text_color(Palette::c(p.muted))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.start_edit(msg_id, edit_text.clone(), cx);
                            }),
                        )
                        .child("Edit"),
                );
            }

            actions = actions
                .child(
                    div()
                        .id(SharedString::from(format!("fwd-{chat_id}-{msg_id}")))
                        .text_xs()
                        .text_color(Palette::c(p.muted))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.open_forward_picker(chat_id, msg_id, cx);
                            }),
                        )
                        .child("Fwd"),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("pin-{chat_id}-{msg_id}")))
                        .text_xs()
                        .text_color(Palette::c(p.muted))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.pin_message(chat_id, msg_id, cx);
                            }),
                        )
                        .child("Pin"),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("react-btn-{chat_id}-{msg_id}")))
                        .text_xs()
                        .text_color(Palette::c(if is_reacting { p.accent } else { p.muted }))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.toggle_reaction_picker(chat_id, msg_id, cx);
                            }),
                        )
                        .child("React"),
                );

            // shortcut: Del shown on outgoing messages only (with two-click confirm); fetch TDLib getMessageProperties to allow group admins to delete others' messages.
            if msg.is_outgoing {
                actions = actions.child(
                    div()
                        .id(SharedString::from(format!("del-{chat_id}-{msg_id}")))
                        .text_xs()
                        .text_color(Palette::c(p.danger))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.request_delete_message(chat_id, msg_id, cx);
                            }),
                        )
                        .child(if is_confirming_del { "Confirm?" } else { "Del" }),
                );
            }

            bubble = bubble.child(actions);
        }

        div()
            .flex_shrink_0()
            .w_full()
            .flex()
            .justify_start()
            .when(msg.is_outgoing, |d| d.justify_end())
            .child(bubble)
    }

    fn render_media_block(
        &self,
        msg: &MessageItem,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let kind_label = media_kind_label(msg.media_kind);
        let size_label = format_file_size(msg.media_size_bytes);
        let inline_visual = matches!(
            msg.media_kind,
            MediaKind::Photo
                | MediaKind::Sticker
                | MediaKind::Animation
                | MediaKind::Video
                | MediaKind::VideoNote
        );
        let is_playable = matches!(
            msg.media_kind,
            MediaKind::Video | MediaKind::Animation | MediaKind::VideoNote
        );

        let mut container = div().flex().flex_col().gap_1().py_1();

        if inline_visual {
            let bounds = fit_media_bounds(msg.media_width, msg.media_height, 320, 280);
            let bw = px(bounds.width as f32);
            let bh = px(bounds.height as f32);

            let local_img = msg
                .media_path
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .filter(|path| {
                    path.is_file()
                        && (msg.media_kind == MediaKind::Photo || is_gpui_image_path(path))
                });

            let media_box = div()
                .id(SharedString::from(format!("img-{}-{}", msg.chat_id, msg.id)))
                .w(bw)
                .h(bh)
                .overflow_hidden()
                .rounded_lg()
                .bg(Palette::c(p.bg))
                .flex()
                .items_center()
                .justify_center();

            if let Some(path) = local_img {
                let open_target = if is_playable {
                    msg.download_path
                        .clone()
                        .filter(|s| !s.is_empty() && Path::new(s).is_file())
                } else {
                    Some(path.to_string_lossy().into_owned())
                };
                let dl_fid_on_click = if is_playable {
                    msg.download_file_id
                } else {
                    None
                };
                let fallback_label = kind_label.to_string();
                let bg_c = Palette::c(p.bg);
                let muted_c = Palette::c(p.muted);

                let box_el = media_box
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _, cx| {
                            if let Some(target) = &open_target {
                                open_external(target);
                            } else if let Some(fid) = dl_fid_on_click {
                                this.download_file(fid, cx);
                            }
                        }),
                    )
                    .child(
                        img(path)
                            .w(bw)
                            .h(bh)
                            .object_fit(ObjectFit::Contain)
                            .with_fallback(move || {
                                div()
                                    .size_full()
                                    .bg(bg_c)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(muted_c)
                                    .child(fallback_label.clone())
                                    .into_any_element()
                            }),
                    );
                container = container.child(box_el);
            } else {
                // Fixed-size placeholder prevents layout jumps while thumbnails/photos download.
                let placeholder_fid = msg.media_file_id.or(msg.download_file_id);
                let is_loading = placeholder_fid
                    .is_some_and(|fid| self.downloading_files.contains(&fid));
                let label = if is_loading {
                    format!("Loading {kind_label}...")
                } else if placeholder_fid.is_some() {
                    if size_label.is_empty() {
                        format!("Load {kind_label}")
                    } else {
                        format!("{kind_label} · {size_label}")
                    }
                } else {
                    kind_label.to_string()
                };
                let mut ph = media_box
                    .border_1()
                    .border_color(Palette::c(p.border))
                    .text_xs()
                    .text_color(Palette::c(p.muted))
                    .child(label);
                if let Some(fid) = placeholder_fid {
                    ph = ph.cursor_pointer().on_click(
                        cx.listener(move |this, _, _, cx| this.download_file(fid, cx)),
                    );
                }
                container = container.child(ph);
            }

            if is_playable {
                let ready_dl = msg
                    .download_path
                    .clone()
                    .filter(|s| !s.is_empty() && Path::new(s).is_file());
                if let Some(dl_path) = ready_dl {
                    let pill_label = if size_label.is_empty() {
                        "▶ Play".to_string()
                    } else {
                        format!("▶ Play · {size_label}")
                    };
                    container = container.child(
                        div()
                            .id(SharedString::from(format!("play-{}-{}", msg.chat_id, msg.id)))
                            .self_start()
                            .px_3()
                            .py_1()
                            .rounded_lg()
                            .bg(Palette::c(p.sidebar))
                            .border_1()
                            .border_color(Palette::c(p.accent))
                            .text_xs()
                            .text_color(Palette::c(p.accent))
                            .cursor_pointer()
                            .on_click(move |_, _, _| {
                                open_external(&dl_path);
                            })
                            .child(pill_label),
                    );
                } else if let Some(dl_fid) = msg.download_file_id {
                    let downloading = self.downloading_files.contains(&dl_fid);
                    let pill_label = if downloading {
                        "Downloading...".to_string()
                    } else if size_label.is_empty() {
                        format!("▶ Download {kind_label}")
                    } else {
                        format!("▶ Download {size_label}")
                    };
                    container = container.child(
                        div()
                            .id(SharedString::from(format!("vdl-{}-{}", msg.chat_id, msg.id)))
                            .self_start()
                            .px_3()
                            .py_1()
                            .rounded_lg()
                            .bg(Palette::c(p.sidebar))
                            .border_1()
                            .border_color(Palette::c(p.border))
                            .text_xs()
                            .text_color(Palette::c(p.accent))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.download_file(dl_fid, cx)),
                            )
                            .child(pill_label),
                    );
                }
            }

            return container;
        }

        // Document / Audio / Voice file card (clean filename + size + Open/Download action)
        let ready_path = msg
            .download_path
            .as_deref()
            .filter(|s| !s.is_empty() && Path::new(s).is_file())
            .or_else(|| {
                msg.media_path
                    .as_deref()
                    .filter(|s| !s.is_empty() && Path::new(s).is_file())
            })
            .map(str::to_string);
        let dl_fid = msg.download_file_id.or(msg.media_file_id);
        let display_name = msg
            .media_file_name
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                ready_path
                    .as_deref()
                    .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
            })
            .unwrap_or(kind_label)
            .to_string();

        let action_label = if ready_path.is_some() {
            "Open"
        } else if dl_fid.is_some_and(|fid| self.downloading_files.contains(&fid)) {
            "Downloading..."
        } else {
            "Download"
        };

        let mut card = div()
            .id(SharedString::from(format!("file-{}-{}", msg.chat_id, msg.id)))
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(Palette::c(p.sidebar))
            .border_1()
            .border_color(Palette::c(p.border))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Palette::c(p.text))
                            .child(display_name),
                    )
                    .when(!size_label.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(Palette::c(p.muted))
                                .child(size_label),
                        )
                    }),
            );

        if ready_path.is_some() || dl_fid.is_some() {
            card = card
                .cursor_pointer()
                .on_click(
                    cx.listener(move |this, _, _, cx| {
                        if let Some(path) = &ready_path {
                            open_external(path);
                        } else if let Some(fid) = dl_fid {
                            this.download_file(fid, cx);
                        }
                    }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px_3()
                        .py_1()
                        .rounded_lg()
                        .bg(Palette::c(p.surface))
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Palette::c(p.accent))
                        .child(action_label),
                );
        }

        container.child(card)
    }

    fn render_composer(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let selected_chat_id = self.selected_chat_id;
        let composer_focused = self.active_input == InputTarget::Composer;
        let composer_display = self.field_display(
            &self.composer_input,
            if selected_chat_id.is_some() {
                if self.editing_msg.is_some() {
                    "Edit message and press Enter..."
                } else {
                    "Type a message and press Enter..."
                }
            } else {
                "Select a chat first..."
            },
            false,
            composer_focused,
        );

        let mut wrapper = div()
            .border_t_1()
            .border_color(Palette::c(p.border))
            .bg(Palette::c(p.sidebar))
            .flex()
            .flex_col();

        // Active Reply or Edit banner
        if let Some((_, sender, preview)) = &self.reply_to {
            wrapper = wrapper.child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(Palette::c(p.border))
                    .bg(Palette::c(p.surface))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(Palette::c(p.accent))
                            .child(format!("Replying to {sender}: {preview}")),
                    )
                    .child(
                        div()
                            .id("cancel-reply-btn")
                            .px_1()
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.cancel_composer_mode(cx)),
                            )
                            .child("×"),
                    ),
            );
        } else if let Some((_, original)) = &self.editing_msg {
            wrapper = wrapper.child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(Palette::c(p.border))
                    .bg(Palette::c(p.surface))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(Palette::c(p.accent))
                            .child(format!("Editing: {}", truncate_str(original, 70))),
                    )
                    .child(
                        div()
                            .id("cancel-edit-btn")
                            .px_1()
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.cancel_composer_mode(cx)),
                            )
                            .child("×"),
                    ),
            );
        }

        wrapper.child(
            div()
                .px_3()
                .py_2()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("attach-file-btn")
                        .px_3()
                        .py_1()
                        .rounded_xl()
                        .bg(Palette::c(p.surface))
                        .border_1()
                        .border_color(Palette::c(p.border))
                        .text_sm()
                        .text_color(Palette::c(p.text))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(|this, _, _, cx| this.pick_and_send_attachment(cx)),
                        )
                        .child("📎"),
                )
                .child(
                    div()
                        .id("composer-input-box")
                        .flex_1()
                        .min_w_0()
                        .max_h(px(180.0))
                        .overflow_y_scroll()
                        .px_3()
                        .py_2()
                        .rounded_xl()
                        .bg(Palette::c(p.surface))
                        .border_1()
                        .border_color(Palette::c(if composer_focused {
                            p.accent
                        } else {
                            p.border
                        }))
                        .text_sm()
                        .text_color(Palette::c(if self.composer_input.is_empty() {
                            p.muted
                        } else {
                            p.text
                        }))
                        .cursor_text()
                        .on_click(
                            cx.listener(|this, _, _, cx| {
                                this.active_input = InputTarget::Composer;
                                cx.notify();
                            }),
                        )
                        .child(composer_display),
                )
                .child(
                    div()
                        .id("send-msg-btn")
                        .px_3()
                        .py_1()
                        .rounded_xl()
                        .bg(Palette::c(p.accent))
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xffffff))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(|this, _, _, cx| this.send_composer(cx)),
                        )
                        .child(if self.editing_msg.is_some() {
                            "Save"
                        } else {
                            "Send"
                        }),
                ),
        )
    }

    fn render_info_field(
        &self,
        label: &'static str,
        value: String,
        value_color: u32,
        p: Palette,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(Palette::c(p.muted)).child(label))
            .child(
                div()
                    .text_xs()
                    .text_color(Palette::c(value_color))
                    .child(value),
            )
    }

    fn render_chat_info_panel(
        &self,
        chat: &ChatSummary,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let chat_id = chat.id;
        let is_muted = chat.is_muted;
        let is_pinned = chat.is_pinned;
        let is_archived = chat.is_archived;
        let details = self.chat_details.as_ref().filter(|d| d.chat_id == chat_id);
        let subtitle = details
            .map(|d| d.subtitle.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| (!chat.status_subtitle.is_empty()).then_some(chat.status_subtitle.as_str()))
            .unwrap_or_else(|| chat_kind_label(&chat.kind))
            .to_string();
        let subtitle_color = if subtitle.eq_ignore_ascii_case("online") {
            p.accent
        } else {
            p.muted
        };

        let mut body = div()
            .w_full()
            .min_h_full()
            .on_scroll(cx.listener(|this, event, window, cx| {
                cx.stop_propagation();
                this.handle_info_scroll(event, window, cx);
            }))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(render_avatar(
                        chat.avatar_path.as_deref(),
                        &chat.title,
                        chat.id,
                        64.0,
                    ))
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Palette::c(p.text))
                            .child(chat.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(Palette::c(subtitle_color))
                            .child(subtitle),
                    ),
            );

        if let Some(d) = details {
            let has_meta = !d.description.trim().is_empty()
                || !d.bio.trim().is_empty()
                || d.birthday.as_deref().is_some_and(|b| !b.is_empty())
                || !d.username.is_empty()
                || !d.phone_number.is_empty()
                || !d.invite_link.is_empty();

            if has_meta {
                let mut meta_box = div()
                    .p_3()
                    .rounded_xl()
                    .bg(Palette::c(p.surface))
                    .border_1()
                    .border_color(Palette::c(p.border))
                    .flex()
                    .flex_col()
                    .gap_3();

                if !d.description.trim().is_empty() {
                    meta_box = meta_box.child(self.render_info_field(
                        "Description",
                        d.description.clone(),
                        p.text,
                        p,
                    ));
                }
                if !d.bio.trim().is_empty() {
                    meta_box = meta_box.child(self.render_info_field(
                        "Bio",
                        d.bio.clone(),
                        p.text,
                        p,
                    ));
                }
                if let Some(bday) = d.birthday.as_deref().filter(|b| !b.is_empty()) {
                    meta_box = meta_box.child(self.render_info_field(
                        "Birthday",
                        bday.to_string(),
                        p.text,
                        p,
                    ));
                }
                if !d.username.is_empty() {
                    meta_box = meta_box.child(self.render_info_field(
                        "Username",
                        format!("@{}", d.username),
                        p.accent,
                        p,
                    ));
                }
                if !d.phone_number.is_empty() {
                    meta_box = meta_box.child(self.render_info_field(
                        "Phone",
                        format!("+{}", d.phone_number.trim_start_matches('+')),
                        p.text,
                        p,
                    ));
                }
                if !d.invite_link.is_empty() {
                    let link = d.invite_link.clone();
                    let link_target = link.clone();
                    meta_box = meta_box.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(Palette::c(p.muted))
                                    .child("Invite Link"),
                            )
                            .child(
                                div()
                                    .id("info-invite-link")
                                    .truncate()
                                    .text_xs()
                                    .text_color(Palette::c(p.accent))
                                    .cursor_pointer()
                                    .on_click(move |_, _, _| {
                                        open_external(&link_target);
                                    })
                                    .child(link),
                            ),
                    );
                }
                body = body.child(meta_box);
            }
        } else if self.chat_details_loading {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(Palette::c(p.muted))
                    .child("Loading details..."),
            );
        }

        // Chat action buttons
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.render_panel_action(
                    "info-mute-btn",
                    if is_muted {
                        "Unmute Notifications"
                    } else {
                        "Mute Notifications"
                    },
                    p,
                    cx.listener(move |this, _, _, cx| {
                        this.toggle_chat_muted(chat_id, !is_muted, cx);
                    }),
                ))
                .child(self.render_panel_action(
                    "info-pin-btn",
                    if is_pinned { "Unpin Chat" } else { "Pin Chat" },
                    p,
                    cx.listener(move |this, _, _, cx| {
                        this.toggle_chat_pinned(chat_id, !is_pinned, cx);
                    }),
                ))
                .child(self.render_panel_action(
                    "info-archive-btn",
                    if is_archived {
                        "Unarchive Chat"
                    } else {
                        "Archive Chat"
                    },
                    p,
                    cx.listener(move |this, _, _, cx| {
                        this.toggle_chat_archived(chat_id, !is_archived, cx);
                    }),
                )),
        );

        // Shared media counts summary
        if let Some(d) = details {
            let counts: [(&str, u32); 6] = [
                ("Photos", d.photo_count),
                ("Videos", d.video_count),
                ("Files", d.file_count),
                ("Audio", d.audio_count),
                ("Links", d.link_count),
                ("Polls", d.poll_count),
            ];
            let non_zero: Vec<(&str, u32)> = counts.into_iter().filter(|(_, n)| *n > 0).collect();
            if !non_zero.is_empty() {
                let mut grid = div().flex().flex_wrap().gap_2();
                for (label, count) in non_zero {
                    grid = grid.child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .border_1()
                            .border_color(Palette::c(p.border))
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Palette::c(p.text))
                                    .child(count.to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(Palette::c(p.muted))
                                    .child(label),
                            ),
                    );
                }
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(Palette::c(p.muted))
                                .child("Shared Media"),
                        )
                        .child(grid),
                );
            }

            // Members list (group / supergroup)
            if !d.members.is_empty() {
                let member_header = if d.member_count > 0 {
                    format!("Members ({})", d.member_count)
                } else {
                    format!("Members ({})", d.members.len())
                };
                let mut members_col = div().flex().flex_col().gap_1().child(
                    div()
                        .pb_1()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Palette::c(p.muted))
                        .child(member_header),
                );

                for member in &d.members {
                    let uid = member.user.id;
                    let is_online = member.user.status_text.eq_ignore_ascii_case("online");
                    let status_color = if is_online { p.accent } else { p.muted };
                    let role = member.role.clone();

                    let mut name_row = div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(Palette::c(p.text))
                                .child(member.user.display_name.clone()),
                        );

                    if !role.is_empty() {
                        name_row = name_row.child(
                            div()
                                .flex_shrink_0()
                                .px_2()
                                .rounded_full()
                                .bg(Palette::c(if role == "owner" {
                                    p.accent
                                } else {
                                    p.surface_active
                                }))
                                .text_xs()
                                .text_color(if role == "owner" {
                                    rgb(0xffffff)
                                } else {
                                    Palette::c(p.accent)
                                })
                                .child(role),
                        );
                    }

                    members_col = members_col.child(
                        div()
                            .id(SharedString::from(format!("info-member-{chat_id}-{uid}")))
                            .px_3()
                            .py_2()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.open_contact_chat(uid, cx);
                                }),
                            )
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(render_avatar(
                                member.user.avatar_path.as_deref(),
                                &member.user.display_name,
                                uid,
                                32.0,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(name_row)
                                    .when(!member.user.status_text.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .truncate()
                                                .text_xs()
                                                .text_color(Palette::c(status_color))
                                                .child(member.user.status_text.clone()),
                                        )
                                    }),
                            ),
                    );
                }
                body = body.child(members_col);
            }
        }

        let info_thumb = self.info_scroll.scrollbar_thumb();
        let scrollable = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("chat-info-scroll")
                    .track_scroll(&self.info_scroll.handle)
                    .size_full()
                    .overflow_y_scroll()
                    .child(body),
            )
            .when_some(info_thumb, |el, (top, h)| {
                el.child(
                    div()
                        .absolute()
                        .right(px(2.0))
                        .top(px(top))
                        .w(px(5.0))
                        .h(px(h))
                        .rounded_full()
                        .bg(Palette::c(p.border)),
                )
            });

        div()
            .w(px(300.0))
            .h_full()
            .min_h_0()
            .bg(Palette::c(p.sidebar))
            .border_l_1()
            .border_color(Palette::c(p.border))
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(Palette::c(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(Palette::c(p.text))
                            .child("Chat Info"),
                    )
                    .child(
                        div()
                            .id("close-chat-info-btn")
                            .px_3()
                            .py_1()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.chat_info_open = false;
                                    cx.notify();
                                }),
                            )
                            .child("×"),
                    ),
            )
            .child(scrollable)
    }

    fn render_panel_action(
        &self,
        id: &'static str,
        label: &'static str,
        p: Palette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .w_full()
            .px_4()
            .py_3()
            .rounded_xl()
            .bg(Palette::c(p.surface))
            .border_1()
            .border_color(Palette::c(p.border))
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(Palette::c(p.text))
            .cursor_pointer()
            .on_click(on_click)
            .child(label)
    }

    fn render_drawer_overlay(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let me_name = self
            .me
            .as_ref()
            .map(|u| u.display_name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "My Account".to_string());
        let me_username = self
            .me
            .as_ref()
            .filter(|u| !u.username.is_empty())
            .map(|u| format!("@{}", u.username))
            .unwrap_or_default();
        let me_phone = self
            .me
            .as_ref()
            .filter(|u| !u.phone_number.is_empty())
            .map(|u| {
                if u.phone_number.starts_with('+') {
                    u.phone_number.clone()
                } else {
                    format!("+{}", u.phone_number)
                }
            })
            .unwrap_or_default();
        let me_avatar = self.me.as_ref().and_then(|u| u.avatar_path.as_deref());
        let me_id = self.me.as_ref().map(|u| u.id).unwrap_or(1);

        let drawer = div()
            .w(px(280.0))
            .h_full()
            .bg(Palette::c(p.sidebar))
            .border_r_1()
            .border_color(Palette::c(p.border))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .p_4()
                    .border_b_1()
                    .border_color(Palette::c(p.border))
                    .bg(Palette::c(p.surface))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(render_avatar(me_avatar, &me_name, me_id, 52.0))
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(Palette::c(p.text))
                            .child(me_name),
                    )
                    .when(!me_username.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(Palette::c(p.accent))
                                .child(me_username),
                        )
                    })
                    .when(!me_phone.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(Palette::c(p.muted))
                                .child(me_phone),
                        )
                    }),
            )
            .child(
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.render_panel_action(
                        "drawer-profile",
                        "My Profile",
                        p,
                        cx.listener(|this, _, _, cx| this.open_overlay(Overlay::Profile, cx)),
                    ))
                    .child(self.render_panel_action(
                        "drawer-saved",
                        "Saved Messages",
                        p,
                        cx.listener(|this, _, _, cx| this.open_saved_messages(cx)),
                    ))
                    .child(self.render_panel_action(
                        "drawer-contacts",
                        "Contacts",
                        p,
                        cx.listener(|this, _, _, cx| this.open_contacts(cx)),
                    ))
                    .child(self.render_panel_action(
                        "drawer-new-group",
                        "New Group",
                        p,
                        cx.listener(|this, _, _, cx| this.open_new_group(cx)),
                    ))
                    .child(self.render_panel_action(
                        "drawer-new-channel",
                        "New Channel",
                        p,
                        cx.listener(|this, _, _, cx| this.open_new_channel(cx)),
                    ))
                    .child(self.render_panel_action(
                        "drawer-settings",
                        "Settings",
                        p,
                        cx.listener(|this, _, _, cx| this.open_overlay(Overlay::Settings, cx)),
                    )),
            );

        div()
            .id("drawer-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000088))
            .flex()
            .flex_row()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.drawer_open = false;
                    cx.notify();
                }),
            )
            .child(drawer)
    }

    fn render_overlay_modal(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(overlay) = self.overlay.clone() else {
            return div().into_any_element();
        };

        let title = match &overlay {
            Overlay::Profile => "My Profile",
            Overlay::Contacts => "Contacts",
            Overlay::NewGroup => "New Group",
            Overlay::NewChannel => "New Channel",
            Overlay::Settings => "Settings",
            Overlay::Forward { .. } => "Forward Message",
        };

        let mut card = div()
            .w(px(440.0))
            .max_h(px(580.0))
            .p_4()
            .rounded_xl()
            .bg(Palette::c(p.sidebar))
            .border_1()
            .border_color(Palette::c(p.border))
            .flex()
            .flex_col()
            .gap_3()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(Palette::c(p.text))
                            .child(title),
                    )
                    .child(
                        div()
                            .id("close-overlay-btn")
                            .px_3()
                            .py_1()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.close_overlay(cx)),
                            )
                            .child("×"),
                    ),
            );

        match overlay {
            Overlay::Profile => {
                if let Some(me) = &self.me {
                    card = card.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(render_avatar(
                                me.avatar_path.as_deref(),
                                &me.display_name,
                                me.id,
                                56.0,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(Palette::c(p.text))
                                            .child(me.display_name.clone()),
                                    )
                                    .when(!me.username.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .text_color(Palette::c(p.accent))
                                                .child(format!("@{}", me.username)),
                                        )
                                    })
                                    .when(!me.phone_number.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .text_color(Palette::c(p.muted))
                                                .child(format!(
                                                    "+{}",
                                                    me.phone_number.trim_start_matches('+')
                                                )),
                                        )
                                    }),
                            ),
                    );

                    let has_bio = !me.bio.trim().is_empty();
                    let birthday = me.birthday.as_deref().filter(|b| !b.is_empty());
                    if has_bio || birthday.is_some() {
                        let mut extra = div()
                            .p_3()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .border_1()
                            .border_color(Palette::c(p.border))
                            .flex()
                            .flex_col()
                            .gap_3();
                        if has_bio {
                            extra = extra.child(self.render_info_field(
                                "Bio",
                                me.bio.clone(),
                                p.text,
                                p,
                            ));
                        }
                        if let Some(bday) = birthday {
                            extra = extra.child(self.render_info_field(
                                "Birthday",
                                bday.to_string(),
                                p.text,
                                p,
                            ));
                        }
                        card = card.child(extra);
                    }

                    card = card.child(self.render_panel_action(
                        "profile-saved-btn",
                        "Open Saved Messages",
                        p,
                        cx.listener(|this, _, _, cx| this.open_saved_messages(cx)),
                    ));
                } else {
                    card = card.child(
                        div()
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .child("Loading profile from TDLib..."),
                    );
                }
            }
            Overlay::Contacts => {
                let q = self.contact_search_input.trim().to_lowercase();
                let mut list = div()
                    .id("contacts-modal-scroll")
                    .max_h(px(360.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1();

                let filtered: Vec<_> = self
                    .contacts
                    .iter()
                    .filter(|c| {
                        q.is_empty()
                            || c.display_name.to_lowercase().contains(&q)
                            || c.username.to_lowercase().contains(&q)
                            || c.phone_number.contains(&q)
                    })
                    .collect();

                if filtered.is_empty() {
                    list = list.child(
                        div()
                            .py_3()
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .child(if self.contacts.is_empty() {
                                "No contacts loaded yet."
                            } else {
                                "No matching contacts."
                            }),
                    );
                } else {
                    for u in filtered {
                        let uid = u.id;
                        let subtitle = if !u.username.is_empty() {
                            format!("@{}", u.username)
                        } else {
                            u.status_text.clone()
                        };
                        list = list.child(
                            div()
                                .id(SharedString::from(format!("contact-row-{uid}")))
                                .px_3()
                                .py_2()
                                .rounded_xl()
                                .bg(Palette::c(p.surface))
                                .cursor_pointer()
                                .on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.open_contact_chat(uid, cx);
                                    }),
                                )
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(render_avatar(
                                    u.avatar_path.as_deref(),
                                    &u.display_name,
                                    uid,
                                    32.0,
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .truncate()
                                                .text_sm()
                                                .text_color(Palette::c(p.text))
                                                .child(u.display_name.clone()),
                                        )
                                        .when(!subtitle.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(Palette::c(p.muted))
                                                    .child(subtitle),
                                            )
                                        }),
                                ),
                        );
                    }
                }

                card = card
                    .child(self.render_input_box(
                        "contacts-search-input",
                        "Filter contacts",
                        self.field_display(
                            &self.contact_search_input,
                            "Type name or @username...",
                            false,
                            self.active_input == InputTarget::ContactSearch,
                        ),
                        self.active_input == InputTarget::ContactSearch,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_input = InputTarget::ContactSearch;
                            cx.notify();
                        }),
                    ))
                    .child(list);
            }
            Overlay::NewGroup => {
                let mut members = div()
                    .id("new-group-contacts-scroll")
                    .max_h(px(260.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1();

                if self.contacts.is_empty() {
                    members = members.child(
                        div()
                            .py_2()
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .child("Loading contacts..."),
                    );
                } else {
                    for u in &self.contacts {
                        let uid = u.id;
                        let selected = self.selected_group_members.contains(&uid);
                        members = members.child(
                            div()
                                .id(SharedString::from(format!("grp-member-{uid}")))
                                .px_3()
                                .py_2()
                                .rounded_xl()
                                .bg(Palette::c(if selected {
                                    p.surface_active
                                } else {
                                    p.surface
                                }))
                                .border_1()
                                .border_color(Palette::c(if selected {
                                    p.accent
                                } else {
                                    p.border
                                }))
                                .cursor_pointer()
                                .on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.toggle_group_member(uid, cx);
                                    }),
                                )
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .child(render_avatar(
                                            u.avatar_path.as_deref(),
                                            &u.display_name,
                                            uid,
                                            26.0,
                                        ))
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(Palette::c(p.text))
                                                .child(u.display_name.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(Palette::c(if selected {
                                            p.accent
                                        } else {
                                            p.muted
                                        }))
                                        .child(if selected { "✓" } else { "+" }),
                                ),
                        );
                    }
                }

                card = card
                    .child(self.render_input_box(
                        "new-group-title",
                        "Group Title",
                        self.field_display(
                            &self.group_title_input,
                            "e.g. Weekend Trip",
                            false,
                            self.active_input == InputTarget::GroupTitle,
                        ),
                        self.active_input == InputTarget::GroupTitle,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_input = InputTarget::GroupTitle;
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .child(format!(
                                "Select members ({} selected)",
                                self.selected_group_members.len()
                            )),
                    )
                    .child(members)
                    .child(
                        div()
                            .id("submit-new-group-btn")
                            .px_3()
                            .py_1()
                            .rounded_xl()
                            .bg(Palette::c(p.accent))
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0xffffff))
                            .flex()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.submit_new_group(cx)),
                            )
                            .child("Create Group"),
                    );
            }
            Overlay::NewChannel => {
                card = card
                    .child(self.render_input_box(
                        "new-channel-title",
                        "Channel Title",
                        self.field_display(
                            &self.channel_title_input,
                            "e.g. Project Updates",
                            false,
                            self.active_input == InputTarget::ChannelTitle,
                        ),
                        self.active_input == InputTarget::ChannelTitle,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_input = InputTarget::ChannelTitle;
                            cx.notify();
                        }),
                    ))
                    .child(self.render_input_box(
                        "new-channel-desc",
                        "Description (optional, Tab switches fields)",
                        self.field_display(
                            &self.channel_desc_input,
                            "What is this channel about?",
                            false,
                            self.active_input == InputTarget::ChannelDesc,
                        ),
                        self.active_input == InputTarget::ChannelDesc,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_input = InputTarget::ChannelDesc;
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .id("submit-new-channel-btn")
                            .px_3()
                            .py_1()
                            .rounded_xl()
                            .bg(Palette::c(p.accent))
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0xffffff))
                            .flex()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.submit_new_channel(cx)),
                            )
                            .child("Create Channel"),
                    );
            }
            Overlay::Settings => {
                let mut theme_row = div().flex().gap_2();
                for mode in [ThemeMode::Dark, ThemeMode::Amoled, ThemeMode::Light] {
                    let active = self.theme_mode == mode;
                    theme_row = theme_row.child(
                        div()
                            .id(SharedString::from(format!("theme-{:?}", mode)))
                            .flex_1()
                            .px_3()
                            .py_1()
                            .rounded_xl()
                            .bg(Palette::c(if active { p.accent } else { p.surface }))
                            .border_1()
                            .border_color(Palette::c(if active { p.accent } else { p.border }))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if active {
                                rgb(0xffffff)
                            } else {
                                Palette::c(p.text)
                            })
                            .flex()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.set_theme_mode(mode, cx)),
                            )
                            .child(mode.label()),
                    );
                }

                card = card
                    .child(div().text_xs().text_color(Palette::c(p.muted)).child("Theme"))
                    .child(theme_row)
                    .child(
                        div()
                            .text_xs()
                            .text_color(Palette::c(p.muted))
                            .child("Forkgram Preferences"),
                    )
                    .child(self.render_setting_toggle(
                        "set-del-everyone",
                        "Delete for everyone by default",
                        self.prefs.default_delete_for_everyone,
                        p,
                        cx.listener(|this, _, _, cx| this.toggle_delete_for_everyone(cx)),
                    ))
                    .child(self.render_setting_toggle(
                        "set-fwd-copy",
                        "Forward without sender by default",
                        self.prefs.forward_without_sender,
                        p,
                        cx.listener(|this, _, _, cx| this.toggle_forward_without_sender(cx)),
                    ))
                    .child(self.render_setting_toggle(
                        "set-exact-ts",
                        "Show exact timestamps (HH:MM:SS)",
                        self.prefs.show_exact_timestamps,
                        p,
                        cx.listener(|this, _, _, cx| this.toggle_exact_timestamps(cx)),
                    ))
                    .child(
                        div()
                            .id("set-sort-mode")
                            .px_3()
                            .py_2()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .border_1()
                            .border_color(Palette::c(p.border))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.cycle_sort_mode(cx)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(Palette::c(p.text))
                                    .child("Chat list sort order"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(Palette::c(p.accent))
                                    .child(sort_mode_label(self.prefs.chat_sort_mode)),
                            ),
                    )
                    .child(
                        div()
                            .id("settings-logout-btn")
                            .mt_2()
                            .px_3()
                            .py_1()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .border_1()
                            .border_color(Palette::c(p.danger))
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Palette::c(p.danger))
                            .flex()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.log_out(cx)),
                            )
                            .child("Log Out"),
                    );
            }
            Overlay::Forward {
                from_chat_id,
                message_id,
                without_sender,
            } => {
                let q = self.forward_filter_input.trim().to_lowercase();
                let mut targets = div()
                    .id("forward-chats-scroll")
                    .max_h(px(300.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1();

                for chat in self.chats.iter().filter(|c| {
                    q.is_empty() || c.title.to_lowercase().contains(&q)
                }) {
                    let to_chat_id = chat.id;
                    targets = targets.child(
                        div()
                            .id(SharedString::from(format!("fwd-target-{to_chat_id}")))
                            .px_3()
                            .py_2()
                            .rounded_xl()
                            .bg(Palette::c(p.surface))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.execute_forward(
                                        to_chat_id,
                                        from_chat_id,
                                        message_id,
                                        without_sender,
                                        cx,
                                    );
                                }),
                            )
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(render_avatar(
                                chat.avatar_path.as_deref(),
                                &chat.title,
                                chat.id,
                                28.0,
                            ))
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .text_color(Palette::c(p.text))
                                    .child(chat.title.clone()),
                            ),
                    );
                }

                card = card
                    .child(self.render_setting_toggle(
                        "fwd-without-sender-toggle",
                        "Forward without sender (send as copy)",
                        without_sender,
                        p,
                        cx.listener(|this, _, _, cx| {
                            if let Some(Overlay::Forward { without_sender, .. }) = &mut this.overlay
                            {
                                *without_sender = !*without_sender;
                                cx.notify();
                            }
                        }),
                    ))
                    .child(self.render_input_box(
                        "forward-filter-input",
                        "Filter destination chat",
                        self.field_display(
                            &self.forward_filter_input,
                            "Type chat name...",
                            false,
                            self.active_input == InputTarget::ForwardFilter,
                        ),
                        self.active_input == InputTarget::ForwardFilter,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_input = InputTarget::ForwardFilter;
                            cx.notify();
                        }),
                    ))
                    .child(targets);
            }
        }

        div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000099))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_overlay(cx)),
            )
            .child(card)
            .into_any_element()
    }

    fn render_setting_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        p: Palette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .px_3()
            .py_2()
            .rounded_xl()
            .bg(Palette::c(p.surface))
            .border_1()
            .border_color(Palette::c(p.border))
            .flex()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .on_click(on_click)
            .child(div().text_xs().text_color(Palette::c(p.text)).child(label))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(Palette::c(if on { p.success } else { p.muted }))
                    .child(if on { "ON" } else { "OFF" }),
            )
    }
}
