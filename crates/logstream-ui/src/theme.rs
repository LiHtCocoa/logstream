use gpui::{rgb, Hsla, Rgba};

/// Fixed row height in pixels for GPUI `uniform_list` O(1) offset calculation.
pub const ROW_HEIGHT_PX: f32 = 22.0;

/// Peak alpha for freshly arrived log row glow animation.
pub const GLOW_PEAK_ALPHA: f32 = 0.28;

/// Alpha threshold below which glow is considered finished (stops requesting frames).
pub const GLOW_CUTOFF_ALPHA: f32 = 0.005;

pub fn bg_app() -> Hsla {
    rgb(0x0F1117).into()
}

pub fn bg_sidebar() -> Hsla {
    rgb(0x141720).into()
}

pub fn bg_toolbar() -> Hsla {
    rgb(0x161A24).into()
}

pub fn bg_surface() -> Hsla {
    rgb(0x1C212E).into()
}

pub fn bg_elevated() -> Hsla {
    rgb(0x23293A).into()
}

pub fn bg_row_selected() -> Hsla {
    rgb(0x22304A).into()
}

pub fn bg_row_hover() -> Hsla {
    rgb(0x191F2C).into()
}

pub fn border_subtle() -> Hsla {
    rgb(0x262D3F).into()
}

pub fn border_strong() -> Hsla {
    rgb(0x364159).into()
}

pub fn text_primary() -> Hsla {
    rgb(0xE6EAF2).into()
}

pub fn text_secondary() -> Hsla {
    rgb(0x9BA6BC).into()
}

pub fn text_muted() -> Hsla {
    rgb(0x64708A).into()
}

pub fn accent_blue() -> Hsla {
    rgb(0x4C8DFF).into()
}

pub fn accent_green() -> Hsla {
    rgb(0x3ECF8E).into()
}

pub fn accent_red() -> Hsla {
    rgb(0xF25F5C).into()
}

pub fn accent_amber() -> Hsla {
    rgb(0xF5B74F).into()
}

pub fn accent_purple() -> Hsla {
    rgb(0xA78BFA).into()
}

pub fn glow_overlay(alpha: f32) -> Hsla {
    Rgba {
        r: 0.28,
        g: 0.62,
        b: 1.0,
        a: alpha.clamp(0.0, 1.0),
    }
    .into()
}
