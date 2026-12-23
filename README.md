# LogStream

[![CI](https://github.com/LiHtCocoa/logstream/actions/workflows/ci.yml/badge.svg)](https://github.com/LiHtCocoa/logstream/actions/workflows/ci.yml)

**A native desktop streaming log collector, real-time rainbow highlighter, and Zip+Zstd archiver built with Rust and GPUI 0.3.0.**

![LogStream screenshot](docs/assets/screenshot.png)

LogStream is built around a strict three-layer architecture: a pure functional core, an imperative data plane with a bounded chunked ring buffer, and a virtualized GPUI view layer.

## Features

- **Live streaming preview** with a bounded 50,000-line preview window, chunked ring buffer and lock-free snapshots.
- **Real-time rainbow highlighting** with regex rules, fixed-hue, text-hash and capture-group color modes, plus a 256-entry viewport LRU cache.
- **Multiple sources**: local process streams, ADB logcat, HarmonyOS HDC hilog and serial devices. The high-frequency synthetic mock generator (100 / 5k / 20k / 50k lines/s plus bursts) is available through the optional `mock-device` feature.
- **Fast search and filtering**: regex or literal search with match navigation, colorize-only and matched-only modes, density minimap and line detail drawer.
- **Full recording and preview slices**: streaming `.lsarc` archives using Zip + Zstd, atomic finalization, instant metadata listing, rename/export/delete, and external-editor handoff with a 1 GiB LRU temp cache.
- **On-demand animation**: glow decay and tail slide redraw only while visible entries are active, keeping idle CPU low.
- **Memory-safe high-throughput pipeline**: coalesced ring updates, bounded control events and cancellable capture streams prevent unbounded queues and thread leaks under sustained 50k lines/s load.
- **Deterministic graceful shutdown**: window close, app quit and Unix `SIGINT`/`SIGTERM` join capture and tracked background I/O tasks, finalize active recordings atomically and clean temporary caches.

## Quick Start

### Requirements

- Rust **1.100.1+** (verified with `rustc 1.100.1`; GPUI 0.3.0 requires the stabilized `std::mem::DropGuard`).
- Windows: MSVC build tools; macOS: Xcode command line tools; Linux: system libraries below.

`@bash
# Linux build dependencies (Debian/Ubuntu)
sudo apt-get install -y pkg-config libfontconfig1-dev libfreetype6-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libwayland-dev libvulkan-dev
`@

### Build and run

`@bash
cargo run --release -p logstream-app
`@

The release binary is written to `target/release/logstream.exe` (Windows) or `target/release/logstream` (Linux/macOS).

The default build includes real log sources only. To include the synthetic mock generator and auto-select it on startup, enable the optional feature:

`@bash
cargo run --release -p logstream-app --features mock-device
`@

### Test

`@bash
cargo test --workspace
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
`@

The suite covers property-based UTF-8 highlighting and state-machine invariants, 500k-line ring stress, 100k-line Zip+Zstd compression, crash-safe archive finalization, a 50k lines/s soak test, graceful-shutdown finalization, and headless GPUI view tests.

## Documentation

- [Usage guide](docs/USAGE.md) — sources, shortcuts, recording, archives and data locations.
- [Architecture](docs/ARCHITECTURE.md) — layers, data flow, ring buffer, UI projection and archive format.
- [Changelog](CHANGELOG.md) — release history, including the 0.2.2 shutdown fix and 0.2.1 memory fix.
- [Contributing](CONTRIBUTING.md)
- [中文说明](README.zh-CN.md)

## Workspace Layout

`@text
crates/
  logstream-core/    Pure functional core: ADTs, state machine, highlight spans, OKLCH palette, glow decay (no IO/GPUI)
  logstream-engine/  Data plane: ChunkedRingBuffer + ArcSwap, providers, Zip+Zstd .lsarc store, FilterEngine (no GPUI)
  logstream-ui/      GPUI 0.3.0 view layer: uniform_list, LRU highlighter, minimap, archive library & viewer
  logstream-app/     Desktop entry point: config persistence, runtime wiring, shutdown hooks, temp-cache cleanup
`@

## Data & Privacy

LogStream runs locally. Captured logs, archives and configuration stay on the local machine unless you export an archive. No telemetry is collected.

## License

Licensed under the [Apache License 2.0](LICENSE).
