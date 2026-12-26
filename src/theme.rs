//! Colours and fonts of the approved design (design/ui.css).

use gpui::{Font, FontFallbacks, FontFeatures, FontWeight, Hsla, Pixels, Rgba, px, rgb};

pub const PAGE: u32 = 0x000000;
pub const BG: u32 = 0x0a0a0a;
pub const RAISED: u32 = 0x141414;
pub const HOVER: u32 = 0x1c1c1c;
pub const PRESSED: u32 = 0x2a2a2a;
pub const LINE: u32 = 0x1f1f1f;
pub const EDGE: u32 = 0x2e2e2e;
pub const TEXT: u32 = 0xededed;
pub const TEXT_2: u32 = 0xa1a1a1;
pub const TEXT_3: u32 = 0x6f6f6f;
pub const RED: u32 = 0xe5484d;

pub const CPU: u32 = 0x338ced;
pub const MEMORY: u32 = 0xe76624;
pub const DISK: u32 = 0x00a888;
pub const NETWORK: u32 = 0xd28e05;
pub const GPU: u32 = 0xe24d8b;

pub fn alpha(color: u32, alpha: f32) -> Hsla {
    Rgba { a: alpha, ..rgb(color) }.into()
}

pub fn ui_font() -> Font {
    Font { family: "Geist".into(), features: FontFeatures::default(), fallbacks: Some(fallbacks()), weight: FontWeight::NORMAL, style: Default::default() }
}

fn fallbacks() -> FontFallbacks {
    FontFallbacks::from_fonts(vec!["Microsoft YaHei UI".into(), "Segoe UI".into()])
}

/// Digits of equal width, so numbers do not dance when they change.
pub fn tabular() -> FontFeatures {
    static FEATURES: std::sync::LazyLock<FontFeatures> = std::sync::LazyLock::new(|| FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])));
    FEATURES.clone()
}

pub const MONO: &str = "Geist Mono";

pub const SIDEBAR: Pixels = px(212.);
pub const NARROW_SIDEBAR: Pixels = px(56.);
pub const HEADER: Pixels = px(52.);
