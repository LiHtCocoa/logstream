use crate::ring::RingSnapshot;
use arc_swap::ArcSwap;
use logstream_core::{
    color_for_rule_match, resolve_highlight_spans, DensityBucket, HighlightRule, LineId,
    RainbowColorMode, RawSpan, ResolvedSpan,
};
use regex::{Regex, RegexBuilder, RegexSet, RegexSetBuilder};
use std::sync::Arc;

/// Precompiled regex rule set for single-pass DFA matching + span extraction.
#[derive(Debug, Clone)]
pub struct CompiledRuleSet {
    pub revision: u64,
    pub regex_set: RegexSet,
    pub regexes: Vec<Regex>,
    pub rules: Vec<HighlightRule>,
    pub invalid_patterns: Vec<(String, String)>,
}

impl CompiledRuleSet {
    pub fn compile(revision: u64, rules: &[HighlightRule]) -> Self {
        let mut valid_rules = Vec::new();
        let mut patterns = Vec::new();
        let mut regexes = Vec::new();
        let mut invalid_patterns = Vec::new();

        for rule in rules {
            if !rule.enabled || rule.pattern.trim().is_empty() {
                continue;
            }
            match RegexBuilder::new(&rule.pattern)
                .size_limit(4 * 1024 * 1024)
                .build()
            {
                Ok(re) => {
                    patterns.push(rule.pattern.clone());
                    regexes.push(re);
                    valid_rules.push(rule.clone());
                }
                Err(err) => {
                    invalid_patterns.push((rule.id.clone(), err.to_string()));
                }
            }
        }

        let regex_set = RegexSetBuilder::new(&patterns)
            .size_limit(8 * 1024 * 1024)
            .build()
            .unwrap_or_else(|_| RegexSet::empty());

        Self {
            revision,
            regex_set,
            regexes,
            rules: valid_rules,
            invalid_patterns,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    #[inline]
    pub fn is_match(&self, text: &str) -> bool {
        !self.rules.is_empty() && self.regex_set.is_match(text)
    }

    /// Scans a single visible line using `RegexSet` first (fast-path <1µs on non-matching lines)
    /// and resolves overlapping spans into strictly sorted, UTF-8-safe `ResolvedSpan`s.
    pub fn highlight_line(&self, text: &str, dark_theme: bool) -> Vec<ResolvedSpan> {
        if self.rules.is_empty() || text.is_empty() {
            return Vec::new();
        }
        let matches = self.regex_set.matches(text);
        if !matches.matched_any() {
            return Vec::new();
        }

        let mut raw_spans = Vec::new();
        for idx in matches.into_iter() {
            let rule = &self.rules[idx];
            let re = &self.regexes[idx];
            let bold = rule.priority <= 2;

            match &rule.color_mode {
                RainbowColorMode::CaptureGroupRainbow => {
                    for caps in re.captures_iter(text) {
                        let mut any_group = false;
                        for group_idx in 1..caps.len() {
                            if let Some(m) = caps.get(group_idx) {
                                any_group = true;
                                raw_spans.push(RawSpan {
                                    range: m.start()..m.end(),
                                    priority: rule.priority,
                                    color: color_for_rule_match(
                                        &rule.color_mode,
                                        m.as_str(),
                                        group_idx,
                                        dark_theme,
                                    ),
                                    rule_id: rule.id.clone(),
                                    bold,
                                });
                            }
                        }
                        if !any_group {
                            if let Some(m) = caps.get(0) {
                                raw_spans.push(RawSpan {
                                    range: m.start()..m.end(),
                                    priority: rule.priority,
                                    color: color_for_rule_match(
                                        &rule.color_mode,
                                        m.as_str(),
                                        0,
                                        dark_theme,
                                    ),
                                    rule_id: rule.id.clone(),
                                    bold,
                                });
                            }
                        }
                    }
                }
                RainbowColorMode::FixedHue { .. } | RainbowColorMode::HashMatchedText => {
                    for m in re.find_iter(text) {
                        raw_spans.push(RawSpan {
                            range: m.start()..m.end(),
                            priority: rule.priority,
                            color: color_for_rule_match(
                                &rule.color_mode,
                                m.as_str(),
                                0,
                                dark_theme,
                            ),
                            rule_id: rule.id.clone(),
                            bold,
                        });
                    }
                }
            }
        }

        resolve_highlight_spans(text, raw_spans)
    }

    /// Returns the display names of all rules matched by `text` (for the detail drawer).
    pub fn matched_rule_names(&self, text: &str) -> Vec<String> {
        if self.rules.is_empty() || text.is_empty() {
            return Vec::new();
        }
        self.regex_set
            .matches(text)
            .into_iter()
            .map(|idx| self.rules[idx].name.clone())
            .collect()
    }
}

/// Immutable background-computed index of matching `LineId`s for Filter Mode.
#[derive(Debug, Clone, Default)]
pub struct FilterIndex {
    pub rules_rev: u64,
    pub matched_ids: Vec<LineId>,
    pub scanned_up_to: Option<LineId>,
}

/// Unified line source consumed by GPUI's `uniform_list` for both AllLines and Filtered modes.
#[derive(Debug, Clone)]
pub enum VisibleLineSource {
    AllLines(Arc<RingSnapshot>),
    Filtered {
        snapshot: Arc<RingSnapshot>,
        index: Arc<FilterIndex>,
    },
}

impl VisibleLineSource {
    #[inline]
    pub fn len(&self) -> usize {
        match self {
            Self::AllLines(snap) => snap.len(),
            Self::Filtered { index, .. } => index.matched_ids.len(),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn line_id_at(&self, visible_ix: usize) -> Option<LineId> {
        match self {
            Self::AllLines(snap) => snap.line_id_at(visible_ix),
            Self::Filtered { index, .. } => index.matched_ids.get(visible_ix).copied(),
        }
    }

    #[inline]
    pub fn get_visible(&self, visible_ix: usize) -> Option<(LineId, &str, u64)> {
        let id = self.line_id_at(visible_ix)?;
        let snap = match self {
            Self::AllLines(s) | Self::Filtered { snapshot: s, .. } => s,
        };
        let (text, ts) = snap.get_line(id)?;
        Some((id, text, ts))
    }
}

/// Background incremental filter index manager with lock-free `ArcSwap` publishing.
pub struct FilterEngine {
    published: Arc<ArcSwap<FilterIndex>>,
    current: FilterIndex,
    compiled: CompiledRuleSet,
}

impl FilterEngine {
    pub fn new(revision: u64, rules: &[HighlightRule]) -> Self {
        let compiled = CompiledRuleSet::compile(revision, rules);
        let current = FilterIndex {
            rules_rev: revision,
            matched_ids: Vec::new(),
            scanned_up_to: None,
        };
        Self {
            published: Arc::new(ArcSwap::from_pointee(current.clone())),
            current,
            compiled,
        }
    }

    pub fn index_handle(&self) -> Arc<ArcSwap<FilterIndex>> {
        Arc::clone(&self.published)
    }

    pub fn load_index(&self) -> Arc<FilterIndex> {
        self.published.load_full()
    }

    /// Recompiles rules and performs a full rescan of `snapshot`.
    pub fn rebuild(&mut self, revision: u64, rules: &[HighlightRule], snapshot: &RingSnapshot) {
        self.compiled = CompiledRuleSet::compile(revision, rules);
        self.current = FilterIndex {
            rules_rev: revision,
            matched_ids: Vec::new(),
            scanned_up_to: None,
        };
        let (_, changed) = self.update_incremental(snapshot);
        if !changed {
            self.published.store(Arc::new(self.current.clone()));
        }
    }

    /// Incrementally scans only lines newer than `scanned_up_to` and prunes evicted IDs.
    /// Returns `(newly_matched_count, index_changed)`.
    pub fn update_incremental(&mut self, snapshot: &RingSnapshot) -> (u64, bool) {
        let Some(newest) = snapshot.newest_line_id else {
            let changed =
                !self.current.matched_ids.is_empty() || self.current.scanned_up_to.is_some();
            self.current.matched_ids.clear();
            self.current.scanned_up_to = None;
            if changed {
                self.published.store(Arc::new(self.current.clone()));
            }
            return (0, changed);
        };

        let oldest = snapshot.oldest_line_id;
        let mut evicted_any = false;

        // If the ring was cleared or switched to a new device (`prev > newest`), reset completely.
        let scan_start = match self.current.scanned_up_to {
            Some(prev) if prev >= oldest && prev <= newest => LineId(prev.0.saturating_add(1)),
            _ => {
                if !self.current.matched_ids.is_empty() {
                    self.current.matched_ids.clear();
                    evicted_any = true;
                }
                oldest
            }
        };

        // Prune evicted head IDs.
        if !self.current.matched_ids.is_empty() {
            let cut = self.current.matched_ids.partition_point(|id| *id < oldest);
            if cut > 0 {
                self.current.matched_ids.drain(0..cut);
                evicted_any = true;
            }
        }

        let mut newly_matched: u64 = 0;
        if scan_start <= newest && !self.compiled.is_empty() {
            let mut id_num = scan_start.0;
            while id_num <= newest.0 {
                let id = LineId(id_num);
                if let Some((text, _)) = snapshot.get_line(id) {
                    if self.compiled.is_match(text) {
                        self.current.matched_ids.push(id);
                        newly_matched += 1;
                    }
                }
                id_num += 1;
            }
        }

        self.current.scanned_up_to = Some(newest);
        let changed = newly_matched > 0 || evicted_any;
        if changed {
            self.published.store(Arc::new(self.current.clone()));
        }
        (newly_matched, changed)
    }
}

/// Searches all lines in `snapshot` for `query`.
/// Attempts regex matching first and falls back gracefully to case-insensitive literal substring search.
pub fn search_snapshot(snapshot: &RingSnapshot, query: &str) -> Vec<LineId> {
    let trimmed = query.trim();
    if trimmed.is_empty() || snapshot.is_empty() {
        return Vec::new();
    }
    if let Ok(re) = RegexBuilder::new(trimmed)
        .size_limit(4 * 1024 * 1024)
        .build()
    {
        snapshot
            .iter_valid_lines()
            .filter_map(|(id, text, _)| if re.is_match(text) { Some(id) } else { None })
            .collect()
    } else {
        let needle = trimmed.to_lowercase();
        snapshot
            .iter_valid_lines()
            .filter_map(|(id, text, _)| {
                if text.to_lowercase().contains(&needle) {
                    Some(id)
                } else {
                    None
                }
            })
            .collect()
    }
}

/// Computes `num_buckets` vertical density buckets across `snapshot` for the scrollbar minimap.
/// Samples evenly when the buffer is large so this stays sub-millisecond even at 50,000 lines.
pub fn compute_density_buckets(
    snapshot: &RingSnapshot,
    compiled: &CompiledRuleSet,
    num_buckets: usize,
) -> Vec<DensityBucket> {
    let n = snapshot.len();
    let buckets = num_buckets.max(1);
    let mut out = vec![DensityBucket::default(); buckets];
    if n == 0 {
        return out;
    }

    // Cap total inspected lines to ~1,024 samples so minimap refresh is always < 0.3ms.
    let stride = (n / 1024).max(1);
    let mut ix = 0usize;
    while ix < n {
        if let Some(id) = snapshot.line_id_at(ix) {
            if let Some((text, _)) = snapshot.get_line(id) {
                let b_ix =
                    ((ix as u64 * buckets as u64) / n as u64).min((buckets - 1) as u64) as usize;
                let bucket = &mut out[b_ix];
                if text.contains("ERROR") || text.contains("FATAL") || text.contains("PANIC") {
                    bucket.error_count = bucket.error_count.saturating_add(1);
                } else if text.contains("WARN") {
                    bucket.warn_count = bucket.warn_count.saturating_add(1);
                } else if !compiled.is_empty() && compiled.is_match(text) {
                    bucket.match_count = bucket.match_count.saturating_add(1);
                }
            }
        }
        ix += stride;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ring::ChunkedRingBuffer;
    use logstream_core::types::default_rules;

    #[test]
    fn incremental_filter_scans_new_lines_and_prunes_evicted() {
        let rules = default_rules();
        let mut ring = ChunkedRingBuffer::new(100);
        let mut engine = FilterEngine::new(1, &rules);

        let batch1: Vec<String> = (0..80)
            .map(|i| {
                if i % 10 == 0 {
                    format!("2026-12-22 ERROR line {i}")
                } else {
                    format!("2026-12-22 debug plain line {i}")
                }
            })
            .collect();
        let snap1 = ring.push_str_batch(&batch1, 1000);
        engine.update_incremental(&snap1);
        assert_eq!(engine.load_index().matched_ids.len(), 8);

        // Push 50 more lines -> oldest becomes 30, evicting 0, 10, 20.
        let batch2: Vec<String> = (80..130)
            .map(|i| {
                if i % 10 == 0 {
                    format!("2026-12-22 ERROR line {i}")
                } else {
                    format!("2026-12-22 debug plain line {i}")
                }
            })
            .collect();
        let snap2 = ring.push_str_batch(&batch2, 1050);
        engine.update_incremental(&snap2);
        let idx = engine.load_index();
        assert_eq!(idx.matched_ids.first(), Some(&LineId(30)));
        assert_eq!(idx.matched_ids.last(), Some(&LineId(120)));
        assert_eq!(idx.matched_ids.len(), 10);
    }

    #[test]
    fn matched_only_ignores_non_matching_delta_and_recovers_after_ring_reset() {
        let rules = default_rules();
        let mut ring = ChunkedRingBuffer::new(100);
        let mut engine = FilterEngine::new(1, &rules);

        // Push 20 non-matching plain lines -> newly_matched must be 0.
        let plain: Vec<String> = (0..20)
            .map(|i| format!("plain line without keywords {i}"))
            .collect();
        let snap1 = ring.push_str_batch(&plain, 100);
        let (matched1, changed1) = engine.update_incremental(&snap1);
        assert_eq!(matched1, 0);
        assert!(!changed1);
        assert!(engine.load_index().matched_ids.is_empty());

        // Push 3 matching ERROR lines -> newly_matched must be 3.
        let errs = vec![
            "ERROR boom 1",
            "plain ignore",
            "ERROR boom 2",
            "ERROR boom 3",
        ];
        let snap2 = ring.push_str_batch(&errs, 200);
        let (matched2, changed2) = engine.update_incremental(&snap2);
        assert_eq!(matched2, 3);
        assert!(changed2);
        assert_eq!(engine.load_index().matched_ids.len(), 3);

        // Simulate device switch (ring cleared and restarted from LineId 0) WITHOUT calling update on empty snap.
        ring.clear();
        let new_dev = vec!["ERROR after switch 1", "plain line", "ERROR after switch 2"];
        let snap3 = ring.push_str_batch(&new_dev, 300);
        let (matched3, changed3) = engine.update_incremental(&snap3);
        assert_eq!(matched3, 2);
        assert!(changed3);
        assert_eq!(engine.load_index().matched_ids, vec![LineId(0), LineId(2)]);
    }
}
