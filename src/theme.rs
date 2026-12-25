//! Design tokens for TSeck: **One Dark Pro** palette + **OpenMono** typography.
//!
//! Colours follow the One Dark Pro theme (background `#282c34`, foreground
//! `#abb2bf`, blue `#61afef`, green `#98c379`, red `#e06c75`, yellow `#e5c07b`,
//! purple `#c678dd`, cyan `#56b6c2`, orange `#d19a66`, accent `#528bff`).
//! OpenMono is the open-source (OFL) monospace family used by OpenCode desktop;
//! it covers Cyrillic and punctuation used in the UI.

use std::borrow::Cow;

use gpui::App;

// Surfaces (One Dark Pro: bg, bg_dark, bg_light, and elevated layers).
pub const BG_BASE: u32 = 0x282c34;
pub const BG_DEEP: u32 = 0x21252b;
pub const BG_LAYER_01: u32 = 0x2c313a;
pub const BG_LAYER_02: u32 = 0x333842;
pub const BG_LAYER_03: u32 = 0x3e4451;
pub const BG_INPUT: u32 = 0x1e2227;

// Borders (One Dark Pro borders/selection).
pub const BORDER_BASE: u32 = 0x3b4048;
pub const BORDER_MUTED: u32 = 0x30353d;
pub const BORDER_STRONG: u32 = 0x4b5263;

// Text (One Dark Pro: fg, light_gray, comment, bright fg).
pub const TEXT_BASE: u32 = 0xd7dae0;
pub const TEXT_MUTED: u32 = 0xabb2bf;
pub const TEXT_FAINT: u32 = 0x5c6370;

// One Dark Pro syntax palette.
pub const ACCENT: u32 = 0x528bff;
pub const ACCENT_HOVER: u32 = 0x4a7ee8;
pub const TEXT_ACCENT: u32 = 0x61afef;
pub const ACCENT_SOFT: u32 = 0x1e2a3a;
pub const ACCENT_BORDER: u32 = 0x3c5f9e;
pub const BLUE: u32 = 0x61afef;
pub const GREEN: u32 = 0x98c379;
pub const RED: u32 = 0xe06c75;
pub const YELLOW: u32 = 0xe5c07b;
pub const PURPLE: u32 = 0xc678dd;
pub const CYAN: u32 = 0x56b6c2;
pub const ORANGE: u32 = 0xd19a66;

// State tokens derived from the One Dark Pro palette.
pub const DANGER_BG: u32 = 0x3a2428;
pub const DANGER_BORDER: u32 = 0x8f3d47;
pub const DANGER_FG: u32 = RED;
pub const WARNING_BG: u32 = 0x3b2f23;
pub const WARNING_BORDER: u32 = 0x8a6a3a;
pub const WARNING_FG: u32 = YELLOW;
pub const SUCCESS_BG: u32 = 0x243328;
pub const SUCCESS_BORDER: u32 = 0x4c7a57;
pub const SUCCESS_FG: u32 = GREEN;
pub const INFO_BG: u32 = 0x1e3540;
pub const INFO_BORDER: u32 = 0x3a7a88;
pub const INFO_FG: u32 = CYAN;

pub const WHITE: u32 = 0xffffff;

// Radii (OpenCode desktop numbers: panel 10, row 6).
pub const RADIUS_PANEL: f32 = 10.0;
pub const RADIUS_ROW: f32 = 6.0;

pub const FONT_UI: &str = "OpenMono";
pub const FONT_MONO: &str = "OpenMono";

const OPEN_MONO_REGULAR: &[u8] = include_bytes!("../assets/fonts/OpenMono-Regular.ttf");
const OPEN_MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/OpenMono-Bold.ttf");

/// Register the bundled OpenMono faces with GPUI.
pub fn install_fonts(cx: &App) {
    let fonts = vec![
        Cow::Borrowed(OPEN_MONO_REGULAR),
        Cow::Borrowed(OPEN_MONO_BOLD),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("TSeck: не удалось загрузить шрифт OpenMono: {error:#}");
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

/// One Dark Pro accent for a work direction (used by charts and reports).
pub fn direction_color(direction: crate::model::Direction) -> u32 {
    use crate::model::Direction;
    match direction {
        Direction::Frontend => BLUE,
        Direction::Backend => GREEN,
        Direction::DevOps => PURPLE,
        Direction::Qa => YELLOW,
        Direction::Analytics => CYAN,
    }
}
