//! Fonts and icons compiled into the binary, so it runs from any folder.
use anyhow::Result;
use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[
            $(($name, include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*
        ];
    };
}
icons!(
    "affogato-glyph",
    "alarm-clock",
    "archive",
    "archive-restore",
    "art-board",
    "art-inbox",
    "art-week",
    "book-open",
    "calendar-clock",
    "calendar-plus",
    "calendar-range",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "clipboard-check",
    "clock-3",
    "copy",
    "ellipsis",
    "file-text",
    "flag",
    "flag-off",
    "git-merge",
    "history",
    "hourglass",
    "inbox",
    "layers",
    "loader-circle",
    "mail",
    "minus",
    "panel-right-close",
    "panel-right-open",
    "pause",
    "pencil",
    "pin",
    "pin-off",
    "play",
    "plus",
    "repeat",
    "search",
    "settings-2",
    "skip-forward",
    "square",
    "sun",
    "tag",
    "trash-2",
    "user-round",
    "waypoints",
    "x",
);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }
    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| (*name).into()).collect())
    }
}

pub fn fonts() -> Vec<Cow<'static, [u8]>> {
    macro_rules! font {
        ($name:literal) => {
            Cow::Borrowed(include_bytes!(concat!("../assets/fonts/", $name, ".ttf")).as_slice())
        };
    }
    vec![
        font!("Geist-Regular"),
        font!("Geist-Medium"),
        font!("Geist-SemiBold"),
        font!("GeistMono-Regular"),
    ]
}
