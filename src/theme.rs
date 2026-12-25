//! Design tokens for the TSeck UI, aligned with the OpenCode desktop dark theme.
//!
//! Values are taken from OpenCode desktop's `theme.json` (dark mode):
//! base/layers, blue accent, state colours, radii, and the Inter / CommitMono
//! fonts shipped in its desktop assets.

use std::borrow::Cow;

use gpui::App;

// Surfaces (grey-1100, grey-1200, grey-1000, grey-900, grey-800).
pub const BG_BASE: u32 = 0x161616;
pub const BG_DEEP: u32 = 0x0f0f0f;
pub const BG_LAYER_01: u32 = 0x242424;
pub const BG_LAYER_02: u32 = 0x2e2e2e;
pub const BG_LAYER_03: u32 = 0x3a3a3a;
pub const BG_INPUT: u32 = 0x1b1b1b;

// Borders (alpha-light over the dark base, flattened to opaque hex).
pub const BORDER_BASE: u32 = 0x2d2d2d;
pub const BORDER_MUTED: u32 = 0x252525;
pub const BORDER_STRONG: u32 = 0x474747;

// Text (grey-100, grey-500, grey-600).
pub const TEXT_BASE: u32 = 0xfafafa;
pub const TEXT_MUTED: u32 = 0xaeaeae;
pub const TEXT_FAINT: u32 = 0x808080;

// Blue accent (blue-600 / blue-700 / blue-400 / blue-1200).
pub const ACCENT: u32 = 0x3b5cf6;
pub const ACCENT_HOVER: u32 = 0x0b34f4;
pub const TEXT_ACCENT: u32 = 0xa2bcff;
pub const ACCENT_SOFT: u32 = 0x021945;
pub const ACCENT_BORDER: u32 = 0x2c47c8;

// State tokens (state-bg-*, state-border-*, state-fg-*).
pub const DANGER_BG: u32 = 0x461516;
pub const DANGER_BORDER: u32 = 0x97252b;
pub const DANGER_FG: u32 = 0xf17471;
pub const WARNING_BG: u32 = 0x4b4025;
pub const WARNING_BORDER: u32 = 0xac8833;
pub const WARNING_FG: u32 = 0xf2cf76;
pub const SUCCESS_BG: u32 = 0x14361d;
pub const SUCCESS_BORDER: u32 = 0x1d783c;
pub const SUCCESS_FG: u32 = 0x6bd586;
pub const INFO_BG: u32 = 0x021945;
pub const INFO_BORDER: u32 = 0x2c47c8;
pub const INFO_FG: u32 = 0x7698fd;

pub const WHITE: u32 = 0xffffff;

// Radii from OpenCode's `numbers` tokens (radius-panel 10, radius-row 6).
pub const RADIUS_PANEL: f32 = 10.0;
pub const RADIUS_ROW: f32 = 6.0;

pub const FONT_UI: &str = "Inter";
pub const FONT_MONO: &str = "CommitMono";

const INTER: &[u8] = include_bytes!("../assets/fonts/InterVariable.ttf");
const COMMIT_MONO_REGULAR: &[u8] = include_bytes!("../assets/fonts/CommitMono-400-Regular.otf");
const COMMIT_MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/CommitMono-700-Regular.otf");

/// Register the bundled OpenCode-style fonts with GPUI.
pub fn install_fonts(cx: &App) {
    let fonts = vec![
        Cow::Borrowed(INTER),
        Cow::Borrowed(COMMIT_MONO_REGULAR),
        Cow::Borrowed(COMMIT_MONO_BOLD),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("TSeck: не удалось загрузить шрифты Inter/CommitMono: {error:#}");
    }
}

pub fn state_style(severity: crate::model::RiskSeverity) -> (u32, u32, u32) {
    use crate::model::RiskSeverity;
    match severity {
        RiskSeverity::High => (DANGER_BG, DANGER_BORDER, DANGER_FG),
        RiskSeverity::Medium => (WARNING_BG, WARNING_BORDER, WARNING_FG),
        RiskSeverity::Low => (BG_LAYER_02, BORDER_BASE, TEXT_MUTED),
    }
}
