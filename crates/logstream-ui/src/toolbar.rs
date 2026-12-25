use crate::app_view::LogStreamView;
use crate::format::{format_count, format_rate};
use crate::icons::{Icon, icon};
use crate::theme;
use gpui::{Context, IntoElement, div, prelude::*, px};
use logstream_core::{Action, FilterMode, RainbowColorMode};

/// Renders the two-row compact toolbar:
/// - Row 1: Regex rainbow rule chips (toggle / delete) + live custom regex input + color mode selector
/// - Row 2: Quick Search (`Ctrl+F`) with `↑`/`↓` jump + FilterMode toggle + Clear (`Ctrl+K`) + live metrics
pub fn render_toolbar(view: &LogStreamView, cx: &mut Context<LogStreamView>) -> impl IntoElement {
    let state = view.state();
    let collapsed = state.sidebar_collapsed;
    let filter_mode = state.filter_mode;
    let metrics = state.metrics;
    let match_count = state.search_matches.len();
    let match_cursor = if match_count > 0 {
        state.search_cursor + 1
    } else {
        0
    };
    let next_color_mode = view.pending_rule_color_mode();
    let color_mode_label = match next_color_mode {
        RainbowColorMode::HashMatchedText => "哈希彩虹",
        RainbowColorMode::FixedHue { .. } => "固定高亮",
        RainbowColorMode::CaptureGroupRainbow => "捕获组",
    };

    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .bg(theme::bg_toolbar())
        .border_b_1()
        .border_color(theme::border_subtle())
        // Row 1: Rainbow Highlight Rules + Inline Custom Regex Input
        .child(
            div()
                .h(px(36.0))
                .w_full()
                .px_3()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .border_b_1()
                .border_color(theme::border_subtle())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .overflow_hidden()
                        .when(collapsed, |el| {
                            el.child(
                                div()
                                    .id("expand-sidebar")
                                    .px_2()
                                    .py_0p5()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .text_xs()
                                    .bg(theme::bg_surface())
                                    .text_color(theme::text_primary())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dispatch(Action::ToggleSidebar, cx);
                                    }))
                                    .child(icon(Icon::PanelLeftOpen, 14.0, theme::text_primary())),
                            )
                        })
                        .children(state.highlight_rules.iter().enumerate().map(|(ix, rule)| {
                            let rule_id_toggle = rule.id.clone();
                            let rule_id_del = rule.id.clone();
                            let enabled = rule.enabled;
                            div()
                                .id(("rule-chip", ix))
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .border_1()
                                .bg(if enabled {
                                    theme::bg_elevated()
                                } else {
                                    theme::bg_app()
                                })
                                .border_color(if enabled {
                                    theme::accent_blue()
                                } else {
                                    theme::border_subtle()
                                })
                                .text_color(if enabled {
                                    theme::text_primary()
                                } else {
                                    theme::text_muted()
                                })
                                .child(
                                    div()
                                        .id(("rule-toggle", ix))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.dispatch(
                                                Action::ToggleHighlightRule(rule_id_toggle.clone()),
                                                cx,
                                            );
                                        }))
                                        .child(rule.name.clone()),
                                )
                                .child(
                                    div()
                                        .id(("rule-del", ix))
                                        .cursor_pointer()
                                        .text_color(theme::text_muted())
                                        .hover(|s| s.text_color(theme::accent_red()))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.dispatch(
                                                Action::RemoveHighlightRule(rule_id_del.clone()),
                                                cx,
                                            );
                                        }))
                                        .child(icon(Icon::Close, 10.0, theme::text_muted())),
                                )
                        })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .flex_shrink_0()
                        .child(div().w(px(210.0)).child(view.regex_input().clone()))
                        .child(
                            div()
                                .id("cycle-color-mode")
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .bg(theme::bg_surface())
                                .text_color(theme::text_secondary())
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cycle_pending_rule_color_mode(cx);
                                }))
                                .child(color_mode_label),
                        )
                        .child(
                            div()
                                .id("add-custom-rule-btn")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_xs()
                                .bg(theme::accent_green())
                                .text_color(theme::bg_app())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.submit_custom_regex_rule(cx);
                                }))
                                .child("+ 添加正则"),
                        ),
                ),
        )
        // Row 2: Quick Search (Ctrl+F) + FilterMode + Clear + Throughput Metrics
        .child(
            div()
                .h(px(34.0))
                .w_full()
                .px_3()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(div().w(px(240.0)).child(view.search_input().clone()))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme::text_muted())
                                .child(if state.search_query.is_empty() {
                                    "Ctrl+F 搜索".to_string()
                                } else {
                                    format!("{match_cursor} / {match_count}")
                                }),
                        )
                        .child(
                            div()
                                .id("search-prev")
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_xs()
                                .bg(theme::bg_surface())
                                .text_color(theme::text_primary())
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.jump_search(false, cx);
                                }))
                                .child(icon(Icon::ChevronUp, 13.0, theme::text_primary())),
                        )
                        .child(
                            div()
                                .id("search-next")
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_xs()
                                .bg(theme::bg_surface())
                                .text_color(theme::text_primary())
                                .hover(|s| s.bg(theme::bg_elevated()))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.jump_search(true, cx);
                                }))
                                .child(icon(Icon::ChevronDown, 13.0, theme::text_primary())),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .child(
                            div()
                                .id("filter-mode-toggle")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_xs()
                                .bg(if filter_mode == FilterMode::MatchedOnly {
                                    theme::accent_purple()
                                } else {
                                    theme::bg_surface()
                                })
                                .text_color(if filter_mode == FilterMode::MatchedOnly {
                                    theme::bg_app()
                                } else {
                                    theme::text_secondary()
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let next = match filter_mode {
                                        FilterMode::ColorizeOnly => FilterMode::MatchedOnly,
                                        FilterMode::MatchedOnly => FilterMode::ColorizeOnly,
                                    };
                                    this.dispatch(Action::SetFilterMode(next), cx);
                                }))
                                .child(match filter_mode {
                                    FilterMode::ColorizeOnly => "模式: 仅着色",
                                    FilterMode::MatchedOnly => "模式: 仅看命中行",
                                }),
                        )
                        .child(
                            div()
                                .id("clear-buffer-btn")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_xs()
                                .bg(theme::bg_surface())
                                .text_color(theme::text_secondary())
                                .hover(|s| s.bg(theme::bg_elevated()).text_color(theme::text_primary()))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dispatch(Action::ClearBuffer, cx);
                                }))
                                .child("清屏"),
                        )
                        .when(metrics.dropped_recording_batches > 0, |el| {
                            el.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(theme::accent_red())
                                    .text_xs()
                                    .text_color(theme::text_primary())
                                    .child(format!("丢弃 {} 批", metrics.dropped_recording_batches)),
                            )
                        })
                        .child(div().text_xs().text_color(theme::text_secondary()).child(
                            format!(
                                "{}  |  {} / {}",
                                format_rate(metrics.lines_per_sec),
                                format_count(metrics.buffered_lines),
                                format_count(metrics.max_lines),
                            ),
                        )),
                ),
        )
}
