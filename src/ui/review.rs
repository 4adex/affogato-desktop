//! Dialogs: the review of what a note turned into, and deleting a page for good.
use super::*;
use affogato_gpui::{
    context::{CapturedTask, Change, plain},
    format,
    store::PendingReview,
};

/// What is ticked in the review that is open.
pub(super) struct Review {
    id: String,
    tasks: Vec<bool>,
    changes: Vec<bool>,
    error: Option<String>,
}

pub(super) enum Dialog {
    Review(Review),
    /// A page in Context, by id.
    Delete(String),
    /// Add context.
    NewPage(context::NewPage),
    /// A `[[Name]]` that several pages share: the pointer and the name.
    WhichPage(String, String),
}

fn chosen(ticks: &[bool]) -> Vec<usize> {
    let on = ticks.iter().enumerate().filter(|(_, on)| **on);
    on.map(|(i, _)| i).collect()
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl AppView {
    /// Opens the next review by itself, and closes a dialog whose subject has gone.
    pub(super) fn sync_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gone = match &self.dialog {
            Some(Dialog::Review(r)) => !self.data.reviews.iter().any(|p| p.id == r.id),
            Some(Dialog::Delete(id)) => !self.data.entities.iter().any(|e| e.id == *id),
            Some(Dialog::NewPage(_) | Dialog::WhichPage(..)) | None => false,
        };
        if gone {
            self.close_dialog(window, cx);
        }
        if self.dialog.is_some() {
            return;
        }
        if let Some((pointer, name)) = self.pages.ask.take() {
            self.open_dialog(Dialog::WhichPage(pointer, name), window, cx);
            return;
        }
        let next = self
            .data
            .reviews
            .iter()
            .find(|r| !self.later.contains(&r.id));
        if let Some(next) = next {
            let review = Review {
                id: next.id.clone(),
                tasks: vec![true; next.review.tasks.len()],
                changes: vec![true; next.review.changes.len()],
                error: None,
            };
            self.open_dialog(Dialog::Review(review), window, cx);
        }
    }

    pub(super) fn open_dialog(
        &mut self,
        dialog: Dialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.dialog = Some(dialog);
        self.dialog_return = window.focused(cx);
        window.focus(&self.dialog_focus, cx);
        cx.notify();
    }

    pub(super) fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog = None;
        let back = self.dialog_return.take();
        window.focus(&back.unwrap_or(self.focus.clone()), cx);
        cx.notify();
    }

    /// Escape, the close button and Later all leave things as they are.
    fn defer_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Dialog::Review(r)) = &self.dialog {
            self.later.insert(r.id.clone());
        }
        self.close_dialog(window, cx);
    }

    /// Moves focus with Tab, staying inside an open dialog.
    pub(super) fn move_focus(&mut self, forward: bool, window: &mut Window, cx: &mut App) {
        for _ in 0..500 {
            if forward {
                window.focus_next(cx);
            } else {
                window.focus_prev(cx);
            }
            if self.dialog.is_none() || self.dialog_focus.contains_focused(window, cx) {
                break;
            }
        }
    }

    pub(super) fn render_dialog(
        &self,
        t: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let card = match self.dialog.as_ref()? {
            Dialog::Review(r) => {
                let pending = self.data.reviews.iter().find(|p| p.id == r.id)?;
                self.review_card(r, pending, t, cx)
            }
            Dialog::Delete(id) => self.delete_card(id, t, cx)?,
            Dialog::NewPage(new) => self.new_page_card(new, window, cx),
            Dialog::WhichPage(pointer, name) => self.which_page_card(pointer, name, t, cx),
        };
        let most = window.viewport_size().height * 0.88;
        let backdrop = Rgba {
            r: 0.01,
            g: 0.01,
            b: 0.02,
            a: 0.58,
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .rounded(frame::rounding(window))
                .bg(backdrop)
                .flex()
                .items_center()
                .justify_center()
                .p(dp(16.))
                .child(
                    card.track_focus(&self.dialog_focus)
                        .occlude()
                        .flex()
                        .flex_col()
                        .max_h(most)
                        .border_1()
                        .border_color(t.line_strong)
                        .rounded(RADIUS_L)
                        .bg(t.raised)
                        .shadow(t.shadow_pop())
                        .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                            match event.keystroke.key.as_str() {
                                "escape" => s.defer_dialog(window, cx),
                                // Does nothing unless Add context is open.
                                "enter" if is_typing(window) => s.create_page(window, cx),
                                // Stopping these would keep the letters out of the field.
                                _ if is_typing(window) => return,
                                _ => {}
                            }
                            cx.stop_propagation();
                        })),
                ),
        )
    }

    fn delete_card(&self, id: &str, t: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let entity = self.data.entities.iter().find(|e| e.id == id)?;
        let id = id.to_owned();
        Some(
            div()
                .w(dp(420.))
                .p(dp(24.))
                .gap(dp(8.))
                .child(
                    div()
                        .text_size(dp(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("Delete \"{}\" for good?", entity.title)),
                )
                .child(
                    div()
                        .text_color(t.ink_2)
                        .child("Archive keeps it searchable instead."),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(dp(8.))
                        .mt(dp(12.))
                        .child(
                            button("delete-cancel", None, "Cancel", Kind::Normal, t).on_click(
                                cx.listener(|s, _, window, cx| s.close_dialog(window, cx)),
                            ),
                        )
                        .child(
                            button("delete", Some("trash-2"), "Delete", Kind::Ghost, t)
                                .text_color(t.late)
                                .on_click(cx.listener(move |s, _, window, cx| {
                                    s.close_dialog(window, cx);
                                    let result = s.store.remove_entity(&id);
                                    s.pages.selected = None;
                                    s.applied(result, cx);
                                })),
                        ),
                ),
        )
    }

    fn review_card(
        &self,
        r: &Review,
        pending: &PendingReview,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let review = &pending.review;
        let waiting = count(self.data.reviews.len(), "note", "notes");
        let head = div()
            .flex()
            .flex_none()
            .justify_between()
            .gap(dp(16.))
            .px(dp(24.))
            .pt(dp(22.))
            .pb(dp(16.))
            .border_b_1()
            .border_color(t.line)
            .child(
                div()
                    .child(
                        div()
                            .mb(dp(6.))
                            .text_size(dp(19.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("Review your note"),
                    )
                    .child(hint_text(
                        format!(
                            "{waiting} awaiting review. Only the items you accept will be added."
                        ),
                        t,
                    )),
            )
            .child(
                icon_button("review-close", "x", "Review later", t)
                    .on_click(cx.listener(|s, _, window, cx| s.defer_dialog(window, cx))),
            );
        let group = |title: &'static str, n: usize, rows: Vec<Stateful<Div>>| {
            (n > 0).then(|| {
                div()
                    .mt(dp(22.))
                    .child(
                        div()
                            .flex()
                            .gap(dp(8.))
                            .mb(dp(10.))
                            .text_size(dp(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title)
                            .child(
                                div()
                                    .text_color(t.ink_3)
                                    .font_weight(FontWeight::NORMAL)
                                    .child(n.to_string()),
                            ),
                    )
                    .children(rows)
            })
        };
        let tasks = review.tasks.iter().enumerate();
        let tasks = tasks.map(|(i, task)| {
            let label = format!("Accept task: {}", task.title);
            self.choice(("task", i), label, task.title.clone(), r.tasks[i], t)
                .child(self.task_lines(task, t))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(Dialog::Review(r)) = &mut s.dialog {
                        r.tasks[i] = !r.tasks[i];
                    }
                    cx.notify();
                }))
        });
        let tasks = tasks.collect();
        let changes = review.changes.iter().enumerate();
        let changes = changes.map(|(i, change)| {
            let title = change.target_title.as_ref().unwrap_or(&change.title);
            let what = match &change.target_id {
                Some(_) => "Update".to_string(),
                None => format!("New {}", change.kind.name()),
            };
            let accepted = review.tasks.iter().zip(&r.tasks).filter(|(_, on)| **on);
            let linked = accepted.map(|(task, _)| task);
            let linked: Vec<_> = linked.filter(|task| task.belongs_to(change)).collect();
            self.choice(
                ("change", i),
                format!("Accept context change: {title}"),
                format!("{what} · {title}"),
                r.changes[i],
                t,
            )
            .child(change_lines(change, &linked, t))
            .on_click(cx.listener(move |s, _, _, cx| {
                if let Some(Dialog::Review(r)) = &mut s.dialog {
                    r.changes[i] = !r.changes[i];
                }
                cx.notify();
            }))
        });
        let changes = changes.collect();
        let body = div()
            .id("review-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(dp(24.))
            .py(dp(18.))
            .child(
                div()
                    .px(dp(14.))
                    .py(dp(12.))
                    .rounded(RADIUS_S)
                    .bg(t.canvas)
                    .text_size(dp(13.))
                    .text_color(t.ink_2)
                    .child(review.text.clone()),
            )
            .children((!review.used_ai).then(|| {
                hint_text(
                    "AI wasn't available. Your note is kept as a plain task for you to review.",
                    t,
                )
                .mt(dp(14.))
            }))
            .children(group("Tasks", review.tasks.len(), tasks))
            .children(group("Context changes", review.changes.len(), changes))
            .children((!review.looked.is_empty()).then(|| {
                let looked = format!(
                    "Threads and people the AI was shown: {}",
                    review.looked.join(", ")
                );
                hint_text(looked, t).mt(dp(18.))
            }))
            .children(r.error.clone().map(|e| {
                div()
                    .mt(dp(14.))
                    .px(dp(14.))
                    .py(dp(12.))
                    .rounded(RADIUS_M)
                    .bg(t.late.opacity(0.12))
                    .text_size(dp(13.5))
                    .child(e)
            }));
        let none = !r.tasks.iter().chain(&r.changes).any(|on| *on);
        let foot = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(dp(8.))
            .px(dp(24.))
            .py(dp(15.))
            .border_t_1()
            .border_color(t.line)
            .child(
                button("reject-all", None, "Reject all", Kind::Ghost, t)
                    .on_click(cx.listener(|s, _, window, cx| s.resolve(true, window, cx))),
            )
            .child(div().flex_1())
            .child(
                button("review-later", None, "Later", Kind::Normal, t)
                    .on_click(cx.listener(|s, _, window, cx| s.defer_dialog(window, cx))),
            )
            .child(
                button(
                    "accept-selected",
                    Some("check"),
                    "Accept selected",
                    Kind::Primary,
                    t,
                )
                .when(none, |d| d.opacity(0.5))
                .on_click(cx.listener(move |s, _, window, cx| {
                    if !none {
                        s.resolve(false, window, cx)
                    }
                })),
            );
        div()
            .w_full()
            .max_w(dp(640.))
            .child(head)
            .child(body)
            .child(foot)
    }

    /// One suggestion with its tick. The whole row toggles it.
    fn choice(
        &self,
        id: impl Into<ElementId>,
        label: String,
        title: String,
        on: bool,
        t: Theme,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .role(gpui::Role::CheckBox)
            .aria_label(label)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .tab_index(0)
            .cursor_pointer()
            .relative()
            .pl(dp(28.))
            .py(dp(14.))
            .border_t_1()
            .border_color(t.line)
            .focus_visible(|s| s.border_color(t.accent))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(dp(17.))
                    .child(check_mark(on, 16., t)),
            )
            .child(
                div()
                    .text_size(dp(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
    }

    fn task_lines(&self, task: &CapturedTask, t: Theme) -> Div {
        let role = self.role(task.role_id).map(|(r, _)| r.name.as_str());
        let mut first = format!(
            "{} · {}",
            role.unwrap_or("No role"),
            format::horizon_label(&task.horizon)
        );
        if let Some(m) = task.effort_minutes {
            first += &format!(" · {}", format::minutes(m));
        }
        if task.high_priority {
            first += " · Priority";
        }
        let due = task
            .due_at
            .map(|at| format!("Due {}", format::local(at).format("%-d %b %Y, %H:%M")));
        lines(t).children([Some(first), due, task.notes.clone()].into_iter().flatten())
    }

    fn resolve(&mut self, reject: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Review(r)) = &mut self.dialog else {
            return;
        };
        let (tasks, changes) = if reject {
            (vec![], vec![])
        } else {
            (chosen(&r.tasks), chosen(&r.changes))
        };
        let done = match self.store.resolve_capture(&r.id, &tasks, &changes) {
            Ok(done) => done,
            Err(e) => {
                r.error = Some(format!("Couldn't save your choices. {e:#}"));
                cx.notify();
                return;
            }
        };
        self.close_dialog(window, cx);
        self.reload(cx);
        if reject {
            self.toast("Suggestions rejected. Nothing was added.", None, cx);
            return;
        }
        self.ai.refresh_notes_soon();
        let text = format!(
            "Saved {} and {}.",
            count(done.tasks.len(), "task", "tasks"),
            count(done.contexts, "context update", "context updates")
        );
        let undo = Undo::Capture {
            batch: done.batch,
            tasks: done.tasks,
        };
        self.toast(text, Some(undo), cx);
    }

    /// The corner card that says notes are being read or waiting for a review.
    pub(super) fn review_reminder(&self, t: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let (sorting, waiting) = (self.ai.sorting(), self.data.reviews.len());
        if sorting + waiting == 0 {
            return None;
        }
        let reading = match sorting {
            0 => None,
            1 => Some("AI is processing your note…".to_string()),
            n => Some(format!("AI is processing {n} notes…")),
        };
        Some(
            div()
                .absolute()
                .right(dp(24.))
                .bottom(dp(24.))
                .occlude()
                .flex()
                .flex_col()
                .gap(dp(10.))
                .p(dp(12.))
                .border_1()
                .border_color(t.line)
                .rounded(RADIUS_M)
                .bg(t.raised)
                .shadow(t.shadow_pop())
                .children(reading.map(|text| {
                    div()
                        .flex()
                        .items_center()
                        .gap(dp(8.))
                        .text_size(dp(13.))
                        .text_color(t.ink_2)
                        .child(spinner(16., t.accent))
                        .child(text)
                }))
                .children((waiting > 0).then(|| {
                    button(
                        "review-queue",
                        Some("clipboard-check"),
                        format!("Review queue ({waiting})"),
                        Kind::Normal,
                        t,
                    )
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.later.clear();
                        cx.notify();
                    }))
                })),
        )
    }
}

fn lines(t: Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(dp(6.))
        .mt(dp(6.))
        .text_size(dp(12.))
        .text_color(t.ink_3)
}

fn change_lines(change: &Change, linked: &[&CapturedTask], t: Theme) -> Div {
    let today = Local::now().date_naive();
    let mut all = Vec::new();
    if let Some(date) = &change.date {
        all.push(match &change.previous_date {
            Some(before) => format!("{} → {}", before.label(today), date.label(today)),
            None => format!("Date: {}", date.label(today)),
        });
    }
    let dates = change.key_dates.iter();
    all.extend(dates.map(|k| format!("{} · {}", k.label, k.date.label(today))));
    let replaces = change.replaces.iter();
    all.extend(replaces.map(|r| format!("{} → {}", plain(&r.before), plain(&r.text))));
    all.extend(change.pointers.iter().map(|p| plain(p)));
    if !linked.is_empty() {
        let titles: Vec<_> = linked.iter().map(|t| format!("“{}”", t.title)).collect();
        let kind = change.kind.name();
        all.push(format!("Link {} to this {kind}.", titles.join(", ")));
    }
    lines(t).children(all.into_iter().map(|line| {
        div()
            .flex()
            .gap(dp(8.))
            .child(div().pt(dp(7.)).child(dot(4., t.ink_4)))
            .child(div().flex_1().min_w_0().child(line))
    }))
}
