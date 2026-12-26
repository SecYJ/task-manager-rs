//! What the user chose, kept in `%LOCALAPPDATA%\TaskManager\settings.txt`.

use std::time::Duration;

use crate::{i18n::Language, sys, ui::Tab};

#[derive(Clone, PartialEq)]
pub struct Settings {
    pub language: Language,
    pub translate_names: bool,
    pub speed: Speed,
    pub always_on_top: bool,
    /// `None` opens the tab that was open last.
    pub start_tab: Option<Tab>,
    pub last_tab: Tab,
    /// Left, top, width and height of the window.
    pub window: Option<[f32; 4]>,
    pub maximized: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    High,
    Normal,
    Low,
    Paused,
}

impl Speed {
    pub const ALL: [(Self, &'static str); 4] = [(Self::High, "High"), (Self::Normal, "Normal"), (Self::Low, "Low"), (Self::Paused, "Paused")];

    /// The same pace as the Windows Task Manager.
    pub fn interval(self) -> Option<Duration> {
        match self {
            Self::High => Some(Duration::from_millis(500)),
            Self::Normal => Some(Duration::from_secs(1)),
            Self::Low => Some(Duration::from_secs(4)),
            Self::Paused => None,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::of_windows(),
            translate_names: false,
            speed: Speed::Normal,
            always_on_top: false,
            start_tab: Some(Tab::Processes),
            last_tab: Tab::Processes,
            window: None,
            maximized: false,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let text = sys::data_dir().and_then(|d| std::fs::read_to_string(d.join("settings.txt")).ok());
        Self::parse(&text.unwrap_or_default())
    }

    fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let on = value == "on";
            match key {
                "language" => settings.language = if value == "zh" { Language::Chinese } else { Language::English },
                "translate_names" => settings.translate_names = on,
                "speed" => settings.speed = Speed::ALL.iter().find(|(_, n)| *n == value).map_or(Speed::Normal, |s| s.0),
                "always_on_top" => settings.always_on_top = on,
                "start_tab" => settings.start_tab = Tab::from_name(value),
                "last_tab" => settings.last_tab = Tab::from_name(value).unwrap_or(Tab::Processes),
                "maximized" => settings.maximized = on,
                "window" => {
                    let numbers: Vec<f32> = value.split(' ').filter_map(|n| n.parse().ok()).collect();
                    settings.window = numbers.try_into().ok();
                }
                _ => {}
            }
        }
        settings
    }

    fn to_text(&self) -> String {
        let on = |value| if value { "on" } else { "off" };
        let speed = Speed::ALL.iter().find(|s| s.0 == self.speed).unwrap().1;
        let window = self.window.map(|w| w.map(|n| n.to_string()).join(" ")).unwrap_or_default();
        [
            ("language", if self.language == Language::Chinese { "zh" } else { "en" }),
            ("translate_names", on(self.translate_names)),
            ("speed", speed),
            ("always_on_top", on(self.always_on_top)),
            ("start_tab", self.start_tab.map_or("last", |t| t.name())),
            ("last_tab", self.last_tab.name()),
            ("window", window.as_str()),
            ("maximized", on(self.maximized)),
        ]
        .map(|(key, value)| format!("{key}={value}\n"))
        .concat()
    }

    pub fn save(&self) {
        if let Some(dir) = sys::data_dir() {
            std::fs::write(dir.join("settings.txt"), self.to_text()).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let settings = Settings {
            language: Language::Chinese,
            translate_names: true,
            speed: Speed::Low,
            always_on_top: true,
            start_tab: None,
            last_tab: Tab::Services,
            window: Some([-8.0, 10.5, 1200.0, 760.0]),
            maximized: true,
        };
        assert!(Settings::parse(&settings.to_text()) == settings);
    }
}
