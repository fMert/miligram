// SPDX-License-Identifier: GPL-3.0-or-later

//! Theme palettes, avatars, and Linux desktop OS helpers (file picker, xdg-open).

use std::path::{Path, PathBuf};
use std::process::Command;

use gpui::{Div, FontWeight, ObjectFit, Rgba, div, img, prelude::*, px, rgb};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
    pub surface_active: u32,
    pub bubble_out: u32,
    pub border: u32,
    pub accent: u32,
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
                surface: 0x0d0d0d,
                surface_active: 0x1a1a1a,
                bubble_out: 0x12263a,
                border: 0x242424,
                accent: 0x2f81f7,
                text: 0xffffff,
                muted: 0x9e9e9e,
                danger: 0xf85149,
                success: 0x3fb950,
            },
            ThemeMode::Dark => Self {
                bg: 0x0f1419,
                sidebar: 0x151b23,
                surface: 0x1c232d,
                surface_active: 0x263140,
                bubble_out: 0x1d3550,
                border: 0x2d3744,
                accent: 0x2f81f7,
                text: 0xe6edf3,
                muted: 0x8b949e,
                danger: 0xf85149,
                success: 0x3fb950,
            },
            ThemeMode::Light => Self {
                bg: 0xf0f4f8,
                sidebar: 0xffffff,
                surface: 0xe7edf3,
                surface_active: 0xd8e6f5,
                bubble_out: 0xd9ecff,
                border: 0xd0d7de,
                accent: 0x0969da,
                text: 0x1f2328,
                muted: 0x656d76,
                danger: 0xcf222e,
                success: 0x1a7f37,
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

/// Spacing/radius scale shared with Android's `Ui` object (ThemePalette.kt). GPUI's rem is 16px, so the
/// tailwind helpers cover most of it: XS=4 `_1`, S=8 `_2`, M=GUTTER=12 `_3`, L=16 `_4`, XL=24 `_6`;
/// R_SM=8 `rounded_lg`, R_MD=12 `rounded_xl`, R_PILL `rounded_full`.
pub(crate) mod ui {
    /// Message bubble radius (no tailwind helper for 18px).
    pub(crate) const R_LG: f32 = 18.0;
}

const AVATAR_COLORS: [u32; 7] = [
    0xe17076, 0xeda86c, 0xa695e7, 0x7bc862, 0x6ec9cb, 0x65aadd, 0xee7aae,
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

    if let Some(p) = path.filter(|p| !p.is_empty() && Path::new(p).is_file()) {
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

pub(crate) fn open_external(target: &str) {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return;
    }
    let _ = Command::new("xdg-open").arg(trimmed).spawn();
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
