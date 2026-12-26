//! Design tokens for TSeck: switchable themes based on well-known OpenCode
//! palettes (One Dark Pro by default) plus **OpenMono** typography.
//!
//! Each [`Theme`] carries a complete UI palette; the active theme is available
//! through [`active`] on the UI thread and is set at the start of each render.
//! OpenMono is the open-source (OFL) monospace family used by OpenCode desktop;
//! it covers Cyrillic and punctuation used in the UI.

use std::borrow::Cow;
use std::cell::Cell;

use gpui::App;

// Radii.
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

/// Available application themes. All names are based on popular OpenCode
/// themes; dark and light variants are included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeId {
    #[default]
    OneDarkPro,
    TokyoNight,
    CatppuccinMocha,
    Nord,
    GruvboxDark,
    GitHubLight,
    CatppuccinLatte,
    SolarizedLight,
}

impl ThemeId {
    pub const ALL: [ThemeId; 8] = [
        ThemeId::OneDarkPro,
        ThemeId::TokyoNight,
        ThemeId::CatppuccinMocha,
        ThemeId::Nord,
        ThemeId::GruvboxDark,
        ThemeId::GitHubLight,
        ThemeId::CatppuccinLatte,
        ThemeId::SolarizedLight,
    ];

    pub fn key(self) -> &'static str {
        match self {
            ThemeId::OneDarkPro => "one-dark-pro",
            ThemeId::TokyoNight => "tokyo-night",
            ThemeId::CatppuccinMocha => "catppuccin-mocha",
            ThemeId::Nord => "nord",
            ThemeId::GruvboxDark => "gruvbox-dark",
            ThemeId::GitHubLight => "github-light",
            ThemeId::CatppuccinLatte => "catppuccin-latte",
            ThemeId::SolarizedLight => "solarized-light",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.key() == value)
    }

    pub fn theme(self) -> Theme {
        match self {
            ThemeId::OneDarkPro => one_dark_pro(),
            ThemeId::TokyoNight => tokyo_night(),
            ThemeId::CatppuccinMocha => catppuccin_mocha(),
            ThemeId::Nord => nord(),
            ThemeId::GruvboxDark => gruvbox_dark(),
            ThemeId::GitHubLight => github_light(),
            ThemeId::CatppuccinLatte => catppuccin_latte(),
            ThemeId::SolarizedLight => solarized_light(),
        }
    }
}

/// Complete colour palette for one application theme.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub id: ThemeId,
    pub name: &'static str,
    pub dark: bool,
    pub bg_base: u32,
    pub bg_deep: u32,
    pub bg_layer_01: u32,
    pub bg_layer_02: u32,
    pub bg_layer_03: u32,
    pub bg_input: u32,
    pub border_base: u32,
    pub border_muted: u32,
    pub border_strong: u32,
    pub text_base: u32,
    pub text_muted: u32,
    pub text_faint: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub text_accent: u32,
    pub on_accent: u32,
    pub blue: u32,
    pub green: u32,
    pub red: u32,
    pub yellow: u32,
    pub purple: u32,
    pub cyan: u32,
    pub orange: u32,
    pub danger_fg: u32,
    pub warning_fg: u32,
    pub success_fg: u32,
    pub info_fg: u32,
}

impl Theme {
    pub fn danger_bg(&self) -> u32 {
        blend(self.bg_layer_02, self.danger_fg, 0.16)
    }

    pub fn danger_border(&self) -> u32 {
        blend(self.border_base, self.danger_fg, 0.55)
    }

    pub fn warning_bg(&self) -> u32 {
        blend(self.bg_layer_02, self.warning_fg, 0.16)
    }

    pub fn warning_border(&self) -> u32 {
        blend(self.border_base, self.warning_fg, 0.55)
    }

    pub fn success_border(&self) -> u32 {
        blend(self.border_base, self.success_fg, 0.55)
    }

    pub fn info_border(&self) -> u32 {
        blend(self.border_base, self.info_fg, 0.55)
    }

    /// Background, border and foreground tokens for a risk severity.
    pub fn state_style(&self, severity: crate::model::RiskSeverity) -> (u32, u32, u32) {
        use crate::model::RiskSeverity;
        match severity {
            RiskSeverity::High => (self.danger_bg(), self.danger_border(), self.danger_fg),
            RiskSeverity::Medium => (self.warning_bg(), self.warning_border(), self.warning_fg),
            RiskSeverity::Low => (self.bg_layer_02, self.border_base, self.text_muted),
        }
    }

    /// Accent colour for a work direction (charts and reports).
    pub fn direction_color(&self, direction: crate::model::Direction) -> u32 {
        use crate::model::Direction;
        match direction {
            Direction::Frontend => self.blue,
            Direction::Backend => self.green,
            Direction::DevOps => self.purple,
            Direction::Qa => self.yellow,
            Direction::Analytics => self.cyan,
        }
    }
}

/// Blend two RGB colours; `t` is the weight of `to` in `[0, 1]`.
pub fn blend(from: u32, to: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |a: u32, b: u32| {
        let a = (a & 0xff) as f32;
        let b = (b & 0xff) as f32;
        (a + (b - a) * t).round().clamp(0.0, 255.0) as u32
    };
    (mix((from >> 16) & 0xff, (to >> 16) & 0xff) << 16)
        | (mix((from >> 8) & 0xff, (to >> 8) & 0xff) << 8)
        | mix(from & 0xff, to & 0xff)
}

thread_local! {
    static ACTIVE: Cell<Theme> = Cell::new(ThemeId::OneDarkPro.theme());
}

/// Select the palette used by the UI helpers for the current render.
pub fn set_active(theme: Theme) {
    ACTIVE.with(|active| active.set(theme));
}

/// Palette currently active on this thread (One Dark Pro by default).
pub fn active() -> Theme {
    ACTIVE.with(Cell::get)
}

pub fn state_style(severity: crate::model::RiskSeverity) -> (u32, u32, u32) {
    active().state_style(severity)
}

/// Accent for a work direction using the active palette (One Dark Pro fallback
/// for background threads such as PDF report generation).
pub fn direction_color(direction: crate::model::Direction) -> u32 {
    active().direction_color(direction)
}

macro_rules! theme {
    (
        $id:ident, $name:expr, $dark:expr, {
            bg_base: $bg_base:expr, bg_deep: $bg_deep:expr,
            bg_layer_01: $bg_layer_01:expr, bg_layer_02: $bg_layer_02:expr,
            bg_layer_03: $bg_layer_03:expr, bg_input: $bg_input:expr,
            border_base: $border_base:expr, border_muted: $border_muted:expr,
            border_strong: $border_strong:expr,
            text_base: $text_base:expr, text_muted: $text_muted:expr, text_faint: $text_faint:expr,
            accent: $accent:expr, accent_hover: $accent_hover:expr,
            text_accent: $text_accent:expr, on_accent: $on_accent:expr,
            blue: $blue:expr, green: $green:expr, red: $red:expr, yellow: $yellow:expr,
            purple: $purple:expr, cyan: $cyan:expr, orange: $orange:expr,
            danger_fg: $danger_fg:expr, warning_fg: $warning_fg:expr,
            success_fg: $success_fg:expr, info_fg: $info_fg:expr $(,)?
        }
    ) => {
        Theme {
            id: ThemeId::$id,
            name: $name,
            dark: $dark,
            bg_base: $bg_base,
            bg_deep: $bg_deep,
            bg_layer_01: $bg_layer_01,
            bg_layer_02: $bg_layer_02,
            bg_layer_03: $bg_layer_03,
            bg_input: $bg_input,
            border_base: $border_base,
            border_muted: $border_muted,
            border_strong: $border_strong,
            text_base: $text_base,
            text_muted: $text_muted,
            text_faint: $text_faint,
            accent: $accent,
            accent_hover: $accent_hover,
            text_accent: $text_accent,
            on_accent: $on_accent,
            blue: $blue,
            green: $green,
            red: $red,
            yellow: $yellow,
            purple: $purple,
            cyan: $cyan,
            orange: $orange,
            danger_fg: $danger_fg,
            warning_fg: $warning_fg,
            success_fg: $success_fg,
            info_fg: $info_fg,
        }
    };
}

fn one_dark_pro() -> Theme {
    theme!(OneDarkPro, "One Dark Pro", true, {
        bg_base: 0x282c34, bg_deep: 0x21252b,
        bg_layer_01: 0x2c313a, bg_layer_02: 0x333842,
        bg_layer_03: 0x3e4451, bg_input: 0x1e2227,
        border_base: 0x3b4048, border_muted: 0x30353d, border_strong: 0x4b5263,
        text_base: 0xd7dae0, text_muted: 0xabb2bf, text_faint: 0x9ba2ae,
        accent: 0x528bff, accent_hover: 0x4a7ee8,
        text_accent: 0x61afef, on_accent: 0xffffff,
        blue: 0x61afef, green: 0x98c379, red: 0xe06c75, yellow: 0xe5c07b,
        purple: 0xc678dd, cyan: 0x56b6c2, orange: 0xd19a66,
        danger_fg: 0xe06c75, warning_fg: 0xe5c07b,
        success_fg: 0x98c379, info_fg: 0x56b6c2,
    })
}

fn tokyo_night() -> Theme {
    theme!(TokyoNight, "Tokyo Night", true, {
        bg_base: 0x1a1b26, bg_deep: 0x16161e,
        bg_layer_01: 0x1f2335, bg_layer_02: 0x24283b,
        bg_layer_03: 0x2f3549, bg_input: 0x15161e,
        border_base: 0x2c3249, border_muted: 0x23283c, border_strong: 0x3b4261,
        text_base: 0xc0caf5, text_muted: 0xa9b1d6, text_faint: 0x8a90af,
        accent: 0x7aa2f7, accent_hover: 0x6b93e8,
        text_accent: 0x7aa2f7, on_accent: 0x16161e,
        blue: 0x7aa2f7, green: 0x9ece6a, red: 0xf7768e, yellow: 0xe0af68,
        purple: 0xbb9af7, cyan: 0x7dcfff, orange: 0xff9e64,
        danger_fg: 0xf7768e, warning_fg: 0xe0af68,
        success_fg: 0x9ece6a, info_fg: 0x7dcfff,
    })
}

fn catppuccin_mocha() -> Theme {
    theme!(CatppuccinMocha, "Catppuccin Mocha", true, {
        bg_base: 0x1e1e2e, bg_deep: 0x181825,
        bg_layer_01: 0x262838, bg_layer_02: 0x313244,
        bg_layer_03: 0x45475a, bg_input: 0x11111b,
        border_base: 0x383b52, border_muted: 0x2a2c3f, border_strong: 0x4a4f68,
        text_base: 0xcdd6f4, text_muted: 0xbac2de, text_faint: 0x989eb7,
        accent: 0x89b4fa, accent_hover: 0x74a0ef,
        text_accent: 0x89b4fa, on_accent: 0x11111b,
        blue: 0x89b4fa, green: 0xa6e3a1, red: 0xf38ba8, yellow: 0xf9e2af,
        purple: 0xcba6f7, cyan: 0x94e2d5, orange: 0xfab387,
        danger_fg: 0xf38ba8, warning_fg: 0xf9e2af,
        success_fg: 0xa6e3a1, info_fg: 0x94e2d5,
    })
}

fn nord() -> Theme {
    theme!(Nord, "Nord", true, {
        bg_base: 0x2e3440, bg_deep: 0x272c36,
        bg_layer_01: 0x3b4252, bg_layer_02: 0x434c5e,
        bg_layer_03: 0x4c566a, bg_input: 0x242933,
        border_base: 0x434c5e, border_muted: 0x3a4150, border_strong: 0x5b667a,
        text_base: 0xeceff4, text_muted: 0xd8dee9, text_faint: 0xb6bcc7,
        accent: 0x88c0d0, accent_hover: 0x76adbd,
        text_accent: 0x88c0d0, on_accent: 0x1b222b,
        blue: 0x81a1c1, green: 0xa3be8c, red: 0xd07780, yellow: 0xebcb8b,
        purple: 0xb48ead, cyan: 0x88c0d0, orange: 0xd08770,
        danger_fg: 0xd07780, warning_fg: 0xebcb8b,
        success_fg: 0xa3be8c, info_fg: 0x88c0d0,
    })
}

fn gruvbox_dark() -> Theme {
    theme!(GruvboxDark, "Gruvbox Dark", true, {
        bg_base: 0x282828, bg_deep: 0x1d2021,
        bg_layer_01: 0x32302f, bg_layer_02: 0x3c3836,
        bg_layer_03: 0x504945, bg_input: 0x1d2021,
        border_base: 0x504945, border_muted: 0x3c3836, border_strong: 0x665c54,
        text_base: 0xfbf1c7, text_muted: 0xd5c4a1, text_faint: 0xafa286,
        accent: 0xfabd2f, accent_hover: 0xe8ad28,
        text_accent: 0xfabd2f, on_accent: 0x282828,
        blue: 0x83a598, green: 0xb8bb26, red: 0xfb4934, yellow: 0xfabd2f,
        purple: 0xd3869b, cyan: 0x8ec07c, orange: 0xfe8019,
        danger_fg: 0xfb4934, warning_fg: 0xfabd2f,
        success_fg: 0xb8bb26, info_fg: 0x83a598,
    })
}

fn github_light() -> Theme {
    theme!(GitHubLight, "GitHub Light", false, {
        bg_base: 0xffffff, bg_deep: 0xf6f8fa,
        bg_layer_01: 0xf6f8fa, bg_layer_02: 0xeef1f4,
        bg_layer_03: 0xe1e6eb, bg_input: 0xffffff,
        border_base: 0xd1d9e0, border_muted: 0xe1e6eb, border_strong: 0xafb8c1,
        text_base: 0x1f2328, text_muted: 0x59636e, text_faint: 0x616b75,
        accent: 0x0969da, accent_hover: 0x0550ae,
        text_accent: 0x0969da, on_accent: 0xffffff,
        blue: 0x0969da, green: 0x1a7f37, red: 0xcf222e, yellow: 0x9a6700,
        purple: 0x8250df, cyan: 0x1b7c83, orange: 0xbc4c00,
        danger_fg: 0xcf222e, warning_fg: 0x9a6700,
        success_fg: 0x1a7f37, info_fg: 0x0969da,
    })
}

fn catppuccin_latte() -> Theme {
    theme!(CatppuccinLatte, "Catppuccin Latte", false, {
        bg_base: 0xeff1f5, bg_deep: 0xe6e9ef,
        bg_layer_01: 0xffffff, bg_layer_02: 0xdce0e8,
        bg_layer_03: 0xccd0da, bg_input: 0xffffff,
        border_base: 0xbcc0cc, border_muted: 0xd0d4de, border_strong: 0x9ca0b0,
        text_base: 0x4c4f69, text_muted: 0x565970, text_faint: 0x5f6279,
        accent: 0x1e66f5, accent_hover: 0x1a5bdd,
        text_accent: 0x1e66f5, on_accent: 0xffffff,
        blue: 0x1e66f5, green: 0x40a02b, red: 0xd20f39, yellow: 0xdf8e1d,
        purple: 0x8839ef, cyan: 0x179299, orange: 0xfe640b,
        danger_fg: 0xd20f39, warning_fg: 0xb06a00,
        success_fg: 0x2a8a1f, info_fg: 0x179299,
    })
}

fn solarized_light() -> Theme {
    theme!(SolarizedLight, "Solarized Light", false, {
        bg_base: 0xfdf6e3, bg_deep: 0xeee8d5,
        bg_layer_01: 0xf7f1de, bg_layer_02: 0xeee8d5,
        bg_layer_03: 0xe4ddc8, bg_input: 0xfffaf0,
        border_base: 0xd8d0b9, border_muted: 0xe6dfc9, border_strong: 0xc0b79d,
        text_base: 0x073642, text_muted: 0x4f656b, text_faint: 0x556a70,
        accent: 0x268bd2, accent_hover: 0x1f78b8,
        text_accent: 0x1c7ac0, on_accent: 0xffffff,
        blue: 0x268bd2, green: 0x859900, red: 0xdc322f, yellow: 0xb58900,
        purple: 0x6c71c4, cyan: 0x2aa198, orange: 0xcb4b16,
        danger_fg: 0xdc322f, warning_fg: 0xb58900,
        success_fg: 0x727c00, info_fg: 0x2aa198,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Direction, RiskSeverity};

    #[test]
    fn all_themes_have_unique_keys_and_roundtrip() {
        assert_eq!(ThemeId::ALL.len(), 8);
        for id in ThemeId::ALL {
            assert_eq!(ThemeId::from_key(id.key()), Some(id));
            let theme = id.theme();
            assert_eq!(theme.id, id);
            assert!(!theme.name.is_empty());
        }
    }

    #[test]
    fn both_dark_and_light_themes_are_available() {
        let dark = ThemeId::ALL.iter().filter(|id| id.theme().dark).count();
        let light = ThemeId::ALL.iter().filter(|id| !id.theme().dark).count();
        assert!(dark >= 3);
        assert!(light >= 2);
    }

    #[test]
    fn default_theme_is_one_dark_pro() {
        let theme = ThemeId::default().theme();
        assert_eq!(theme.id, ThemeId::OneDarkPro);
        assert_eq!(theme.bg_base, 0x282c34);
        assert_eq!(theme.accent, 0x528bff);
    }

    #[test]
    fn state_style_and_directions_use_palette_colours() {
        let theme = ThemeId::OneDarkPro.theme();
        let (bg, border, fg) = theme.state_style(RiskSeverity::High);
        assert_eq!(fg, theme.danger_fg);
        assert_ne!(bg, border);
        let colors: Vec<u32> = Direction::ALL
            .into_iter()
            .map(|direction| theme.direction_color(direction))
            .collect();
        for (index, color) in colors.iter().enumerate() {
            assert!(!colors[..index].contains(color));
        }
    }

    #[test]
    fn secondary_text_is_readable_on_all_surfaces() {
        let luminance = |value: u32| {
            let channel = |shift: u32| {
                let raw = ((value >> shift) & 0xff) as f32 / 255.0;
                if raw <= 0.04045 {
                    raw / 12.92
                } else {
                    ((raw + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        };
        let contrast = |a: u32, b: u32| {
            let (l1, l2) = {
                let (l1, l2) = (luminance(a), luminance(b));
                if l1 >= l2 { (l1, l2) } else { (l2, l1) }
            };
            (l1 + 0.05) / (l2 + 0.05)
        };
        for id in ThemeId::ALL {
            let theme = id.theme();
            for surface in [theme.bg_base, theme.bg_layer_01, theme.bg_layer_02] {
                let ratio = contrast(theme.text_faint, surface);
                assert!(
                    ratio >= 4.5,
                    "{}: text_faint contrast {ratio:.2} is too low",
                    theme.name
                );
            }
        }
    }

    #[test]
    fn light_theme_has_dark_text_on_light_background() {
        let theme = ThemeId::GitHubLight.theme();
        assert!(!theme.dark);
        let luminance = |value: u32| {
            0.2126 * ((value >> 16) & 0xff) as f32
                + 0.7152 * ((value >> 8) & 0xff) as f32
                + 0.0722 * (value & 0xff) as f32
        };
        assert!(luminance(theme.bg_base) > 200.0);
        assert!(luminance(theme.text_base) < 80.0);
    }
}
