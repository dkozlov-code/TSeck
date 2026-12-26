//! Embedded UI assets (SVG icons) for the GPUI application.
//!
//! Assets are compiled into the binary so the macOS `.app` bundle and the
//! release archives work from any working directory without extra files.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

const ICONS: &[(&str, &[u8])] = &[
    (
        "icons/dashboard.svg",
        include_bytes!("../assets/icons/dashboard.svg"),
    ),
    (
        "icons/documents.svg",
        include_bytes!("../assets/icons/documents.svg"),
    ),
    ("icons/qa.svg", include_bytes!("../assets/icons/qa.svg")),
    ("icons/team.svg", include_bytes!("../assets/icons/team.svg")),
    (
        "icons/report.svg",
        include_bytes!("../assets/icons/report.svg"),
    ),
    (
        "icons/settings.svg",
        include_bytes!("../assets/icons/settings.svg"),
    ),
    (
        "icons/panel-close.svg",
        include_bytes!("../assets/icons/panel-close.svg"),
    ),
    (
        "icons/panel-open.svg",
        include_bytes!("../assets/icons/panel-open.svg"),
    ),
    (
        "icons/check.svg",
        include_bytes!("../assets/icons/check.svg"),
    ),
    (
        "icons/chevron-down.svg",
        include_bytes!("../assets/icons/chevron-down.svg"),
    ),
    (
        "icons/chevron-up.svg",
        include_bytes!("../assets/icons/chevron-up.svg"),
    ),
    (
        "icons/spinner.svg",
        include_bytes!("../assets/icons/spinner.svg"),
    ),
    (
        "icons/open-window.svg",
        include_bytes!("../assets/icons/open-window.svg"),
    ),
    (
        "icons/close.svg",
        include_bytes!("../assets/icons/close.svg"),
    ),
    (
        "icons/resize.svg",
        include_bytes!("../assets/icons/resize.svg"),
    ),
    ("icons/pdf.svg", include_bytes!("../assets/icons/pdf.svg")),
    ("icons/chat.svg", include_bytes!("../assets/icons/chat.svg")),
    ("icons/drag.svg", include_bytes!("../assets/icons/drag.svg")),
];

/// Bundled assets; only the static SVG icon set is currently shipped.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, data)| Cow::Borrowed(*data)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect())
    }
}
