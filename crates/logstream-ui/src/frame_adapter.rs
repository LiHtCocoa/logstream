use gpui::{Hsla, Rgba, Window};
use logstream_core::RgbaColor;

/// Thin adapter isolating GPUI's on-demand frame scheduling API.
///
/// Called ONLY when at least one visible log row is actively decaying its glow
/// or sliding in, allowing the UI render loop to sleep at ~0% CPU when idle.
#[inline]
pub fn request_next_frame(window: &mut Window) {
    window.request_animation_frame();
}

/// Converts pure domain `RgbaColor` into GPUI `Hsla`.
#[inline]
pub fn rgba_to_hsla(c: RgbaColor) -> Hsla {
    Rgba {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
    .into()
}
