//! Long-term goals: this week's quota, history and cadence.
use super::*;
use affogato_gpui::format;

const DAY: i64 = 86_400;

impl AppView {
    pub(super) fn week(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let goals = |status: &str| -> Vec<Item> {
            self.data
                .items
                .iter()
                .filter(|i| i.kind == "goal" && i.status == status)
                .cloned()
                .collect()
        };
        let (active, paused) = (goals("open"), goals("paused"));
        let none = active.is_empty() && paused.is_empty();
        let (start, ..) = scheduler::week_bounds(&Local::now(), self.week_starts_on);
        let day = |at| format::local(at).format("%-d %b").to_string();
        let range = if none {
            String::new()
        } else {
            format!("{} – {}. ", day(start), day(start + 6 * DAY))
        };
        let new_goal = |id: &'static str, cx: &mut Context<Self>| {
            button(id, Some("plus"), "New goal", Kind::Normal, t)
                .on_click(cx.listener(|s, _, window, cx| s.open_new_goal(window, cx)))
        };
        let head = page_head()
            .child(
                div()
                    .min_w_0()
                    .child(page_title("calendar-range", "This week", t))
                    .child(
                        page_sub(
                            format!("{range}The long-term things you've given a regular slot."),
                            t,
                        )
                        .mt(dp(6.)),
                    ),
            )
            .children(self.new_goal.is_none().then(|| new_goal("new-goal", cx)));
        let empty = (none && self.new_goal.is_none()).then(|| {
            empty_state(
                "art-week",
                "Give something a regular slot",
                "A book, a side project, practice. Pick how often you want to sit with it, and Affogato keeps room for it each week.",
                t,
            )
            .child(new_goal("empty-new-goal", cx).mt(dp(18.)))
        });
        let paused_title = (!paused.is_empty()).then(|| {
            div()
                .flex()
                .justify_between()
                .mt(dp(44.))
                .mb(dp(10.))
                .pb(dp(8.))
                .border_b_1()
                .border_color(t.line)
                .text_size(dp(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.ink_2)
                .child("Paused")
                .child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.ink_3)
                        .child("Not counted this week"),
                )
        });
        let block = |(i, goal): (usize, &Item), cx: &mut Context<Self>| {
            self.goal_block(goal, i == 0, window, cx)
        };
        let active: Vec<_> = active.iter().enumerate().map(|g| block(g, cx)).collect();
        let paused: Vec<_> = paused
            .iter()
            .enumerate()
            .map(|(i, g)| block((i + 1, g), cx))
            .collect();
        page()
            .child(head)
            .children(self.goal_form(window, cx))
            .children(empty)
            .children(active)
            .children(paused_title)
            .children(paused)
    }

    fn open_new_goal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let item = Item {
            kind: "goal".into(),
            horizon: "long".into(),
            ..Item::default()
        };
        let draft = Draft::new(
            item,
            "Read Designing Data-Intensive Applications",
            window,
            cx,
        );
        window.focus(&draft.title.focus_handle(cx), cx);
        self.new_goal = Some(draft);
        cx.notify();
    }

    fn goal_form(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let t = Theme::get(cx);
        let draft = self.new_goal.as_ref()?;
        let small = |input| div().w(dp(64.)).child(field_box(input, 36., window, cx));
        let cadence = div()
            .flex()
            .items_center()
            .gap(dp(8.))
            .text_color(t.ink_2)
            .whitespace_nowrap()
            .child(small(&draft.frequency))
            .child("times a week, for")
            .child(small(&draft.duration))
            .child("min");
        let role = self.select("goal-role", Menu::Field(Form::NewGoal, Field::Role), cx);
        Some(
            div()
                .flex()
                .flex_col()
                .gap(dp(16.))
                .mb(dp(32.))
                .p(dp(18.))
                .border_1()
                .border_color(t.line)
                .rounded(RADIUS_L)
                .bg(t.raised)
                .on_key_down(Self::submit_on_enter(Form::NewGoal, cx))
                .child(field(
                    "What do you want to make time for?",
                    field_box(&draft.title, 36., window, cx),
                    t,
                ))
                .child(
                    div()
                        .flex()
                        .gap(dp(16.))
                        .child(field("Role", role, t).flex_1().min_w_0())
                        .child(field("How often", cadence, t).flex_none()),
                )
                .child(
                    div()
                        .flex()
                        .gap(dp(8.))
                        .child(
                            button("goal-add", None, "Add goal", Kind::Primary, t)
                                .when(draft.is_blank(cx), |d| d.opacity(0.5))
                                .on_click(cx.listener(|s, _, window, cx| {
                                    s.save_form(&Form::NewGoal, window, cx)
                                })),
                        )
                        .child(
                            button("goal-cancel", None, "Cancel", Kind::Ghost, t).on_click(
                                cx.listener(|s, _, window, cx| {
                                    s.new_goal = None;
                                    window.focus(&s.focus, cx);
                                    cx.notify();
                                }),
                            ),
                        ),
                ),
        )
    }

    fn goal_block(
        &self,
        goal: &Item,
        first: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = Theme::get(cx);
        let id = goal.id.clone();
        let now = Local::now();
        let role = self.role(goal.role);
        let paused = goal.status == "paused";
        let week = scheduler::goal_week(goal, &self.data.sessions, &now, self.week_starts_on);

        let (edit_id, menu) = (id.clone(), Menu::Goal(id.clone()));
        let menu_open = self.menu.as_ref() == Some(&menu);
        let head =
            div()
                .flex()
                .items_start()
                .gap(dp(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(dp(16.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(goal.title.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(dp(8.))
                                .mt(dp(3.))
                                .text_size(dp(13.))
                                .text_color(t.ink_3)
                                .children(role.map(|r| dot(9., r.1)))
                                .children(role.map(|r| format!("{} ·", r.0.name)))
                                .child(format!(
                                    "{} × {} a week",
                                    goal.frequency,
                                    format::minutes(goal.duration)
                                )),
                        ),
                )
                .children((!paused).then(|| {
                    div()
                        .flex()
                        .gap(dp(4.))
                        .pt(dp(2.))
                        .text_size(dp(13.5))
                        .text_color(t.ink_2)
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.ink)
                                .child(week.done.to_string()),
                        )
                        .child(format!("of {}", week.target))
                }))
                .child(icon_button("edit-goal", "pencil", "Edit", t).on_click(
                    cx.listener(move |s, _, window, cx| s.toggle_edit(&edit_id, window, cx)),
                ))
                .child(
                    div()
                        .relative()
                        .child(
                            icon_trigger("goal-menu", "ellipsis", "Goal options", menu_open, t)
                                .on_click(
                                    cx.listener(move |s, _, _, cx| s.toggle_menu(menu.clone(), cx)),
                                ),
                        )
                        .children(menu_open.then(|| popover(true, self.goal_menu(goal, t, cx)))),
                );

        let mut block = div()
            .id(SharedString::from(id.clone()))
            .pt(dp(20.))
            .pb(dp(22.))
            .border_b_1()
            .when(first, |d| d.border_t_1())
            .border_color(t.line)
            .child(head)
            .children(
                self.edits
                    .get(&id)
                    .map(|draft| self.task_editor(&id, draft, window, cx)),
            );
        if !paused {
            block = block
                .child(self.day_marks(goal, week.start, role.map_or(t.accent, |r| r.1), t))
                .child(self.goal_foot(goal, &week, window, cx))
                .children(self.renegotiate(goal, week.start, t, cx));
        }
        block
    }

    fn goal_menu(&self, goal: &Item, t: Theme, cx: &mut Context<Self>) -> Div {
        let paused = goal.status == "paused";
        let (pause_icon, pause) = if paused {
            ("play", "Resume")
        } else {
            ("pause", "Pause")
        };
        let (toggle_id, done_id, title) = (goal.id.clone(), goal.id.clone(), goal.title.clone());
        let card = menu_card(t)
            .child(
                menu_item("pause", Some(pause_icon), pause, t).on_click(cx.listener(
                    move |s, _, _, cx| {
                        s.menu = None;
                        let result = s.store.action(&toggle_id, Action::TogglePause);
                        s.applied(result, cx);
                    },
                )),
            )
            .child(
                menu_item("finish", Some("check"), "Finished it", t).on_click(cx.listener(
                    move |s, _, _, cx| {
                        s.menu = None;
                        let result = s.store.action(&done_id, Action::Done);
                        if s.applied(result, cx) {
                            s.toast(format!("Marked \"{title}\" as finished"), None, cx);
                        }
                    },
                )),
            );
        self.dismissable(card, cx)
    }

    fn day_marks(&self, goal: &Item, start: i64, color: Hsla, t: Theme) -> Div {
        let now = Local::now();
        let days = (0..7).map(|i| {
            // Midday, so a clock change can't push a day onto its neighbour.
            let day = format::local(start + i * DAY + DAY / 2);
            let done = self
                .data
                .sessions
                .iter()
                .any(|s| s.item == goal.id && scheduler::same_day(s.at, &day));
            let today = day.date_naive() == now.date_naive();
            let past = day.date_naive() < now.date_naive();
            let border = match (done, today) {
                (_, true) => t.ink_2,
                (true, _) => color,
                _ => t.line_strong,
            };
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .gap(dp(6.))
                .text_size(dp(11.5))
                .font_weight(if today {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if today { t.ink } else { t.ink_3 })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(dp(26.))
                        .rounded_full()
                        .border(dp(1.5))
                        .border_color(border)
                        .when(past && !done, |d| d.border_dashed())
                        .when(done, |d| d.bg(color).child(icon("check", 13., t.on_accent))),
                )
                .child(day.format("%a").to_string()[..1].to_string())
        });
        div()
            .flex()
            .gap(dp(6.))
            .mt(dp(16.))
            .max_w(dp(440.))
            .children(days)
    }

    fn goal_foot(
        &self,
        goal: &Item,
        week: &scheduler::GoalWeek,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = Theme::get(cx);
        let status = if week.remaining == 0 {
            "Done for the week".into()
        } else if week.remaining >= week.days_left {
            let days = if week.days_left == 1 { "day" } else { "days" };
            format!("{} to go, {} {days} left", week.remaining, week.days_left)
        } else {
            format!("{} to go, plenty of room", week.remaining)
        };
        let id = goal.id.clone();
        let log = match self.logging.get(&goal.id) {
            Some(input) => {
                let (enter, save, cancel) = (id.clone(), id.clone(), id);
                div()
                    .flex()
                    .items_center()
                    .gap(dp(8.))
                    .on_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "enter" && is_typing(window) {
                            s.log_from_week(&enter, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(div().w(dp(84.)).child(field_box(input, 32., window, cx)))
                    .child(page_sub("minutes", t))
                    .child(
                        button("log", None, "Log", Kind::Primary, t)
                            .on_click(cx.listener(move |s, _, _, cx| s.log_from_week(&save, cx))),
                    )
                    .child(
                        button("log-cancel", None, "Cancel", Kind::Ghost, t).on_click(cx.listener(
                            move |s, _, _, cx| {
                                s.logging.remove(&cancel);
                                cx.notify();
                            },
                        )),
                    )
                    .into_any_element()
            }
            None => {
                let minutes = goal.duration.to_string();
                button("log-open", Some("check"), "Log a session", Kind::Normal, t)
                    .on_click(cx.listener(move |s, _, window, cx| {
                        let input = text_input(&minutes, "", window, cx);
                        window.focus(&input.focus_handle(cx), cx);
                        s.logging.insert(id.clone(), input);
                        cx.notify();
                    }))
                    .into_any_element()
            }
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(dp(16.))
            .mt(dp(16.))
            .child(log)
            .child(page_sub(status, t))
            .child(div().flex_1())
            .children(
                self.history(goal)
                    .map(|text| div().text_size(dp(12.5)).text_color(t.ink_3).child(text)),
            )
    }

    fn log_from_week(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(input) = self.logging.get(id) else {
            return;
        };
        let mut logged = 0;
        let result = number(input, "minutes", cx).and_then(|m| {
            logged = m;
            self.store.log_session(id, m)
        });
        if self.applied(result, cx) {
            self.logging.remove(id);
            self.toast(format!("Logged {}", format::minutes(logged)), None, cx);
        }
    }

    fn weeks(&self, goal: &Item) -> Vec<scheduler::WeekRecord> {
        scheduler::recent_weeks(
            goal,
            &self.data.sessions,
            &Local::now(),
            self.week_starts_on,
            4,
        )
    }

    /// Only weeks since the goal existed carry meaning.
    fn history(&self, goal: &Item) -> Option<String> {
        let done: Vec<_> = self
            .weeks(goal)
            .into_iter()
            .filter(|w| w.start + 7 * DAY > goal.created)
            .map(|w| w.done.to_string())
            .collect();
        let label = match done.len() {
            0 => return None,
            1 => "week".into(),
            n => format!("{n} weeks"),
        };
        Some(format!(
            "Last {label}: {} of {}",
            done.join(", "),
            goal.frequency
        ))
    }

    fn renegotiate(
        &self,
        goal: &Item,
        week_start: i64,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        // "Keep" answers the question for this week.
        if goal.kept.is_some_and(|at| at >= week_start) {
            return None;
        }
        let suggested = scheduler::renegotiation(goal, &self.weeks(goal))?;
        let (lower, pause, keep) = (goal.id.clone(), goal.id.clone(), goal.id.clone());
        let duration = goal.duration;
        Some(
            div()
                .mt(dp(16.))
                .px(dp(16.))
                .py(dp(14.))
                .rounded(RADIUS_M)
                .bg(t.accent_soft)
                .child(format!(
                    "The last two weeks were quieter than planned. That happens. Want to make it {suggested} a week for now, or pause it until things calm down?"
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(dp(6.))
                        .mt(dp(12.))
                        .child(
                            button(
                                "lower",
                                None,
                                format!("Make it {suggested} a week"),
                                Kind::Primary,
                                t,
                            )
                            .on_click(cx.listener(move |s, _, _, cx| {
                                let result = s
                                    .store
                                    .set_cadence(&lower, suggested, duration)
                                    .and_then(|_| s.store.keep_cadence(&lower));
                                s.applied(result, cx);
                            })),
                        )
                        .child(
                            button("pause-now", None, "Pause for now", Kind::Normal, t).on_click(
                                cx.listener(move |s, _, _, cx| {
                                    let result = s.store.action(&pause, Action::TogglePause);
                                    s.applied(result, cx);
                                }),
                            ),
                        )
                        .child(
                            button(
                                "keep",
                                None,
                                format!("Keep {}", goal.frequency),
                                Kind::Ghost,
                                t,
                            )
                            .on_click(cx.listener(move |s, _, _, cx| {
                                let result = s.store.keep_cadence(&keep);
                                s.applied(result, cx);
                            })),
                        ),
                ),
        )
    }
}
