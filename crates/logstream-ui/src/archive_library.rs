use crate::app_view::LogStreamView;
use crate::detail_drawer::render_detail_drawer;
use crate::format::{format_bytes, format_count, format_duration_ms};
use crate::theme::{self, ROW_HEIGHT_PX};
use gpui::{
    div, prelude::*, px, uniform_list, ClipboardItem, Context, FontWeight, Hsla, IntoElement,
    Render, Window,
};
use logstream_core::{Action, ActiveView, ArchiveFilter, ArchiveKind, ArchiveMeta};
use std::ops::Range;
use std::sync::Arc;

struct IconTooltip {
    text: &'static str,
}

impl IconTooltip {
    fn new(text: &'static str) -> Self {
        Self { text }
    }
}

impl Render for IconTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_sm()
            .shadow_md()
            .bg(theme::bg_elevated())
            .border_1()
            .border_color(theme::border_strong())
            .text_xs()
            .text_color(theme::text_primary())
            .child(self.text)
    }
}

fn icon_btn(
    id: (&'static str, usize),
    icon: &'static str,
    tip: &'static str,
    fg: Hsla,
    hover_bg: Hsla,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w(px(30.0))
        .h(px(28.0))
        .rounded_sm()
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .bg(theme::bg_elevated())
        .border_1()
        .border_color(theme::border_subtle())
        .text_color(fg)
        .hover(move |s| s.bg(hover_bg))
        .tooltip(move |_window, cx| cx.new(|_| IconTooltip::new(tip)).into())
        .child(icon)
}

/// Renders the Archive Library page with filter tabs, clickable inline rename,
/// and compact per-row icon actions: Copy Path, View In-App, External Editor, Open Folder, Delete.
pub fn render_archive_library(
    view: &LogStreamView,
    cx: &mut Context<LogStreamView>,
) -> impl IntoElement {
    let state = view.state();
    let filter = state.archive_filter;
    let filtered: Vec<ArchiveMeta> = state
        .archives
        .iter()
        .filter(|a| match filter {
            ArchiveFilter::All => true,
            ArchiveFilter::FullRecordingOnly => {
                matches!(a.kind, ArchiveKind::FullRecording { .. })
            }
            ArchiveFilter::PreviewSliceOnly => matches!(a.kind, ArchiveKind::PreviewSlice { .. }),
        })
        .cloned()
        .collect();

    let renaming_id = view.renaming_archive_id().cloned();
    let archive_store = view.runtime().archive_store.clone();

    div()
        .flex_1()
        .h_full()
        .flex()
        .flex_col()
        .bg(theme::bg_app())
        .p_4()
        .gap_3()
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
                                .text_base()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme::text_primary())
                                .child("归档库 (.lsarc)"),
                        )
                        .children(
                            [
                                (ArchiveFilter::All, "全部"),
                                (ArchiveFilter::FullRecordingOnly, "全量录制"),
                                (ArchiveFilter::PreviewSliceOnly, "预览切片"),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(ix, (tab, label))| {
                                let active = filter == tab;
                                div()
                                    .id(("arch-filter", ix))
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_xs()
                                    .bg(if active {
                                        theme::accent_blue()
                                    } else {
                                        theme::bg_surface()
                                    })
                                    .text_color(theme::text_primary())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dispatch(Action::SetArchiveFilter(tab), cx);
                                    }))
                                    .child(label)
                            }),
                        ),
                )
                .child(
                    div()
                        .id("refresh-archives")
                        .px_2p5()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .text_xs()
                        .bg(theme::bg_surface())
                        .border_1()
                        .border_color(theme::border_subtle())
                        .text_color(theme::text_primary())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dispatch(Action::Navigate(ActiveView::ArchiveLibrary), cx);
                        }))
                        .child("↻ 刷新归档列表"),
                ),
        )
        .child(if filtered.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(theme::text_muted())
                .child(
                    "暂无归档文件。请在“实时日志流”中点击“开始全量录制”或“保存当前 5 万行切片”。",
                )
                .into_any_element()
        } else {
            div()
                .id("archive-list-scroll")
                .flex_1()
                .flex()
                .flex_col()
                .gap_2()
                .overflow_y_scroll()
                .children(filtered.into_iter().enumerate().map(|(ix, meta)| {
                    let is_full = matches!(meta.kind, ArchiveKind::FullRecording { .. });
                    let is_renaming = renaming_id.as_ref() == Some(&meta.id);
                    let kind_badge = match meta.kind {
                        ArchiveKind::FullRecording { duration_ms } => {
                            format!("全量录制 · {}", format_duration_ms(duration_ms))
                        }
                        ArchiveKind::PreviewSlice { max_lines } => {
                            format!("预览切片 · 上限 {}", format_count(max_lines))
                        }
                    };
                    let archive_path_str = archive_store
                        .archive_path(&meta.id)
                        .to_string_lossy()
                        .to_string();
                    let id_view = meta.id.clone();
                    let id_ext = meta.id.clone();
                    let id_folder = meta.id.clone();
                    let id_del = meta.id.clone();
                    let id_ren = meta.id.clone();
                    let cur_title = meta.display_title().to_string();
                    let rename_title = cur_title.clone();

                    div()
                        .id(("archive-card", ix))
                        .px_3()
                        .py_2p5()
                        .rounded_md()
                        .bg(theme::bg_surface())
                        .border_1()
                        .border_color(if is_renaming {
                            theme::accent_blue()
                        } else {
                            theme::border_subtle()
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .flex_shrink_0()
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .bg(if is_full {
                                                    theme::accent_blue()
                                                } else {
                                                    theme::accent_purple()
                                                })
                                                .text_color(theme::text_primary())
                                                .child(kind_badge),
                                        )
                                        .child(if is_renaming {
                                            div()
                                                .w(px(260.0))
                                                .child(view.rename_input().clone())
                                                .into_any_element()
                                        } else {
                                            div()
                                                .id(("archive-title", ix))
                                                .cursor_pointer()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme::text_primary())
                                                .hover(|s| s.text_color(theme::accent_blue()))
                                                .tooltip(|_w, cx| {
                                                    cx.new(|_| IconTooltip::new("点击重命名归档"))
                                                        .into()
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.begin_rename_archive(
                                                            id_ren.clone(),
                                                            rename_title.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(cur_title.clone())
                                                .into_any_element()
                                        }),
                                )
                                .child(div().text_xs().text_color(theme::text_secondary()).child(
                                    format!(
                                        "设备: {}  ·  {} 行  ·  原始 {} → 压缩 {} ({:.1}x)",
                                        meta.device_name,
                                        format_count(meta.line_count as usize),
                                        format_bytes(meta.raw_bytes),
                                        format_bytes(meta.compressed_bytes),
                                        meta.compression_ratio()
                                    ),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_shrink_0()
                                .gap_1p5()
                                // 1. 复制文件路径
                                .child(
                                    icon_btn(
                                        ("copy-path", ix),
                                        "📋",
                                        "复制文件路径",
                                        theme::text_primary(),
                                        theme::border_strong(),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                archive_path_str.clone(),
                                            ));
                                            this.dispatch(
                                                Action::NotifyStatus(format!(
                                                    "已复制文件路径: {archive_path_str}"
                                                )),
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                // 2. 应用内查看
                                .child(
                                    icon_btn(
                                        ("open-in-app", ix),
                                        "👁",
                                        "应用内查看",
                                        theme::accent_blue(),
                                        theme::border_strong(),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.dispatch(
                                                Action::Navigate(ActiveView::ArchiveViewer {
                                                    archive_id: id_view.clone(),
                                                }),
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                // 3. 外部编辑器打开
                                .child(
                                    icon_btn(
                                        ("open-external", ix),
                                        "↗",
                                        "外部编辑器打开",
                                        theme::text_primary(),
                                        theme::border_strong(),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.dispatch(
                                                Action::OpenArchiveExternal(id_ext.clone()),
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                // 4. 打开文件夹
                                .child(
                                    icon_btn(
                                        ("reveal-folder", ix),
                                        "📂",
                                        "打开所在文件夹",
                                        theme::accent_amber(),
                                        theme::border_strong(),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.dispatch(
                                                Action::RevealArchiveFolder(id_folder.clone()),
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                // 5. 删除
                                .child(
                                    icon_btn(
                                        ("delete-archive", ix),
                                        "🗑",
                                        "删除归档",
                                        theme::accent_red(),
                                        theme::bg_app(),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.dispatch(
                                                Action::DeleteArchive(id_del.clone()),
                                                cx,
                                            );
                                        },
                                    )),
                                ),
                        )
                }))
                .into_any_element()
        })
}

/// Renders the in-app ArchiveViewer reusing the exact same `uniform_list` + rainbow highlighter.
pub fn render_archive_viewer(
    view: &LogStreamView,
    cx: &mut Context<LogStreamView>,
) -> impl IntoElement {
    let meta = view.archive_viewer_meta().cloned();
    let snap_opt = view.archive_viewer_snapshot().cloned();
    let selected_line = view.state().selected_line;

    let header = div()
        .h(px(38.0))
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .px_3()
        .bg(theme::bg_surface())
        .border_b_1()
        .border_color(theme::border_subtle())
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("back-to-library")
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .text_xs()
                        .bg(theme::bg_elevated())
                        .text_color(theme::text_primary())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dispatch(Action::Navigate(ActiveView::ArchiveLibrary), cx);
                        }))
                        .child("← 返回归档库"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme::text_primary())
                        .child(match &meta {
                            Some(m) => format!(
                                "{} · {} 行 · 压缩率 {:.1}x",
                                m.display_title(),
                                format_count(m.line_count as usize),
                                m.compression_ratio()
                            ),
                            None => "正在流式解压归档...".to_string(),
                        }),
                ),
        )
        .when_some(meta.clone(), |el, m| {
            let id_ext = m.id.clone();
            el.child(
                div()
                    .id("viewer-open-external")
                    .px_2p5()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .bg(theme::accent_blue())
                    .text_color(theme::text_primary())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.dispatch(Action::OpenArchiveExternal(id_ext.clone()), cx);
                    }))
                    .child("外部编辑器打开原文"),
            )
        });

    let body = if let Some(snapshot) = snap_opt.clone() {
        let total_len = snapshot.len();
        let snap_for_list = Arc::clone(&snapshot);
        div()
            .flex_1()
            .w_full()
            .overflow_hidden()
            .bg(theme::bg_app())
            .child(
                uniform_list(
                    "archive-viewer-list",
                    total_len,
                    cx.processor(move |this, range: Range<usize>, _, cx| {
                        let range_start = range.start;
                        let mut items = Vec::with_capacity(range.len());
                        for ix in range {
                            let slot = ix.saturating_sub(range_start);
                            if let Some(line_id) = snap_for_list.line_id_at(ix) {
                                if let Some((text, _)) = snap_for_list.get_line(line_id) {
                                    let is_selected = selected_line == Some(line_id);
                                    let styled =
                                        this.highlighter_mut().build_styled_text(line_id, text);
                                    items.push(
                                        div()
                                            .id(("arch-row", slot))
                                            .h(px(ROW_HEIGHT_PX))
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .px_2()
                                            .gap_2()
                                            .bg(if is_selected {
                                                theme::bg_row_selected()
                                            } else {
                                                theme::bg_app()
                                            })
                                            .hover(|s| s.bg(theme::bg_row_hover()))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let next_sel = if this.state().selected_line
                                                    == Some(line_id)
                                                {
                                                    None
                                                } else {
                                                    Some(line_id)
                                                };
                                                this.dispatch(Action::SelectLine(next_sel), cx);
                                            }))
                                            .child(
                                                div()
                                                    .w(px(64.0))
                                                    .flex_shrink_0()
                                                    .text_right()
                                                    .text_size(px(11.0))
                                                    .text_color(theme::text_muted())
                                                    .child(format!("{:>7}", line_id.as_u64())),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .text_size(px(12.0))
                                                    .text_color(theme::text_primary())
                                                    .child(styled),
                                            ),
                                    );
                                }
                            }
                        }
                        items
                    }),
                )
                .size_full()
                .track_scroll(view.archive_scroll_handle()),
            )
    } else {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(theme::text_muted())
            .child("正在加载归档内容...")
    };

    let drawer = snap_opt
        .as_ref()
        .and_then(|snap| render_detail_drawer(view, snap, cx));

    div()
        .flex_1()
        .h_full()
        .flex()
        .flex_col()
        .child(header)
        .child(body)
        .children(drawer)
}
