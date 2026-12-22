use crate::types::{RainbowColorMode, RgbaColor};
use std::ops::Range;

/// Raw match span produced by regex matching before overlap resolution.
#[derive(Debug, Clone, PartialEq)]
pub struct RawSpan {
    pub range: Range<usize>,
    pub priority: u8,
    pub color: RgbaColor,
    pub rule_id: String,
    pub bold: bool,
}

/// Resolved, strictly sorted, non-overlapping span guaranteed to align on valid UTF-8 boundaries.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSpan {
    pub range: Range<usize>,
    pub color: RgbaColor,
    pub rule_id: String,
    pub bold: bool,
}

/// Deterministic 64-bit FNV-1a hash for mapping matched tokens to rainbow hues.
#[inline]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;
    let mut hash = FNV_OFFSET_BASIS;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Converts perceptual OKLCH `(l, c, h_deg)` to sRGB `RgbaColor` with `a = 1.0`.
///
/// Recommended presets:
/// - Dark theme: `L = 0.78, C = 0.14`
/// - Light theme: `L = 0.52, C = 0.16`
pub fn oklch_to_rgba(l: f32, c: f32, h_deg: f32) -> RgbaColor {
    let h_rad = h_deg.rem_euclid(360.0).to_radians();
    let a_ok = c * h_rad.cos();
    let b_ok = c * h_rad.sin();

    // OKLab -> LMS (cube root)
    let l_ = l + 0.396_337_78 * a_ok + 0.215_803_76 * b_ok;
    let m_ = l - 0.105_561_35 * a_ok - 0.063_854_17 * b_ok;
    let s_ = l - 0.089_484_18 * a_ok - 1.291_485_5 * b_ok;

    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;

    // LMS -> linear sRGB
    let r_lin = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let g_lin = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
    let b_lin = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;

    RgbaColor::new(
        linear_to_srgb(r_lin),
        linear_to_srgb(g_lin),
        linear_to_srgb(b_lin),
        1.0,
    )
}

#[inline]
fn linear_to_srgb(x: f32) -> f32 {
    let clamped = x.clamp(0.0, 1.0);
    if clamped <= 0.003_130_8 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    }
}

/// Computes a deterministic rainbow color for a matched text slice under a rule's color mode.
pub fn color_for_rule_match(
    mode: &RainbowColorMode,
    matched_text: &str,
    capture_group_index: usize,
    dark_theme: bool,
) -> RgbaColor {
    let (l, c) = if dark_theme {
        (0.78_f32, 0.14_f32)
    } else {
        (0.52_f32, 0.16_f32)
    };

    let hue_deg = match mode {
        RainbowColorMode::FixedHue { hue_deg } => (*hue_deg % 360) as f32,
        RainbowColorMode::HashMatchedText => {
            // Discretize into 24 perceptually distinct hue buckets spaced by golden angle.
            const BUCKETS: u64 = 24;
            const GOLDEN_ANGLE: f32 = 137.507_77;
            let bucket = fnv1a_64(matched_text.as_bytes()) % BUCKETS;
            (bucket as f32 * GOLDEN_ANGLE).rem_euclid(360.0)
        }
        RainbowColorMode::CaptureGroupRainbow => {
            const GOLDEN_ANGLE: f32 = 137.507_77;
            ((capture_group_index as f32 + 1.0) * GOLDEN_ANGLE + 45.0).rem_euclid(360.0)
        }
    };

    oklch_to_rgba(l, c, hue_deg)
}

/// Adjusts a byte index inward to the nearest valid UTF-8 character boundary within `text`.
#[inline]
fn snap_start_boundary(text: &str, idx: usize) -> usize {
    let mut i = idx.min(text.len());
    while i < text.len() && !text.is_char_boundary(i) {
        i += 1;
    }
    i
}

#[inline]
fn snap_end_boundary(text: &str, idx: usize) -> usize {
    let mut i = idx.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Resolves arbitrary overlapping `RawSpan`s into strictly ascending, non-overlapping
/// `ResolvedSpan`s guaranteed to fall on valid UTF-8 character boundaries of `text`.
///
/// Higher-priority spans (smaller `priority` value) win overlaps; lower-priority spans
/// have their non-overlapping fragments preserved by clipping around already-accepted spans.
pub fn resolve_highlight_spans(text: &str, mut raw_spans: Vec<RawSpan>) -> Vec<ResolvedSpan> {
    if text.is_empty() || raw_spans.is_empty() {
        return Vec::new();
    }

    // Sanitize all incoming ranges to valid UTF-8 boundaries and drop empty/inverted ranges.
    raw_spans.retain_mut(|span| {
        let s = snap_start_boundary(text, span.range.start);
        let e = snap_end_boundary(text, span.range.end);
        span.range = s..e;
        s < e
    });

    if raw_spans.is_empty() {
        return Vec::new();
    }

    // Sort by priority ascending (higher priority first), then start ascending, then length descending.
    raw_spans.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.range.start.cmp(&b.range.start))
            .then_with(|| b.range.len().cmp(&a.range.len()))
    });

    // Accepted spans kept sorted by `range.start` and strictly non-overlapping.
    let mut accepted: Vec<ResolvedSpan> = Vec::with_capacity(raw_spans.len());

    for raw in raw_spans {
        // Subtract all overlapping accepted intervals from `raw.range`.
        let mut cursor = raw.range.start;
        let end = raw.range.end;
        let mut fragments: Vec<Range<usize>> = Vec::new();

        for acc in &accepted {
            if acc.range.end <= cursor {
                continue;
            }
            if acc.range.start >= end {
                break;
            }
            if acc.range.start > cursor {
                fragments.push(cursor..acc.range.start);
            }
            cursor = cursor.max(acc.range.end);
            if cursor >= end {
                break;
            }
        }
        if cursor < end {
            fragments.push(cursor..end);
        }

        for frag in fragments {
            if frag.start < frag.end {
                let insert_pos = accepted.partition_point(|s| s.range.start < frag.start);
                accepted.insert(
                    insert_pos,
                    ResolvedSpan {
                        range: frag,
                        color: raw.color,
                        rule_id: raw.rule_id.clone(),
                        bold: raw.bold,
                    },
                );
            }
        }
    }

    accepted
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn higher_priority_clips_lower_priority_preserving_outer_fragments() {
        let text = "2026-12-22 [ERROR] req_id=abc123 failed";
        let red = RgbaColor::new(1.0, 0.2, 0.2, 1.0);
        let blue = RgbaColor::new(0.2, 0.6, 1.0, 1.0);

        let raw = vec![
            RawSpan {
                range: 11..18, // "[ERROR]"
                priority: 5,
                color: blue,
                rule_id: "bracket".into(),
                bold: false,
            },
            RawSpan {
                range: 12..17, // "ERROR"
                priority: 1,
                color: red,
                rule_id: "error".into(),
                bold: true,
            },
        ];

        let resolved = resolve_highlight_spans(text, raw);
        assert_eq!(resolved.len(), 3);
        assert_eq!(resolved[0].range, 11..12);
        assert_eq!(resolved[0].rule_id, "bracket");
        assert_eq!(resolved[1].range, 12..17);
        assert_eq!(resolved[1].rule_id, "error");
        assert_eq!(resolved[2].range, 17..18);
        assert_eq!(resolved[2].rule_id, "bracket");
    }

    #[test]
    fn deterministic_oklch_hash_colors_in_valid_srgb_range() {
        let c1 = color_for_rule_match(&RainbowColorMode::HashMatchedText, "req_id=alpha", 0, true);
        let c2 = color_for_rule_match(&RainbowColorMode::HashMatchedText, "req_id=alpha", 0, true);
        assert_eq!(c1, c2);
        assert!((0.0..=1.0).contains(&c1.r));
        assert!((0.0..=1.0).contains(&c1.g));
        assert!((0.0..=1.0).contains(&c1.b));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(10_000))]
        #[test]
        fn prop_resolved_spans_strictly_sorted_non_overlapping_and_utf8_safe(
            text in ".{0,80}",
            spans in prop::collection::vec(
                (0usize..100, 0usize..100, 0u8..10),
                0..20
            )
        ) {
            let raw: Vec<RawSpan> = spans
                .into_iter()
                .enumerate()
                .map(|(idx, (s, e, prio))| RawSpan {
                    range: s..e,
                    priority: prio,
                    color: oklch_to_rgba(0.78, 0.14, (idx * 37 % 360) as f32),
                    rule_id: format!("r{idx}"),
                    bold: prio == 0,
                })
                .collect();

            let resolved = resolve_highlight_spans(&text, raw);

            for (i, span) in resolved.iter().enumerate() {
                prop_assert!(span.range.start < span.range.end);
                prop_assert!(span.range.end <= text.len());
                prop_assert!(text.is_char_boundary(span.range.start));
                prop_assert!(text.is_char_boundary(span.range.end));
                if i > 0 {
                    prop_assert!(resolved[i - 1].range.end <= span.range.start);
                }
            }
        }
    }
}
