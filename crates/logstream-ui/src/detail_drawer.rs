use crate::app_view::LogStreamView;
use crate::icons::{Icon, icon};
use crate::theme;
use gpui::{ClipboardItem, Context, FontWeight, IntoElement, div, prelude::*, px};
use logstream_core::{Action, LineId};
use logstream_engine::RingSnapshot;
use std::sync::Arc;

/// Attempts to extract and pretty-print the first embedded JSON object inside a log line.
fn try_pretty_json_snippet(line: &str) -> Option<String> {
    let start = line.find('{')?;
    let end = line.rfind('}')?;
    if end <= start {
        return None;
    }
    let candidate = &line[start..=end];
    let parsed: serde_json::Value = serde_json::from_str(candidate).ok()?;
    serde_json::to_string_pretty(&parsed).ok()
}

/// Renders the expandable bottom full-line detail drawer with LineId, timestamp,
/// matched rule badges, JSON pretty-print preview, and one-click copy.
pub fn render_detail_drawer(
    view: &LogStreamView,
    snapshot: &Arc<RingSnapshot>,
    cx: &mut Context<LogStreamView>,
) -> Option<impl IntoElement> {
    let line_id: LineId = view.state().selected_line?;
    let (text, arrived_at_ms) = snapshot.get_line(line_id)?;
    let raw_owned = text.to_string();
    let matched_rules = view.highlighter().matched_rule_names(text);
    let pretty_json = try_pretty_json_snippet(text);

    Some(
        div()
            .h(px(192.0))
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(theme::bg_sidebar())
            .border_t_1()
            .border_color(theme::border_strong())
            .p_3()
            .gap_2()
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
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text_primary())
                                    .child(format!("行详情 · LineId #{}", line_id.as_u64())),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme::text_muted())
                                    .child(format!("到达: {} ms · {} B", arrived_at_ms, text.len())),
                            )
                            .children(matched_rules.into_iter().map(|rname| {
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(theme::bg_elevated())
                                    .text_size(px(11.0))
                                    .text_color(theme::accent_amber())
                                    .child(rname)
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("copy-line-detail")
                                    .px_2()
                                    .py_0p5()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .text_xs()
                                    .bg(theme::bg_elevated())
                                    .text_color(theme::text_primary())
                                    .hover(|s| s.bg(theme::border_strong()))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            raw_owned.clone(),
                                        ));
                                        this.dispatch(
                                            Action::NotifyStatus("已复制完整日志原文到剪贴板".into()),
                                            cx,
                                        );
                                    }))
                                    .child(icon(Icon::Copy, 12.0, theme::text_primary()))
                                    .child("复制原文"),
                            )
                            .child(
                                div()
                                    .id("close-detail-drawer")
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(theme::text_muted())
                                    .hover(|s| s.text_color(theme::text_primary()))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(theme::bg_elevated()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dispatch(Action::SelectLine(None), cx);
                                    }))
                                    .child(icon(Icon::Close, 13.0, theme::text_muted())),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .gap_2()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .p_2()
                            .rounded_md()
                            .bg(theme::bg_app())
                            .border_1()
                            .border_color(theme::border_subtle())
                            .overflow_hidden()
                            .text_xs()
                            .text_color(theme::text_primary())
                            .child(text.to_string()),
                    )
                    .when_some(pretty_json, |el, json_str| {
                        el.child(
                            div()
                                .w(px(340.0))
                                .h_full()
                                .p_2()
                                .rounded_md()
                                .bg(theme::bg_app())
                                .border_1()
                                .border_color(theme::accent_blue())
                                .overflow_hidden()
                                .text_size(px(11.0))
                                .text_color(theme::accent_green())
                                .child(json_str),
                        )
                    }),
            ),
    )
}
