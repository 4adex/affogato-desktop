//! The ranked board.
use super::*;
use affogato_gpui::format::{self, Tone};

const WINDOWS: [(i64, &str); 4] = [(15, "15m"), (30, "30m"), (60, "1h"), (90, "1½h")];

impl AppView {
    pub(super) fn today(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let role = self.role(self.role_filter);
        let filtered = role.is_some();
        let (title, sub) = match role {
            Some((role, color)) => (
                title_row(dot(14., color), role.name.clone()),
                "What's on for this role today".to_string(),
            ),
            None => (
                page_title("sun", "Today", t),
                Local::now().format("%A, %-d %B").to_string(),
            ),
        };
        let items: Vec<_> = self
            .board
            .iter()
            .filter(|i| !filtered || i.item.role == self.role_filter)
            .collect();
        let intro = |text: String, color| {
            div()
                .mt(dp(-8.))
                .mb(dp(28.))
                .max_w(dp(560.))
                .text_size(dp(15.))
                .line_height(dp(24.))
                .text_color(color)
                .child(text)
        };
        let line = match self.window_minutes {
            Some(m) => Some(intro(self.what_now_answer(m), t.accent_ink)),
            None if filtered => None,
            None => self.day_summary().map(|s| intro(s, t.ink_2)),
        };
        let list = if items.is_empty() {
            self.empty_board(filtered, t, cx).into_any_element()
        } else {
            let rows: Vec<_> = items
                .into_iter()
                .enumerate()
                .map(|(i, item)| self.board_row(item, i == 0, window, cx))
                .collect();
            div().flex().flex_col().children(rows).into_any_element()
        };
        // The column beside the board takes over where there's room for it.
        let strip = self
            .around()
            .filter(|_| !filtered && (self.around_collapsed || !self.fits(1180., window)));
        page()
            .child(
                page_head()
                    .child(
                        div()
                            .min_w_0()
                            .child(title)
                            .child(page_sub(sub, t).mt(dp(6.))),
                    )
                    .child(self.what_now_control(t, cx)),
            )
            .children(line)
            .children(strip.map(|around| self.around_strip(around, t, cx)))
            .child(self.quick_add(window, cx))
            .child(list)
    }

    fn what_now_answer(&self, minutes: i64) -> String {
        let label = WINDOWS
            .iter()
            .find(|(m, _)| *m == minutes)
            .map_or("", |(_, l)| *l);
        match self.picks.len() {
            0 => "Nothing on your board fits that window. A good moment for a break.".into(),
            1 => format!("One thing fits in {label}. The rest can wait."),
            n => format!("{n} things fit in {label}. The rest can wait."),
        }
    }

    fn what_now_control(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(dp(10.))
            .child(
                div()
                    .text_size(dp(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink_2)
                    .child("What now?"),
            )
            .child(segmented(t).children(WINDOWS.map(|(minutes, label)| {
                let pressed = self.window_minutes == Some(minutes);
                segment(label, label, pressed, t).on_click(cx.listener(move |s, _, _, cx| {
                    s.window_minutes = (!pressed).then_some(minutes);
                    s.rank();
                    cx.notify();
                }))
            })))
    }

    fn empty_board(&self, filtered: bool, t: Theme, cx: &mut Context<Self>) -> Div {
        if filtered {
            return empty_state(
                "art-board",
                "Nothing here for this role",
                "Nothing needs this hat today. Enjoy it.",
                t,
            );
        }
        empty_state(
            "art-board",
            "A clear board",
            "Nothing needs you right now. Add a task above, or set up a long-term goal so it gets its time each week.",
            t,
        )
        .child(
            button("empty-goal", None, "Add a goal", Kind::Normal, t)
                .mt(dp(18.))
                .on_click(cx.listener(|s, _, window, cx| s.go(Page::Week, None, window, cx))),
        )
    }

    fn board_row(
        &self,
        plan: &PlanItem,
        first: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Theme::get(cx);
        let item = &plan.item;
        let id = item.id.clone();
        let picking = self.window_minutes.is_some();
        let fits = self.picks.contains(&id);
        let lead = first && !picking;
        let leaving = self.leaving.get(&id).copied();
        let role = self.role(item.role);
        let group: SharedString = format!("row-{id}").into();

        let title = div()
            .id("title")
            .text_size(dp(if lead { 20. } else { 15. }))
            .line_height(dp(if lead { 26. } else { 21. }))
            .font_weight(if lead {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .when(leaving.is_some(), |d| {
                d.text_color(t.ink_3)
                    .line_through()
                    .text_decoration_color(t.ink_4)
            })
            .child(item.title.clone());
        let title = {
            let id = id.clone();
            title
                .role(gpui::Role::Button)
                .aria_label(format!("Edit {}", item.title))
                .tab_index(0)
                .cursor_pointer()
                .hover(|s| s.text_color(t.accent_ink))
                .focus_visible(|s| s.text_color(t.accent_ink))
                .on_click(cx.listener(move |s, _, window, cx| s.toggle_edit(&id, window, cx)))
        };

        let row = div()
            .id(SharedString::from(id.clone()))
            .group(group.clone())
            .relative()
            .flex()
            .items_start()
            .gap(dp(12.))
            .mx(dp(-10.))
            .px(dp(10.))
            .py(dp(11.))
            .rounded(RADIUS_M)
            .hover(|s| s.bg(t.hover).opacity(1.))
            .when(picking && !fits, |d| d.opacity(0.36))
            .when(lead, |d| {
                d.pt(dp(16.)).pb(dp(20.)).mb(dp(10.)).child(
                    div()
                        .absolute()
                        .left(dp(42.))
                        .right(dp(10.))
                        .bottom(dp(-5.))
                        .h(dp(1.))
                        .bg(t.line),
                )
            })
            .child(
                div()
                    .w(dp(22.))
                    .flex_none()
                    .pt(dp(if lead { 4. } else { 1. }))
                    .child(if plan.is_goal() {
                        self.session_mark(item, role.map(|r| r.1), window, cx)
                    } else {
                        self.checkbox(item, leaving.is_some(), t, cx)
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(title)
                    .child(self.meta_line(plan, fits, t, cx))
                    .child(
                        div()
                            .mt(dp(if lead { 8. } else { 6. }))
                            .max_w(dp(500.))
                            .text_size(dp(if lead { 14.5 } else { 13.5 }))
                            .text_color(t.ink_2)
                            .child(self.board_note(plan)),
                    )
                    .children(
                        self.edits
                            .get(&id)
                            .map(|draft| self.task_editor(&id, draft, window, cx)),
                    ),
            )
            .child(self.row_actions(plan, group, t, cx));

        if leaving == Some(Leaving::Folding) {
            row.overflow_hidden()
                .with_animation(
                    SharedString::from(format!("leave-{id}")),
                    Animation::new(Duration::from_millis(320)).with_easing(ease_out_quint()),
                    |row, x| {
                        row.opacity(1. - x)
                            .ml(dp(-10. + 10. * x))
                            .max_h(dp(120. * (1. - x)))
                    },
                )
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }

    pub(super) fn toggle_edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.edits.contains_key(id) {
            self.close_edit(id, cx);
        } else {
            self.edit(id, window, cx);
        }
        cx.notify();
    }

    /// Closes a form, unless that would lose typed notes. Cancel always closes it.
    pub(super) fn close_edit(&mut self, id: &str, cx: &mut Context<Self>) {
        let notes = self.edits.get(id).and_then(|d| d.notes.as_ref());
        if notes.is_some_and(|n| n.changed(cx)) {
            let text = "Your notes aren't saved yet. Save them, or press Cancel to drop them.";
            self.toast(text, None, cx);
        } else {
            self.edits.remove(id);
        }
    }

    fn edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.data.items.iter().find(|i| i.id == id) else {
            return;
        };
        let mut item = item.clone();
        if item.kind == "goal" {
            item.horizon = "long".into();
        }
        let notes = match self.store.notes(id) {
            Ok(notes) => notes,
            Err(e) => {
                self.toast(
                    format!("Couldn't read the notes of this task: {e:#}"),
                    None,
                    cx,
                );
                return;
            }
        };
        let mut draft = Draft::new(item, "", window, cx);
        draft.notes = Some(draft::Notes::new(notes, window, cx));
        window.focus(&draft.title.focus_handle(cx), cx);
        self.edits.insert(id.to_owned(), draft);
        cx.notify();
    }

    fn checkbox(&self, item: &Item, checked: bool, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let (id, title) = (item.id.clone(), item.title.clone());
        check_box("check", format!("Complete {title}"), checked, t)
            .on_click(cx.listener(move |s, _, _, cx| {
                if s.leaving.contains_key(&id) {
                    return;
                }
                let result = s.store.action(&id, Action::Done);
                s.leave(&id, result, format!("Done: {title}"), true, cx);
            }))
            .into_any_element()
    }

    /// A ring instead of a box, because a session recurs.
    fn session_mark(
        &self,
        goal: &Item,
        role: Option<Hsla>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Theme::get(cx);
        let menu = Menu::Log(goal.id.clone());
        let open = self.menu.as_ref() == Some(&menu);
        let (duration, submit) = (goal.duration, goal.id.clone());
        let ring = role.unwrap_or(t.ink_4);
        let card = open.then(|| {
            let card = menu_card(t).child(menu_label("Log a session", t)).child(
                div()
                    .flex()
                    .gap(dp(6.))
                    .p(dp(4.))
                    .child(
                        div()
                            .w(dp(80.))
                            .child(field_box(&self.log_minutes, 32., window, cx)),
                    )
                    .child(
                        button("log-submit", Some("check"), "Log", Kind::Primary, t).on_click(
                            cx.listener(move |s, _, _, cx| s.log_from_board(&submit, cx)),
                        ),
                    ),
            );
            popover(false, self.dismissable(card, cx))
        });
        div()
            .relative()
            .child(
                div()
                    .id("session")
                    .role(gpui::Role::Button)
                    .aria_label(format!("Log a session of {}", goal.title))
                    .aria_expanded(open)
                    .tab_index(0)
                    .cursor_pointer()
                    .size(dp(20.))
                    .border(dp(1.6))
                    .border_dashed()
                    .border_color(ring)
                    .rounded_full()
                    .hover(|s| s.bg(ring.opacity(0.14)))
                    .focus_visible(|s| s.shadow(t.focus_ring()))
                    .on_click(cx.listener(move |s, _, window, cx| {
                        s.toggle_menu(menu.clone(), cx);
                        if s.menu.is_some() {
                            let minutes = duration.to_string();
                            s.log_minutes
                                .update(cx, |i, cx| i.set(&minutes, window, cx));
                            window.focus(&s.log_minutes.focus_handle(cx), cx);
                        }
                    })),
            )
            .children(card)
            .into_any_element()
    }

    pub(super) fn log_from_board(&mut self, id: &str, cx: &mut Context<Self>) {
        let title = self
            .data
            .items
            .iter()
            .find(|i| i.id == id)
            .map_or(String::new(), |i| i.title.clone());
        let logged = number(&self.log_minutes, "minutes", cx)
            .and_then(|m| self.store.log_session(id, m).map(|_| m));
        match logged {
            Ok(m) => {
                self.menu = None;
                let text = format!("Logged {} for {title}", format::minutes(m));
                self.leave(id, Ok(()), text, false, cx);
            }
            Err(e) => self.toast(format!("{e:#}"), None, cx),
        }
    }

    fn meta_line(&self, plan: &PlanItem, fits: bool, t: Theme, cx: &mut Context<Self>) -> Div {
        let item = &plan.item;
        let role = self.role(item.role);
        let meta = |icon_name, text: String, color, strong: bool| {
            div()
                .flex()
                .items_center()
                .gap(dp(5.))
                .whitespace_nowrap()
                .text_color(color)
                .when(strong, |d| d.font_weight(FontWeight::MEDIUM))
                .child(icon(icon_name, 13., color))
                .child(text)
        };
        let calm = |icon_name, text: String| meta(icon_name, text, t.ink_3, false);
        let quota = plan.is_goal().then(|| {
            let week = scheduler::goal_week(
                item,
                &self.data.sessions,
                &Local::now(),
                self.week_starts_on,
            );
            let ring = role.map_or(t.ink_4, |r| r.1);
            let dots = (0..week.target).map(|i| {
                div()
                    .size(dp(7.))
                    .rounded_full()
                    .border(dp(1.4))
                    .border_color(ring)
                    .when(i < week.done, |d| d.bg(ring))
            });
            div()
                .flex()
                .items_center()
                .gap(dp(5.))
                .child(icon("repeat", 13., t.ink_3))
                .child(div().flex().gap(dp(3.)).children(dots))
                .child(format!("{} of {} this week", week.done, week.target))
        });
        // Goals show their quota; a target date isn't a due date.
        let due = item.due.filter(|_| !plan.is_goal()).map(|at| {
            let (label, tone) = format::due(at, &Local::now());
            match tone {
                Tone::Late => meta("calendar-clock", label, t.late, true),
                Tone::Soon => meta("calendar-clock", label, t.soon, true),
                Tone::Calm => calm("calendar-clock", label),
            }
        });
        let today = Local::now().date_naive();
        let pages = self.pages_of(item).into_iter().enumerate().map(|(i, e)| {
            let id = e.id.clone();
            pressable(("page", i), format!("Open {}", e.title).into(), t)
                .role(gpui::Role::Link)
                .flex()
                .items_center()
                .gap(dp(5.))
                .whitespace_nowrap()
                .text_color(t.ink_2)
                .hover(|s| s.text_color(t.ink).underline())
                .child(icon(context::mark(e.kind), 13., t.ink_3))
                .child(e.title.clone())
                .children(e.next_date(today).map(|span| {
                    div()
                        .text_color(t.ink_3)
                        .child(format!("· {}", span.label(today)))
                }))
                .on_click(cx.listener(move |s, _, window, cx| s.open_thread(&id, window, cx)))
        });
        let pages: Vec<_> = pages.collect();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(dp(12.))
            .gap_y(dp(4.))
            .mt(dp(4.))
            .text_size(dp(12.5))
            .text_color(t.ink_3)
            .children(role.map(|(role, color)| {
                div()
                    .flex()
                    .items_center()
                    .gap(dp(5.))
                    .child(dot(9., color))
                    .child(role.name.clone())
            }))
            .child(calm("layers", format::horizon_label(&item.horizon).into()))
            .children(quota)
            .children(due)
            .children(
                plan.estimate()
                    .map(|m| calm("hourglass", format::minutes(m))),
            )
            .children(pages)
            .children(self.data.noted.contains(&item.id).then(|| {
                let id = item.id.clone();
                pressable("notes", format!("Notes of {}", item.title).into(), t)
                    .role(gpui::Role::Button)
                    .flex()
                    .items_center()
                    .gap(dp(5.))
                    .hover(|s| s.text_color(t.ink).underline())
                    .child(icon("file-text", 13., t.ink_3))
                    .child("Notes")
                    .on_click(cx.listener(move |s, _, window, cx| s.toggle_edit(&id, window, cx)))
            }))
            .children(
                item.priority
                    .then(|| meta("flag", "Priority".into(), t.late, true)),
            )
            .children(item.pinned.then(|| calm("pin", "Pinned".into())))
            .children(fits.then(|| meta("clock-3", "Fits now".into(), t.accent_ink, true)))
    }

    fn row_actions(
        &self,
        plan: &PlanItem,
        group: SharedString,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let item = &plan.item;
        let id = item.id.clone();
        let snooze = Menu::Snooze(id.clone());
        let more = Menu::More(id.clone());
        let open = |menu: &Menu| self.menu.as_ref() == Some(menu);
        let shown = open(&snooze) || open(&more);
        // Quiet until the row is hovered, focused, or has a menu open.
        let quiet = |b: Stateful<Div>| {
            b.when(!shown, |d| {
                d.opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .focus_visible(|s| s.opacity(1.).bg(t.press))
            })
        };
        if plan.is_goal() {
            return div().flex_none().child(
                quiet(icon_button("skip", "skip-forward", "Skip for today", t)).on_click(
                    cx.listener(move |s, _, _, cx| {
                        let result = s.store.skip(&id);
                        if s.applied(result, cx) {
                            s.toast("Skipped for today. It'll come back tomorrow.", None, cx);
                        }
                    }),
                ),
            );
        }
        let trigger = |menu: Menu,
                       name: &'static str,
                       label: &'static str,
                       card: Option<Div>,
                       cx: &mut Context<Self>| {
            div()
                .relative()
                .child(
                    quiet(icon_trigger(label, name, label, card.is_some(), t))
                        .on_click(cx.listener(move |s, _, _, cx| s.toggle_menu(menu.clone(), cx))),
                )
                .children(card.map(|card| popover(true, card)))
        };
        let snooze_card = open(&snooze).then(|| self.snooze_menu(&id, t, cx));
        let more_card = open(&more).then(|| self.more_menu(item, t, cx));
        div()
            .flex()
            .flex_none()
            .gap(dp(2.))
            .child(trigger(snooze, "alarm-clock", "Snooze", snooze_card, cx))
            .child(trigger(more, "ellipsis", "More", more_card, cx))
    }

    fn snooze_menu(&self, id: &str, t: Theme, cx: &mut Context<Self>) -> Div {
        let targets = format::snooze_targets(Local::now()).map(|target| {
            let id = id.to_owned();
            menu_item(target.label, None, target.label, t)
                .child(
                    div()
                        .text_size(dp(12.))
                        .text_color(t.ink_3)
                        .child(target.hint),
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.menu = None;
                    let result = s.store.snooze(&id, target.until);
                    let text = format!("Snoozed until {}", target.label.to_lowercase());
                    s.leave(&id, result, text, false, cx);
                }))
        });
        let card = menu_card(t)
            .min_w(dp(210.))
            .child(menu_label("Snooze until", t))
            .children(targets);
        self.dismissable(card, cx)
    }

    fn more_menu(&self, item: &Item, t: Theme, cx: &mut Context<Self>) -> Div {
        let toggle = |icon_name, label: &'static str, action: Action, cx: &mut Context<Self>| {
            let id = item.id.clone();
            menu_item(label, Some(icon_name), label, t).on_click(cx.listener(move |s, _, _, cx| {
                s.menu = None;
                let result = s.store.action(&id, action);
                s.applied(result, cx);
            }))
        };
        let (pin_icon, pin) = if item.pinned {
            ("pin-off", "Unpin")
        } else {
            ("pin", "Pin to top")
        };
        let (flag_icon, flag) = if item.priority {
            ("flag-off", "Not a priority")
        } else {
            ("flag", "Mark as priority")
        };
        let (edit, remove) = (item.id.clone(), item.id.clone());
        let card = menu_card(t)
            .child(toggle(pin_icon, pin, Action::TogglePin, cx))
            .child(toggle(flag_icon, flag, Action::TogglePriority, cx))
            .child(
                menu_item("edit", Some("pencil"), "Edit", t).on_click(cx.listener(
                    move |s, _, window, cx| {
                        s.menu = None;
                        s.edit(&edit, window, cx);
                    },
                )),
            )
            .child(div().h(dp(1.)).mx(dp(2.)).my(dp(4.)).bg(t.line))
            .child(
                menu_item("remove", Some("x"), "Remove", t).on_click(cx.listener(
                    move |s, _, _, cx| {
                        s.menu = None;
                        let result = s.store.action(&remove, Action::Dismiss);
                        s.leave(&remove, result, "Removed from your board".into(), true, cx);
                    },
                )),
            );
        self.dismissable(card, cx)
    }
}
