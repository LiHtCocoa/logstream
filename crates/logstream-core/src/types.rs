use serde::{Deserialize, Serialize};

/// Monotonically increasing logical line identifier, globally unique and never reused.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
pub struct LineId(pub u64);

impl LineId {
    pub const ZERO: Self = Self(0);

    #[inline]
    pub fn as_u64(self) -> u64 {
        self.0
    }

    #[inline]
    pub fn saturating_add(self, delta: u64) -> Self {
        Self(self.0.saturating_add(delta))
    }

    #[inline]
    pub fn saturating_sub(self, delta: u64) -> Self {
        Self(self.0.saturating_sub(delta))
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
pub struct DeviceId(pub String);

#[derive(Debug, Clone, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct ArchiveId(pub String);

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: DeviceId,
    pub display_name: String,
    pub transport: DeviceTransport,
    pub online: bool,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub enum DeviceTransport {
    MockGenerator,
    ProcessStream,
    Adb,
    Hdc,
    Serial,
}

impl DeviceTransport {
    pub fn label(&self) -> &'static str {
        match self {
            Self::MockGenerator => "MOCK",
            Self::ProcessStream => "PROC",
            Self::Adb => "ADB",
            Self::Hdc => "HDC",
            Self::Serial => "SERIAL",
        }
    }
}

/// Mutually exclusive viewport anchor: follow tail vs. pinned inspection.
#[derive(Debug, Copy, Clone, PartialEq)]
pub enum ViewportAnchor {
    /// Always pinned to the latest line; incoming lines slide in and glow.
    FollowTail,
    /// Locked to a logical line + fine pixel offset while high-frequency logs stream in.
    Pinned {
        anchor_line: LineId,
        offset_px: f32,
        /// Lines arrived since pinning that the user hasn't scrolled down to see.
        unseen_new_lines: u64,
    },
}

/// Capture & recording lifecycle: eliminates illegal states such as recording without a device.
#[derive(Debug, Clone, PartialEq)]
pub enum CaptureSession {
    Idle,
    Active {
        device_id: DeviceId,
        mode: CaptureMode,
    },
}

impl CaptureSession {
    pub fn active_device_id(&self) -> Option<&DeviceId> {
        match self {
            Self::Idle => None,
            Self::Active { device_id, .. } => Some(device_id),
        }
    }

    pub fn is_recording(&self) -> bool {
        matches!(
            self,
            Self::Active {
                mode: CaptureMode::Recording { .. },
                ..
            }
        )
    }

    pub fn recording_archive_id(&self) -> Option<&ArchiveId> {
        match self {
            Self::Active {
                mode: CaptureMode::Recording { archive_id, .. },
                ..
            } => Some(archive_id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CaptureMode {
    /// Writes only to the bounded in-memory ring buffer (default 50,000 lines).
    PreviewOnly,
    /// Writes to both the ring buffer and a Tee Zstd streaming archive.
    Recording {
        archive_id: ArchiveId,
        started_at_ms: u64,
        written_lines: u64,
        raw_bytes: u64,
        compressed_bytes: u64,
    },
}

/// Archive metadata stored uncompressed (`Stored`) inside `<archive_id>.lsarc`.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ArchiveMeta {
    pub schema_version: u32,
    pub id: ArchiveId,
    #[serde(default)]
    pub title: Option<String>,
    pub device_id: DeviceId,
    pub device_name: String,
    pub created_at_ms: u64,
    pub line_count: u64,
    pub raw_bytes: u64,
    pub compressed_bytes: u64,
    pub kind: ArchiveKind,
    pub tags: Vec<String>,
}

impl ArchiveMeta {
    pub const SCHEMA_VERSION: u32 = 1;

    pub fn display_title(&self) -> &str {
        self.title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or(&self.id.0)
    }

    pub fn compression_ratio(&self) -> f64 {
        if self.compressed_bytes == 0 {
            1.0
        } else {
            self.raw_bytes as f64 / self.compressed_bytes as f64
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub enum ArchiveKind {
    PreviewSlice { max_lines: usize },
    FullRecording { duration_ms: u64 },
}

/// Regex rainbow highlight rule.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct HighlightRule {
    pub id: String,
    pub name: String,
    pub pattern: String,
    pub enabled: bool,
    /// Lower value means higher priority when resolving overlapping spans.
    pub priority: u8,
    pub color_mode: RainbowColorMode,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub enum RainbowColorMode {
    /// Fixed hue in degrees [0, 360) (e.g. ERROR -> red, WARN -> amber).
    FixedHue { hue_deg: u16 },
    /// Deterministic FNV-1a hash of matched substring mapped onto OKLCH hue ring.
    HashMatchedText,
    /// Distinct hue per capture group index.
    CaptureGroupRainbow,
}

/// Active view route.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum ActiveView {
    LiveStream,
    ArchiveLibrary,
    ArchiveViewer { archive_id: ArchiveId },
}

/// Display filter mode for highlight rules.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub enum FilterMode {
    /// Show all lines, colorize visible matches only.
    ColorizeOnly,
    /// Show only lines matching at least one enabled rule via background FilterIndex.
    MatchedOnly,
}

/// Archive library filter tab.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum ArchiveFilter {
    All,
    FullRecordingOnly,
    PreviewSliceOnly,
}

/// Pure sRGB color representation in `[0.0, 1.0]` independent of GPUI types.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct RgbaColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl RgbaColor {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub fn to_u32_rgb(self) -> u32 {
        let r = (self.r.clamp(0.0, 1.0) * 255.0).round() as u32;
        let g = (self.g.clamp(0.0, 1.0) * 255.0).round() as u32;
        let b = (self.b.clamp(0.0, 1.0) * 255.0).round() as u32;
        (r << 16) | (g << 8) | b
    }
}

/// Live streaming throughput and backpressure metrics.
#[derive(Debug, Copy, Clone, Default, PartialEq)]
pub struct StreamMetrics {
    pub lines_per_sec: f64,
    pub buffered_lines: usize,
    pub max_lines: usize,
    pub dropped_recording_batches: u64,
}

/// Persisted application configuration.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    pub max_preview_lines: usize,
    pub auto_persist_preview_on_disconnect: bool,
    pub external_editor_command: Option<String>,
    pub default_highlight_rules: Vec<HighlightRule>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            max_preview_lines: 50_000,
            auto_persist_preview_on_disconnect: false,
            external_editor_command: None,
            default_highlight_rules: default_rules(),
        }
    }
}

/// Curated out-of-the-box rainbow highlight rules demonstrating all three color modes.
pub fn default_rules() -> Vec<HighlightRule> {
    vec![
        HighlightRule {
            id: "rule-error".to_string(),
            name: "ERROR / FATAL".to_string(),
            pattern: r"\b(ERROR|FATAL|PANIC|CRITICAL)\b".to_string(),
            enabled: true,
            priority: 1,
            color_mode: RainbowColorMode::FixedHue { hue_deg: 24 },
        },
        HighlightRule {
            id: "rule-warn".to_string(),
            name: "WARN".to_string(),
            pattern: r"\b(WARN|WARNING)\b".to_string(),
            enabled: true,
            priority: 2,
            color_mode: RainbowColorMode::FixedHue { hue_deg: 82 },
        },
        HighlightRule {
            id: "rule-req-id".to_string(),
            name: "Request / Trace ID".to_string(),
            pattern: r"\b(?:req|trace|span)_id=[A-Za-z0-9_-]+".to_string(),
            enabled: true,
            priority: 3,
            color_mode: RainbowColorMode::HashMatchedText,
        },
        HighlightRule {
            id: "rule-module".to_string(),
            name: "Module Tag".to_string(),
            pattern: r"\[[A-Za-z0-9_.:/-]+\]".to_string(),
            enabled: true,
            priority: 4,
            color_mode: RainbowColorMode::HashMatchedText,
        },
        HighlightRule {
            id: "rule-kv".to_string(),
            name: "Key=Value Pairs".to_string(),
            pattern: r"\b(latency_ms|status|uid)=([A-Za-z0-9_.-]+)".to_string(),
            enabled: true,
            priority: 5,
            color_mode: RainbowColorMode::CaptureGroupRainbow,
        },
    ]
}

/// Vertical bucket density counts for the scrollbar activity / error minimap.
#[derive(Debug, Copy, Clone, Default, Eq, PartialEq)]
pub struct DensityBucket {
    pub error_count: u16,
    pub warn_count: u16,
    pub match_count: u16,
}
