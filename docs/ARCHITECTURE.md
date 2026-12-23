# Architecture

LogStream follows a strict dependency direction: **Core -> Engine -> UI -> App**. Core has no IO or UI dependencies, Engine has no GPUI dependency, and UI contains only view projection and GPUI-specific adapters.

`@text
logstream-app  (binary entry point)
   |-- logstream-ui       GPUI 0.3.0 view layer
   |-- logstream-engine   data plane
   |-- logstream-core     pure functional core
`@

## Crate Responsibilities

### `logstream-core`

Pure domain layer with **no IO, threads, clocks or GPUI**:

- `types.rs`: `AppConfig`, `AppState`, `Action`, `Effect`, `DeviceInfo`, `ArchiveMeta`, `HighlightRule`, color modes.
- `state.rs`: total `reduce(state, action, now_ms) -> (state, effects)` state machine covering device switching, recording, viewport anchoring, filtering, archives and persistence.
- `highlight.rs`: `RawSpan` priority resolution, overlap clipping and UTF-8-safe slicing; deterministic FNV-1a hash to OKLCH to sRGB conversion.
- `glow.rs`: arrival glow alpha decay and tail slide offset calculations.

State transitions are covered by property-based tests (`proptest`) in addition to deterministic unit tests.

### `logstream-engine`

Imperative data plane:

- **Ring buffer** (`ring.rs`): `ChunkedRingBuffer` stores lines in immutable chunks capped at 32 KiB or 512 lines; each line has 16-byte metadata (`offset`, `len`, `arrived_at_ms`). Snapshots are published lock-free through `ArcSwap<RingSnapshot>`; random access finds the owning chunk with binary search.
- **Providers** (`provider.rs`): `DeviceProvider` yields `OpenedStream` with a reader and cancellation closure. Sources include local processes, ADB, HDC and serial ports; the synthetic mock generator is compiled only with the `mock-device` feature. Child processes are killed and joined on cancellation/drop.
- **Runtime** (`runtime.rs`): one capture thread per selected device reads lines into reused buffers and flushes batches every 16 ms or 256 lines. `EngineRuntime` owns the ring, recorder tee, filter index, archive store, and a list of tracked background I/O tasks.
- **High-throughput backpressure (0.2.1)**: high-frequency ring changes are coalesced with an atomic `ring_dirty` flag and accumulated delta; the UI polls `take_ring_update()` once per tick. Low-frequency events use a bounded channel (256). This prevents event queues from growing without bound and eliminates capture-thread leaks when switching to a paused source.
- **Graceful shutdown (0.2.2)**: `EngineRuntime::shutdown()` is deterministic and idempotent. It stops capture and joins capture threads, signals/joins the recorder finalizer, joins all tracked background tasks (recording finalizers, archive operations, filter rebuilds), runs a final recorder cleanup so active recordings are finalized atomically into `.lsarc` without `.tmp` leftovers, and cleans the external-editor temp cache. `logstream-app` invokes it from GPUI `on_window_closed`/`on_app_quit` hooks, Unix `SIGINT`/`SIGTERM` handlers (libc signal flag + watcher thread), and a final safety call after the event loop returns.
- **Filtering** (`filter.rs`): `CompiledRuleSet` uses `RegexSet` for fast pre-checks then per-rule captures; `FilterEngine` incrementally indexes matched line IDs; `search_snapshot` and density minimap sampling stay bounded.
- **Archive store** (`archive.rs`): streaming `RecordingWriter` writes ZIP entries directly; metadata is stored uncompressed for fast listing; rename copies the compressed log entry verbatim (`raw_copy_file`); extraction uses an atomic temp file and enforces a 1 GiB LRU cache.

### `logstream-ui`

GPUI 0.3.0 projection layer:

- `LogStreamView` coordinates state reduction, engine events and view rendering.
- `uniform_list` virtualizes log rows; only visible rows are highlighted and styled.
- `ViewportHighlighter` keeps a 256-entry LRU keyed by `(LineId, rules_revision)`, so glow-decay redraws hit cache without rerunning regexes.
- Row animation requests the next frame only when a visible line is glowing or the tail is sliding; idle windows do not redraw continuously.
- The scrollbar minimap refreshes from sampled density buckets at 2 Hz.
- Archive Library and Archive Viewer render archived snapshots independently from the live ring. The live sidebar exposes mock controls only when `mock-device` is enabled; the default build lists real sources only.

### `logstream-app`

Minimal desktop shell: resolves the data directory, loads `config.json`, creates `EngineRuntime`, installs Unix signal handling when applicable, registers GPUI window-close/app-quit shutdown hooks, opens a 1360x860 window and performs a final idempotent `shutdown()` on exit.

## Feature Flags

- `mock-device` (engine, UI and app; **off by default**): compiles the synthetic high-frequency generator, mock controls in the sidebar, auto-selection of the mock source, and mock-only soak/leak tests.
- Build with `--features mock-device` for the demo/test source, or `--all-features` for the complete test matrix.

## Data Flow

`@text
Provider stream -> capture thread -> batch (256 lines / 16 ms)
    -> ChunkedRingBuffer (bounded preview window)
    -> ArcSwap snapshot + atomic ring_dirty flag
    -> UI poll (16 ms tick) -> reduce(AppState)
    -> virtualized uniform_list + LRU highlighter

             \-> optional recorder tee (bounded channel 256)
                    -> RecordingWriter -> .lsarc.tmp -> atomic .lsarc
`@

For archived logs, `session.log` is streamed into an independent `ChunkedRingBuffer` capped at the archive line count (up to the configured preview limit) and rendered by the same viewer components. Large archive snapshots are released when leaving the viewer.

## Testing Strategy

- `logstream-core`: property tests for highlight span invariants and state-machine transitions; deterministic glow/highlight/state tests.
- `logstream-engine`: 500k-line bounded-memory ring stress, 100k-line 10x compression, archive atomicity/rename/temp cache, incremental filtering, real-process stdout, graceful-shutdown finalization with active recording and no leftover tmp files; mock-feature tests add 50k lines/s memory soak and rapid device-switch thread/child leak checks.
- `logstream-ui`: headless GPUI test covering initialization, custom regex rules, search and recording toggle.
- CI runs formatting, Clippy with `-D warnings` and `--all-features`, default and all-features workspace tests, and a release build across Linux, Windows and macOS.
