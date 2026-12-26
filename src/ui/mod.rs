//! The window and its pages.

mod chart;
mod details;
mod dialogs;
mod history;
mod input;
mod menu;
mod palette;
mod performance;
mod processes;
mod root;
mod series;
mod services;
mod settings;
mod startup;
mod table;
mod target;
mod users;
mod widgets;

pub use root::{Root, bind_keys};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Processes,
    Performance,
    History,
    Startup,
    Users,
    Details,
    Services,
    Settings,
}

impl Tab {
    /// In the order of Ctrl+1 to Ctrl+7. Ctrl+9 opens the last one.
    pub const MAIN: [Self; 7] = [Self::Processes, Self::Performance, Self::History, Self::Startup, Self::Users, Self::Details, Self::Services];

    pub fn name(self) -> &'static str {
        match self {
            Self::Processes => "Processes",
            Self::Performance => "Performance",
            Self::History => "App history",
            Self::Startup => "Startup",
            Self::Users => "Users",
            Self::Details => "Details",
            Self::Services => "Services",
            Self::Settings => "Settings",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::MAIN.into_iter().find(|t| t.name() == name)
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Processes => "layout-list",
            Self::Performance => "activity",
            Self::History => "history",
            Self::Startup => "rocket",
            Self::Users => "users",
            Self::Details => "table-properties",
            Self::Services => "blocks",
            Self::Settings => "settings",
        }
    }
}
