// SPDX-License-Identifier: GPL-3.0-or-later

//! Theme palettes, avatars, and Linux desktop OS helpers (file picker, xdg-open).

use std::path::{Path, PathBuf};
use std::process::Command;

use gpui::{Div, FontWeight, ObjectFit, Rgba, div, img, prelude::*, px, rgb};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub(crate) enum ThemeMode {
    Dark,
    Amoled,
    Light,
}

impl ThemeMode {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Amoled => "AMOLED #000",
            Self::Light => "Light",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub bg: u32,
    pub sidebar: u32,
    pub surface: u32,
    pub surface_hover: u32,
    pub surface_active: u32,
    pub bubble_out: u32,
    pub border: u32,
    pub accent: u32,
    pub accent_fg: u32,
    pub text: u32,
    pub muted: u32,
    pub danger: u32,
    pub success: u32,
}

impl Palette {
    pub(crate) fn for_theme(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Amoled => Self {
                bg: 0x000000,
                sidebar: 0x000000,
                surface: 0x0e1116,
                surface_hover: 0x161b24,
                surface_active: 0x1a2230,
                bubble_out: 0x122b4a,
                border: 0x202632,
                accent: 0x58a6ff,
                accent_fg: 0x061324,
                text: 0xf2f5f9,
                muted: 0x9aa4b2,
                danger: 0xff7b72,
                success: 0x4ac26b,
            },
            ThemeMode::Dark => Self {
                bg: 0x0e1116,
                sidebar: 0x13171f,
                surface: 0x1a202b,
                surface_hover: 0x222a38,
                surface_active: 0x263144,
                bubble_out: 0x163252,
                border: 0x273042,
                accent: 0x58a6ff,
                accent_fg: 0x061324,
                text: 0xedf2f7,
                muted: 0x9aa4b2,
                danger: 0xff7b72,
                success: 0x4ac26b,
            },
            ThemeMode::Light => Self {
                bg: 0xf4f6f9,
                sidebar: 0xffffff,
                surface: 0xe9eef4,
                surface_hover: 0xdfe6ef,
                surface_active: 0xdce7f7,
                bubble_out: 0xdcebff,
                border: 0xd2dae4,
                accent: 0x1254d8,
                accent_fg: 0xffffff,
                text: 0x111827,
                muted: 0x4e5866,
                danger: 0xc81e1e,
                success: 0x15803d,
            },
        }
    }

    #[cfg(test)]
    pub(crate) fn for_amoled(amoled: bool) -> Self {
        Self::for_theme(if amoled {
            ThemeMode::Amoled
        } else {
            ThemeMode::Dark
        })
    }

    pub(crate) fn c(hex: u32) -> Rgba {
        rgb(hex)
    }
}

/// Shared concentric radius and control-height tokens.
pub(crate) mod ui {
    pub(crate) const R_XS: f32 = 6.0;
    pub(crate) const R_SM: f32 = 10.0;
    pub(crate) const R_MD: f32 = 16.0;
    pub(crate) const R_LG: f32 = 18.0;
    pub(crate) const CONTROL_H: f32 = 36.0;
}

const AVATAR_COLORS: [u32; 7] = [
    0xc94a54, 0xb85d19, 0x6d4ec9, 0x2e7d4f, 0x197a82, 0x2563b8, 0xb53d7b,
];

pub(crate) fn avatar_color(id: i64) -> u32 {
    AVATAR_COLORS[(id.unsigned_abs() as usize) % AVATAR_COLORS.len()]
}

pub(crate) fn initials_for(name: &str) -> String {
    let mut parts = name.split_whitespace();
    let first = parts.next().and_then(|w| w.chars().next());
    let second = parts.next().and_then(|w| w.chars().next());
    match (first, second) {
        (Some(a), Some(b)) => format!("{}{}", a.to_uppercase(), b.to_uppercase()),
        (Some(a), None) => a.to_uppercase().to_string(),
        _ => "?".to_string(),
    }
}

pub(crate) fn render_avatar(path: Option<&str>, name: &str, id: i64, size_px: f32) -> Div {
    let fallback_bg = avatar_color(id);
    let initials = initials_for(name);

    let circle = div()
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink_0()
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(fallback_bg))
        .flex()
        .items_center()
        .justify_center();

    // Trust non-empty TDLib paths without synchronous stat; GPUI's fallback handles missing files.
    if let Some(p) = path.filter(|p| !p.is_empty()) {
        let fallback_text = initials.clone();
        circle.child(
            img(PathBuf::from(p))
                .w(px(size_px))
                .h(px(size_px))
                .rounded_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || {
                    div()
                        .size_full()
                        .bg(rgb(fallback_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xffffff))
                        .child(fallback_text.clone())
                        .into_any_element()
                }),
        )
    } else {
        circle
            .text_xs()
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(0xffffff))
            .child(initials)
    }
}

pub(crate) fn is_photo_send_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp"
            )
        })
}

pub(crate) fn is_gpui_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "avif"
            )
        })
}

/// Only permit safe external URI schemes from message text or invite links.
pub(crate) fn is_allowed_external_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("tg://")
}

pub(crate) fn open_external_url(url: &str) {
    let trimmed = url.trim();
    if !is_allowed_external_url(trimmed) {
        return;
    }
    let _ = Command::new("xdg-open").arg(trimmed).spawn();
}

pub(crate) fn open_local_file(path: &str) {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return;
    }
    let p = Path::new(trimmed);
    if !p.is_file() {
        return;
    }
    let target = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let _ = Command::new("xdg-open").arg(target).spawn();
}

/// Runs native Linux file picker (`zenity`, falling back to `kdialog`). Call on a background thread.
pub(crate) fn pick_file_native() -> Option<PathBuf> {
    if let Ok(out) = Command::new("zenity")
        .args(["--file-selection", "--title=Attach file to Miligram"])
        .output()
    {
        if out.status.success() {
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
        return None;
    }
    if let Ok(out) = Command::new("kdialog")
        .args(["--getopenfilename", "."])
        .output()
    {
        if out.status.success() {
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
    }
    None
}
