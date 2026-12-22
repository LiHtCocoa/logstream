use crate::theme;
use gpui::{
    div, prelude::*, px, Context, EventEmitter, FocusHandle, Focusable, IntoElement, KeyDownEvent,
    Render, SharedString, Window,
};

/// Events emitted by `TextInput` to parent views.
#[derive(Debug, Clone)]
pub enum TextInputEvent {
    Changed(String),
    Submit(String),
    Cancel,
}

/// Reusable single-line interactive GPUI text input with focus handling, keyboard editing,
/// clipboard paste (`Ctrl/Cmd+V`), clear (`Ctrl/Cmd+U`), Enter submit, and Escape cancel.
pub struct TextInput {
    value: String,
    placeholder: SharedString,
    focus_handle: FocusHandle,
    invalid: bool,
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            value: String::new(),
            placeholder: placeholder.into(),
            focus_handle: cx.focus_handle(),
            invalid: false,
        }
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn set_value(&mut self, val: impl Into<String>, cx: &mut Context<Self>) {
        self.value = val.into();
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.value.clear();
        cx.emit(TextInputEvent::Changed(String::new()));
        cx.notify();
    }

    pub fn set_invalid(&mut self, invalid: bool, cx: &mut Context<Self>) {
        if self.invalid != invalid {
            self.invalid = invalid;
            cx.notify();
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let cmd_or_ctrl = ks.modifiers.control || ks.modifiers.platform;

        if cmd_or_ctrl && ks.key.eq_ignore_ascii_case("v") {
            if let Some(clip) = cx.read_from_clipboard() {
                if let Some(text) = clip.text() {
                    let single_line = text.replace(['\r', '\n'], " ");
                    self.value.push_str(&single_line);
                    cx.emit(TextInputEvent::Changed(self.value.clone()));
                    cx.notify();
                }
            }
            return;
        }

        if cmd_or_ctrl && (ks.key.eq_ignore_ascii_case("u") || ks.key.eq_ignore_ascii_case("a")) {
            if ks.key.eq_ignore_ascii_case("u") {
                self.value.clear();
                cx.emit(TextInputEvent::Changed(self.value.clone()));
                cx.notify();
            }
            return;
        }

        match ks.key.as_str() {
            "backspace" => {
                if self.value.pop().is_some() {
                    cx.emit(TextInputEvent::Changed(self.value.clone()));
                    cx.notify();
                }
            }
            "enter" => {
                cx.emit(TextInputEvent::Submit(self.value.clone()));
            }
            "escape" => {
                cx.emit(TextInputEvent::Cancel);
            }
            _ => {
                if !cmd_or_ctrl {
                    if let Some(ch) = &ks.key_char {
                        if !ch.chars().any(|c| c.is_control()) {
                            self.value.push_str(ch);
                            cx.emit(TextInputEvent::Changed(self.value.clone()));
                            cx.notify();
                        }
                    } else if ks.key.len() == 1 {
                        let s = if ks.modifiers.shift {
                            ks.key.to_uppercase()
                        } else {
                            ks.key.clone()
                        };
                        self.value.push_str(&s);
                        cx.emit(TextInputEvent::Changed(self.value.clone()));
                        cx.notify();
                    }
                }
            }
        }
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_focused = self.focus_handle.is_focused(window);
        let is_empty = self.value.is_empty();
        let border = if self.invalid {
            theme::accent_red()
        } else if is_focused {
            theme::accent_blue()
        } else {
            theme::border_subtle()
        };

        div()
            .id("text-input-box")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }),
            )
            .px_2()
            .py_0p5()
            .h(px(24.0))
            .w_full()
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded_sm()
            .bg(theme::bg_app())
            .border_1()
            .border_color(border)
            .cursor_text()
            .text_xs()
            .child(if is_empty {
                div()
                    .whitespace_nowrap()
                    .text_color(theme::text_muted())
                    .child(self.placeholder.clone())
            } else {
                div()
                    .whitespace_nowrap()
                    .text_color(theme::text_primary())
                    .child(self.value.clone())
            })
            .when(is_focused, |el| {
                el.child(
                    div()
                        .ml(px(1.0))
                        .w(px(1.5))
                        .h(px(13.0))
                        .bg(theme::accent_blue()),
                )
            })
    }
}
