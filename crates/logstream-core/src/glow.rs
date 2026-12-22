/// Duration of the new-log background glow decay animation in milliseconds.
pub const GLOW_DURATION_MS: u64 = 800;

/// Duration of the FollowTail smooth slide-in interpolation in milliseconds.
pub const TAIL_SLIDE_DURATION_MS: u64 = 100;

/// Pure timestamp-based glow alpha calculation in `[0.0, peak_alpha]`.
///
/// Uses a quadratic ease-out curve so freshly arrived batches flash distinctly
/// and smoothly decay to zero with zero timers or animation objects.
#[inline]
pub fn compute_glow_alpha(arrived_at_ms: u64, now_ms: u64, peak_alpha: f32) -> f32 {
    if peak_alpha <= 0.0 {
        return 0.0;
    }
    let elapsed = now_ms.saturating_sub(arrived_at_ms);
    if elapsed >= GLOW_DURATION_MS {
        return 0.0;
    }
    let progress = elapsed as f32 / GLOW_DURATION_MS as f32;
    let remaining = 1.0 - progress;
    peak_alpha * remaining * remaining
}

/// Pure timestamp-based FollowTail slide-in pixel offset for smooth streaming feel.
///
/// Clamps visual jump to at most 3 row heights and decays smoothly to `0.0`
/// over `TAIL_SLIDE_DURATION_MS`.
#[inline]
pub fn compute_tail_slide_offset_px(
    last_batch_arrived_ms: u64,
    now_ms: u64,
    delta_lines: u64,
    row_height_px: f32,
) -> f32 {
    if delta_lines == 0 || row_height_px <= 0.0 {
        return 0.0;
    }
    let elapsed = now_ms.saturating_sub(last_batch_arrived_ms);
    if elapsed >= TAIL_SLIDE_DURATION_MS {
        return 0.0;
    }
    let clamped_rows = delta_lines.min(3) as f32;
    let progress = elapsed as f32 / TAIL_SLIDE_DURATION_MS as f32;
    let remaining = 1.0 - progress;
    clamped_rows * row_height_px * remaining * remaining
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glow_alpha_boundaries_and_monotonic_decay() {
        let peak = 0.28_f32;
        assert!((compute_glow_alpha(1000, 1000, peak) - peak).abs() < 1e-6);
        assert!((compute_glow_alpha(1000, 900, peak) - peak).abs() < 1e-6);
        assert_eq!(compute_glow_alpha(1000, 1800, peak), 0.0);
        assert_eq!(compute_glow_alpha(1000, 5000, peak), 0.0);

        let mid = compute_glow_alpha(1000, 1400, peak);
        assert!(mid > 0.0 && mid < peak);
        assert!((mid - peak * 0.25).abs() < 1e-6);
    }

    #[test]
    fn tail_slide_clamps_to_three_rows() {
        let row_h = 22.0;
        let big = compute_tail_slide_offset_px(1000, 1000, 500, row_h);
        assert!((big - 66.0).abs() < 1e-5);
        assert_eq!(compute_tail_slide_offset_px(1000, 1100, 500, row_h), 0.0);
    }
}
