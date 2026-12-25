use crate::archive_library::{render_archive_library, render_archive_viewer};
use crate::detail_drawer::render_detail_drawer;
use crate::format::format_count;
use crate::frame_adapter::request_next_frame;
use crate::highlighter::ViewportHighlighter;
use crate::icons::{Icon, icon};
use crate::scrollbar::{ScrollbarDragState, render_minimap_scrollbar};
use crate::sidebar::render_sidebar;
use crate::text_input::{TextInput, TextInputEvent};
use crate::theme::{self, GLOW_CUTOFF_ALPHA, GLOW_PEAK_ALPHA, ROW_HEIGHT_PX};
use crate::toolbar::render_toolbar;
use gpui::{
    Context, Entity, FocusHandle, FontWeight, IntoElement, KeyDownEvent, Render, ScrollEvent,
    ScrollStrategy, Subscription, Task, UniformListScrollHandle, Window, div, point, prelude::*,
    px, uniform_list,
};
use logstream_core::{
    Action, ActiveView, AppConfig, AppState, ArchiveId, ArchiveMeta, DensityBucket,
    FilterMode, HighlightRule, LineId, RainbowColorMode, ViewportAnchor, compute_glow_alpha,
    compute_tail_slide_offset_px, reduce,
};
use logstream_engine::{
    EngineEvent, RingSnapshot, SharedRuntime, VisibleLineSource,
    compute_density_buckets, search_snapshot,
};
#[cfg(feature = "mock-device")]
use logstream_core::DeviceId;
#[cfg(feature = "mock-device")]
use logstream_engine::MockHighFreqProvider;
use regex::Regex;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const MINIMAP_BUCKETS: usize = 64;

/// Clean, modular GPUI root coordinator wiring `AppState`, `EngineRuntime`,
/// interactive `TextInput`s, keyboard shortcuts, and specialized view submodules.
pub struct LogStreamView {
    state: AppState,
    runtime: SharedRuntime,
    highlighter: ViewportHighlighter,
    focus_handle: FocusHandle,
    live_scroll_handle: UniformListScrollHandle,
    archive_scroll_handle: UniformListScrollHandle,
    scrollbar_drag: Rc<RefCell<ScrollbarDragState>>,
    density_buckets: Vec<DensityBucket>,
    last_live_oldest: Option<LineId>,
    last_visible_range: Range<usize>,
    archive_viewer_meta: Option<ArchiveMeta>,
    archive_viewer_snapshot: Option<Arc<RingSnapshot>>,
    regex_input: Entity<TextInput>,
    search_input: Entity<TextInput>,
    editor_input: Entity<TextInput>,
    rename_input: Entity<TextInput>,
    renaming_archive_id: Option<ArchiveId>,
    pending_rule_color_mode: RainbowColorMode,
    custom_rule_seq: usize,
    _subscriptions: Vec<Subscription>,
    _poll_task: Task<()>,
}

impl LogStreamView {
    pub fn new(runtime: SharedRuntime, config: AppConfig, cx: &mut Context<Self>) -> Self {
        let initial_editor = config.external_editor_command.clone().unwrap_or_default();
        let mut state = AppState::new(config);
        let highlighter = ViewportHighlighter::new(state.rules_revision, &state.highlight_rules);
        let focus_handle = cx.focus_handle();

        // Reusable interactive text inputs
        let regex_input = cx.new(|cx| TextInput::new("输入自定义正则，Enter 添加...", cx));
        let search_input = cx.new(|cx| TextInput::new("搜索日志 (正则或关键词)...", cx));
        let editor_input = cx.new(|cx| {
            let mut inp = TextInput::new("如 code / zed / nvim", cx);
            inp.set_value(initial_editor, cx);
            inp
        });
        let rename_input = cx.new(|cx| TextInput::new("输入新归档名称，Enter 确认...", cx));

        let mut subscriptions = Vec::new();

        // Live regex validation + Enter to add rule
        subscriptions.push(cx.subscribe(&regex_input, |this, inp, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Changed(text) => {
                    let invalid = !text.trim().is_empty() && Regex::new(text.trim()).is_err();
                    inp.update(cx, |i, cx| i.set_invalid(invalid, cx));
                }
                TextInputEvent::Submit(_) => {
                    this.submit_custom_regex_rule(cx);
                }
                TextInputEvent::Cancel => {
                    inp.update(cx, |i, cx| {
                        i.clear(cx);
                        i.set_invalid(false, cx);
                    });
                }
            }
        }));

        // Live search + Enter to jump to next match
        subscriptions.push(cx.subscribe(&search_input, |this, _inp, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Changed(query) => {
                    this.run_search(query.clone(), cx);
                }
                TextInputEvent::Submit(_) => {
                    this.jump_search(true, cx);
                }
                TextInputEvent::Cancel => {
                    this.run_search(String::new(), cx);
                }
            }
        }));

        // Custom external editor command persistence on Enter
        subscriptions.push(cx.subscribe(&editor_input, |this, _inp, ev: &TextInputEvent, cx| {
            if let TextInputEvent::Submit(cmd) = ev {
                let trimmed = cmd.trim().to_string();
                let opt = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.clone())
                };
                this.dispatch(Action::SetExternalEditor(opt), cx);
                this.dispatch(
                    Action::NotifyStatus(if trimmed.is_empty() {
                        "已恢复系统默认外部编辑器".into()
                    } else {
                        format!("外部编辑器已设置为: {trimmed}")
                    }),
                    cx,
                );
            }
        }));

        // Archive inline rename submit / cancel
        subscriptions.push(cx.subscribe(&rename_input, |this, _inp, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Submit(new_title) => {
                    if let Some(aid) = this.renaming_archive_id.take() {
                        this.dispatch(
                            Action::RenameArchive {
                                archive_id: aid,
                                new_title: new_title.clone(),
                            },
                            cx,
                        );
                    }
                }
                TextInputEvent::Cancel => {
                    this.renaming_archive_id = None;
                    cx.notify();
                }
                TextInputEvent::Changed(_) => {}
            }
        }));

        // Initial device discovery; only auto-select MockHighFreqProvider when compiled with `mock-device`.
        let devices = runtime.poll_devices();
        let now_ms = runtime.now_ms();
        let (s, _) = reduce(&state, Action::DevicesUpdated(devices), now_ms);
        state = s;

        #[cfg(feature = "mock-device")]
        {
            let (s, effs) = reduce(
                &state,
                Action::SelectDevice(DeviceId(MockHighFreqProvider::DEVICE_ID.to_string())),
                now_ms,
            );
            state = s;
            for eff in effs {
                runtime.execute_effect(
                    eff,
                    &state.highlight_rules,
                    state.config.external_editor_command.as_deref(),
                );
            }
        }

        runtime.execute_effect(
            logstream_core::Effect::RefreshArchiveLibrary,
            &state.highlight_rules,
            state.config.external_editor_command.as_deref(),
        );

        let rt_poll = Arc::clone(&runtime);
        let poll_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let ring_update = rt_poll.take_ring_update();
                let events = rt_poll.drain_events();
                if ring_update.is_none() && events.is_empty() {
                    continue;
                }
                let updated = this.update(cx, |view, cx| {
                    view.apply_engine_events(ring_update, events, cx);
                });
                if updated.is_err() {
                    break;
                }
            }
        });

        Self {
            state,
            runtime,
            highlighter,
            focus_handle,
            live_scroll_handle: UniformListScrollHandle::new(),
            archive_scroll_handle: UniformListScrollHandle::new(),
            scrollbar_drag: Rc::new(RefCell::new(ScrollbarDragState::default())),
            density_buckets: vec![DensityBucket::default(); MINIMAP_BUCKETS],
            last_live_oldest: None,
            last_visible_range: 0..0,
            archive_viewer_meta: None,
            archive_viewer_snapshot: None,
            regex_input,
            search_input,
            editor_input,
            rename_input,
            renaming_archive_id: None,
            pending_rule_color_mode: RainbowColorMode::HashMatchedText,
            custom_rule_seq: 0,
            _subscriptions: subscriptions,
            _poll_task: poll_task,
        }
    }

    // Accessors for modular view submodules
    pub fn state(&self) -> &AppState {
        &self.state
    }
    pub fn runtime(&self) -> &SharedRuntime {
        &self.runtime
    }
    pub fn highlighter(&self) -> &ViewportHighlighter {
        &self.highlighter
    }
    pub fn highlighter_mut(&mut self) -> &mut ViewportHighlighter {
        &mut self.highlighter
    }
    pub fn regex_input(&self) -> &Entity<TextInput> {
        &self.regex_input
    }
    pub fn search_input(&self) -> &Entity<TextInput> {
        &self.search_input
    }
    pub fn editor_input(&self) -> &Entity<TextInput> {
        &self.editor_input
    }
    pub fn rename_input(&self) -> &Entity<TextInput> {
        &self.rename_input
    }
    pub fn renaming_archive_id(&self) -> Option<&ArchiveId> {
        self.renaming_archive_id.as_ref()
    }
    pub fn archive_viewer_meta(&self) -> Option<&ArchiveMeta> {
        self.archive_viewer_meta.as_ref()
    }
    pub fn archive_viewer_snapshot(&self) -> Option<&Arc<RingSnapshot>> {
        self.archive_viewer_snapshot.as_ref()
    }
    pub fn archive_scroll_handle(&self) -> &UniformListScrollHandle {
        &self.archive_scroll_handle
    }
    pub fn pending_rule_color_mode(&self) -> &RainbowColorMode {
        &self.pending_rule_color_mode
    }

    pub fn cycle_pending_rule_color_mode(&mut self, cx: &mut Context<Self>) {
        self.pending_rule_color_mode = match self.pending_rule_color_mode {
            RainbowColorMode::HashMatchedText => RainbowColorMode::FixedHue { hue_deg: 310 },
            RainbowColorMode::FixedHue { .. } => RainbowColorMode::CaptureGroupRainbow,
            RainbowColorMode::CaptureGroupRainbow => RainbowColorMode::HashMatchedText,
        };
        cx.notify();
    }

    pub fn submit_custom_regex_rule(&mut self, cx: &mut Context<Self>) {
        let pattern = self.regex_input.read(cx).value().trim().to_string();
        if pattern.is_empty() {
            return;
        }
        if let Err(err) = Regex::new(&pattern) {
            self.regex_input.update(cx, |i, cx| i.set_invalid(true, cx));
            self.dispatch(Action::NotifyStatus(format!("正则表达式无效: {err}")), cx);
            return;
        }

        self.custom_rule_seq += 1;
        let short_name = if pattern.chars().count() > 14 {
            format!("{}…", pattern.chars().take(14).collect::<String>())
        } else {
            pattern.clone()
        };
        let rule = HighlightRule {
            id: format!("rule-user-{}", self.custom_rule_seq),
            name: short_name,
            pattern,
            enabled: true,
            priority: 6,
            color_mode: self.pending_rule_color_mode.clone(),
        };
        self.regex_input.update(cx, |i, cx| {
            i.clear(cx);
            i.set_invalid(false, cx);
        });
        self.dispatch(Action::AddHighlightRule(rule), cx);
    }

    pub fn begin_rename_archive(
        &mut self,
        archive_id: ArchiveId,
        current_title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.renaming_archive_id = Some(archive_id);
        self.rename_input.update(cx, |inp, cx| {
            inp.set_value(current_title, cx);
            inp.focus(window, cx);
        });
        cx.notify();
    }

    pub fn run_search(&mut self, query: String, cx: &mut Context<Self>) {
        self.dispatch(Action::SetSearchQuery(query.clone()), cx);
        if query.trim().is_empty() {
            return;
        }
        let snap = match self.state.active_view {
            ActiveView::ArchiveViewer { .. } => self
                .archive_viewer_snapshot
                .clone()
                .unwrap_or_else(|| self.runtime.snapshot_handle().load_full()),
            _ => self.runtime.snapshot_handle().load_full(),
        };
        let matches = search_snapshot(&snap, &query);
        self.dispatch(Action::SearchMatchesUpdated(matches), cx);
    }

    pub fn jump_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.state.search_matches.is_empty() {
            return;
        }
        if forward {
            self.dispatch(Action::SearchNext, cx);
        } else {
            self.dispatch(Action::SearchPrev, cx);
        }
        if let Some(&target_line) = self.state.search_matches.get(self.state.search_cursor) {
            match self.state.active_view {
                ActiveView::ArchiveViewer { .. } => {
                    if let Some(snap) = &self.archive_viewer_snapshot {
                        if let Some(ix) = snap.index_of(target_line) {
                            self.archive_scroll_handle
                                .scroll_to_item(ix, ScrollStrategy::Center);
                        }
                    }
                }
                _ => {
                    let source = self.current_live_source();
                    let target_ix = match &source {
                        VisibleLineSource::AllLines(s) => s.index_of(target_line),
                        VisibleLineSource::Filtered { index, .. } => {
                            index.matched_ids.binary_search(&target_line).ok()
                        }
                    };
                    if let Some(ix) = target_ix {
                        self.live_scroll_handle
                            .scroll_to_item(ix, ScrollStrategy::Center);
                    }
                }
            }
        }
    }

    /// Dispatches a pure domain `Action` through `logstream_core::reduce` and runs effects.
    pub fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        let prev_focused = self.state.focused_device.clone();
        let prev_view = self.state.active_view.clone();
        let now_ms = self.runtime.now_ms();
        let (next_state, effects) = reduce(&self.state, action, now_ms);
        self.state = next_state;

        // Release large (up to 200k-line) archive snapshot immediately when leaving ArchiveViewer.
        if !matches!(self.state.active_view, ActiveView::ArchiveViewer { .. }) {
            self.archive_viewer_snapshot = None;
            self.archive_viewer_meta = None;
        }

        self.highlighter
            .sync_rules(self.state.rules_revision, &self.state.highlight_rules);
        self.runtime.set_filter_mode(self.state.filter_mode);

        for eff in effects {
            self.runtime.execute_effect(
                eff,
                &self.state.highlight_rules,
                self.state.config.external_editor_command.as_deref(),
            );
        }

        let switched_device = prev_focused != self.state.focused_device;
        if switched_device || prev_view != self.state.active_view {
            // LineId spaces are per-device / per-archive, so invalidate styled span cache on switch.
            self.highlighter.clear_cache();
        }
        if switched_device {
            self.last_live_oldest = self.state.ring_oldest;
            let snap = self.runtime.snapshot_handle().load_full();
            self.density_buckets = compute_density_buckets(
                &snap,
                self.highlighter.compiled(),
                MINIMAP_BUCKETS,
            );
            if let ViewportAnchor::Pinned { anchor, .. } = self.state.anchor {
                let source = self.current_live_source();
                let target_ix = match &source {
                    VisibleLineSource::AllLines(s) => s.index_of(anchor),
                    VisibleLineSource::Filtered { index, .. } => {
                        index.matched_ids.binary_search(&anchor).ok()
                    }
                };
                if let Some(ix) = target_ix {
                    self.live_scroll_handle
                        .scroll_to_item(ix, ScrollStrategy::Top);
                }
            }
        }

        cx.notify();
    }

    fn apply_engine_events(
        &mut self,
        ring_update: Option<(Option<LineId>, Option<LineId>, u64)>,
        events: Vec<EngineEvent>,
        cx: &mut Context<Self>,
    ) {
        let mut needs_notify = false;
        let now_ms = self.runtime.now_ms();

        if let Some((oldest, newest, delta)) = ring_update {
            if matches!(self.state.anchor, ViewportAnchor::Pinned { .. })
                && self.state.filter_mode == FilterMode::ColorizeOnly
            {
                if let (Some(prev_old), Some(new_old)) = (self.last_live_oldest, oldest) {
                    if new_old > prev_old {
                        let evicted = (new_old.0 - prev_old.0) as f32;
                        let base = self.live_scroll_handle.0.borrow().base_handle.clone();
                        let cur = base.offset();
                        let adjusted_y = (cur.y + px(evicted * ROW_HEIGHT_PX)).min(px(0.0));
                        base.set_offset(point(cur.x, adjusted_y));
                    }
                }
            }
            self.last_live_oldest = oldest;

            let (next, _) = reduce(
                &self.state,
                Action::RingBoundsUpdated {
                    oldest,
                    newest,
                    delta,
                },
                now_ms,
            );
            self.state = next;
            needs_notify = true;
        }

        for ev in events {
            match ev {
                EngineEvent::MetricsUpdated(metrics) => {
                    let (next, _) = reduce(&self.state, Action::UpdateMetrics(metrics), now_ms);
                    self.state = next;
                    // Recompute scrollbar density minimap at 2Hz (every metrics tick) for <0.3ms cost.
                    let snap = self.runtime.snapshot_handle().load_full();
                    self.density_buckets = compute_density_buckets(
                        &snap,
                        self.highlighter.compiled(),
                        MINIMAP_BUCKETS,
                    );
                    needs_notify = true;
                }
                EngineEvent::RecordingProgress {
                    archive_id,
                    written_lines,
                    raw_bytes,
                    compressed_bytes,
                } => {
                    let (next, _) = reduce(
                        &self.state,
                        Action::RecordingProgress {
                            archive_id,
                            written_lines,
                            raw_bytes,
                            compressed_bytes,
                        },
                        now_ms,
                    );
                    self.state = next;
                    needs_notify = true;
                }
                EngineEvent::ArchiveFinalized(_) => {
                    self.runtime.execute_effect(
                        logstream_core::Effect::RefreshArchiveLibrary,
                        &self.state.highlight_rules,
                        self.state.config.external_editor_command.as_deref(),
                    );
                    needs_notify = true;
                }
                EngineEvent::ArchivesRefreshed(list) => {
                    let (next, _) = reduce(&self.state, Action::ArchivesLoaded(list), now_ms);
                    self.state = next;
                    needs_notify = true;
                }
                EngineEvent::ArchiveLoadedForViewer { meta, snapshot } => {
                    if matches!(
                        &self.state.active_view,
                        ActiveView::ArchiveViewer { archive_id } if *archive_id == meta.id
                    ) {
                        self.archive_viewer_meta = Some(meta);
                        self.archive_viewer_snapshot = Some(snapshot);
                        self.state.selected_line = None;
                        needs_notify = true;
                    }
                }
                EngineEvent::DeviceDisconnected(dev_id) => {
                    let (next, effs) =
                        reduce(&self.state, Action::DeviceDisconnected(dev_id), now_ms);
                    self.state = next;
                    for eff in effs {
                        self.runtime.execute_effect(
                            eff,
                            &self.state.highlight_rules,
                            self.state.config.external_editor_command.as_deref(),
                        );
                    }
                    needs_notify = true;
                }
                EngineEvent::StatusNotice(msg) => {
                    let (next, _) = reduce(&self.state, Action::NotifyStatus(msg), now_ms);
                    self.state = next;
                    needs_notify = true;
                }
            }
        }

        if needs_notify {
            cx.notify();
        }
    }

    fn current_live_source(&self) -> VisibleLineSource {
        let snapshot = self.runtime.snapshot_handle().load_full();
        match self.state.filter_mode {
            FilterMode::ColorizeOnly => VisibleLineSource::AllLines(snapshot),
            FilterMode::MatchedOnly => VisibleLineSource::Filtered {
                snapshot,
                index: self.runtime.filter_handle().load_full(),
            },
        }
    }

    fn handle_global_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let cmd_or_ctrl = ks.modifiers.control || ks.modifiers.platform;

        if cmd_or_ctrl && ks.key.eq_ignore_ascii_case("f") {
            self.search_input.update(cx, |inp, cx| inp.focus(window, cx));
            cx.notify();
        } else if cmd_or_ctrl && ks.key.eq_ignore_ascii_case("k") {
            self.dispatch(Action::ClearBuffer, cx);
        } else if ks.key == "escape" {
            if self.renaming_archive_id.is_some() {
                self.renaming_archive_id = None;
                cx.notify();
            } else if self.state.selected_line.is_some() {
                self.dispatch(Action::SelectLine(None), cx);
            }
        }
    }

    fn handle_live_scroll_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        let dy: f32 = ev.delta.pixel_delta(px(ROW_HEIGHT_PX)).y.into();
        let source = self.current_live_source();
        if source.is_empty() {
            return;
        }

        if dy > 0.5 && matches!(self.state.anchor, ViewportAnchor::FollowTail) {
            let anchor_ix = self
                .last_visible_range
                .start
                .min(source.len().saturating_sub(1));
            if let Some(anchor_line) = source.line_id_at(anchor_ix) {
                self.dispatch(
                    Action::UserScrolledUp {
                        anchor: anchor_line,
                        offset_px: 0.0,
                    },
                    cx,
                );
            }
        } else if dy < -0.5 && matches!(self.state.anchor, ViewportAnchor::Pinned { .. }) {
            if self.last_visible_range.end >= source.len().saturating_sub(1) {
                self.dispatch(Action::UserScrolledToBottom, cx);
            }
        }
    }

    fn handle_scrollbar_dragged(&mut self, cx: &mut Context<Self>) {
        let source = self.current_live_source();
        if source.is_empty() {
            return;
        }
        let base = self.live_scroll_handle.0.borrow().base_handle.clone();
        let scroll_top: f32 = (-base.offset().y).into();
        let viewport_h: f32 = base.bounds().size.height.into();
        let content_h = source.len() as f32 * ROW_HEIGHT_PX;

        if scroll_top + viewport_h >= content_h - ROW_HEIGHT_PX {
            if matches!(self.state.anchor, ViewportAnchor::Pinned { .. }) {
                self.dispatch(Action::UserScrolledToBottom, cx);
            }
        } else {
            let top_ix = ((scroll_top / ROW_HEIGHT_PX).floor() as usize)
                .min(source.len().saturating_sub(1));
            if let Some(anchor_line) = source.line_id_at(top_ix) {
                self.dispatch(
                    Action::UserScrolledUp {
                        anchor: anchor_line,
                        offset_px: 0.0,
                    },
                    cx,
                );
            }
        }
    }

    fn render_live_viewport(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let source = self.current_live_source();
        let total_len = source.len();
        let now_ms = self.runtime.now_ms();
        let is_follow_tail = matches!(self.state.anchor, ViewportAnchor::FollowTail);

        if is_follow_tail && total_len > 0 {
            self.live_scroll_handle
                .scroll_to_item(total_len - 1, ScrollStrategy::Bottom);
        }

        let raw_buffered_len = self.runtime.snapshot_handle().load().len();
        let is_matched_only = self.state.filter_mode == FilterMode::MatchedOnly;
        let tail_slide_px = if is_follow_tail && total_len > 0 && !is_matched_only {
            let snap = self.runtime.snapshot_handle().load_full();
            compute_tail_slide_offset_px(
                snap.last_batch_arrived_ms,
                now_ms,
                snap.last_batch_delta,
                ROW_HEIGHT_PX,
            )
        } else {
            0.0
        };

        let unseen_new = match self.state.anchor {
            ViewportAnchor::Pinned {
                unseen_new_lines, ..
            } if total_len > 0 => Some(unseen_new_lines),
            _ => None,
        };

        let selected_line = self.state.selected_line;
        let source_for_list = source.clone();
        let scrollbar = render_minimap_scrollbar(
            &self.live_scroll_handle,
            Rc::clone(&self.scrollbar_drag),
            total_len,
            &self.density_buckets,
            |this: &mut Self, cx| this.handle_scrollbar_dragged(cx),
            cx,
        );

        div()
            .id("live-viewport-container")
            .relative()
            .flex_1()
            .w_full()
            .overflow_hidden()
            .bg(theme::bg_app())
            .on_scroll(cx.listener(|this, ev, _, cx| {
                this.handle_live_scroll_wheel(ev, cx);
            }))
            .child(
                div()
                    .size_full()
                    .pr(px(14.0))
                    .pt(px(tail_slide_px))
                    .child(
                        uniform_list(
                            "live-log-uniform-list",
                            total_len,
                            cx.processor(move |this, range: Range<usize>, window, cx| {
                                this.last_visible_range = range.clone();
                                let mut any_visible_line_glowing = tail_slide_px > 0.1;
                                let mut items = Vec::with_capacity(range.len());

                                let range_start = range.start;
                                for ix in range {
                                    let slot = ix.saturating_sub(range_start);
                                    if let Some((line_id, text, arrived_at_ms)) =
                                        source_for_list.get_visible(ix)
                                    {
                                        let glow_alpha = compute_glow_alpha(
                                            arrived_at_ms,
                                            now_ms,
                                            GLOW_PEAK_ALPHA,
                                        );
                                        if glow_alpha > GLOW_CUTOFF_ALPHA {
                                            any_visible_line_glowing = true;
                                        }
                                        let is_selected = selected_line == Some(line_id);
                                        let styled =
                                            this.highlighter.build_styled_text(line_id, text);

                                        let row_bg = if is_selected {
                                            theme::bg_row_selected()
                                        } else if glow_alpha > GLOW_CUTOFF_ALPHA {
                                            theme::glow_overlay(glow_alpha)
                                        } else {
                                            theme::bg_app()
                                        };

                                        items.push(
                                            div()
                                                .id(("log-row", slot))
                                                .h(px(ROW_HEIGHT_PX))
                                                .w_full()
                                                .flex()
                                                .items_center()
                                                .px_2()
                                                .gap_2()
                                                .bg(row_bg)
                                                .hover(|s| s.bg(theme::bg_row_hover()))
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let next_sel =
                                                        if this.state.selected_line == Some(line_id)
                                                        {
                                                            None
                                                        } else {
                                                            Some(line_id)
                                                        };
                                                    this.dispatch(Action::SelectLine(next_sel), cx);
                                                }))
                                                .child(
                                                    div()
                                                        .w(px(64.0))
                                                        .flex_shrink_0()
                                                        .text_right()
                                                        .text_size(px(11.0))
                                                        .text_color(theme::text_muted())
                                                        .child(format!("{:>7}", line_id.as_u64())),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .whitespace_nowrap()
                                                        .overflow_hidden()
                                                        .text_size(px(12.0))
                                                        .text_color(theme::text_primary())
                                                        .child(styled),
                                                ),
                                        );
                                    }
                                }

                                if any_visible_line_glowing {
                                    request_next_frame(window);
                                }

                                items
                            }),
                        )
                        .size_full()
                        .track_scroll(&self.live_scroll_handle),
                    ),
            )
            .child(scrollbar)
            .when(total_len == 0, |el| {
                let empty_msg = if is_matched_only && raw_buffered_len > 0 {
                    format!(
                        "仅看命中行模式：当前缓冲 {} 行，暂无命中已启用高亮规则的日志",
                        format_count(raw_buffered_len)
                    )
                } else if self.state.capture.active_device_id().is_some() {
                    "正在等待设备日志流入...".to_string()
                } else if self.state.focused_device.is_some() {
                    "该设备已停止采集且缓冲为空，点击左侧设备可重新开始采集".to_string()
                } else {
                    "请在左侧选择一个在线设备开始采集日志".to_string()
                };
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .text_color(theme::text_muted())
                        .child(empty_msg),
                )
            })
            .when_some(unseen_new, |el, unseen| {
                el.child(
                    div()
                        .absolute()
                        .bottom_4()
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .id("jump-to-tail-pill")
                                .px_3p5()
                                .py_1p5()
                                .rounded_full()
                                .cursor_pointer()
                                .shadow_lg()
                                .bg(theme::accent_blue())
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_color(theme::text_primary())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dispatch(Action::UserScrolledToBottom, cx);
                                }))
                                .child(icon(Icon::ArrowDown, 12.0, theme::text_primary()))
                                .child(if unseen > 0 {
                                    format!("{} 条新日志 · 回到最新", format_count(unseen as usize))
                                } else {
                                    "已锁定回看 · 回到最新".to_string()
                                }),
                        ),
                )
            })
    }
}

impl Render for LogStreamView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let collapsed = self.state.sidebar_collapsed;
        let active_view = self.state.active_view.clone();
        let notice = self.state.status_notice.clone();

        let main_content = match active_view {
            ActiveView::LiveStream => {
                let snap = self.runtime.snapshot_handle().load_full();
                let drawer = render_detail_drawer(self, &snap, cx);
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(render_toolbar(self, cx))
                    .child(self.render_live_viewport(cx))
                    .children(drawer)
            }
            ActiveView::ArchiveLibrary => div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(render_archive_library(self, cx)),
            ActiveView::ArchiveViewer { .. } => div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(render_toolbar(self, cx))
                .child(render_archive_viewer(self, cx)),
        };

        div()
            .id("logstream-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_global_key_down))
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .bg(theme::bg_app())
            .text_color(theme::text_primary())
            .when(!collapsed, |el| el.child(render_sidebar(self, cx)))
            .child(main_content)
            .when_some(notice, |el, msg| {
                el.child(
                    div()
                        .id("status-toast")
                        .absolute()
                        .top_12()
                        .right_4()
                        .px_3()
                        .py_1p5()
                        .rounded_md()
                        .shadow_lg()
                        .bg(theme::bg_elevated())
                        .border_1()
                        .border_color(theme::accent_blue())
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(theme::text_primary())
                        .child(msg)
                        .child(
                            div()
                                .id("dismiss-toast")
                                .p_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(theme::border_strong()))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dispatch(Action::ClearStatusNotice, cx);
                                }))
                                .child(icon(Icon::Close, 12.0, theme::text_muted())),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use logstream_engine::EngineRuntime;
    use tempfile::tempdir;

    #[gpui::test]
    fn headless_ui_view_initializes_adds_custom_regex_searches_and_toggles_recording(
        cx: &mut TestAppContext,
    ) {
        let dir = tempdir().unwrap();
        let cfg = AppConfig::default();
        let runtime = EngineRuntime::new(
            dir.path().join("data"),
            dir.path().join("tmp"),
            &cfg,
        );
        #[cfg(feature = "mock-device")]
        runtime.mock_controls.set_paused(true);

        let view = cx.new(|cx| LogStreamView::new(Arc::clone(&runtime), cfg, cx));

        view.update(cx, |this, cx| {
            assert_eq!(this.state().active_view, ActiveView::LiveStream);
            #[cfg(feature = "mock-device")]
            assert!(this.state().capture.active_device_id().is_some());
            #[cfg(not(feature = "mock-device"))]
            {
                assert!(this.state().capture.active_device_id().is_none());
                let first_dev = this.state().devices[0].id.clone();
                this.dispatch(Action::SelectDevice(first_dev), cx);
                assert!(this.state().capture.active_device_id().is_some());
            }

            // Custom regex input submission
            let initial_rules = this.state().highlight_rules.len();
            this.regex_input().update(cx, |inp, cx| {
                inp.set_value(r"timeout|retry", cx);
            });
            this.submit_custom_regex_rule(cx);
            assert_eq!(this.state().highlight_rules.len(), initial_rules + 1);

            // Recording toggle
            this.dispatch(Action::StartRecording, cx);
            assert!(this.state().capture.is_recording());
            this.dispatch(Action::StopRecording, cx);
            assert!(!this.state().capture.is_recording());

            // Clear buffer + Archive library navigation
            this.dispatch(Action::ClearBuffer, cx);
            this.dispatch(Action::Navigate(ActiveView::ArchiveLibrary), cx);
            assert_eq!(this.state().active_view, ActiveView::ArchiveLibrary);

            this.dispatch(Action::DisconnectCurrentDevice, cx);
        });
    }
}
