use crate::app_view::LogStreamView;
use crate::format::{format_bytes, format_count, format_duration_ms};
use crate::icons::{Icon, icon};
use crate::theme;
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};
use logstream_core::{Action, ActiveView, CaptureMode, CaptureSession};
#[cfg(feature = "mock-device")]
use logstream_engine::MockHighFreqProvider;

/// Renders the collapsible left sidebar: navigation, online devices (Mock/Process/ADB/HDC/Serial)
/// with per-device session status & stop controls, mock rate controls, recording & slice controls,
/// and custom external editor input.
pub fn render_sidebar(view: &LogStreamView, cx: &mut Context<LogStreamView>) -> impl IntoElement {
    let state = view.state();
    let active_view = state.active_view.clone();
    let archive_count = state.archives.len();
    let focused_device = state.focused_device.clone();
    let is_recording = state.capture.is_recording();
    let current_editor = state
        .config
        .external_editor_command
        .clone()
        .unwrap_or_default();

    let rec_info = match &state.capture {
        CaptureSession::Active {
            mode:
                CaptureMode::Recording {
                    started_at_ms,
                    written_lines,
                    compressed_bytes,
                    ..
                },
            ..
        } => Some((
            view.runtime().now_ms().saturating_sub(*started_at_ms),
            *written_lines,
            *compressed_bytes,
        )),
        _ => None,
    };

    let live_active = matches!(active_view, ActiveView::LiveStream);
    let archive_active = !live_active;

    div()
        .w(px(244.0))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .bg(theme::bg_sidebar())
        .border_r_1()
        .border_color(theme::border_subtle())
        .p_3()
        .gap_3()
        // Brand header
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().size(px(8.0)).rounded_full().bg(theme::accent_blue()))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme::text_primary())
                                .child("LogStream"),
                        ),
                )
                .child(
                    div()
                        .id("collapse-sidebar")
                        .p_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(theme::bg_elevated()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dispatch(Action::ToggleSidebar, cx);
                        }))
                        .child(icon(Icon::PanelLeftClose, 14.0, theme::text_muted())),
                ),
        )
        // Navigation tabs
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .id("nav-live")
                        .px_2p5()
                        .py_1p5()
                        .rounded_md()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .bg(if live_active {
                            theme::bg_elevated()
                        } else {
                            theme::bg_sidebar()
                        })
                        .text_color(if live_active {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        })
                        .hover(|s| s.bg(theme::bg_surface()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dispatch(Action::Navigate(ActiveView::LiveStream), cx);
                        }))
                        .child(icon(
                            Icon::Activity,
                            13.0,
                            if live_active {
                                theme::accent_blue()
                            } else {
                                theme::text_muted()
                            },
                        ))
                        .child("实时日志流"),
                )
                .child(
                    div()
                        .id("nav-archives")
                        .px_2p5()
                        .py_1p5()
                        .rounded_md()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .bg(if archive_active {
                            theme::bg_elevated()
                        } else {
                            theme::bg_sidebar()
                        })
                        .text_color(if archive_active {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        })
                        .hover(|s| s.bg(theme::bg_surface()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dispatch(Action::Navigate(ActiveView::ArchiveLibrary), cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icon(
                                    Icon::Archive,
                                    13.0,
                                    if archive_active {
                                        theme::accent_blue()
                                    } else {
                                        theme::text_muted()
                                    },
                                ))
                                .child("归档库"),
                        )
                        .child(
                            div()
                                .px_1p5()
                                .rounded_sm()
                                .bg(theme::bg_surface())
                                .text_color(theme::text_muted())
                                .child(format!("{archive_count}")),
                        ),
                ),
        )
        // Online devices list (per-device independent sessions)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::text_muted())
                                .child("设备会话 (ADB/HDC/串口)"),
                        )
                        .child(
                            div()
                                .id("refresh-devices")
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(theme::text_muted())
                                .hover(|s| {
                                    s.bg(theme::bg_elevated()).text_color(theme::text_primary())
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let list = this.runtime().poll_devices();
                                    this.dispatch(Action::DevicesUpdated(list), cx);
                                }))
                                .child(icon(Icon::Refresh, 11.0, theme::text_muted()))
                                .child("刷新"),
                        ),
                )
                .children(state.devices.iter().enumerate().map(|(ix, dev)| {
                    let is_focused = focused_device.as_ref() == Some(&dev.id);
                    let is_capturing = state.is_device_capturing(&dev.id);
                    let is_dev_recording = state.is_device_recording(&dev.id);
                    let buffered = view.runtime().device_buffered_lines(&dev.id);
                    let dev_id = dev.id.clone();
                    let stop_dev_id = dev.id.clone();

                    let status_dot_color = if is_dev_recording {
                        theme::accent_red()
                    } else if is_capturing {
                        theme::accent_green()
                    } else if buffered > 0 {
                        theme::accent_amber()
                    } else if dev.online {
                        theme::text_secondary()
                    } else {
                        theme::text_muted()
                    };

                    div()
                        .id(("device-row", ix))
                        .px_2()
                        .py_1p5()
                        .rounded_md()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .bg(if is_focused {
                            theme::bg_row_selected()
                        } else {
                            theme::bg_surface()
                        })
                        .border_1()
                        .border_color(if is_focused {
                            theme::accent_blue()
                        } else {
                            theme::border_subtle()
                        })
                        .hover(|s| s.bg(theme::bg_elevated()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dispatch(Action::SelectDevice(dev_id.clone()), cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .overflow_hidden()
                                .child(div().size(px(6.0)).flex_shrink_0().rounded_full().bg(
                                    status_dot_color,
                                ))
                                .child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(theme::text_primary())
                                        .child(dev.display_name.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_shrink_0()
                                .gap_1()
                                .when(buffered > 0, |el| {
                                    el.child(
                                        div()
                                            .px_1()
                                            .rounded_sm()
                                            .bg(theme::bg_elevated())
                                            .text_size(px(10.0))
                                            .text_color(theme::text_secondary())
                                            .child(format_count(buffered)),
                                    )
                                })
                                .child(
                                    div()
                                        .px_1()
                                        .rounded_sm()
                                        .bg(theme::bg_app())
                                        .text_size(px(10.0))
                                        .text_color(theme::text_muted())
                                        .child(dev.transport.label()),
                                )
                                .when(is_capturing, |el| {
                                    el.child(
                                        div()
                                            .id(("stop-device", ix))
                                            .w(px(18.0))
                                            .h(px(18.0))
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .bg(theme::bg_app())
                                            .hover(|s| s.bg(theme::border_strong()))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.dispatch(
                                                    Action::StopDeviceCapture(stop_dev_id.clone()),
                                                    cx,
                                                );
                                            }))
                                            .child(icon(Icon::Stop, 9.0, theme::accent_red())),
                                    )
                                }),
                        )
                })),
        )
        .children(render_mock_controls(view, cx))
        // Recording & Preview Slice panel
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2p5()
                .rounded_md()
                .bg(theme::bg_surface())
                .border_1()
                .border_color(if is_recording {
                    theme::accent_red()
                } else {
                    theme::border_subtle()
                })
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::text_secondary())
                        .child("归档与录制"),
                )
                .child(
                    div()
                        .id("record-toggle-btn")
                        .py_1p5()
                        .px_2()
                        .rounded_md()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_1p5()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .bg(if is_recording {
                            theme::accent_red()
                        } else {
                            theme::accent_blue()
                        })
                        .text_color(theme::text_primary())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if is_recording {
                                this.dispatch(Action::StopRecording, cx);
                            } else {
                                this.dispatch(Action::StartRecording, cx);
                            }
                        }))
                        .child(icon(
                            if is_recording {
                                Icon::Stop
                            } else {
                                Icon::Record
                            },
                            12.0,
                            theme::text_primary(),
                        ))
                        .child(if is_recording {
                            "停止全量录制"
                        } else {
                            "开始全量录制"
                        }),
                )
                .when_some(rec_info, |el, (dur_ms, lines, comp_bytes)| {
                    el.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .text_size(px(11.0))
                            .text_color(theme::accent_red())
                            .child(format!("录制中 · {}", format_duration_ms(dur_ms)))
                            .child(div().text_color(theme::text_secondary()).child(format!(
                                "{} 行 · {}",
                                format_count(lines as usize),
                                format_bytes(comp_bytes)
                            ))),
                    )
                })
                .child(
                    div()
                        .id("save-preview-slice")
                        .py_1p5()
                        .px_2()
                        .rounded_md()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_1p5()
                        .text_xs()
                        .bg(theme::bg_elevated())
                        .border_1()
                        .border_color(theme::border_strong())
                        .text_color(theme::text_primary())
                        .hover(|s| s.bg(theme::border_strong()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dispatch(Action::SavePreviewSlice, cx);
                        }))
                        .child(icon(Icon::Save, 12.0, theme::text_secondary()))
                        .child("保存当前 5 万行切片"),
                ),
        )
        // Spacer + External Editor presets & custom path input
        .child(div().flex_1())
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .pt_2()
                .border_t_1()
                .border_color(theme::border_subtle())
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme::text_muted())
                        .child("外部编辑器命令 (Enter 保存)"),
                )
                .child(view.editor_input().clone())
                .child(div().flex().flex_wrap().gap_1().children(
                    [("", "系统默认"), ("code", "VS Code"), ("zed", "Zed")]
                        .into_iter()
                        .enumerate()
                        .map(|(ix, (cmd, label))| {
                            let active = current_editor == cmd;
                            let cmd_owned = cmd.to_string();
                            div()
                                .id(("editor-opt", ix))
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .bg(if active {
                                    theme::bg_row_selected()
                                } else {
                                    theme::bg_surface()
                                })
                                .text_color(if active {
                                    theme::text_primary()
                                } else {
                                    theme::text_secondary()
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let opt = if cmd_owned.is_empty() {
                                        None
                                    } else {
                                        Some(cmd_owned.clone())
                                    };
                                    this.editor_input().update(cx, |inp, cx| {
                                        inp.set_value(cmd_owned.clone(), cx);
                                    });
                                    this.dispatch(Action::SetExternalEditor(opt), cx);
                                }))
                                .child(label)
                        }),
                )),
        )
}

#[cfg(feature = "mock-device")]
fn render_mock_controls(
    view: &LogStreamView,
    cx: &mut Context<LogStreamView>,
) -> Option<impl IntoElement> {
    let is_mock_focused = view
        .state()
        .focused_device
        .as_ref()
        .map(|d| d.0 == MockHighFreqProvider::DEVICE_ID)
        .unwrap_or(false);
    if !is_mock_focused {
        return None;
    }
    let mock_rate = view.runtime().mock_controls.rate();
    let mock_paused = view.runtime().mock_controls.is_paused();

    Some(
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .rounded_md()
            .bg(theme::bg_surface())
            .border_1()
            .border_color(theme::border_subtle())
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text_secondary())
                    .child("模拟源速率控制"),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children([100u64, 5_000, 20_000, 50_000].into_iter().map(|rate| {
                        let label = if rate >= 1000 {
                            format!("{}k/s", rate / 1000)
                        } else {
                            format!("{rate}/s")
                        };
                        let selected = mock_rate == rate && !mock_paused;
                        div()
                            .id(("mock-rate", rate as usize))
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_size(px(11.0))
                            .bg(if selected {
                                theme::accent_blue()
                            } else {
                                theme::bg_elevated()
                            })
                            .text_color(theme::text_primary())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.runtime().mock_controls.set_paused(false);
                                this.runtime().mock_controls.set_rate(rate);
                                cx.notify();
                            }))
                            .child(label)
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(
                        div()
                            .id("mock-pause-toggle")
                            .flex_1()
                            .py_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_center()
                            .text_xs()
                            .bg(if mock_paused {
                                theme::accent_amber()
                            } else {
                                theme::bg_elevated()
                            })
                            .text_color(if mock_paused {
                                theme::bg_app()
                            } else {
                                theme::text_primary()
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                let next = !this.runtime().mock_controls.is_paused();
                                this.runtime().mock_controls.set_paused(next);
                                cx.notify();
                            }))
                            .child(if mock_paused { "继续注入" } else { "暂停注入" }),
                    )
                    .child(
                        div()
                            .id("mock-burst")
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(theme::bg_elevated())
                            .text_color(theme::accent_purple())
                            .hover(|s| s.bg(theme::border_strong()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.runtime().mock_controls.trigger_burst(2_000);
                                cx.notify();
                            }))
                            .child("+2k 突发"),
                    ),
            ),
    )
}

#[cfg(not(feature = "mock-device"))]
fn render_mock_controls(
    _view: &LogStreamView,
    _cx: &mut Context<LogStreamView>,
) -> Option<gpui::Div> {
    None
}
