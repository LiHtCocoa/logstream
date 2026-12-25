use gpui::{Hsla, Svg, prelude::*, px, svg};

/// Cohesive 16×16 geometric vector icons matching LogStream's dark developer UI.
///
/// Rendered via GPUI's native `svg().data(...)` alpha-mask pipeline with automatic
/// GPU atlas caching and dynamic `text_color(...)` tinting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Activity,
    Archive,
    ArrowDown,
    ArrowLeft,
    ChevronDown,
    ChevronUp,
    Close,
    Copy,
    ExternalLink,
    Eye,
    FolderOpen,
    PanelLeftClose,
    PanelLeftOpen,
    Record,
    Refresh,
    Save,
    Stop,
    Trash,
}

impl Icon {
    pub const ALL: [Icon; 18] = [
        Icon::Activity,
        Icon::Archive,
        Icon::ArrowDown,
        Icon::ArrowLeft,
        Icon::ChevronDown,
        Icon::ChevronUp,
        Icon::Close,
        Icon::Copy,
        Icon::ExternalLink,
        Icon::Eye,
        Icon::FolderOpen,
        Icon::PanelLeftClose,
        Icon::PanelLeftOpen,
        Icon::Record,
        Icon::Refresh,
        Icon::Save,
        Icon::Stop,
        Icon::Trash,
    ];

    pub const fn svg_bytes(self) -> &'static [u8] {
        match self {
            // Live stream pulse waveform
            Icon::Activity => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M1.5 8.5H4L5.8 3.5L9.2 12.5L11.2 8.5H14.5"/></svg>"##,
            // Archive box
            Icon::Archive => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="1.75" y="2.25" width="12.5" height="3.25" rx="0.8"/><path d="M2.75 5.5V12.5C2.75 13.19 3.31 13.75 4 13.75H12C12.69 13.75 13.25 13.19 13.25 12.5V5.5"/><path d="M6.25 8.75H9.75"/></svg>"##,
            // Downward jump-to-tail arrow
            Icon::ArrowDown => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M8 2.75V13.25"/><path d="M4 9.25L8 13.25L12 9.25"/></svg>"##,
            // Back arrow
            Icon::ArrowLeft => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M13 8H3.25"/><path d="M7 4L3 8L7 12"/></svg>"##,
            // Search next chevron
            Icon::ChevronDown => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M4 6L8 10L12 6"/></svg>"##,
            // Search prev chevron
            Icon::ChevronUp => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10L8 6L12 10"/></svg>"##,
            // Crisp close X
            Icon::Close => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.6" stroke-linecap="round"><path d="M4.25 4.25L11.75 11.75"/><path d="M11.75 4.25L4.25 11.75"/></svg>"##,
            // Copy path / text (overlapping rounded sheets)
            Icon::Copy => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"><rect x="5.5" y="5.5" width="8.25" height="8.25" rx="1.5"/><path d="M3.75 10.5H3.5C2.81 10.5 2.25 9.94 2.25 9.25V3.5C2.25 2.81 2.81 2.25 3.5 2.25H9.25C9.94 2.25 10.5 2.81 10.5 3.5V3.75"/></svg>"##,
            // Open in external editor
            Icon::ExternalLink => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"><path d="M9.5 2.25H13.75V6.5"/><path d="M7.5 8.5L13.5 2.5"/><path d="M12.25 9.5V12.25C12.25 13.08 11.58 13.75 10.75 13.75H3.75C2.92 13.75 2.25 13.08 2.25 12.25V5.25C2.25 4.42 2.92 3.75 3.75 3.75H6.5"/></svg>"##,
            // View in-app (eye)
            Icon::Eye => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"><path d="M1.5 8C2.85 5.25 5.2 3.75 8 3.75C10.8 3.75 13.15 5.25 14.5 8C13.15 10.75 10.8 12.25 8 12.25C5.2 12.25 2.85 10.75 1.5 8Z"/><circle cx="8" cy="8" r="2"/></svg>"##,
            // Reveal in folder
            Icon::FolderOpen => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"><path d="M1.75 4.25C1.75 3.56 2.31 3 3 3H6.1L7.6 4.75H13C13.69 4.75 14.25 5.31 14.25 6V11.75C14.25 12.44 13.69 13 13 13H3C2.31 13 1.75 12.44 1.75 11.75V4.25Z"/></svg>"##,
            // Collapse sidebar panel
            Icon::PanelLeftClose => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"><rect x="1.75" y="2.25" width="12.5" height="11.5" rx="1.5"/><path d="M5.75 2.5V13.5"/><path d="M10.75 6L8.75 8L10.75 10"/></svg>"##,
            // Expand sidebar panel
            Icon::PanelLeftOpen => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"><rect x="1.75" y="2.25" width="12.5" height="11.5" rx="1.5"/><path d="M5.75 2.5V13.5"/><path d="M8.75 6L10.75 8L8.75 10"/></svg>"##,
            // Record (ring + filled inner dot)
            Icon::Record => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none"><circle cx="8" cy="8" r="5.75" stroke="#000000" stroke-width="1.45"/><circle cx="8" cy="8" r="2.75" fill="#000000"/></svg>"##,
            // Refresh circular arrow
            Icon::Refresh => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"><path d="M13.5 8A5.5 5.5 0 1 1 11.89 4.11L13.75 5.75"/><path d="M13.75 2.5V5.75H10.5"/></svg>"##,
            // Save preview slice
            Icon::Save => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"><path d="M3 2.25H11L13.75 5V12.5C13.75 13.19 13.19 13.75 12.5 13.75H3.5C2.81 13.75 2.25 13.19 2.25 12.5V3.5C2.25 2.81 2.81 2.25 3.5 2.25Z"/><path d="M5.25 2.25V5.75H10.25V2.25"/><rect x="4.75" y="9" width="6.5" height="4.75" rx="0.5"/></svg>"##,
            // Stop (rounded solid square)
            Icon::Stop => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#000000"><rect x="3.5" y="3.5" width="9" height="9" rx="1.6"/></svg>"##,
            // Delete trash bin
            Icon::Trash => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 4.25H13.5"/><path d="M6 4.25V2.75C6 2.34 6.34 2 6.75 2H9.25C9.66 2 10 2.34 10 2.75V4.25"/><path d="M3.75 4.25L4.4 12.6C4.46 13.25 5 13.75 5.65 13.75H10.35C11 13.75 11.54 13.25 11.6 12.6L12.25 4.25"/><path d="M6.5 7V11"/><path d="M9.5 7V11"/></svg>"##,
        }
    }
}

/// Builds a crisp GPUI vector `Svg` element tinted with `color` at `size_px` × `size_px`.
pub fn icon(kind: Icon, size_px: f32, color: Hsla) -> Svg {
    svg()
        .data(kind.svg_bytes())
        .size(px(size_px))
        .flex_shrink_0()
        .text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_svg_icons_are_well_formed_16x16_vectors() {
        for kind in Icon::ALL {
            let s = std::str::from_utf8(kind.svg_bytes()).expect("valid utf-8 svg");
            assert!(
                s.starts_with("<svg ") && s.ends_with("</svg>"),
                "icon {kind:?} must wrap in <svg>...</svg>"
            );
            assert!(
                s.contains(r#"viewBox="0 0 16 16""#),
                "icon {kind:?} must use 16x16 viewBox"
            );
        }
    }
}
