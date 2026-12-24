#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

use gpui::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use gpui_platform::application;
use logstream_engine::EngineRuntime;
use logstream_ui::LogStreamView;
use std::path::PathBuf;

#[cfg(unix)]
mod unix_signals {
    use logstream_engine::SharedRuntime;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Duration;

    static SIGNAL_RECEIVED: AtomicBool = AtomicBool::new(false);

    extern "C" fn handle_termination_signal(_sig: libc::c_int) {
        SIGNAL_RECEIVED.store(true, Ordering::SeqCst);
    }

    /// Installs async-signal-safe SIGINT/SIGTERM handlers and spawns a watcher thread
    /// that runs deterministic `runtime.shutdown()` before exiting the process.
    pub fn install(runtime: SharedRuntime) {
        unsafe {
            libc::signal(
                libc::SIGINT,
                handle_termination_signal as *const () as libc::sighandler_t,
            );
            libc::signal(
                libc::SIGTERM,
                handle_termination_signal as *const () as libc::sighandler_t,
            );
        }
        thread::spawn(move || {
            while !SIGNAL_RECEIVED.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(50));
            }
            runtime.shutdown();
            std::process::exit(0);
        });
    }
}

fn resolve_data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("LOGSTREAM_DATA_DIR") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("logstream");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("logstream");
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("logstream");
    }
    std::env::temp_dir().join("logstream-data")
}

fn main() {
    let data_dir = resolve_data_dir();
    let temp_dir = std::env::temp_dir().join("logstream-open");
    let config = EngineRuntime::load_config(&data_dir);
    let runtime = EngineRuntime::new(data_dir, temp_dir, &config);

    #[cfg(unix)]
    unix_signals::install(runtime.clone());

    let shutdown_runtime = runtime.clone();
    application().run(move |cx: &mut App| {
        // Quit the app cleanly when the last window is closed.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        // Deterministic graceful shutdown hook executed by GPUI before process exit.
        let rt_quit = runtime.clone();
        cx.on_app_quit(move |_cx| {
            let rt = rt_quit.clone();
            async move {
                rt.shutdown();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1360.0), px(860.0)), cx);
        let rt = runtime.clone();
        let cfg = config.clone();

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("LogStream — High-Performance GPUI Log Collector".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| cx.new(|cx| LogStreamView::new(rt, cfg, cx)),
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });

    // Final idempotent safety net after the event loop returns.
    shutdown_runtime.shutdown();
}
