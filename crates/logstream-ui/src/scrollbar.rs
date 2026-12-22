use crate::theme::{self, ROW_HEIGHT_PX};
use gpui::{
    canvas, div, point, prelude::*, px, Context, IntoElement, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, UniformListScrollHandle, Window,
};
use logstream_core::DensityBucket;
use std::cell::RefCell;
use std::rc::Rc;

const TRACK_WIDTH_PX: f32 = 14.0;

/// Drag state for interactive scrollbar thumb dragging.
#[derive(Debug, Default, Clone)]
pub struct ScrollbarDragState {
    pub dragging: bool,
    pub drag_offset_y: f32,
}

/// Renders an interactive draggable scrollbar track overlaid with an error/warn/match
/// density minimap heatmap (inspired by Zed / IntelliJ log panels).
pub fn render_minimap_scrollbar<V: 'static>(
    scroll_handle: &UniformListScrollHandle,
    drag_state: Rc<RefCell<ScrollbarDragState>>,
    total_len: usize,
    buckets: &[DensityBucket],
    on_drag_scroll: impl Fn(&mut V, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let base_handle = scroll_handle.0.borrow().base_handle.clone();
    let table_bounds = base_handle.bounds();
    let viewport_h: f32 = table_bounds.size.height.into();
    let scroll_top: f32 = (-base_handle.offset().y).into();

    if total_len == 0 || viewport_h <= 1.0 {
        return div().id("minimap-scrollbar-empty");
    }

    let content_h = (total_len as f32 * ROW_HEIGHT_PX).max(1.0);
    let thumb_ratio = (viewport_h / content_h).clamp(0.05, 1.0);
    let thumb_h = (viewport_h * thumb_ratio).max(26.0).min(viewport_h);
    let max_scroll = (content_h - viewport_h).max(1.0);
    let scroll_pct = (scroll_top / max_scroll).clamp(0.0, 1.0);
    let thumb_top = ((viewport_h - thumb_h) * scroll_pct).max(0.0);

    let bucket_count = buckets.len().max(1);
    let bucket_h = (viewport_h / bucket_count as f32).max(2.0);

    let entity = cx.entity();
    let on_drag_rc = Rc::new(on_drag_scroll);

    div()
        .id("minimap-scrollbar")
        .absolute()
        .top_0()
        .right_0()
        .w(px(TRACK_WIDTH_PX))
        .h_full()
        .bg(theme::bg_sidebar())
        .border_l_1()
        .border_color(theme::border_subtle())
        // Minimap density ticks (red=ERROR, amber=WARN, blue=regex match)
        .children(buckets.iter().enumerate().filter_map(|(i, b)| {
            let color = if b.error_count > 0 {
                theme::accent_red()
            } else if b.warn_count > 0 {
                theme::accent_amber()
            } else if b.match_count > 0 {
                theme::accent_blue()
            } else {
                return None;
            };
            let top = i as f32 * bucket_h;
            Some(
                div()
                    .absolute()
                    .top(px(top))
                    .left(px(1.0))
                    .w(px(3.0))
                    .h(px(bucket_h.max(2.0)))
                    .bg(color),
            )
        }))
        // Interactive draggable thumb
        .child(
            div()
                .absolute()
                .top(px(thumb_top))
                .right(px(2.0))
                .w(px(7.0))
                .h(px(thumb_h))
                .rounded_full()
                .bg(theme::border_strong())
                .hover(|s| s.bg(theme::accent_blue())),
        )
        // Full-track mouse interaction canvas (click-to-jump + drag thumb)
        .child(
            canvas(
                |_, _, _| (),
                move |track_bounds, _, window: &mut Window, _| {
                    let drag_down = Rc::clone(&drag_state);
                    let handle_down = base_handle.clone();
                    let entity_down = entity.clone();
                    let cb_down = Rc::clone(&on_drag_rc);

                    window.on_mouse_event(move |ev: &MouseDownEvent, _, _, cx| {
                        if !track_bounds.contains(&ev.position) {
                            return;
                        }
                        let rel_y: f32 = (ev.position.y - track_bounds.origin.y).into();
                        let track_h: f32 = track_bounds.size.height.into();
                        if track_h <= 1.0 {
                            return;
                        }
                        let mut st = drag_down.borrow_mut();
                        st.dragging = true;
                        if rel_y >= thumb_top && rel_y <= thumb_top + thumb_h {
                            st.drag_offset_y = rel_y - thumb_top;
                        } else {
                            st.drag_offset_y = thumb_h * 0.5;
                            let pct = ((rel_y - thumb_h * 0.5) / (track_h - thumb_h).max(1.0))
                                .clamp(0.0, 1.0);
                            let new_y: Pixels = px(-(max_scroll * pct));
                            handle_down.set_offset(point(px(0.0), new_y));
                            entity_down.update(cx, |this, cx| cb_down(this, cx));
                        }
                    });

                    let drag_up = Rc::clone(&drag_state);
                    window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| {
                        drag_up.borrow_mut().dragging = false;
                    });

                    let drag_move = Rc::clone(&drag_state);
                    let handle_move = base_handle.clone();
                    let entity_move = entity.clone();
                    let cb_move = Rc::clone(&on_drag_rc);
                    window.on_mouse_event(move |ev: &MouseMoveEvent, _, _, cx| {
                        if !ev.dragging() {
                            return;
                        }
                        let st = drag_move.borrow();
                        if !st.dragging {
                            return;
                        }
                        let rel_y: f32 = (ev.position.y - track_bounds.origin.y).into();
                        let track_h: f32 = track_bounds.size.height.into();
                        let pct = ((rel_y - st.drag_offset_y) / (track_h - thumb_h).max(1.0))
                            .clamp(0.0, 1.0);
                        let new_y: Pixels = px(-(max_scroll * pct));
                        handle_move.set_offset(point(px(0.0), new_y));
                        entity_move.update(cx, |this, cx| cb_move(this, cx));
                    });
                },
            )
            .size_full(),
        )
}
