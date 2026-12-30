//! The task fields shared by Quick add, inline editing and the new-goal form.
use super::*;
use crate::input::Shape;
use affogato_gpui::{
    context::{Entity as ContextEntity, Kind as EntityKind},
    format,
};

const EFFORTS: [i64; 9] = [5, 15, 30, 60, 90, 120, 180, 240, 480];
const HORIZONS: [&str; 3] = ["daily", "short", "long"];

pub(super) fn quick_hint(smart: bool) -> &'static str {
    if smart {
        "Add a task, or jot it down the way it comes"
    } else {
        "Add a task"
    }
}

/// A task's notes while they are edited. They are a Markdown file that other programs may
/// change too.
pub(super) struct Notes {
    pub input: Entity<TextInput>,
    /// The file's text when the form opened, and how the field showed it.
    stored: String,
    shown: SharedString,
}

impl Notes {
    pub fn new(stored: String, window: &mut Window, cx: &mut App) -> Self {
        let input = role_context::text_area(&stored, "Details, links, a checklist", 2, window, cx);
        let shown = input.read(cx).content.clone();
        Self {
            input,
            stored,
            shown,
        }
    }
    pub fn changed(&self, cx: &App) -> bool {
        self.input.read(cx).content != self.shown
    }
    /// What to save. Notes that weren't touched stay as they are in the file.
    fn read(&self, now: String, cx: &App) -> Result<String> {
        if !self.changed(cx) {
            return Ok(now);
        }
        if now != self.stored {
            anyhow::bail!(
                "These notes were changed by another program. Copy yours, then open the task again."
            )
        }
        Ok(self.input.read(cx).content.to_string())
    }
}

pub(super) struct Draft {
    pub item: Item,
    pub title: Entity<TextInput>,
    pub frequency: Entity<TextInput>,
    pub duration: Entity<TextInput>,
    /// Only when editing something that exists.
    pub notes: Option<Notes>,
    /// A field was set by hand, so the text is a title and not a note to sort.
    pub touched: bool,
}

impl Draft {
    pub fn new(item: Item, placeholder: &str, window: &mut Window, cx: &mut App) -> Self {
        Self {
            title: text_input(&item.title, placeholder, window, cx),
            frequency: text_input(&item.frequency.to_string(), "3", window, cx),
            duration: text_input(&item.duration.to_string(), "60", window, cx),
            notes: None,
            touched: false,
            item,
        }
    }

    /// The box on Today, where a longer note wraps.
    pub fn quick(role: Option<i64>, smart: bool, window: &mut Window, cx: &mut App) -> Self {
        let item = Item {
            role,
            ..Item::default()
        };
        let mut draft = Self::new(item, "", window, cx);
        let shape = Shape::Note { max_rows: 7 };
        draft.title = cx.new(|cx| TextInput::new(quick_hint(smart), cx).shaped(shape));
        draft
    }

    /// Long-term work is a weekly goal, not a task.
    pub fn recurring(&self) -> bool {
        self.item.horizon == "long"
    }

    /// Editing something that is a goal already.
    fn was_goal(&self) -> bool {
        self.item.kind == "goal"
    }

    /// The usual efforts, and the current one if it isn't among them.
    fn efforts(&self) -> Vec<i64> {
        let mut all = EFFORTS.to_vec();
        if let Some(own) = self.item.effort
            && let Err(at) = all.binary_search(&own)
        {
            all.insert(at, own);
        }
        all
    }

    pub fn is_blank(&self, cx: &App) -> bool {
        self.title.read(cx).content.trim().is_empty()
    }

    pub fn options(&self, field: Field, roles: &[Role]) -> Vec<(String, bool)> {
        let item = &self.item;
        match field {
            Field::Role => std::iter::once(("No role".to_string(), item.role.is_none()))
                .chain(
                    roles
                        .iter()
                        .map(|r| (r.name.clone(), item.role == Some(r.id))),
                )
                .collect(),
            Field::Kind => HORIZONS
                .map(|h| (format::horizon_label(h).to_string(), item.horizon == h))
                .to_vec(),
            Field::Effort => std::iter::once(("Effort".to_string(), item.effort.is_none()))
                .chain(
                    self.efforts()
                        .into_iter()
                        .map(|m| (format::minutes(m), item.effort == Some(m))),
                )
                .collect(),
            Field::Due | Field::Pages => vec![],
        }
    }

    pub fn choose(
        &mut self,
        field: Field,
        index: usize,
        roles: &[i64],
        window: &mut Window,
        cx: &mut App,
    ) {
        self.touched = true;
        match field {
            Field::Role => {
                self.item.role = index.checked_sub(1).and_then(|i| roles.get(i)).copied()
            }
            Field::Effort => {
                let efforts = self.efforts();
                self.item.effort = index.checked_sub(1).and_then(|i| efforts.get(i)).copied()
            }
            Field::Kind => {
                let was_recurring = self.recurring();
                self.item.horizon = HORIZONS[index].into();
                if self.was_goal() {
                    // Its schedule stays as typed; a sitting's length is the best guess at effort.
                    if was_recurring && !self.recurring() {
                        let typed = number(&self.duration, "", cx).ok();
                        let minutes = typed.filter(|m| (5..=600).contains(m));
                        self.item.effort = minutes.or(Some(self.item.duration));
                    }
                } else if self.recurring() && !was_recurring {
                    let minutes = self.item.effort.unwrap_or(60).clamp(5, 600).to_string();
                    self.frequency.update(cx, |i, cx| i.set("3", window, cx));
                    self.duration
                        .update(cx, |i, cx| i.set(&minutes, window, cx));
                }
            }
            Field::Due | Field::Pages => {}
        }
    }

    /// The item as the form now describes it.
    fn read(&self, cx: &App) -> Result<Item> {
        let mut item = self.item.clone();
        let title = &self.title.read(cx).content;
        item.title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if self.recurring() {
            item.kind = "goal".into();
            item.frequency = number(&self.frequency, "times per week", cx)?;
            item.duration = number(&self.duration, "minutes per session", cx)?;
        } else {
            item.kind = "task".into();
        }
        Ok(item)
    }
}

impl AppView {
    pub(super) fn draft(&self, form: &Form) -> Option<&Draft> {
        match form {
            Form::Quick => Some(&self.quick),
            Form::Edit(id) => self.edits.get(id),
            Form::NewGoal => self.new_goal.as_ref(),
        }
    }
    pub(super) fn draft_mut(&mut self, form: &Form) -> Option<&mut Draft> {
        match form {
            Form::Quick => Some(&mut self.quick),
            Form::Edit(id) => self.edits.get_mut(id),
            Form::NewGoal => self.new_goal.as_mut(),
        }
    }

    pub(super) fn save_form(&mut self, form: &Form, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.draft(form) else {
            return;
        };
        if draft.is_blank(cx) {
            return;
        }
        if *form == Form::Quick && self.ai.ready() && !draft.touched {
            self.capture(window, cx);
            return;
        }
        // It may have been paused since the form was opened.
        let status = |item: &Item| {
            let now = self.data.items.iter().find(|i| i.id == item.id);
            now.unwrap_or(item).status.clone()
        };
        let read = draft.read(cx).and_then(|item| {
            let stored = self.store.notes(&item.id)?;
            let notes = match &draft.notes {
                Some(notes) => notes.read(stored, cx)?,
                None => stored,
            };
            Ok((item, notes))
        });
        let saved = read.and_then(|(item, notes)| {
            let made = self.store.save(&item, &notes)?;
            let status = status(&item);
            Ok((item, made, status))
        });
        let (item, made, status) = match saved {
            Ok(saved) => saved,
            Err(e) => {
                let text = format!("Couldn't save. Your choices are still here. {e:#}");
                self.toast(text, None, cx);
                return;
            }
        };
        let recurring = item.kind == "goal";
        match form {
            Form::Quick => {
                self.ai.refresh_notes_soon();
                if recurring {
                    self.toast(
                        format!(
                            "Added recurring work: {} times a week. Manage it on Week.",
                            item.frequency
                        ),
                        None,
                        cx,
                    );
                }
                self.reset_quick(window, cx);
                window.focus(&self.quick.title.focus_handle(cx), cx);
            }
            Form::Edit(id) => {
                if made != *id {
                    let text = if recurring {
                        format!(
                            "Now recurring {} times a week. Manage it on Week.",
                            item.frequency
                        )
                    } else {
                        "Now a one-off task on your board.".into()
                    };
                    let undo = Undo::Conversion {
                        original: id.clone(),
                        status,
                        made,
                    };
                    self.toast(text, Some(undo), cx);
                } else if recurring {
                    self.toast("Recurring work updated", None, cx);
                }
                self.ai.refresh_notes_soon();
                self.edits.remove(id);
                window.focus(&self.focus, cx);
            }
            Form::NewGoal => {
                self.new_goal = None;
                window.focus(&self.focus, cx);
            }
        }
        self.reload(cx);
    }

    pub(super) fn reset_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quick = Draft::quick(self.role_filter, self.ai.ready(), window, cx);
        cx.notify();
    }

    // ── due date ──

    fn open_due(&mut self, form: &Form, window: &mut Window, cx: &mut Context<Self>) {
        let menu = Menu::Field(form.clone(), Field::Due);
        self.toggle_menu(menu.clone(), cx);
        if self.menu != Some(menu) {
            return;
        }
        let due = self.draft(form).and_then(|d| d.item.due).map(format::local);
        let (date, time) = match due {
            Some(d) => (
                d.format("%Y-%m-%d").to_string(),
                d.format("%H:%M").to_string(),
            ),
            None => (String::new(), "18:00".into()),
        };
        self.due_date.update(cx, |i, cx| i.set(&date, window, cx));
        self.due_time.update(cx, |i, cx| i.set(&time, window, cx));
        self.due_error = None;
        window.focus(&self.due_date.focus_handle(cx), cx);
    }

    pub(super) fn apply_due(&mut self, form: &Form, cx: &mut Context<Self>) {
        let parsed = format::parse_due(
            &self.due_date.read(cx).content,
            &self.due_time.read(cx).content,
        );
        match parsed {
            Ok(at) => {
                if let Some(draft) = self.draft_mut(form) {
                    draft.touched = true;
                    draft.item.due = Some(at);
                    // Work with a date is no longer grunt work.
                    if draft.item.horizon == "daily" {
                        draft.item.horizon = "short".into();
                    }
                }
                self.close_menu(cx);
            }
            Err(e) => {
                self.due_error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    fn due_popover(
        &self,
        form: &Form,
        recurring: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = Theme::get(cx);
        let shortcuts = [("Today", 0), ("Tomorrow", 1)].map(|(label, days)| {
            button(label, None, label, Kind::Ghost, t)
                .flex_1()
                .on_click(cx.listener(move |s, _, window, cx| {
                    let day = Local::now() + chrono::Duration::days(days);
                    let day = day.format("%Y-%m-%d").to_string();
                    s.due_date.update(cx, |i, cx| i.set(&day, window, cx));
                    // So Enter applies the date instead of pressing the shortcut again.
                    window.focus(&s.due_date.focus_handle(cx), cx);
                }))
        });
        let (clear, apply) = (form.clone(), form.clone());
        let small =
            |text: SharedString, color| div().text_size(dp(12.)).text_color(color).child(text);
        let card = menu_card(t)
            .border_color(t.line_strong)
            .w(dp(260.))
            .p(dp(14.))
            .gap(dp(12.))
            .child(div().flex().gap(dp(6.)).children(shortcuts))
            .child(field("Date", field_box(&self.due_date, 36., window, cx), t))
            .child(field("Time", field_box(&self.due_time, 36., window, cx), t))
            .children(recurring.then(|| {
                small(
                    "Optional date to finish this recurring goal.".into(),
                    t.ink_3,
                )
            }))
            .children(self.due_error.clone().map(|e| small(e.into(), t.late)))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(button("due-clear", None, "Clear", Kind::Ghost, t).on_click(
                        cx.listener(move |s, _, _, cx| {
                            if let Some(draft) = s.draft_mut(&clear) {
                                draft.touched = true;
                                draft.item.due = None;
                            }
                            s.close_menu(cx);
                        }),
                    ))
                    .child(
                        button("due-apply", None, "Apply", Kind::Primary, t)
                            .on_click(cx.listener(move |s, _, _, cx| s.apply_due(&apply, cx))),
                    ),
            );
        self.dismissable(card, cx)
    }

    // ── fields ──

    /// The row of chips: role, kind, due date, effort, priority, or the weekly schedule.
    pub(super) fn task_fields(
        &self,
        form: &Form,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = Theme::get(cx);
        let Some(draft) = self.draft(form) else {
            return vec![];
        };
        let recurring = draft.recurring();
        let mut fields = vec![
            self.choice_chip(form, Field::Role, "tag", draft.item.role.is_some(), cx),
            self.choice_chip(form, Field::Kind, "layers", true, cx),
        ];
        let due_label = match draft.item.due {
            Some(at) => format::local(at).format("%-d %b, %H:%M").to_string(),
            None if recurring => "Target date".into(),
            None => "Due date".into(),
        };
        let open = self.menu == Some(Menu::Field(form.clone(), Field::Due));
        let due_form = form.clone();
        fields.push(
            div()
                .relative()
                .child(
                    chip(
                        "due",
                        "calendar-clock",
                        due_label,
                        draft.item.due.is_some(),
                        false,
                        t,
                    )
                    .aria_expanded(open)
                    .on_click(
                        cx.listener(move |s, _, window, cx| s.open_due(&due_form, window, cx)),
                    ),
                )
                .children(
                    open.then(|| popover(false, self.due_popover(form, recurring, window, cx))),
                )
                .into_any_element(),
        );
        if recurring {
            let input = |label: &'static str, input| {
                div()
                    .flex()
                    .items_center()
                    .gap(dp(8.))
                    .child(label)
                    .child(div().w(dp(75.)).child(field_box(input, 36., window, cx)))
            };
            fields.push(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(dp(12.))
                    .pt(dp(10.))
                    .text_size(dp(12.))
                    .text_color(t.ink_2)
                    .child(input("Times per week", &draft.frequency))
                    .child(input("Minutes per session", &draft.duration))
                    .children((!draft.was_goal()).then(|| div().w_full().text_color(t.ink_3).child(
                        "Appears on Today as a session. Track and change its weekly schedule on Week.",
                    )))
                    .into_any_element(),
            );
        } else {
            fields.push(self.choice_chip(
                form,
                Field::Effort,
                "hourglass",
                draft.item.effort.is_some(),
                cx,
            ));
            let high = draft.item.priority;
            let priority_form = form.clone();
            fields.push(
                chip("priority", "flag", "Priority", high, false, t)
                    .aria_selected(high)
                    .when(high, |d| {
                        d.text_color(t.late).border_color(t.late.opacity(0.4))
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(draft) = s.draft_mut(&priority_form) {
                            draft.touched = true;
                            draft.item.priority = !draft.item.priority;
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        fields.extend(self.pages_chip(form, cx));
        fields
    }

    // ── context ──

    /// The threads and people a task is about, threads first.
    pub(super) fn pages_of(&self, item: &Item) -> Vec<&ContextEntity> {
        let all = self.data.entities.iter();
        let mut pages: Vec<_> = all.filter(|e| item.entities.contains(&e.id)).collect();
        pages.sort_by_key(|e| e.kind == EntityKind::Person);
        pages
    }

    /// What a task can be linked to: live pages, and any it is on already.
    fn linkable(&self, form: &Form) -> Vec<&ContextEntity> {
        let linked = self.draft(form).map(|d| &d.item.entities);
        let on = |e: &ContextEntity| linked.is_some_and(|l| l.contains(&e.id));
        let all = self.data.entities.iter();
        let mut pages: Vec<_> = all.filter(|e| !e.is_archived() || on(e)).collect();
        pages.sort_by_key(|e| (e.kind == EntityKind::Person, e.title.to_lowercase()));
        pages
    }

    pub(super) fn page_options(&self, form: &Form) -> Vec<(String, bool)> {
        let linked = self.draft(form).map(|d| &d.item.entities);
        let on = |e: &ContextEntity| linked.is_some_and(|l| l.contains(&e.id));
        let pages = self.linkable(form).into_iter();
        pages.map(|e| (self.page_name(e), on(e))).collect()
    }

    pub(super) fn toggle_page(&mut self, form: &Form, index: usize) {
        let Some(id) = self.linkable(form).get(index).map(|e| e.id.clone()) else {
            return;
        };
        if let Some(draft) = self.draft_mut(form) {
            draft.touched = true;
            let linked = &mut draft.item.entities;
            match linked.iter().position(|e| *e == id) {
                Some(at) => drop(linked.remove(at)),
                None => linked.push(id),
            }
        }
    }

    /// Nothing until there is a page to pick.
    fn pages_chip(&self, form: &Form, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = Theme::get(cx);
        let menu = Menu::Field(form.clone(), Field::Pages);
        let options = self.options(&menu);
        if options.is_empty() {
            return None;
        }
        let mut on = options.iter().filter(|(_, on)| *on).map(|(name, _)| name);
        let label = match (on.next(), on.count()) {
            (None, _) => "Context".into(),
            (Some(one), 0) => one.clone(),
            (Some(one), more) => format!("{one} +{more}"),
        };
        let set = options.iter().any(|(_, on)| *on);
        let open = self.menu.as_ref() == Some(&menu);
        let toggle = menu.clone();
        let chip = chip("pages", "waypoints", label, set, true, t)
            .aria_expanded(open)
            .on_click(cx.listener(move |s, _, _, cx| s.toggle_menu(toggle.clone(), cx)));
        Some(
            div()
                .relative()
                .child(chip)
                .children(open.then(|| popover(false, self.choice_menu(menu, t, cx))))
                .into_any_element(),
        )
    }

    fn choice_chip(
        &self,
        form: &Form,
        which: Field,
        icon_name: &'static str,
        set: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Theme::get(cx);
        let menu = Menu::Field(form.clone(), which);
        let open = self.menu.as_ref() == Some(&menu);
        let label = self
            .options(&menu)
            .into_iter()
            .find(|(_, selected)| *selected)
            .map_or("Choose".into(), |(label, _)| label);
        let toggle = menu.clone();
        div()
            .relative()
            .child(
                chip(icon_name, icon_name, label, set, true, t)
                    .aria_expanded(open)
                    .on_click(cx.listener(move |s, _, _, cx| s.toggle_menu(toggle.clone(), cx))),
            )
            .children(open.then(|| popover(false, self.choice_menu(menu, t, cx))))
            .into_any_element()
    }

    /// A full-width select, for the forms that use one.
    pub(super) fn select(
        &self,
        id: &'static str,
        menu: Menu,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = Theme::get(cx);
        let open = self.menu.as_ref() == Some(&menu);
        let label: SharedString = self
            .options(&menu)
            .into_iter()
            .find(|(_, selected)| *selected)
            .map_or("Choose".into(), |(label, _)| label.into());
        let toggle = menu.clone();
        div()
            .relative()
            .w_full()
            .child(
                div()
                    .id(id)
                    .role(gpui::Role::ComboBox)
                    .aria_label(label.clone())
                    .aria_expanded(open)
                    .tab_index(0)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(dp(36.))
                    .pl(dp(11.))
                    .pr(dp(8.))
                    .border_1()
                    .border_color(if open { t.accent } else { t.line_strong })
                    .focus_visible(|s| s.border_color(t.accent))
                    .rounded(RADIUS_S)
                    .bg(t.raised)
                    .child(label)
                    .child(icon("chevron-down", 16., t.ink_3))
                    .on_click(cx.listener(move |s, _, _, cx| s.toggle_menu(toggle.clone(), cx))),
            )
            .children(open.then(|| popover(false, self.choice_menu(menu, t, cx))))
    }

    /// Enter in one of a form's text fields saves it.
    pub(super) fn submit_on_enter(
        form: Form,
        cx: &mut Context<Self>,
    ) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |s, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "enter" && is_typing(window) {
                s.save_form(&form, window, cx);
                cx.stop_propagation();
            }
        })
    }

    pub(super) fn quick_add(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = Theme::get(cx);
        let focused = self.quick.title.focus_handle(cx).is_focused(window);
        let open = self.quick_open || focused || !self.quick.is_blank(cx);
        let row = div()
            .flex()
            .items_center()
            .gap(dp(10.))
            .min_h(dp(46.))
            .py(dp(12.))
            .pl(dp(14.))
            .pr(dp(12.))
            .text_size(dp(15.))
            .line_height(dp(22.))
            .child(if self.ai.sorting() > 0 {
                spinner(18., t.accent).into_any_element()
            } else {
                icon("plus", 18., t.ink_4).into_any_element()
            })
            .child(div().flex_1().min_w_0().child(self.quick.title.clone()))
            .children((!open).then(|| {
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w(dp(20.))
                    .h(dp(20.))
                    .border_1()
                    .border_b_2()
                    .border_color(t.line_strong)
                    .rounded(dp(5.))
                    .text_color(t.ink_3)
                    .text_size(dp(11.))
                    .font_family("Geist Mono")
                    .child("N")
            }));
        let label = if self.quick.recurring() {
            "Add recurring work"
        } else {
            "Add"
        };
        let options = open.then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(dp(6.))
                .pl(dp(42.))
                .pr(dp(12.))
                .pb(dp(12.))
                .children(self.task_fields(&Form::Quick, window, cx))
                .child(
                    button("quick-submit", None, label, Kind::Primary, t)
                        .ml_auto()
                        .when(self.quick.is_blank(cx), |d| d.opacity(0.5))
                        .on_click(
                            cx.listener(|s, _, window, cx| s.save_form(&Form::Quick, window, cx)),
                        ),
                )
        });
        div()
            .id("quick-add")
            .flex()
            .flex_col()
            .mb(dp(20.))
            .border_1()
            .border_color(if open { t.line_strong } else { t.line })
            .rounded(RADIUS_L)
            .bg(t.raised)
            .when(open, |d| d.shadow(t.shadow_pop()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.quick_open = true;
                    cx.notify();
                }),
            )
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                if s.menu.is_none() && s.quick_open && s.quick.is_blank(cx) {
                    s.quick_open = false;
                    cx.notify();
                }
            }))
            .on_key_down(Self::submit_on_enter(Form::Quick, cx))
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    s.quick_open = false;
                    s.reset_quick(window, cx);
                }
            }))
            .child(row)
            .children(options)
    }

    pub(super) fn task_editor(
        &self,
        id: &str,
        draft: &Draft,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = Theme::get(cx);
        let form = Form::Edit(id.to_owned());
        let (save, cancel, escape) = (form.clone(), id.to_owned(), id.to_owned());
        let label = match (draft.was_goal(), draft.recurring()) {
            (false, true) => "Make recurring",
            (true, false) => "Make one-off",
            _ => "Save",
        };
        div()
            .id("editor")
            .flex()
            .flex_wrap()
            .items_center()
            .gap(dp(6.))
            .mt(dp(10.))
            .on_key_down(Self::submit_on_enter(form.clone(), cx))
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    s.close_edit(&escape, cx);
                    if s.edits.contains_key(&escape) {
                        // Still typing, so the field keeps the keyboard.
                        cx.stop_propagation();
                    }
                }
            }))
            .child(div().w_full().text_size(dp(15.)).child(field_box(
                &draft.title,
                34.,
                window,
                cx,
            )))
            .children(draft.notes.as_ref().map(|notes| {
                let typing = notes.input.focus_handle(cx).is_focused(window);
                div()
                    .w_full()
                    .mb(dp(4.))
                    .flex()
                    .flex_col()
                    .gap(dp(4.))
                    .child(area_box(&notes.input, window, cx))
                    .children(typing.then(|| hint_text("Ctrl+Enter saves.", t)))
            }))
            .children(self.task_fields(&form, window, cx))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .ml_auto()
                    .gap(dp(6.))
                    .child(
                        button("edit-cancel", None, "Cancel", Kind::Ghost, t).on_click(
                            cx.listener(move |s, _, window, cx| {
                                s.edits.remove(&cancel);
                                window.focus(&s.focus, cx);
                                cx.notify();
                            }),
                        ),
                    )
                    .child(button("edit-save", None, label, Kind::Primary, t).on_click(
                        cx.listener(move |s, _, window, cx| s.save_form(&save, window, cx)),
                    )),
            )
    }
}
