pub mod glow;
pub mod highlight;
pub mod state;
pub mod types;

pub use glow::{compute_glow_alpha, compute_tail_slide_offset_px, GLOW_DURATION_MS};
pub use highlight::{
    color_for_rule_match, fnv1a_64, oklch_to_rgba, resolve_highlight_spans, RawSpan, ResolvedSpan,
};
pub use state::{reduce, Action, AppState, DeviceSessionState, Effect};
pub use types::{
    ActiveView, AppConfig, ArchiveFilter, ArchiveId, ArchiveKind, ArchiveMeta, CaptureMode,
    CaptureSession, DensityBucket, DeviceId, DeviceInfo, DeviceTransport, FilterMode, HighlightRule, LineId,
    RainbowColorMode, RgbaColor, StreamMetrics, ViewportAnchor,
};
