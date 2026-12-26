//! Fonts and icons that are built into the exe.

use std::borrow::Cow;

use gpui::{App, AssetSource, Result, SharedString};

pub struct Assets;

macro_rules! icons {
    ($($name:literal)*) => {
        fn find(path: &str) -> Option<&'static [u8]> {
            match path {
                $($name => Some(include_bytes!(concat!("../assets/icons/", $name, ".svg"))),)*
                _ => None,
            }
        }
    };
}

icons! {
    "activity" "app-window" "arrow-down" "arrow-left" "arrow-right" "arrow-up" "blocks" "check"
    "chevron-down" "chevron-right" "circle-x" "circuit-board" "clipboard" "cog"
    "command" "copy" "corner-down-left" "cpu" "ethernet-port" "external-link"
    "eye" "file-text" "folder-open" "globe" "hard-drive" "history"
    "info" "keyboard" "languages" "layout-list" "leaf" "list-tree"
    "list-x" "lock" "log-out" "maximize-2" "memory-stick" "minus"
    "monitor" "moon" "network" "pause" "pin" "play"
    "plus" "refresh-cw" "rocket" "rotate-ccw" "search" "settings"
    "shield" "shield-check" "square" "square-terminal" "table-properties" "trash-2"
    "triangle-alert" "unplug" "user" "users" "volume-2" "wifi"
    "x"
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(find(path).map(Cow::Borrowed))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn load_fonts(cx: &App) {
    let fonts: [&'static [u8]; 4] = [
        include_bytes!("../assets/fonts/Geist-Regular.ttf"),
        include_bytes!("../assets/fonts/Geist-Medium.ttf"),
        include_bytes!("../assets/fonts/Geist-SemiBold.ttf"),
        include_bytes!("../assets/fonts/GeistMono-Regular.ttf"),
    ];
    let result = cx.text_system().add_fonts(fonts.map(Cow::Borrowed).to_vec());
    debug_assert!(result.is_ok(), "{result:?}");
}
