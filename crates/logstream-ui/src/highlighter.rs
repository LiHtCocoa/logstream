use crate::frame_adapter::rgba_to_hsla;
use gpui::{FontWeight, HighlightStyle, StyledText};
use logstream_core::{HighlightRule, LineId, ResolvedSpan};
use logstream_engine::CompiledRuleSet;
use lru::LruCache;
use std::num::NonZeroUsize;
use std::sync::Arc;

/// Capacity of visible-row highlight LRU cache (per technical spec).
pub const HIGHLIGHT_CACHE_CAPACITY: usize = 256;

/// Visible-window rainbow regex highlighter with `RegexSet` DFA pre-check and 256-entry LRU cache.
///
/// Cache keys are `(LineId, rules_revision)` so glow-decay redraws across 40~60 frames
/// achieve ~100% cache hit rate with zero redundant regex execution.
pub struct ViewportHighlighter {
    compiled: CompiledRuleSet,
    cache: LruCache<(LineId, u64), Arc<Vec<ResolvedSpan>>>,
    empty_spans: Arc<Vec<ResolvedSpan>>,
}

impl ViewportHighlighter {
    pub fn new(revision: u64, rules: &[HighlightRule]) -> Self {
        Self {
            compiled: CompiledRuleSet::compile(revision, rules),
            cache: LruCache::new(NonZeroUsize::new(HIGHLIGHT_CACHE_CAPACITY).unwrap()),
            empty_spans: Arc::new(Vec::new()),
        }
    }

    /// Recompiles rules when `rules_revision` advances.
    pub fn sync_rules(&mut self, revision: u64, rules: &[HighlightRule]) {
        if self.compiled.revision != revision {
            self.compiled = CompiledRuleSet::compile(revision, rules);
            self.cache.clear();
        }
    }

    /// Clears the per-line highlight cache (must be called when switching devices or archive views).
    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    pub fn compiled(&self) -> &CompiledRuleSet {
        &self.compiled
    }

    /// Looks up cached resolved spans for `(line_id, rev)`, scanning on miss.
    pub fn spans_for_line(&mut self, line_id: LineId, text: &str) -> Arc<Vec<ResolvedSpan>> {
        let key = (line_id, self.compiled.revision);
        if let Some(cached) = self.cache.get(&key) {
            return Arc::clone(cached);
        }

        let spans = self.compiled.highlight_line(text, true);
        let result = if spans.is_empty() {
            Arc::clone(&self.empty_spans)
        } else {
            Arc::new(spans)
        };
        self.cache.put(key, Arc::clone(&result));
        result
    }

    /// Builds a GPUI `StyledText` with strictly ascending, non-overlapping rainbow highlights.
    pub fn build_styled_text(&mut self, line_id: LineId, text: &str) -> StyledText {
        let spans = self.spans_for_line(line_id, text);
        if spans.is_empty() {
            return StyledText::new(text.to_string());
        }

        let highlights = spans.iter().map(|span| {
            let style = HighlightStyle {
                color: Some(rgba_to_hsla(span.color)),
                font_weight: if span.bold {
                    Some(FontWeight::SEMIBOLD)
                } else {
                    None
                },
                ..Default::default()
            };
            (span.range.clone(), style)
        });

        StyledText::new(text.to_string()).with_highlights(highlights)
    }

    /// Returns matched rule names for the bottom detail drawer.
    pub fn matched_rule_names(&self, text: &str) -> Vec<String> {
        self.compiled.matched_rule_names(text)
    }
}
