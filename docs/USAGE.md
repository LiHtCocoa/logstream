# Usage Guide

## Launching

`@bash
cargo run --release -p logstream-app
`@

The default build provides real log sources. On first launch, click an online source in the sidebar (for example the local process stream preset) and LogStream starts capturing from it.

To include the synthetic high-frequency mock source and auto-select it on startup:

`@bash
cargo run --release -p logstream-app --features mock-device
`@

## Main Window

- **Sidebar**: switch between Live Stream and Archive Library, choose an online device, control capture/recording, save a preview slice, and configure an external editor.
- **Toolbar**: add custom regex highlight rules, toggle filter mode (Colorize Only / Matched Only), clear the buffer, search logs, and inspect live throughput / buffer usage.
- **Log viewport**: virtualized list with line numbers, rainbow highlights, glow decay on arrival and an error/warn/match density minimap on the right.
- **Detail drawer**: click any line to inspect its full text, `LineId`, arrival time and matched rules.

### Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+F` / `Cmd+F` | Focus log search |
| `Ctrl+K` / `Cmd+K` | Clear the live preview buffer |
| `Esc` | Close the detail drawer or cancel archive rename |
| `Enter` | Submit a search, regex rule or external editor command |

Search accepts a regular expression and falls back to case-insensitive literal matching when the query is not valid regex. Use the match counter and arrow controls to jump between hits.

## Log Sources

- **Mock High-Freq Generator** *(requires `--features mock-device`)* — synthetic structured logs with ERROR/WARN/INFO levels, request IDs, latency, status codes and periodic multi-line JSON detail payloads. Rates: 100, 5,000, 20,000, 50,000 lines/s, pause/resume and +2k burst. Enabled only when the optional feature is compiled in.
- **Local Process Stream** — `sh` preset on Unix, `cmd` preset on Windows. Each line from stdout is ingested.
- **ADB** — discovered Android devices appear as `adb://<serial>` and run `adb -s <serial> logcat -v threadtime`.
- **HarmonyOS HDC** — discovered targets appear as `hdc://<target>` and run `hdc -t <target> hilog`.
- **Serial** — detected serial ports can be opened as raw line streams.

Switching devices stops the previous capture thread and closes its stream/child process before starting the new source.

## Highlighting and Filtering

Default rules cover ERROR/FATAL, WARN, request/trace IDs, module tags and key=value pairs. Rules can be toggled, removed or added from the toolbar. Supported color modes:

- `FixedHue` — fixed OKLCH hue, e.g. red for errors and amber for warnings.
- `HashMatchedText` — stable deterministic OKLCH color derived from matched text.
- `CaptureGroupRainbow` — distinct rainbow colors for captured groups, e.g. `key=value` pairs.

Higher-priority rules clip lower-priority spans while preserving outer fragments, and all resolved spans are strictly sorted, non-overlapping and UTF-8 safe.

## Recording and Archives

### Full recording

Click **Start Full Recording** to stream all incoming lines into a `.lsarc` file. The recorder uses a bounded channel; if disk I/O falls behind, dropped batches are counted and shown in metrics instead of blocking the preview. Stopping finalizes the archive atomically.

Closing the app window, quitting the app, or receiving `SIGINT`/`SIGTERM` on Unix triggers deterministic shutdown: active capture stops, an active recording is finalized, tracked background I/O tasks are joined, and temporary caches are cleaned.

### Preview slice

**Save Preview Slice** writes the current valid ring-buffer window to a `.lsarc` archive.

### Archive library

Archives are listed from `meta.json` without decompressing the log payload. From the library you can:

- Open an archive in the read-only viewer.
- Rename its title (updates metadata only, no recompression).
- Export a copy (via the system path prompt).
- Delete an archive.
- Open in an external editor (configured command or OS default).

### `.lsarc` format

A `.lsarc` file is a standard ZIP archive containing:

| Entry | Compression | Contents |
| --- | --- | --- |
| `session.log` | Zstd level 3 | One sanitized UTF-8 log line per newline |
| `meta.json` | Stored (uncompressed) | Schema version, IDs, device info, timestamps, counts, compression bytes, kind and tags |

Writes go to `<id>.lsarc.tmp`, are fsynced and atomically renamed to `<id>.lsarc`. Incomplete `.tmp` files are ignored and safe to delete.

## Data Locations

The data directory is resolved in this order:

1. `LOGSTREAM_DATA_DIR` environment variable
2. `$XDG_DATA_HOME/logstream`
3. `$HOME/.local/share/logstream`
4. `%APPDATA%\logstream`
5. System temporary directory `/logstream-data`

It contains `config.json` and `archives/`. Extracted logs for external editors are cached under the system temp directory `logstream-open/` with an LRU cap of 1 GiB.

The default preview window is 50,000 lines (`max_preview_lines` in `config.json`). Clearing the data directory resets configuration and archives.
