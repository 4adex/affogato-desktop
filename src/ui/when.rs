//! Edits a thread's or key date's day, range and time.
use super::*;
use affogato_gpui::context::Span;

pub(super) struct WhenDraft {
    /// Only key dates have one.
    pub name: Option<Entity<TextInput>>,
    start: Entity<TextInput>,
    end: Entity<TextInput>,
    time: Entity<TextInput>,
    ranged: bool,
    error: Option<&'static str>,
}

impl WhenDraft {
    pub fn new(name: Option<&str>, span: Option<&Span>, window: &mut Window, cx: &mut App) -> Self {
        let day = |d: Option<chrono::NaiveDate>| d.map_or(String::new(), |d| d.to_string());
        let start = span.map_or(Local::now().date_naive(), |s| s.start);
        let end = span.and_then(|s| s.end);
        let time = span.and_then(|s| s.time.clone()).unwrap_or_default();
        let draft = Self {
            name: name.map(|n| text_input(n, "What happens: Sponsor pitch meet", window, cx)),
            start: text_input(&day(Some(start)), "YYYY-MM-DD", window, cx),
            end: text_input(&day(end), "YYYY-MM-DD", window, cx),
            time: text_input(&time, "HH:MM", window, cx),
            ranged: end.is_some(),
            error: None,
        };
        let first = draft.name.as_ref().unwrap_or(&draft.start);
        window.focus(&first.focus_handle(cx), cx);
        draft
    }

    /// The dates as typed, and the name for a key date. `None` leaves the form open.
    pub fn read(&mut self, cx: &App) -> Option<(Span, String)> {
        let text = |i: &Entity<TextInput>| i.read(cx).content.trim().to_string();
        let name = self.name.as_ref().map(text);
        if name.as_deref() == Some("") {
            self.error = Some("Say what happens on that date.");
            return None;
        }
        let end = text(&self.end);
        let end = (self.ranged && !end.is_empty()).then_some(end.as_str());
        let time = if self.ranged {
            String::new()
        } else {
            text(&self.time)
        };
        match Span::parse(&text(&self.start), end, &time) {
            Ok(span) => Some((span, name.unwrap_or_default())),
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }
}

impl AppView {
    /// The day, range and time, without the frame and buttons.
    pub(super) fn when_fields(
        &self,
        draft: &WhenDraft,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = Theme::get(cx);
        let part = |label: &'static str, input, cx: &App| {
            field(label, field_box(input, 36., window, cx), t)
                .flex_1()
                .min_w_0()
        };
        let second = if draft.ranged {
            part("To", &draft.end, cx)
        } else {
            part("Time (optional)", &draft.time, cx)
        };
        let ranged = draft.ranged;
        let toggle = div()
            .id("when-ranged")
            .role(gpui::Role::CheckBox)
            .aria_label("Spans several days")
            .aria_toggled(if ranged {
                Toggled::True
            } else {
                Toggled::False
            })
            .tab_index(0)
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(dp(8.))
            .text_size(dp(13.5))
            .text_color(t.ink_2)
            .focus_visible(|s| s.text_color(t.accent_ink))
            .child(check_mark(ranged, 16., t))
            .child("Spans several days")
            .on_click(cx.listener(move |s, _, _, cx| {
                if let Some(draft) = s.when_draft() {
                    draft.ranged = !ranged;
                    draft.error = None;
                }
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap(dp(10.))
            .children(draft.name.as_ref().map(|n| field_box(n, 36., window, cx)))
            .child(
                div()
                    .flex()
                    .gap(dp(10.))
                    .child(part(if ranged { "From" } else { "Date" }, &draft.start, cx))
                    .child(second),
            )
            .child(div().flex().child(toggle))
            .children(
                draft
                    .error
                    .map(|e| div().text_size(dp(12.5)).text_color(t.late).child(e)),
            )
    }

    pub(super) fn when_editor(
        &self,
        draft: &WhenDraft,
        can_clear: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = Theme::get(cx);
        div()
            .flex()
            .flex_col()
            .gap(dp(10.))
            .max_w(dp(440.))
            .mt(dp(14.))
            .mb(dp(4.))
            .p(dp(14.))
            .border_1()
            .border_color(t.line)
            .rounded(RADIUS_M)
            .bg(t.raised)
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" if is_typing(window) => s.save_when(window, cx),
                    "escape" => s.close_when(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(self.when_fields(draft, window, cx))
            .child(
                div()
                    .flex()
                    .gap(dp(8.))
                    .mt(dp(2.))
                    .child(
                        button("when-save", None, "Save", Kind::Primary, t)
                            .on_click(cx.listener(|s, _, window, cx| s.save_when(window, cx))),
                    )
                    .child(
                        button("when-cancel", None, "Cancel", Kind::Ghost, t)
                            .on_click(cx.listener(|s, _, window, cx| s.close_when(window, cx))),
                    )
                    .children(can_clear.then(|| {
                        button("when-clear", None, "Remove date", Kind::Ghost, t)
                            .ml_auto()
                            .text_color(t.late)
                            .on_click(cx.listener(|s, _, window, cx| s.clear_when(window, cx)))
                    })),
            )
    }
}
