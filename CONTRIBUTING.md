# Contributing

Thanks for considering a contribution to LogStream.

## Development setup

1. Install Rust **1.100.1+** (the workspace is verified on `1.100.1`).
2. Install platform dependencies listed in [README.md](README.md).
3. Run checks locally:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --release -p logstream-app
```

## Architecture rules

- `logstream-core` must stay pure: no IO, threads, system clocks or GPUI.
- `logstream-engine` must not depend on GPUI.
- `logstream-ui` projects state and engine snapshots into views; keep domain decisions in the core reducer.
- Keep high-frequency paths bounded: use coalesced ring updates and bounded channels instead of unbounded queues.
- Add tests for state, engine and headless UI changes when behavior changes.

## Pull requests

- Keep changes focused and explain the user-visible effect.
- Update `README.md`, `docs/`, or `CHANGELOG.md` when behavior, configuration or setup changes.
- Ensure CI (fmt, clippy, tests and release build) passes on all supported platforms.
