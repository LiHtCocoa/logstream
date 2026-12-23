# Changelog

All notable changes to LogStream are documented here. Format follows Keep a Changelog and versions use Semantic Versioning.

## [Unreleased]

## [0.2.2] - 2026-12-23

### Added

- Deterministic, idempotent `EngineRuntime::shutdown()`: stops and joins capture threads, joins tracked background I/O tasks (recording finalizers, archive operations, filter rebuilds), finalizes active recordings atomically and cleans the external-editor temp cache.
- Graceful app shutdown on window close, GPUI app quit and Unix `SIGINT`/`SIGTERM` signals.
- Optional `mock-device` Cargo feature (off by default) for the engine, UI and app; the synthetic generator and its 50k lines/s soak/leak tests are enabled with `--features mock-device` or `--all-features`.
- Test verifying shutdown finalizes an active recording with no leftover `.lsarc.tmp` files.

### Changed

- Default desktop build ships real log sources only and does not auto-select the mock generator.
- CI runs Clippy and tests with `--all-features` in addition to the default workspace checks.

## [0.2.1] - 2026-12-23

### Fixed

- Bounded memory and UI stalls under sustained high-throughput capture: ring updates are coalesced via atomic dirty/delta flags and control events use a bounded channel instead of an unbounded queue.
- Capture threads and child processes no longer leak when switching devices or stopping a paused stream: opened streams carry an immediate cancellation handle and are joined cleanly.
- Released archive snapshots and metadata immediately when leaving Archive Viewer, guarded against stale async archive loads.
- Stabilized virtualized row IDs per visible slot and capped reusable line-buffer capacity to avoid retaining oversized outlier lines.

### Added

- 50k lines/s memory/queue soak test and rapid device-switching thread/child leak test.

## [0.2.0] - 2026-12-22

### Added

- Initial LogStream desktop application built with Rust and GPUI 0.3.0.
- Chunked ring buffer with lock-free snapshots, mock/process/ADB/HDC/serial providers.
- Real-time rainbow highlighting, filtering, search, density minimap and detail drawer.
- Streaming Zip+Zstd `.lsarc` recording, preview slices, archive library/viewer and external editor integration.
- CI-ready workspace with core, engine, UI and app crates.

[0.2.2]: https://github.com/LiHtCocoa/logstream/releases/tag/v0.2.2
[0.2.1]: https://github.com/LiHtCocoa/logstream/releases/tag/v0.2.1
[0.2.0]: https://github.com/LiHtCocoa/logstream/releases/tag/v0.2.0
