use gpui::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use gpui_platform::application;
use logstream_engine::EngineRuntime;
use logstream_ui::LogStreamView;
use std::path::PathBuf;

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

    let cleanup_store = runtime.archive_store.clone();
    application().run(move |cx: &mut App| {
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

    // Clean up extracted external-editor cache on exit (1 GiB LRU cap).
    let _ = cleanup_store.cleanup_temp_cache();
}
