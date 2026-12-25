use crate::types::{
    ActiveView, AppConfig, ArchiveFilter, ArchiveId, ArchiveKind, ArchiveMeta, CaptureMode,
    CaptureSession, DeviceId, DeviceInfo, FilterMode, HighlightRule, LineId, StreamMetrics,
    ViewportAnchor,
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Per-device session metadata preserved across device focus switches.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceSessionState {
    pub capturing: bool,
    pub recording: Option<CaptureMode>,
    pub anchor: ViewportAnchor,
    pub ring_oldest: Option<LineId>,
    pub ring_newest: Option<LineId>,
    pub selected_line: Option<LineId>,
}

impl Default for DeviceSessionState {
    fn default() -> Self {
        Self {
            capturing: false,
            recording: None,
            anchor: ViewportAnchor::FollowTail,
            ring_oldest: None,
            ring_newest: None,
            selected_line: None,
        }
    }
}

/// Complete pure application state managed by `reduce`.
#[derive(Debug, Clone, PartialEq)]
pub struct AppState {
    pub active_view: ActiveView,
    pub devices: Vec<DeviceInfo>,
    /// Device currently displayed in the LiveStream viewport (retained even when stopped/disconnected).
    pub focused_device: Option<DeviceId>,
    /// Active capture & recording state for `focused_device` (`Idle` if stopped/disconnected/none).
    pub capture: CaptureSession,
    /// Per-device session states (capturing, background recording, and saved viewport anchor/bounds).
    pub device_sessions: BTreeMap<DeviceId, DeviceSessionState>,
    pub anchor: ViewportAnchor,
    pub ring_oldest: Option<LineId>,
    pub ring_newest: Option<LineId>,
    pub highlight_rules: Vec<HighlightRule>,
    pub rules_revision: u64,
    pub filter_mode: FilterMode,
    pub selected_line: Option<LineId>,
    pub archives: Vec<ArchiveMeta>,
    pub archive_filter: ArchiveFilter,
    pub metrics: StreamMetrics,
    pub sidebar_collapsed: bool,
    pub config: AppConfig,
    pub next_archive_seq: u64,
    pub status_notice: Option<String>,
    pub search_query: String,
    pub search_matches: Arc<Vec<LineId>>,
    pub search_cursor: usize,
}

impl AppState {
    pub fn new(config: AppConfig) -> Self {
        let max_lines = config.max_preview_lines;
        let rules = config.default_highlight_rules.clone();
        Self {
            active_view: ActiveView::LiveStream,
            devices: Vec::new(),
            focused_device: None,
            capture: CaptureSession::Idle,
            device_sessions: BTreeMap::new(),
            anchor: ViewportAnchor::FollowTail,
            ring_oldest: None,
            ring_newest: None,
            highlight_rules: rules,
            rules_revision: 1,
            filter_mode: FilterMode::ColorizeOnly,
            selected_line: None,
            archives: Vec::new(),
            archive_filter: ArchiveFilter::All,
            metrics: StreamMetrics {
                max_lines,
                ..Default::default()
            },
            sidebar_collapsed: false,
            config,
            next_archive_seq: 1,
            status_notice: None,
            search_query: String::new(),
            search_matches: Arc::new(Vec::new()),
            search_cursor: 0,
        }
    }

    pub fn is_device_capturing(&self, id: &DeviceId) -> bool {
        if self.focused_device.as_ref() == Some(id) {
            return matches!(self.capture, CaptureSession::Active { .. });
        }
        self.device_sessions
            .get(id)
            .map(|s| s.capturing)
            .unwrap_or(false)
    }

    pub fn is_device_recording(&self, id: &DeviceId) -> bool {
        if self.focused_device.as_ref() == Some(id) {
            return self.capture.is_recording();
        }
        self.device_sessions
            .get(id)
            .map(|s| s.recording.is_some())
            .unwrap_or(false)
    }

    pub fn active_recording_ids(&self) -> Vec<ArchiveId> {
        let mut ids = Vec::new();
        if let Some(id) = self.capture.recording_archive_id() {
            ids.push(id.clone());
        }
        for (dev_id, sess) in &self.device_sessions {
            if self.focused_device.as_ref() == Some(dev_id) {
                continue;
            }
            if let Some(CaptureMode::Recording { archive_id, .. }) = &sess.recording {
                ids.push(archive_id.clone());
            }
        }
        ids
    }

    fn allocate_archive_id(&mut self, prefix: &str, now_ms: u64) -> ArchiveId {
        let seq = self.next_archive_seq;
        self.next_archive_seq = self.next_archive_seq.saturating_add(1);
        ArchiveId(format!("{prefix}_{now_ms}_{seq:04}"))
    }

    fn sync_focused_into_sessions(&mut self) {
        if let Some(dev_id) = self.focused_device.clone() {
            let (capturing, recording) = match &self.capture {
                CaptureSession::Active { device_id, mode } if device_id == &dev_id => (
                    true,
                    match mode {
                        CaptureMode::Recording { .. } => Some(mode.clone()),
                        CaptureMode::PreviewOnly => None,
                    },
                ),
                _ => (false, None),
            };
            self.device_sessions.insert(
                dev_id,
                DeviceSessionState {
                    capturing,
                    recording,
                    anchor: self.anchor,
                    ring_oldest: self.ring_oldest,
                    ring_newest: self.ring_newest,
                    selected_line: self.selected_line,
                },
            );
        }
    }
}

/// All user and engine intents dispatched into the pure reducer.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    DevicesUpdated(Vec<DeviceInfo>),
    SelectDevice(DeviceId),
    StopDeviceCapture(DeviceId),
    DisconnectCurrentDevice,
    DeviceDisconnected(DeviceId),
    StartRecording,
    StopRecording,
    RecordingProgress {
        archive_id: ArchiveId,
        written_lines: u64,
        raw_bytes: u64,
        compressed_bytes: u64,
    },
    SavePreviewSlice,
    UserScrolledUp {
        anchor: LineId,
        offset_px: f32,
    },
    UserScrolledToBottom,
    RingBoundsUpdated {
        oldest: Option<LineId>,
        newest: Option<LineId>,
        delta: u64,
    },
    UpdateHighlightRules(Vec<HighlightRule>),
    ToggleHighlightRule(String),
    AddHighlightRule(HighlightRule),
    RemoveHighlightRule(String),
    SetFilterMode(FilterMode),
    SelectLine(Option<LineId>),
    Navigate(ActiveView),
    ToggleSidebar,
    ArchivesLoaded(Vec<ArchiveMeta>),
    SetArchiveFilter(ArchiveFilter),
    OpenArchiveExternal(ArchiveId),
    RevealArchiveFolder(ArchiveId),
    DeleteArchive(ArchiveId),
    RenameArchive {
        archive_id: ArchiveId,
        new_title: String,
    },
    ClearBuffer,
    SetSearchQuery(String),
    SearchMatchesUpdated(Vec<LineId>),
    SearchNext,
    SearchPrev,
    ExportArchive {
        archive_id: ArchiveId,
        destination_path: String,
    },
    SetExternalEditor(Option<String>),
    UpdateMetrics(StreamMetrics),
    ClearStatusNotice,
    NotifyStatus(String),
}

/// Side-effect commands produced by `reduce` and executed by the outer runtime shell.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    FocusDevice {
        device_id: DeviceId,
        start_capture: bool,
    },
    StopDeviceCapture(DeviceId),
    BeginRecordingStream {
        archive_id: ArchiveId,
        device_id: DeviceId,
    },
    StopRecordingAndFinalize {
        archive_id: ArchiveId,
    },
    DumpRingToArchive {
        archive_id: ArchiveId,
        device_id: DeviceId,
        kind: ArchiveKind,
    },
    PersistPreviewSlice {
        archive_id: ArchiveId,
        device_id: DeviceId,
    },
    RebuildFilterIndex {
        rules_revision: u64,
    },
    RefreshArchiveLibrary,
    LoadArchiveForViewer {
        archive_id: ArchiveId,
    },
    ExtractAndOpenInEditor {
        archive_id: ArchiveId,
    },
    RevealArchiveInFolder {
        archive_id: ArchiveId,
    },
    DeleteArchiveFile {
        archive_id: ArchiveId,
    },
    RenameArchiveFile {
        archive_id: ArchiveId,
        new_title: String,
    },
    ClearRingBuffer,
    ExportArchiveFile {
        archive_id: ArchiveId,
        destination_path: String,
    },
    PersistConfig(AppConfig),
}

/// Clamps `anchor` against non-empty ring bounds so `oldest <= anchor_line <= newest` always holds.
fn clamp_anchor(
    anchor: ViewportAnchor,
    oldest: Option<LineId>,
    newest: Option<LineId>,
) -> ViewportAnchor {
    match (anchor, oldest, newest) {
        (
            ViewportAnchor::Pinned {
                anchor_line,
                offset_px,
                unseen_new_lines,
            },
            Some(old),
            Some(new),
        ) => {
            let clamped = if anchor_line < old {
                old
            } else if anchor_line > new {
                new
            } else {
                anchor_line
            };
            ViewportAnchor::Pinned {
                anchor_line: clamped,
                offset_px,
                unseen_new_lines,
            }
        }
        (ViewportAnchor::Pinned { .. }, None, _) | (ViewportAnchor::Pinned { .. }, _, None) => {
            ViewportAnchor::FollowTail
        }
        (other, _, _) => other,
    }
}

fn stop_device_capture_in_state(
    next: &mut AppState,
    target_id: &DeviceId,
    effects: &mut Vec<Effect>,
) {
    if next.focused_device.as_ref() == Some(target_id) {
        if let CaptureSession::Active { mode, .. } = &next.capture {
            if let CaptureMode::Recording { archive_id, .. } = mode {
                effects.push(Effect::StopRecordingAndFinalize {
                    archive_id: archive_id.clone(),
                });
            }
            next.capture = CaptureSession::Idle;
            effects.push(Effect::StopDeviceCapture(target_id.clone()));
            next.sync_focused_into_sessions();
        }
    } else if let Some(sess) = next.device_sessions.get_mut(target_id) {
        if sess.capturing {
            if let Some(CaptureMode::Recording { archive_id, .. }) = sess.recording.take() {
                effects.push(Effect::StopRecordingAndFinalize { archive_id });
            }
            sess.capturing = false;
            effects.push(Effect::StopDeviceCapture(target_id.clone()));
        }
    }
}

/// Pure state transition function: `(AppState, Action, now_ms) -> (AppState, Vec<Effect>)`.
pub fn reduce(state: &AppState, action: Action, now_ms: u64) -> (AppState, Vec<Effect>) {
    let mut next = state.clone();
    let mut effects = Vec::new();

    match action {
        Action::DevicesUpdated(devices) => {
            next.devices = devices;
        }

        Action::SelectDevice(target_id) => {
            if state.focused_device.as_ref() == Some(&target_id) {
                next.active_view = ActiveView::LiveStream;
                if matches!(state.capture, CaptureSession::Active { .. }) {
                    return (next, effects);
                }
                // Resume capture on the already-focused stopped/disconnected device while keeping its buffer.
                next.capture = CaptureSession::Active {
                    device_id: target_id.clone(),
                    mode: CaptureMode::PreviewOnly,
                };
                next.sync_focused_into_sessions();
                effects.push(Effect::FocusDevice {
                    device_id: target_id,
                    start_capture: true,
                });
                return (next, effects);
            }

            // Preserve the outgoing device's viewport and keep its background capture/recording running.
            next.sync_focused_into_sessions();

            let (start_capture, restored_mode) =
                if let Some(saved) = next.device_sessions.get(&target_id).cloned() {
                    next.anchor = clamp_anchor(saved.anchor, saved.ring_oldest, saved.ring_newest);
                    next.ring_oldest = saved.ring_oldest;
                    next.ring_newest = saved.ring_newest;
                    next.selected_line = saved.selected_line;
                    if saved.capturing {
                        (false, saved.recording.unwrap_or(CaptureMode::PreviewOnly))
                    } else {
                        (true, CaptureMode::PreviewOnly)
                    }
                } else {
                    next.anchor = ViewportAnchor::FollowTail;
                    next.ring_oldest = None;
                    next.ring_newest = None;
                    next.selected_line = None;
                    (true, CaptureMode::PreviewOnly)
                };

            next.focused_device = Some(target_id.clone());
            next.capture = CaptureSession::Active {
                device_id: target_id.clone(),
                mode: restored_mode,
            };
            next.sync_focused_into_sessions();
            next.search_matches = Arc::new(Vec::new());
            next.search_cursor = 0;
            next.active_view = ActiveView::LiveStream;
            effects.push(Effect::FocusDevice {
                device_id: target_id,
                start_capture,
            });
        }

        Action::StopDeviceCapture(target_id) => {
            stop_device_capture_in_state(&mut next, &target_id, &mut effects);
        }

        Action::DisconnectCurrentDevice => {
            if let Some(focused) = state.focused_device.clone() {
                stop_device_capture_in_state(&mut next, &focused, &mut effects);
            }
        }

        Action::DeviceDisconnected(disconnected_id) => {
            if next.focused_device.as_ref() == Some(&disconnected_id) {
                if let CaptureSession::Active { mode, .. } = &next.capture {
                    if let CaptureMode::Recording { archive_id, .. } = mode {
                        effects.push(Effect::StopRecordingAndFinalize {
                            archive_id: archive_id.clone(),
                        });
                    }
                    if next.config.auto_persist_preview_on_disconnect && next.ring_newest.is_some()
                    {
                        let slice_id = next.allocate_archive_id("slice", now_ms);
                        effects.push(Effect::PersistPreviewSlice {
                            archive_id: slice_id,
                            device_id: disconnected_id.clone(),
                        });
                    }
                    next.capture = CaptureSession::Idle;
                    next.sync_focused_into_sessions();
                    next.status_notice = Some(format!(
                        "设备 {} 已断开连接（已保留当前缓冲日志）",
                        disconnected_id.0
                    ));
                }
            } else if let Some(sess) = next.device_sessions.get_mut(&disconnected_id) {
                if sess.capturing {
                    if let Some(CaptureMode::Recording { archive_id, .. }) = sess.recording.take() {
                        effects.push(Effect::StopRecordingAndFinalize { archive_id });
                    }
                    let has_lines = sess.ring_newest.is_some();
                    sess.capturing = false;
                    if next.config.auto_persist_preview_on_disconnect && has_lines {
                        let slice_id = next.allocate_archive_id("slice", now_ms);
                        effects.push(Effect::PersistPreviewSlice {
                            archive_id: slice_id,
                            device_id: disconnected_id.clone(),
                        });
                    }
                    next.status_notice = Some(format!(
                        "后台设备 {} 已断开连接（已保留缓冲日志）",
                        disconnected_id.0
                    ));
                }
            }

            for dev in &mut next.devices {
                if dev.id == disconnected_id {
                    dev.online = false;
                }
            }
        }

        Action::StartRecording => {
            if let CaptureSession::Active {
                device_id,
                mode: CaptureMode::PreviewOnly,
            } = &state.capture
            {
                let archive_id = next.allocate_archive_id("rec", now_ms);
                next.capture = CaptureSession::Active {
                    device_id: device_id.clone(),
                    mode: CaptureMode::Recording {
                        archive_id: archive_id.clone(),
                        started_at_ms: now_ms,
                        written_lines: 0,
                        raw_bytes: 0,
                        compressed_bytes: 0,
                    },
                };
                next.sync_focused_into_sessions();
                effects.push(Effect::BeginRecordingStream {
                    archive_id,
                    device_id: device_id.clone(),
                });
            }
        }

        Action::StopRecording => {
            if let CaptureSession::Active {
                device_id,
                mode: CaptureMode::Recording { archive_id, .. },
            } = &state.capture
            {
                let finished_id = archive_id.clone();
                next.capture = CaptureSession::Active {
                    device_id: device_id.clone(),
                    mode: CaptureMode::PreviewOnly,
                };
                next.sync_focused_into_sessions();
                effects.push(Effect::StopRecordingAndFinalize {
                    archive_id: finished_id,
                });
            }
        }

        Action::RecordingProgress {
            archive_id,
            written_lines,
            raw_bytes,
            compressed_bytes,
        } => {
            if let CaptureSession::Active {
                mode:
                    CaptureMode::Recording {
                        archive_id: active_id,
                        written_lines: w,
                        raw_bytes: r,
                        compressed_bytes: c,
                        ..
                    },
                ..
            } = &mut next.capture
            {
                if *active_id == archive_id {
                    *w = written_lines;
                    *r = raw_bytes;
                    *c = compressed_bytes;
                }
            }
            for sess in next.device_sessions.values_mut() {
                if let Some(CaptureMode::Recording {
                    archive_id: active_id,
                    written_lines: w,
                    raw_bytes: r,
                    compressed_bytes: c,
                    ..
                }) = &mut sess.recording
                {
                    if *active_id == archive_id {
                        *w = written_lines;
                        *r = raw_bytes;
                        *c = compressed_bytes;
                    }
                }
            }
        }

        Action::SavePreviewSlice => {
            if let Some(device_id) = state.focused_device.clone() {
                let archive_id = next.allocate_archive_id("slice", now_ms);
                effects.push(Effect::DumpRingToArchive {
                    archive_id,
                    device_id,
                    kind: ArchiveKind::PreviewSlice {
                        max_lines: next.config.max_preview_lines,
                    },
                });
            }
        }

        Action::UserScrolledUp { anchor, offset_px } => {
            if next.ring_oldest.is_some() && next.ring_newest.is_some() {
                let unseen = match state.anchor {
                    ViewportAnchor::FollowTail => 0,
                    ViewportAnchor::Pinned {
                        unseen_new_lines, ..
                    } => unseen_new_lines,
                };
                next.anchor = clamp_anchor(
                    ViewportAnchor::Pinned {
                        anchor_line: anchor,
                        offset_px,
                        unseen_new_lines: unseen,
                    },
                    next.ring_oldest,
                    next.ring_newest,
                );
            }
        }

        Action::UserScrolledToBottom => {
            next.anchor = ViewportAnchor::FollowTail;
        }

        Action::RingBoundsUpdated {
            oldest,
            newest,
            delta,
        } => {
            next.ring_oldest = oldest;
            next.ring_newest = newest;
            next.anchor = match next.anchor {
                ViewportAnchor::FollowTail => ViewportAnchor::FollowTail,
                ViewportAnchor::Pinned {
                    anchor_line,
                    offset_px,
                    unseen_new_lines,
                } => clamp_anchor(
                    ViewportAnchor::Pinned {
                        anchor_line,
                        offset_px,
                        unseen_new_lines: unseen_new_lines.saturating_add(delta),
                    },
                    oldest,
                    newest,
                ),
            };
            if let (Some(sel), Some(old)) = (next.selected_line, oldest) {
                if sel < old {
                    next.selected_line = None;
                }
            }
        }

        Action::UpdateHighlightRules(rules) => {
            next.highlight_rules = rules.clone();
            next.rules_revision = next.rules_revision.saturating_add(1);
            next.config.default_highlight_rules = rules;
            if next.filter_mode == FilterMode::MatchedOnly {
                effects.push(Effect::RebuildFilterIndex {
                    rules_revision: next.rules_revision,
                });
            }
            effects.push(Effect::PersistConfig(next.config.clone()));
        }

        Action::ToggleHighlightRule(rule_id) => {
            let mut changed = false;
            for rule in &mut next.highlight_rules {
                if rule.id == rule_id {
                    rule.enabled = !rule.enabled;
                    changed = true;
                }
            }
            if changed {
                next.rules_revision = next.rules_revision.saturating_add(1);
                next.config.default_highlight_rules = next.highlight_rules.clone();
                if next.filter_mode == FilterMode::MatchedOnly {
                    effects.push(Effect::RebuildFilterIndex {
                        rules_revision: next.rules_revision,
                    });
                }
                effects.push(Effect::PersistConfig(next.config.clone()));
            }
        }

        Action::AddHighlightRule(rule) => {
            next.highlight_rules.push(rule);
            next.rules_revision = next.rules_revision.saturating_add(1);
            next.config.default_highlight_rules = next.highlight_rules.clone();
            if next.filter_mode == FilterMode::MatchedOnly {
                effects.push(Effect::RebuildFilterIndex {
                    rules_revision: next.rules_revision,
                });
            }
            effects.push(Effect::PersistConfig(next.config.clone()));
        }

        Action::RemoveHighlightRule(rule_id) => {
            let before = next.highlight_rules.len();
            next.highlight_rules.retain(|r| r.id != rule_id);
            if next.highlight_rules.len() != before {
                next.rules_revision = next.rules_revision.saturating_add(1);
                next.config.default_highlight_rules = next.highlight_rules.clone();
                if next.filter_mode == FilterMode::MatchedOnly {
                    effects.push(Effect::RebuildFilterIndex {
                        rules_revision: next.rules_revision,
                    });
                }
                effects.push(Effect::PersistConfig(next.config.clone()));
            }
        }

        Action::SetFilterMode(mode) => {
            if next.filter_mode != mode {
                next.filter_mode = mode;
                if let ViewportAnchor::Pinned {
                    anchor_line,
                    offset_px,
                    ..
                } = next.anchor
                {
                    next.anchor = ViewportAnchor::Pinned {
                        anchor_line,
                        offset_px,
                        unseen_new_lines: 0,
                    };
                }
                if mode == FilterMode::MatchedOnly {
                    effects.push(Effect::RebuildFilterIndex {
                        rules_revision: next.rules_revision,
                    });
                }
            }
        }

        Action::SelectLine(line) => {
            next.selected_line = line;
        }

        Action::Navigate(view) => {
            match &view {
                ActiveView::ArchiveLibrary => {
                    next.selected_line = None;
                    next.search_matches = Arc::new(Vec::new());
                    next.search_cursor = 0;
                    effects.push(Effect::RefreshArchiveLibrary);
                }
                ActiveView::ArchiveViewer { archive_id } => {
                    effects.push(Effect::LoadArchiveForViewer {
                        archive_id: archive_id.clone(),
                    });
                }
                ActiveView::LiveStream => {}
            }
            next.active_view = view;
        }

        Action::ToggleSidebar => {
            next.sidebar_collapsed = !next.sidebar_collapsed;
        }

        Action::ArchivesLoaded(mut list) => {
            list.sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms));
            next.archives = list;
        }

        Action::SetArchiveFilter(filter) => {
            next.archive_filter = filter;
        }

        Action::OpenArchiveExternal(archive_id) => {
            effects.push(Effect::ExtractAndOpenInEditor { archive_id });
        }

        Action::RevealArchiveFolder(archive_id) => {
            effects.push(Effect::RevealArchiveInFolder { archive_id });
        }

        Action::DeleteArchive(archive_id) => {
            if matches!(
                &next.active_view,
                ActiveView::ArchiveViewer { archive_id: open_id } if open_id == &archive_id
            ) {
                next.active_view = ActiveView::ArchiveLibrary;
            }
            next.archives.retain(|a| a.id != archive_id);
            effects.push(Effect::DeleteArchiveFile { archive_id });
        }

        Action::RenameArchive {
            archive_id,
            new_title,
        } => {
            let trimmed = new_title.trim().to_string();
            if !trimmed.is_empty() {
                for a in &mut next.archives {
                    if a.id == archive_id {
                        a.title = Some(trimmed.clone());
                    }
                }
                effects.push(Effect::RenameArchiveFile {
                    archive_id,
                    new_title: trimmed,
                });
            }
        }

        Action::ClearBuffer => {
            next.ring_oldest = None;
            next.ring_newest = None;
            next.selected_line = None;
            next.anchor = ViewportAnchor::FollowTail;
            next.search_matches = Arc::new(Vec::new());
            next.search_cursor = 0;
            next.sync_focused_into_sessions();
            effects.push(Effect::ClearRingBuffer);
        }

        Action::SetSearchQuery(query) => {
            next.search_query = query;
            next.search_cursor = 0;
            if next.search_query.is_empty() {
                next.search_matches = Arc::new(Vec::new());
            }
        }

        Action::SearchMatchesUpdated(matches) => {
            next.search_matches = Arc::new(matches);
            if next.search_matches.is_empty() {
                next.search_cursor = 0;
            } else if next.search_cursor >= next.search_matches.len() {
                next.search_cursor = next.search_matches.len() - 1;
            }
        }

        Action::SearchNext => {
            if !next.search_matches.is_empty() {
                next.search_cursor = (next.search_cursor + 1) % next.search_matches.len();
                let line = next.search_matches[next.search_cursor];
                next.selected_line = Some(line);
                if matches!(next.active_view, ActiveView::LiveStream) {
                    next.anchor = clamp_anchor(
                        ViewportAnchor::Pinned {
                            anchor_line: line,
                            offset_px: 0.0,
                            unseen_new_lines: 0,
                        },
                        next.ring_oldest,
                        next.ring_newest,
                    );
                }
            }
        }

        Action::SearchPrev => {
            if !next.search_matches.is_empty() {
                next.search_cursor = if next.search_cursor == 0 {
                    next.search_matches.len() - 1
                } else {
                    next.search_cursor - 1
                };
                let line = next.search_matches[next.search_cursor];
                next.selected_line = Some(line);
                if matches!(next.active_view, ActiveView::LiveStream) {
                    next.anchor = clamp_anchor(
                        ViewportAnchor::Pinned {
                            anchor_line: line,
                            offset_px: 0.0,
                            unseen_new_lines: 0,
                        },
                        next.ring_oldest,
                        next.ring_newest,
                    );
                }
            }
        }

        Action::ExportArchive {
            archive_id,
            destination_path,
        } => {
            effects.push(Effect::ExportArchiveFile {
                archive_id,
                destination_path,
            });
        }

        Action::SetExternalEditor(editor) => {
            next.config.external_editor_command = editor;
            effects.push(Effect::PersistConfig(next.config.clone()));
        }

        Action::UpdateMetrics(metrics) => {
            next.metrics = metrics;
        }

        Action::ClearStatusNotice => {
            next.status_notice = None;
        }

        Action::NotifyStatus(msg) => {
            next.status_notice = Some(msg);
        }
    }

    (next, effects)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::RainbowColorMode;
    use proptest::prelude::*;

    fn dev(name: &str) -> DeviceId {
        DeviceId(name.to_string())
    }

    #[test]
    fn switching_device_preserves_background_capture_recording_and_viewport() {
        let state = AppState::new(AppConfig::default());
        let (state, effs) = reduce(&state, Action::SelectDevice(dev("dev-a")), 100);
        assert_eq!(
            effs,
            vec![Effect::FocusDevice {
                device_id: dev("dev-a"),
                start_capture: true,
            }]
        );

        let (state, _) = reduce(
            &state,
            Action::RingBoundsUpdated {
                oldest: Some(LineId(0)),
                newest: Some(LineId(500)),
                delta: 501,
            },
            150,
        );
        let (state, _) = reduce(
            &state,
            Action::UserScrolledUp {
                anchor: LineId(120),
                offset_px: 6.0,
            },
            160,
        );
        let (state, _) = reduce(&state, Action::SelectLine(Some(LineId(125))), 170);
        let (state, effs) = reduce(&state, Action::StartRecording, 200);
        assert!(matches!(
            effs.as_slice(),
            [Effect::BeginRecordingStream { .. }]
        ));
        let rec_id = state.capture.recording_archive_id().unwrap().clone();

        // Switch focus to dev-b: dev-a keeps capturing and recording in background.
        let (state, effs) = reduce(&state, Action::SelectDevice(dev("dev-b")), 300);
        assert_eq!(state.focused_device, Some(dev("dev-b")));
        assert_eq!(
            state.capture,
            CaptureSession::Active {
                device_id: dev("dev-b"),
                mode: CaptureMode::PreviewOnly,
            }
        );
        assert!(state.is_device_capturing(&dev("dev-a")));
        assert!(state.is_device_recording(&dev("dev-a")));
        assert_eq!(
            effs,
            vec![Effect::FocusDevice {
                device_id: dev("dev-b"),
                start_capture: true,
            }]
        );

        // Switch back to dev-a: restores anchor, selected_line, and recording without restarting capture.
        let (state, effs) = reduce(&state, Action::SelectDevice(dev("dev-a")), 400);
        assert_eq!(state.focused_device, Some(dev("dev-a")));
        assert_eq!(state.capture.recording_archive_id(), Some(&rec_id));
        assert_eq!(state.selected_line, Some(LineId(125)));
        assert_eq!(
            state.anchor,
            ViewportAnchor::Pinned {
                anchor_line: LineId(120),
                offset_px: 6.0,
                unseen_new_lines: 0,
            }
        );
        assert_eq!(
            effs,
            vec![Effect::FocusDevice {
                device_id: dev("dev-a"),
                start_capture: false,
            }]
        );

        // Explicitly stopping dev-b in background emits StopDeviceCapture(dev-b) without disturbing dev-a.
        let (state, effs) = reduce(&state, Action::StopDeviceCapture(dev("dev-b")), 500);
        assert!(!state.is_device_capturing(&dev("dev-b")));
        assert!(state.is_device_capturing(&dev("dev-a")));
        assert_eq!(effs, vec![Effect::StopDeviceCapture(dev("dev-b"))]);
    }

    #[test]
    fn disconnect_while_recording_finalizes_and_optionally_persists_slice() {
        let mut cfg = AppConfig::default();
        cfg.auto_persist_preview_on_disconnect = true;
        let state = AppState::new(cfg);
        let (state, _) = reduce(&state, Action::SelectDevice(dev("dev-a")), 100);
        let (state, _) = reduce(
            &state,
            Action::RingBoundsUpdated {
                oldest: Some(LineId(0)),
                newest: Some(LineId(99)),
                delta: 100,
            },
            150,
        );
        let (state, _) = reduce(&state, Action::StartRecording, 200);
        let (state, effs) = reduce(&state, Action::DeviceDisconnected(dev("dev-a")), 300);

        assert_eq!(state.capture, CaptureSession::Idle);
        // Focused device stays set so buffered logs remain inspectable.
        assert_eq!(state.focused_device, Some(dev("dev-a")));
        assert!(effs
            .iter()
            .any(|e| matches!(e, Effect::StopRecordingAndFinalize { .. })));
        assert!(effs
            .iter()
            .any(|e| matches!(e, Effect::PersistPreviewSlice { .. })));
    }

    #[test]
    fn pinned_anchor_clamps_on_ring_eviction_and_accumulates_unseen() {
        let state = AppState::new(AppConfig::default());
        let (state, _) = reduce(
            &state,
            Action::RingBoundsUpdated {
                oldest: Some(LineId(0)),
                newest: Some(LineId(1000)),
                delta: 1001,
            },
            100,
        );
        let (state, _) = reduce(
            &state,
            Action::UserScrolledUp {
                anchor: LineId(10),
                offset_px: 4.5,
            },
            110,
        );
        let (state, _) = reduce(
            &state,
            Action::RingBoundsUpdated {
                oldest: Some(LineId(50)),
                newest: Some(LineId(1050)),
                delta: 50,
            },
            120,
        );

        assert_eq!(
            state.anchor,
            ViewportAnchor::Pinned {
                anchor_line: LineId(50),
                offset_px: 4.5,
                unseen_new_lines: 50,
            }
        );
    }

    #[test]
    fn rules_revision_strictly_monotonic_and_triggers_filter_rebuild() {
        let state = AppState::new(AppConfig::default());
        let rev0 = state.rules_revision;
        let (state, effs) = reduce(&state, Action::SetFilterMode(FilterMode::MatchedOnly), 100);
        assert!(effs
            .iter()
            .any(|e| matches!(e, Effect::RebuildFilterIndex { .. })));

        let new_rule = HighlightRule {
            id: "r-new".into(),
            name: "Custom".into(),
            pattern: "foo".into(),
            enabled: true,
            priority: 10,
            color_mode: RainbowColorMode::HashMatchedText,
        };
        let (state, effs) = reduce(&state, Action::AddHighlightRule(new_rule), 200);
        assert!(state.rules_revision > rev0);
        assert!(effs.iter().any(|e| matches!(
            e,
            Effect::RebuildFilterIndex { rules_revision } if *rules_revision == state.rules_revision
        )));
    }

    #[derive(Debug, Clone)]
    enum Step {
        SelectDevice(u8),
        StopDevice(u8),
        StartRec,
        StopRec,
        Disconnect(u8),
        ScrollUp(u64),
        ScrollBottom,
        PushLines(u64),
        ToggleRule,
        SaveSlice,
    }

    fn arb_step() -> impl Strategy<Value = Step> {
        prop_oneof![
            (0u8..3).prop_map(Step::SelectDevice),
            (0u8..3).prop_map(Step::StopDevice),
            Just(Step::StartRec),
            Just(Step::StopRec),
            (0u8..3).prop_map(Step::Disconnect),
            (0u64..1000).prop_map(Step::ScrollUp),
            Just(Step::ScrollBottom),
            (1u64..500).prop_map(Step::PushLines),
            Just(Step::ToggleRule),
            Just(Step::SaveSlice),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2_000))]
        #[test]
        fn prop_state_machine_invariants_always_hold(steps in prop::collection::vec(arb_step(), 1..80)) {
            let mut state = AppState::new(AppConfig::default());
            let mut next_line: u64 = 0;
            let mut now_ms: u64 = 1000;
            let max_lines: u64 = 200;

            for step in steps {
                now_ms += 17;
                let prev_rev = state.rules_revision;
                let prev_recs = state.active_recording_ids();

                let action = match step {
                    Step::SelectDevice(i) => {
                        Action::SelectDevice(DeviceId(format!("dev-{i}")))
                    }
                    Step::StopDevice(i) => {
                        Action::StopDeviceCapture(DeviceId(format!("dev-{i}")))
                    }
                    Step::StartRec => Action::StartRecording,
                    Step::StopRec => Action::StopRecording,
                    Step::Disconnect(i) => Action::DeviceDisconnected(DeviceId(format!("dev-{i}"))),
                    Step::ScrollUp(line) => Action::UserScrolledUp {
                        anchor: LineId(line),
                        offset_px: 0.0,
                    },
                    Step::ScrollBottom => Action::UserScrolledToBottom,
                    Step::PushLines(delta) => {
                        next_line = next_line.saturating_add(delta);
                        let newest = LineId(next_line - 1);
                        let oldest = LineId(next_line.saturating_sub(max_lines));
                        Action::RingBoundsUpdated {
                            oldest: Some(oldest),
                            newest: Some(newest),
                            delta,
                        }
                    }
                    Step::ToggleRule => Action::ToggleHighlightRule("rule-error".into()),
                    Step::SaveSlice => Action::SavePreviewSlice,
                };

                let (next_state, effects) = reduce(&state, action, now_ms);

                // Invariant 1: Anchor never out of bounds when ring is non-empty.
                if let (
                    ViewportAnchor::Pinned { anchor_line, .. },
                    Some(oldest),
                    Some(newest),
                ) = (next_state.anchor, next_state.ring_oldest, next_state.ring_newest)
                {
                    prop_assert!(anchor_line >= oldest && anchor_line <= newest);
                }

                // Invariant 2: If ANY active recording (focused or background) ended,
                // StopRecordingAndFinalize MUST be emitted for it.
                let next_recs = next_state.active_recording_ids();
                for old_rec in prev_recs {
                    if !next_recs.contains(&old_rec) {
                        let has_finalize = effects.iter().any(|e| matches!(
                            e,
                            Effect::StopRecordingAndFinalize { archive_id } if archive_id == &old_rec
                        ));
                        prop_assert!(has_finalize);
                    }
                }

                // Invariant 3: rules_revision never decreases.
                prop_assert!(next_state.rules_revision >= prev_rev);

                state = next_state;
            }
        }
    }
}
