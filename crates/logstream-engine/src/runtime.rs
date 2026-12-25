use crate::archive::{ArchiveStore, RecordingWriter};
use crate::filter::{FilterEngine, FilterIndex};
use crate::provider::{CommandStreamProvider, CompositeDeviceProvider, DeviceProvider};
#[cfg(feature = "mock-device")]
use crate::provider::{MockControls, MockHighFreqProvider};
use crate::ring::{ChunkedRingBuffer, RingSnapshot};
use arc_swap::ArcSwap;
use crossbeam_channel::{bounded, Receiver, Sender, TrySendError};
use logstream_core::{
    AppConfig, ArchiveId, ArchiveKind, ArchiveMeta, DeviceId, DeviceInfo, Effect, FilterMode,
    HighlightRule, LineId, StreamMetrics,
};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const BATCH_MAX_LINES: usize = 256;
const BATCH_FLUSH_MS: u64 = 16;
const RECORDING_CHANNEL_CAPACITY: usize = 256;
const CONTROL_EVENT_CHANNEL_CAPACITY: usize = 256;
const MAX_REUSABLE_LINE_BUF_CAP: usize = 64 * 1024;
/// Maximum number of stopped/disconnected background device ring buffers kept in memory (LRU).
const MAX_INACTIVE_CACHED_SESSIONS: usize = 4;

/// Low-frequency control events pushed from the engine back to the UI shell.
/// High-frequency ring updates are coalesced atomically via `take_ring_update()`
/// so the event channel can never back up or leak memory.
#[derive(Debug, Clone)]
pub enum EngineEvent {
    MetricsUpdated(StreamMetrics),
    RecordingProgress {
        archive_id: ArchiveId,
        written_lines: u64,
        raw_bytes: u64,
        compressed_bytes: u64,
    },
    ArchiveFinalized(ArchiveMeta),
    ArchivesRefreshed(Vec<ArchiveMeta>),
    ArchiveLoadedForViewer {
        meta: ArchiveMeta,
        snapshot: Arc<RingSnapshot>,
    },
    DeviceDisconnected(DeviceId),
    StatusNotice(String),
}

enum RecordCommand {
    Batch(Arc<Vec<String>>),
    Finish,
}

struct ActiveRecorder {
    archive_id: ArchiveId,
    tx: Sender<RecordCommand>,
    join: Option<JoinHandle<()>>,
}

struct ActiveCapture {
    stop_flag: Arc<AtomicBool>,
    cancel_stream: Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>,
    join: Option<JoinHandle<()>>,
}

struct DeviceSessionRuntime {
    ring: Arc<Mutex<ChunkedRingBuffer>>,
    snapshot_handle: Arc<ArcSwap<RingSnapshot>>,
    active_capture: Mutex<Option<ActiveCapture>>,
    active_recorder: Arc<Mutex<Option<ActiveRecorder>>>,
    force_flush_capture: Arc<AtomicBool>,
    buffered_lines: Arc<AtomicU64>,
    last_accessed_seq: AtomicU64,
}

impl DeviceSessionRuntime {
    fn new(max_lines: usize, access_seq: u64) -> Arc<Self> {
        let ring = ChunkedRingBuffer::new(max_lines);
        let snapshot_handle = ring.snapshot_handle();
        Arc::new(Self {
            ring: Arc::new(Mutex::new(ring)),
            snapshot_handle,
            active_capture: Mutex::new(None),
            active_recorder: Arc::new(Mutex::new(None)),
            force_flush_capture: Arc::new(AtomicBool::new(false)),
            buffered_lines: Arc::new(AtomicU64::new(0)),
            last_accessed_seq: AtomicU64::new(access_seq),
        })
    }

    fn is_capturing(&self) -> bool {
        self.active_capture
            .lock()
            .ok()
            .and_then(|g| {
                g.as_ref()
                    .map(|cap| !cap.stop_flag.load(Ordering::Relaxed) && cap.join.as_ref().map(|j| !j.is_finished()).unwrap_or(false))
            })
            .unwrap_or(false)
    }

    fn is_recording(&self) -> bool {
        self.active_recorder
            .lock()
            .ok()
            .map(|g| g.is_some())
            .unwrap_or(false)
    }

    fn stop_capture_sync(&self) {
        let taken = self.active_capture.lock().ok().and_then(|mut g| g.take());
        if let Some(mut cap) = taken {
            cap.stop_flag.store(true, Ordering::SeqCst);
            if let Ok(mut cancel_guard) = cap.cancel_stream.lock() {
                if let Some(cancel) = cancel_guard.take() {
                    cancel();
                }
            }
            if let Some(handle) = cap.join.take() {
                let _ = handle.join();
            }
        }
    }

    fn stop_recording_sync(&self) {
        let taken = self.active_recorder.lock().ok().and_then(|mut g| g.take());
        if let Some(mut rec) = taken {
            let _ = rec.tx.send(RecordCommand::Finish);
            if let Some(handle) = rec.join.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Imperative runtime shell coordinating per-device capture threads, independent ring buffers,
/// Tee recording, incremental background filter index, archive store, config persistence,
/// and deterministic graceful shutdown.
pub struct EngineRuntime {
    pub config_path: PathBuf,
    pub archive_store: ArchiveStore,
    #[cfg(feature = "mock-device")]
    pub mock_controls: Arc<MockControls>,
    provider: Arc<dyn DeviceProvider>,
    sessions: Mutex<HashMap<DeviceId, Arc<DeviceSessionRuntime>>>,
    focused_device: Mutex<Option<DeviceId>>,
    access_clock: AtomicU64,
    /// Lock-free snapshot of whichever device is currently focused in the UI.
    snapshot_handle: Arc<ArcSwap<RingSnapshot>>,
    ring_dirty: AtomicBool,
    pending_ring_delta: AtomicU64,
    filter_engine: Arc<Mutex<FilterEngine>>,
    filter_handle: Arc<ArcSwap<FilterIndex>>,
    filter_mode: Arc<Mutex<FilterMode>>,
    bg_tasks: Mutex<Vec<JoinHandle<()>>>,
    shutting_down: AtomicBool,
    dropped_recording_batches: Arc<AtomicU64>,
    event_tx: Sender<EngineEvent>,
    event_rx: Receiver<EngineEvent>,
    epoch: Instant,
    max_lines: usize,
    devices_cache: Mutex<Vec<DeviceInfo>>,
}

pub type SharedRuntime = Arc<EngineRuntime>;

impl EngineRuntime {
    pub fn new(data_dir: PathBuf, temp_dir: PathBuf, config: &AppConfig) -> Arc<Self> {
        let archives_dir = data_dir.join("archives");
        let config_path = data_dir.join("config.json");
        let _ = fs::create_dir_all(&archives_dir);

        let mut providers: Vec<Arc<dyn DeviceProvider>> = Vec::new();
        #[cfg(feature = "mock-device")]
        let mock_controls = {
            let controls = Arc::new(MockControls::new(5_000));
            providers.push(Arc::new(MockHighFreqProvider::new(Arc::clone(&controls))));
            controls
        };
        providers.push(Arc::new(CommandStreamProvider::with_default_presets()));
        let provider: Arc<dyn DeviceProvider> = Arc::new(CompositeDeviceProvider::new(providers));

        let empty_ring = ChunkedRingBuffer::new(config.max_preview_lines);
        let snapshot_handle = empty_ring.snapshot_handle();

        let filter_engine = FilterEngine::new(1, &config.default_highlight_rules);
        let filter_handle = filter_engine.index_handle();

        // Strictly bounded control event channel: never grows unboundedly if UI is throttled.
        let (event_tx, event_rx) = bounded(CONTROL_EVENT_CHANNEL_CAPACITY);
        let archive_store = ArchiveStore::new(archives_dir, temp_dir);
        let _ = archive_store.cleanup_temp_cache();

        let devices = provider.poll_devices();

        Arc::new(Self {
            config_path,
            archive_store,
            #[cfg(feature = "mock-device")]
            mock_controls,
            provider,
            sessions: Mutex::new(HashMap::new()),
            focused_device: Mutex::new(None),
            access_clock: AtomicU64::new(1),
            snapshot_handle,
            ring_dirty: AtomicBool::new(false),
            pending_ring_delta: AtomicU64::new(0),
            filter_engine: Arc::new(Mutex::new(filter_engine)),
            filter_handle,
            filter_mode: Arc::new(Mutex::new(FilterMode::ColorizeOnly)),
            bg_tasks: Mutex::new(Vec::new()),
            shutting_down: AtomicBool::new(false),
            dropped_recording_batches: Arc::new(AtomicU64::new(0)),
            event_tx,
            event_rx,
            epoch: Instant::now(),
            max_lines: config.max_preview_lines,
            devices_cache: Mutex::new(devices),
        })
    }

    #[inline]
    fn send_event_nonblocking(&self, ev: EngineEvent) {
        let _ = self.event_tx.try_send(ev);
    }

    fn get_or_create_session(&self, device_id: &DeviceId) -> Arc<DeviceSessionRuntime> {
        let seq = self.access_clock.fetch_add(1, Ordering::Relaxed);
        let mut guard = self.sessions.lock().expect("sessions lock poisoned");
        let entry = guard
            .entry(device_id.clone())
            .or_insert_with(|| DeviceSessionRuntime::new(self.max_lines, seq));
        entry.last_accessed_seq.store(seq, Ordering::Relaxed);
        Arc::clone(entry)
    }

    fn get_session(&self, device_id: &DeviceId) -> Option<Arc<DeviceSessionRuntime>> {
        self.sessions
            .lock()
            .ok()
            .and_then(|g| g.get(device_id).cloned())
    }

    fn focused_device_id(&self) -> Option<DeviceId> {
        self.focused_device.lock().ok().and_then(|g| g.clone())
    }

    fn is_focused(&self, device_id: &DeviceId) -> bool {
        self.focused_device
            .lock()
            .ok()
            .map(|g| g.as_ref() == Some(device_id))
            .unwrap_or(false)
    }

    /// Returns the number of currently buffered lines for a given device (lock-free atomic read).
    pub fn device_buffered_lines(&self, device_id: &DeviceId) -> usize {
        self.get_session(device_id)
            .map(|s| s.buffered_lines.load(Ordering::Relaxed) as usize)
            .unwrap_or(0)
    }

    /// Evicts oldest inactive (non-focused, non-capturing, non-recording) cached sessions
    /// beyond `MAX_INACTIVE_CACHED_SESSIONS` so idle device buffers stay strictly bounded.
    fn evict_inactive_sessions_lru(&self) {
        let focused = self.focused_device_id();
        let Ok(mut guard) = self.sessions.lock() else {
            return;
        };
        let mut inactive: Vec<(DeviceId, u64)> = guard
            .iter()
            .filter(|(id, sess)| {
                focused.as_ref() != Some(*id) && !sess.is_capturing() && !sess.is_recording()
            })
            .map(|(id, sess)| (id.clone(), sess.last_accessed_seq.load(Ordering::Relaxed)))
            .collect();

        if inactive.len() <= MAX_INACTIVE_CACHED_SESSIONS {
            return;
        }
        inactive.sort_by_key(|(_, seq)| *seq);
        let to_evict = inactive.len() - MAX_INACTIVE_CACHED_SESSIONS;
        for (id, _) in inactive.into_iter().take(to_evict) {
            guard.remove(&id);
        }
    }

    /// Spawns a tracked background I/O task that is guaranteed to be joined on `shutdown()`.
    fn spawn_tracked<F>(&self, f: F)
    where
        F: FnOnce() + Send + 'static,
    {
        let handle = thread::spawn(f);
        self.track_handle(handle);
    }

    fn track_handle(&self, handle: JoinHandle<()>) {
        if let Ok(mut guard) = self.bg_tasks.lock() {
            // Reap already-finished handles so the vector stays tiny.
            guard.retain(|h| !h.is_finished());
            guard.push(handle);
        }
    }

    /// Monotonic milliseconds since runtime startup (used for glow decay & state machine timestamps).
    #[inline]
    pub fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    /// Wall-clock unix milliseconds (for `ArchiveMeta::created_at_ms`).
    pub fn unix_now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    pub fn snapshot_handle(&self) -> Arc<ArcSwap<RingSnapshot>> {
        Arc::clone(&self.snapshot_handle)
    }

    pub fn filter_handle(&self) -> Arc<ArcSwap<FilterIndex>> {
        Arc::clone(&self.filter_handle)
    }

    /// Coalesced lock-free ring update check for the UI frame loop.
    /// Returns `Some((oldest, newest, accumulated_delta))` at most once per UI poll tick.
    pub fn take_ring_update(&self) -> Option<(Option<LineId>, Option<LineId>, u64)> {
        if !self.ring_dirty.swap(false, Ordering::AcqRel) {
            return None;
        }
        let delta = self.pending_ring_delta.swap(0, Ordering::AcqRel);
        let snap = self.snapshot_handle.load();
        Some((snap.oldest_opt(), snap.newest_line_id, delta))
    }

    pub fn poll_devices(&self) -> Vec<DeviceInfo> {
        let devices = self.provider.poll_devices();
        if let Ok(mut guard) = self.devices_cache.lock() {
            *guard = devices.clone();
        }
        devices
    }

    pub fn drain_events(&self) -> Vec<EngineEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn set_filter_mode(&self, mode: FilterMode) {
        if let Ok(mut guard) = self.filter_mode.lock() {
            *guard = mode;
        }
    }

    pub fn load_config(data_dir: &PathBuf) -> AppConfig {
        let path = data_dir.join("config.json");
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn device_name_for(&self, id: &DeviceId) -> String {
        self.devices_cache
            .lock()
            .ok()
            .and_then(|list| {
                list.iter()
                    .find(|d| d.id == *id)
                    .map(|d| d.display_name.clone())
            })
            .unwrap_or_else(|| id.0.clone())
    }

    /// Deterministic, idempotent graceful shutdown:
    /// 1. Stops ALL active device captures (flushing in-flight tail lines and killing child procs).
    /// 2. Finalizes ALL active recordings (`fsync` + atomic `.lsarc.tmp` -> `.lsarc` rename).
    /// 3. Joins all tracked background I/O tasks (previously stopped recordings, slice exports, config saves).
    /// 4. Cleans up extracted external-editor temp cache.
    pub fn shutdown(&self) {
        if self.shutting_down.swap(true, Ordering::SeqCst) {
            return;
        }
        let all_sessions: Vec<Arc<DeviceSessionRuntime>> = self
            .sessions
            .lock()
            .ok()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default();

        for sess in &all_sessions {
            sess.stop_capture_sync();
        }
        for sess in &all_sessions {
            sess.stop_recording_sync();
        }

        let handles: Vec<JoinHandle<()>> = self
            .bg_tasks
            .lock()
            .ok()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();
        for h in handles {
            let _ = h.join();
        }
        let _ = self.archive_store.cleanup_temp_cache();
    }

    /// Executes a single `Effect` produced by `logstream_core::reduce`.
    pub fn execute_effect(
        self: &Arc<Self>,
        effect: Effect,
        rules: &[HighlightRule],
        external_editor: Option<&str>,
    ) {
        if self.shutting_down.load(Ordering::Relaxed) {
            return;
        }

        match effect {
            Effect::FocusDevice {
                device_id,
                start_capture,
            } => {
                let session = self.get_or_create_session(&device_id);
                if let Ok(mut fg) = self.focused_device.lock() {
                    *fg = Some(device_id.clone());
                }

                // Immediately swap UI viewport snapshot to the target device's preserved ring buffer.
                let snap = session.snapshot_handle.load_full();
                self.snapshot_handle.store(Arc::clone(&snap));

                // Rebuild filter index for the newly focused device's snapshot so MatchedOnly is accurate.
                if let Ok(mut eng) = self.filter_engine.lock() {
                    let rev = eng.load_index().rules_rev;
                    eng.rebuild(rev, rules, &snap);
                }

                self.pending_ring_delta.store(0, Ordering::Relaxed);
                self.ring_dirty.store(true, Ordering::Release);
                self.send_event_nonblocking(EngineEvent::MetricsUpdated(StreamMetrics {
                    lines_per_sec: 0.0,
                    buffered_lines: snap.len(),
                    max_lines: self.max_lines,
                    dropped_recording_batches: self
                        .dropped_recording_batches
                        .load(Ordering::Relaxed),
                }));

                if start_capture && !session.is_capturing() {
                    self.start_capture_for_session(device_id, session);
                }

                self.evict_inactive_sessions_lru();
            }

            Effect::StopDeviceCapture(device_id) => {
                if let Some(session) = self.get_session(&device_id) {
                    session.stop_capture_sync();
                }
                self.evict_inactive_sessions_lru();
            }

            Effect::BeginRecordingStream {
                archive_id,
                device_id,
            } => {
                let session = self.get_or_create_session(&device_id);
                self.start_recording_for_session(archive_id, device_id, session);
            }

            Effect::StopRecordingAndFinalize { archive_id } => {
                self.stop_recording_internal(&archive_id);
            }

            Effect::DumpRingToArchive {
                archive_id,
                device_id,
                kind: _,
            }
            | Effect::PersistPreviewSlice {
                archive_id,
                device_id,
            } => {
                let snapshot = self
                    .get_session(&device_id)
                    .map(|s| s.snapshot_handle.load_full())
                    .unwrap_or_else(|| self.snapshot_handle.load_full());
                let store = self.archive_store.clone();
                let device_name = self.device_name_for(&device_id);
                let max_lines = self.max_lines;
                let tx = self.event_tx.clone();
                let now_unix = Self::unix_now_ms();
                self.spawn_tracked(move || {
                    match store.save_preview_slice(
                        archive_id,
                        device_id,
                        device_name,
                        &snapshot,
                        max_lines,
                        now_unix,
                    ) {
                        Ok(meta) => {
                            let msg = format!(
                                "已保存预览切片 {}（{} 行，{:.1}x 压缩）",
                                meta.id.0,
                                meta.line_count,
                                meta.compression_ratio()
                            );
                            let _ = tx.try_send(EngineEvent::ArchiveFinalized(meta));
                            let _ = tx.try_send(EngineEvent::StatusNotice(msg));
                        }
                        Err(err) => {
                            let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                                "保存预览切片失败: {err}"
                            )));
                        }
                    }
                });
            }

            Effect::RebuildFilterIndex { rules_revision } => {
                let rules_owned = rules.to_vec();
                let snapshot = self.snapshot_handle.load_full();
                let filter_engine = Arc::clone(&self.filter_engine);
                let rt = Arc::clone(self);
                self.spawn_tracked(move || {
                    if let Ok(mut eng) = filter_engine.lock() {
                        eng.rebuild(rules_revision, &rules_owned, &snapshot);
                    }
                    // Notify UI to repaint immediately with the newly built filter index.
                    rt.ring_dirty.store(true, Ordering::Release);
                });
            }

            Effect::RefreshArchiveLibrary => {
                let store = self.archive_store.clone();
                let tx = self.event_tx.clone();
                self.spawn_tracked(move || match store.list_archives() {
                    Ok(list) => {
                        let _ = tx.try_send(EngineEvent::ArchivesRefreshed(list));
                    }
                    Err(err) => {
                        let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                            "读取归档列表失败: {err}"
                        )));
                    }
                });
            }

            Effect::LoadArchiveForViewer { archive_id } => {
                let store = self.archive_store.clone();
                let tx = self.event_tx.clone();
                let cap = self.max_lines.max(200_000);
                self.spawn_tracked(move || match store.load_archive_into_ring(&archive_id, cap) {
                    Ok((meta, ring)) => {
                        let snapshot = ring.load_snapshot();
                        let _ = tx.try_send(EngineEvent::ArchiveLoadedForViewer { meta, snapshot });
                    }
                    Err(err) => {
                        let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                            "打开归档失败: {err}"
                        )));
                    }
                });
            }

            Effect::ExtractAndOpenInEditor { archive_id } => {
                let store = self.archive_store.clone();
                let editor = external_editor.map(|s| s.to_string());
                let tx = self.event_tx.clone();
                self.spawn_tracked(move || {
                    match store.open_in_external_editor(&archive_id, editor.as_deref()) {
                        Ok(path) => {
                            let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                                "已解压并在外部编辑器打开: {}",
                                path.display()
                            )));
                        }
                        Err(err) => {
                            let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                                "外部编辑器打开失败: {err}"
                            )));
                        }
                    }
                });
            }

            Effect::RevealArchiveInFolder { archive_id } => {
                let store = self.archive_store.clone();
                let tx = self.event_tx.clone();
                self.spawn_tracked(move || match store.reveal_in_folder(&archive_id) {
                    Ok(path) => {
                        let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                            "已打开归档所在目录: {}",
                            path.display()
                        )));
                    }
                    Err(err) => {
                        let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                            "打开文件夹失败: {err}"
                        )));
                    }
                });
            }

            Effect::ClearRingBuffer => {
                if let Some(dev_id) = self.focused_device_id() {
                    if let Some(session) = self.get_session(&dev_id) {
                        if let Ok(mut ring) = session.ring.lock() {
                            ring.clear();
                        }
                        session.buffered_lines.store(0, Ordering::Relaxed);
                        let snap = session.snapshot_handle.load_full();
                        self.snapshot_handle.store(Arc::clone(&snap));
                        if let Ok(mut eng) = self.filter_engine.lock() {
                            let _ = eng.update_incremental(&snap);
                        }
                    }
                }
                self.pending_ring_delta.store(0, Ordering::Relaxed);
                self.ring_dirty.store(true, Ordering::Release);
            }

            Effect::RenameArchiveFile {
                archive_id,
                new_title,
            } => {
                let store = self.archive_store.clone();
                let tx = self.event_tx.clone();
                self.spawn_tracked(move || match store.rename_archive(&archive_id, new_title) {
                    Ok(meta) => {
                        let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                            "归档已重命名为 {}",
                            meta.display_title()
                        )));
                        if let Ok(list) = store.list_archives() {
                            let _ = tx.try_send(EngineEvent::ArchivesRefreshed(list));
                        }
                    }
                    Err(err) => {
                        let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                            "重命名失败: {err}"
                        )));
                    }
                });
            }

            Effect::DeleteArchiveFile { archive_id } => {
                let store = self.archive_store.clone();
                let tx = self.event_tx.clone();
                self.spawn_tracked(move || {
                    if let Err(err) = store.delete_archive(&archive_id) {
                        let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                            "删除归档失败: {err}"
                        )));
                    } else if let Ok(list) = store.list_archives() {
                        let _ = tx.try_send(EngineEvent::ArchivesRefreshed(list));
                    }
                });
            }

            Effect::ExportArchiveFile {
                archive_id,
                destination_path,
            } => {
                let store = self.archive_store.clone();
                let tx = self.event_tx.clone();
                self.spawn_tracked(move || {
                    let dest = PathBuf::from(&destination_path);
                    match store.export_archive(&archive_id, &dest) {
                        Ok(()) => {
                            let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                                "归档已导出至 {}",
                                dest.display()
                            )));
                        }
                        Err(err) => {
                            let _ = tx.try_send(EngineEvent::StatusNotice(format!(
                                "导出归档失败: {err}"
                            )));
                        }
                    }
                });
            }

            Effect::PersistConfig(cfg) => {
                let path = self.config_path.clone();
                self.spawn_tracked(move || {
                    if let Some(parent) = path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    if let Ok(json) = serde_json::to_string_pretty(&cfg) {
                        let _ = fs::write(path, json);
                    }
                });
            }
        }
    }

    fn start_capture_for_session(
        self: &Arc<Self>,
        device_id: DeviceId,
        session: Arc<DeviceSessionRuntime>,
    ) {
        // Ensure any stale finished handle is cleaned up first.
        session.stop_capture_sync();

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let cancel_stream: Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>> =
            Arc::new(Mutex::new(None));
        let cancel_slot = Arc::clone(&cancel_stream);
        let runtime = Arc::clone(self);
        let dev_id = device_id.clone();
        let sess_for_thread = Arc::clone(&session);

        let join = thread::spawn(move || {
            let opened = match runtime
                .provider
                .open_stream(&dev_id, Arc::clone(&stop_clone))
            {
                Ok(s) => s,
                Err(err) => {
                    runtime.send_event_nonblocking(EngineEvent::StatusNotice(format!(
                        "打开设备流失败: {err}"
                    )));
                    runtime.send_event_nonblocking(EngineEvent::DeviceDisconnected(dev_id));
                    return;
                }
            };

            let (reader, cancel_opt) = opened.into_parts();
            if let Ok(mut guard) = cancel_slot.lock() {
                *guard = cancel_opt;
            }
            // Close the TOCTOU window if stop_capture_sync ran while open_stream was executing.
            if stop_clone.load(Ordering::SeqCst) {
                if let Ok(mut guard) = cancel_slot.lock() {
                    if let Some(cancel) = guard.take() {
                        cancel();
                    }
                }
                return;
            }

            let mut buf_reader = BufReader::with_capacity(64 * 1024, reader);
            let mut raw_line = Vec::with_capacity(512);
            let mut batch_raw: Vec<Vec<u8>> = Vec::with_capacity(BATCH_MAX_LINES);
            let mut batch_strings: Vec<String> = Vec::with_capacity(BATCH_MAX_LINES);
            let mut last_flush = Instant::now();
            let mut last_metrics = Instant::now();
            let mut window_lines: u64 = 0;

            loop {
                if stop_clone.load(Ordering::Relaxed) {
                    if !batch_raw.is_empty() || !batch_strings.is_empty() {
                        runtime.flush_batch_for_session(
                            &dev_id,
                            &sess_for_thread,
                            &mut batch_raw,
                            &mut batch_strings,
                        );
                    }
                    break;
                }

                raw_line.clear();
                if raw_line.capacity() > MAX_REUSABLE_LINE_BUF_CAP {
                    raw_line.shrink_to(4096);
                }

                match buf_reader.read_until(b'\n', &mut raw_line) {
                    Ok(0) => {
                        if !batch_raw.is_empty() || !batch_strings.is_empty() {
                            runtime.flush_batch_for_session(
                                &dev_id,
                                &sess_for_thread,
                                &mut batch_raw,
                                &mut batch_strings,
                            );
                        }
                        if !stop_clone.load(Ordering::Relaxed) {
                            runtime.send_event_nonblocking(EngineEvent::DeviceDisconnected(
                                dev_id.clone(),
                            ));
                        }
                        break;
                    }
                    Ok(_) => {
                        let is_recording = sess_for_thread
                            .active_recorder
                            .lock()
                            .ok()
                            .map(|g| g.is_some())
                            .unwrap_or(false);
                        if is_recording {
                            let trimmed = raw_line.strip_suffix(b"\n").unwrap_or(&raw_line);
                            let trimmed = trimmed.strip_suffix(b"\r").unwrap_or(trimmed);
                            batch_strings.push(String::from_utf8_lossy(trimmed).into_owned());
                        }
                        batch_raw.push(raw_line.clone());
                        window_lines += 1;

                        let force_flush = sess_for_thread
                            .force_flush_capture
                            .swap(false, Ordering::AcqRel);
                        let should_flush = force_flush
                            || batch_raw.len() >= BATCH_MAX_LINES
                            || last_flush.elapsed() >= Duration::from_millis(BATCH_FLUSH_MS);
                        if should_flush {
                            runtime.flush_batch_for_session(
                                &dev_id,
                                &sess_for_thread,
                                &mut batch_raw,
                                &mut batch_strings,
                            );
                            last_flush = Instant::now();
                        }

                        if last_metrics.elapsed() >= Duration::from_millis(500) {
                            if runtime.is_focused(&dev_id) {
                                let secs = last_metrics.elapsed().as_secs_f64().max(0.001);
                                let lps = window_lines as f64 / secs;
                                let snap = sess_for_thread.snapshot_handle.load();
                                let metrics = StreamMetrics {
                                    lines_per_sec: lps,
                                    buffered_lines: snap.len(),
                                    max_lines: runtime.max_lines,
                                    dropped_recording_batches: runtime
                                        .dropped_recording_batches
                                        .load(Ordering::Relaxed),
                                };
                                runtime.send_event_nonblocking(EngineEvent::MetricsUpdated(
                                    metrics,
                                ));
                            }
                            window_lines = 0;
                            last_metrics = Instant::now();
                        }
                    }
                    Err(_) => {
                        if !batch_raw.is_empty() || !batch_strings.is_empty() {
                            runtime.flush_batch_for_session(
                                &dev_id,
                                &sess_for_thread,
                                &mut batch_raw,
                                &mut batch_strings,
                            );
                        }
                        if !stop_clone.load(Ordering::Relaxed) {
                            runtime.send_event_nonblocking(EngineEvent::DeviceDisconnected(
                                dev_id.clone(),
                            ));
                        }
                        break;
                    }
                }
            }

            // Release cancel closure so any captured Arcs/Child handles drop promptly.
            if let Ok(mut guard) = cancel_slot.lock() {
                let _ = guard.take();
            }
        });

        if let Ok(mut guard) = session.active_capture.lock() {
            *guard = Some(ActiveCapture {
                stop_flag,
                cancel_stream,
                join: Some(join),
            });
        }
    }

    fn flush_batch_for_session(
        &self,
        device_id: &DeviceId,
        session: &DeviceSessionRuntime,
        batch_raw: &mut Vec<Vec<u8>>,
        batch_strings: &mut Vec<String>,
    ) {
        let now_ms = self.now_ms();
        let delta = batch_raw.len() as u64;

        if delta > 0 {
            let snapshot = if let Ok(mut ring) = session.ring.lock() {
                ring.push_raw_batch(batch_raw.drain(..), now_ms)
            } else {
                batch_raw.clear();
                session.snapshot_handle.load_full()
            };
            session
                .buffered_lines
                .store(snapshot.len() as u64, Ordering::Relaxed);

            // Only the focused device drives the UI snapshot, filter index, and dirty notifications.
            if self.is_focused(device_id) {
                self.snapshot_handle.store(Arc::clone(&snapshot));
                let is_matched_only = self
                    .filter_mode
                    .lock()
                    .map(|m| *m == FilterMode::MatchedOnly)
                    .unwrap_or(false);
                if is_matched_only {
                    let (matched_delta, filter_changed) =
                        if let Ok(mut eng) = self.filter_engine.lock() {
                            eng.update_incremental(&snapshot)
                        } else {
                            (0, false)
                        };
                    if matched_delta > 0 {
                        self.pending_ring_delta
                            .fetch_add(matched_delta, Ordering::Relaxed);
                    }
                    if filter_changed {
                        self.ring_dirty.store(true, Ordering::Release);
                    }
                } else {
                    self.pending_ring_delta.fetch_add(delta, Ordering::Relaxed);
                    self.ring_dirty.store(true, Ordering::Release);
                }
            }
        }

        // Tee into this device's non-blocking bounded recording channel if active.
        if !batch_strings.is_empty() {
            let to_send = Arc::new(std::mem::take(batch_strings));
            if let Ok(guard) = session.active_recorder.lock() {
                if let Some(rec) = guard.as_ref() {
                    if let Err(TrySendError::Full(_)) =
                        rec.tx.try_send(RecordCommand::Batch(to_send))
                    {
                        self.dropped_recording_batches
                            .fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }
    }

    fn start_recording_for_session(
        &self,
        archive_id: ArchiveId,
        device_id: DeviceId,
        session: Arc<DeviceSessionRuntime>,
    ) {
        session.stop_recording_sync();

        let (tx, rx) = bounded::<RecordCommand>(RECORDING_CHANNEL_CAPACITY);
        let store = self.archive_store.clone();
        let dev_name = self.device_name_for(&device_id);
        let event_tx = self.event_tx.clone();
        let aid = archive_id.clone();
        let created_unix = Self::unix_now_ms();

        let join = thread::spawn(move || {
            let mut writer = match RecordingWriter::start(
                &store.archives_dir,
                aid.clone(),
                device_id,
                dev_name,
                created_unix,
                Vec::new(),
            ) {
                Ok(w) => w,
                Err(err) => {
                    let _ = event_tx.try_send(EngineEvent::StatusNotice(format!(
                        "启动全量录制失败: {err}"
                    )));
                    return;
                }
            };

            let mut last_progress = Instant::now();
            while let Ok(cmd) = rx.recv() {
                match cmd {
                    RecordCommand::Batch(lines) => {
                        if let Err(err) = writer.write_lines(&lines) {
                            let _ = event_tx.try_send(EngineEvent::StatusNotice(format!(
                                "录制写入失败: {err}"
                            )));
                            break;
                        }
                        if last_progress.elapsed() >= Duration::from_millis(500) {
                            let (written_lines, raw_bytes, compressed_bytes) = writer.stats();
                            let _ = event_tx.try_send(EngineEvent::RecordingProgress {
                                archive_id: aid.clone(),
                                written_lines,
                                raw_bytes,
                                compressed_bytes,
                            });
                            last_progress = Instant::now();
                        }
                    }
                    RecordCommand::Finish => break,
                }
            }

            let ended_unix = Self::unix_now_ms();
            match writer.finish(ended_unix, ArchiveKind::FullRecording { duration_ms: 0 }) {
                Ok(meta) => {
                    let msg = format!(
                        "全量录制已归档 {}（{} 行，{:.1}x 压缩）",
                        meta.id.0,
                        meta.line_count,
                        meta.compression_ratio()
                    );
                    let _ = event_tx.try_send(EngineEvent::ArchiveFinalized(meta));
                    let _ = event_tx.try_send(EngineEvent::StatusNotice(msg));
                }
                Err(err) => {
                    let _ = event_tx.try_send(EngineEvent::StatusNotice(format!(
                        "归档封装失败: {err}"
                    )));
                }
            }
        });

        if let Ok(mut guard) = session.active_recorder.lock() {
            *guard = Some(ActiveRecorder {
                archive_id,
                tx,
                join: Some(join),
            });
        }
    }

    /// Finds the session owning `archive_id`, requests an immediate tail flush, signals `Finish`,
    /// and tracks the finalizer thread so `shutdown()` always waits for `fsync` + rename.
    fn stop_recording_internal(&self, archive_id: &ArchiveId) {
        let all_sessions: Vec<Arc<DeviceSessionRuntime>> = self
            .sessions
            .lock()
            .ok()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default();

        for sess in all_sessions {
            let matches = sess
                .active_recorder
                .lock()
                .ok()
                .map(|g| g.as_ref().map(|r| &r.archive_id) == Some(archive_id))
                .unwrap_or(false);
            if !matches {
                continue;
            }
            sess.force_flush_capture.store(true, Ordering::Release);
            let deadline = Instant::now() + Duration::from_millis(25);
            while sess.force_flush_capture.load(Ordering::Acquire) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(1));
            }
            let taken = sess.active_recorder.lock().ok().and_then(|mut g| {
                if g.as_ref().map(|r| &r.archive_id) == Some(archive_id) {
                    g.take()
                } else {
                    None
                }
            });
            if let Some(mut rec) = taken {
                let _ = rec.tx.send(RecordCommand::Finish);
                if let Some(handle) = rec.join.take() {
                    self.track_handle(handle);
                }
            }
            break;
        }
    }
}

impl Drop for EngineRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use logstream_core::{AppConfig, ArchiveId, DeviceId};
    use tempfile::tempdir;

    #[test]
    fn graceful_shutdown_finalizes_active_recording_and_leaves_no_tmp_files() {
        let dir = tempdir().unwrap();
        let cfg = AppConfig::default();
        let runtime = EngineRuntime::new(dir.path().join("data"), dir.path().join("tmp"), &cfg);

        let shell_id = DeviceId("proc://system-heartbeat".to_string());
        let rec_id = ArchiveId("rec_shutdown_test".to_string());

        runtime.execute_effect(
            Effect::FocusDevice {
                device_id: shell_id.clone(),
                start_capture: true,
            },
            &cfg.default_highlight_rules,
            None,
        );
        runtime.execute_effect(
            Effect::BeginRecordingStream {
                archive_id: rec_id.clone(),
                device_id: shell_id,
            },
            &cfg.default_highlight_rules,
            None,
        );

        // Allow real OS process to emit at least 2-3 lines.
        thread::sleep(Duration::from_millis(800));

        // Trigger graceful shutdown WITHOUT calling StopRecording first.
        runtime.shutdown();
        // Idempotent second call must be a no-op.
        runtime.shutdown();

        let archives = runtime.archive_store.list_archives().unwrap();
        let saved = archives
            .iter()
            .find(|m| m.id == rec_id)
            .expect("shutdown must finalize active recording into .lsarc");
        assert!(
            saved.line_count > 0,
            "finalized recording should contain lines"
        );

        // Verify zero leftover .lsarc.tmp files in archives_dir.
        for entry in fs::read_dir(&runtime.archive_store.archives_dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().to_string();
            assert!(
                !name.ends_with(".tmp"),
                "found leftover tmp archive after graceful shutdown: {name}"
            );
        }
    }

    #[test]
    fn switching_devices_preserves_buffers_and_background_capture() {
        let dir = tempdir().unwrap();
        let cfg = AppConfig::default();
        let runtime = EngineRuntime::new(dir.path().join("data"), dir.path().join("tmp"), &cfg);

        let dev_a = DeviceId("proc://system-heartbeat".to_string());
        let dev_b = DeviceId("proc://nonexistent-second".to_string());

        runtime.execute_effect(
            Effect::FocusDevice {
                device_id: dev_a.clone(),
                start_capture: true,
            },
            &cfg.default_highlight_rules,
            None,
        );
        thread::sleep(Duration::from_millis(600));
        let count_a_before = runtime.snapshot_handle().load().len();
        assert!(
            count_a_before > 0,
            "dev_a should have buffered lines before switch"
        );

        // Focus dev_b: UI snapshot swaps to dev_b's empty buffer, but dev_a keeps capturing in background.
        runtime.execute_effect(
            Effect::FocusDevice {
                device_id: dev_b,
                start_capture: false,
            },
            &cfg.default_highlight_rules,
            None,
        );
        assert_eq!(runtime.snapshot_handle().load().len(), 0);
        thread::sleep(Duration::from_millis(550));

        // Focus back to dev_a: preserved lines + new lines captured in background are all present!
        runtime.execute_effect(
            Effect::FocusDevice {
                device_id: dev_a.clone(),
                start_capture: false,
            },
            &cfg.default_highlight_rules,
            None,
        );
        let count_a_after = runtime.snapshot_handle().load().len();
        assert!(
            count_a_after > count_a_before,
            "dev_a should have retained prior lines ({count_a_before}) and kept capturing in background (got {count_a_after})"
        );

        // Explicitly stopping dev_a must keep its buffered lines readable.
        runtime.execute_effect(
            Effect::StopDeviceCapture(dev_a.clone()),
            &cfg.default_highlight_rules,
            None,
        );
        assert!(runtime.device_buffered_lines(&dev_a) >= count_a_after);

        runtime.shutdown();
    }

    #[cfg(feature = "mock-device")]
    #[test]
    fn no_thread_or_child_leak_on_rapid_device_switching_including_paused_mock() {
        let dir = tempdir().unwrap();
        let cfg = AppConfig::default();
        let runtime = EngineRuntime::new(dir.path().join("data"), dir.path().join("tmp"), &cfg);

        runtime.mock_controls.set_paused(true);

        let mock_id = DeviceId(MockHighFreqProvider::DEVICE_ID.to_string());
        let shell_id = DeviceId("proc://system-heartbeat".to_string());

        let start = Instant::now();
        for i in 0..8 {
            let target = if i % 2 == 0 {
                mock_id.clone()
            } else {
                shell_id.clone()
            };
            runtime.execute_effect(
                Effect::FocusDevice {
                    device_id: target,
                    start_capture: i < 2,
                },
                &cfg.default_highlight_rules,
                None,
            );
            thread::sleep(Duration::from_millis(25));
        }

        runtime.shutdown();
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_secs(5),
            "rapid device switching stalled/leaked: elapsed={elapsed:?}"
        );
    }

    #[cfg(feature = "mock-device")]
    #[test]
    fn no_unbounded_memory_or_queue_growth_under_50k_lps_soak() {
        let dir = tempdir().unwrap();
        let cfg = AppConfig {
            max_preview_lines: 50_000,
            ..AppConfig::default()
        };
        let runtime = EngineRuntime::new(dir.path().join("data"), dir.path().join("tmp"), &cfg);

        runtime.mock_controls.set_rate(50_000);
        runtime.execute_effect(
            Effect::FocusDevice {
                device_id: DeviceId(MockHighFreqProvider::DEVICE_ID.to_string()),
                start_capture: true,
            },
            &cfg.default_highlight_rules,
            None,
        );

        thread::sleep(Duration::from_millis(1200));

        assert!(
            runtime.event_rx.len() <= CONTROL_EVENT_CHANNEL_CAPACITY,
            "control event channel exceeded capacity: {}",
            runtime.event_rx.len()
        );

        let snap = runtime.snapshot_handle().load_full();
        assert!(
            snap.len() <= 50_000,
            "ring snapshot exceeded max_preview_lines: {}",
            snap.len()
        );
        assert!(
            snap.physical_bytes() < 25 * 1024 * 1024,
            "ring physical_bytes exceeded 25 MiB cap: {}",
            snap.physical_bytes()
        );

        let coalesced = runtime.take_ring_update();
        assert!(coalesced.is_some());
        assert!(runtime.take_ring_update().is_none());

        runtime.shutdown();
    }
}
