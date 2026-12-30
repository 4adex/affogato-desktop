//! First run: pick your hats, make room for one long-term thing, and set up the day.
//! Nothing is saved until the last step.
use super::*;
use affogato_gpui::{
    context::clean_time,
    role_context::{RoleContext, parse_lines},
    store::{Setup, SetupGoal, SetupRole},
    theme::ROLE_COLORS,
};

const SUGGESTED: [&str; 6] = [
    "Student",
    "Developer",
    "Club",
    "Intern",
    "Freelance",
    "Research",
];
const STEPS: usize = 5;

pub(super) struct Welcome {
    step: usize,
    picked: Vec<Picked>,
    custom: Entity<TextInput>,
    /// What was typed about each hat, by name, kept if one is unpicked and picked again.
    details: HashMap<String, Details>,
    goal: Entity<TextInput>,
    goal_role: Option<String>,
    sessions: Entity<TextInput>,
    minutes: Entity<TextInput>,
    morning: Entity<TextInput>,
    hours: Entity<TextInput>,
}

struct Picked {
    name: String,
    priority: i64,
}

struct Details {
    summary: Entity<TextInput>,
    people: Entity<TextInput>,
}

impl Welcome {
    /// Only for someone with no roles yet, and only until it is finished or skipped.
    pub fn wanted(store: &Store) -> bool {
        let seen = store.pref("onboarded").ok().flatten().is_some();
        !seen && store.roles().is_ok_and(|roles| roles.is_empty())
    }

    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            step: 0,
            picked: vec![],
            custom: text_input("", "Something else", window, cx),
            details: HashMap::new(),
            goal: text_input("", "Read Designing Data-Intensive Applications", window, cx),
            goal_role: None,
            sessions: text_input("3", "3", window, cx),
            minutes: text_input("60", "60", window, cx),
            morning: text_input("07:30", "07:30", window, cx),
            hours: text_input("6", "6", window, cx),
        }
    }

    fn is_picked(&self, name: &str) -> bool {
        self.picked.iter().any(|r| r.name == name)
    }

    fn pick(&mut self, name: &str) {
        self.picked.push(Picked {
            name: name.into(),
            priority: 3,
        });
    }

    /// The hat the goal belongs to, unless it was unpicked since.
    fn goal_role(&self) -> Option<&str> {
        self.goal_role
            .as_deref()
            .filter(|name| self.is_picked(name))
    }

    fn roles(&self, cx: &App) -> Result<Vec<SetupRole>> {
        let one = |(i, role): (usize, &Picked)| {
            let mut context = RoleContext::default();
            if let Some(details) = self.details.get(&role.name) {
                context.summary = details.summary.read(cx).content.trim().to_string();
                context.people = parse_lines(&details.people.read(cx).content);
            }
            context.check().map_err(|e| anyhow::anyhow!(e))?;
            Ok(SetupRole {
                name: role.name.clone(),
                priority: role.priority,
                color: ROLE_COLORS[i % ROLE_COLORS.len()].0,
                context,
            })
        };
        self.picked.iter().enumerate().map(one).collect()
    }

    fn goal(&self, cx: &App) -> Result<Option<SetupGoal>> {
        let title = self.goal.read(cx).content.trim().to_string();
        if title.is_empty() {
            return Ok(None);
        }
        let goal = SetupGoal {
            title,
            role: self
                .goal_role()
                .and_then(|name| self.picked.iter().position(|r| r.name == name)),
            frequency: number(&self.sessions, "times a week", cx)?,
            duration: number(&self.minutes, "minutes each", cx)?,
        };
        goal.check()?;
        Ok(Some(goal))
    }

    fn day(&self, cx: &App) -> Result<(String, f64)> {
        let morning = clean_time(&self.morning.read(cx).content)
            .ok_or_else(|| anyhow::anyhow!("Use HH:MM for the morning board."))?;
        let hours = self.hours.read(cx).content.trim().parse::<f64>().ok();
        let hours = hours
            .filter(|h| (0.5..=16.).contains(h))
            .ok_or_else(|| anyhow::anyhow!("Enter between 0.5 and 16 hours."))?;
        Ok((morning, hours))
    }

    fn setup(&self, cx: &App) -> Result<Setup> {
        let (morning, work_hours) = self.day(cx)?;
        Ok(Setup {
            roles: self.roles(cx)?,
            goal: self.goal(cx)?,
            morning,
            work_hours,
        })
    }
}

impl AppView {
    fn welcome_step(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = &mut self.welcome else {
            return;
        };
        // Moving on, what was just typed has to make sense.
        let checked = match w.step {
            _ if step < w.step => Ok(()),
            1 => w.roles(cx).map(|_| ()),
            2 => w.goal(cx).map(|_| ()),
            3 => w.day(cx).map(|_| ()),
            _ => Ok(()),
        };
        if let Err(e) = checked {
            self.toast(format!("{e:#}"), None, cx);
            return;
        }
        w.step = step;
        self.menu = None;
        if step == 1 {
            for role in &w.picked {
                if w.details.contains_key(&role.name) {
                    continue;
                }
                let hint = match role.name.as_str() {
                    "Student" => "B.Tech CSE, 5th semester",
                    _ => "What it involves",
                };
                let details = Details {
                    summary: text_input("", hint, window, cx),
                    people: role_context::text_area(
                        "",
                        "People, one per line: Prof. Rao: OS lab",
                        2,
                        window,
                        cx,
                    ),
                };
                w.details.insert(role.name.clone(), details);
            }
        }
        let focus = match step {
            2 => w.goal.focus_handle(cx),
            _ => self.focus.clone(),
        };
        window.focus(&focus, cx);
        cx.notify();
    }

    fn add_custom_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = &mut self.welcome else {
            return;
        };
        let name = w.custom.read(cx).content.trim().to_string();
        if name.chars().count() > 100 {
            self.toast("Enter a role name (1–100 characters).", None, cx);
            return;
        }
        if !name.is_empty() && !w.is_picked(&name) {
            w.pick(&name);
        }
        w.custom.update(cx, |i, cx| i.set("", window, cx));
        cx.notify();
    }

    fn skip_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.store.set_pref("onboarded", "1");
        if self.applied(result, cx) {
            self.leave_welcome(window, cx);
        }
    }

    fn finish_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = &self.welcome else {
            return;
        };
        let setup = w.setup(cx);
        let result = setup.and_then(|setup| self.store.set_up(&setup).map(|_| setup));
        match result {
            Ok(setup) => {
                self.work_hours = setup.work_hours;
                self.ai.morning = setup.morning.clone();
                let hours = setup.work_hours.to_string();
                self.hours_input
                    .update(cx, |i, cx| i.set(&hours, window, cx));
                self.morning_input
                    .update(cx, |i, cx| i.set(&setup.morning, window, cx));
                self.reload(cx);
                self.leave_welcome(window, cx);
            }
            Err(e) => self.toast(format!("{e:#}"), None, cx),
        }
    }

    fn leave_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.welcome = None;
        self.go(Page::Today, None, window, cx);
    }

    pub(super) fn welcome_roles(&self) -> Vec<(String, bool)> {
        let Some(w) = &self.welcome else {
            return vec![];
        };
        let current = w.goal_role();
        let names = w.picked.iter().map(|r| r.name.clone());
        std::iter::once(("None".to_string(), current.is_none()))
            .chain(names.map(|name| {
                let selected = current == Some(name.as_str());
                (name, selected)
            }))
            .collect()
    }

    pub(super) fn choose_welcome_role(&mut self, index: usize) {
        if let Some(w) = &mut self.welcome {
            let role = index.checked_sub(1).and_then(|i| w.picked.get(i));
            w.goal_role = role.map(|r| r.name.clone());
        }
    }

    // ── screens ──

    pub(super) fn render_welcome(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let w = self.welcome.as_ref()?;
        let t = Theme::get(cx);
        let body = match w.step {
            0 => self.pick_hats(w, window, cx),
            1 => self.describe_hats(w, window, cx),
            2 => self.first_goal(w, window, cx),
            3 => self.usual_day(w, window, cx),
            _ => self.connect_email(cx),
        };
        let brand = div()
            .flex()
            .items_center()
            .gap(dp(9.))
            .pb(dp(36.))
            .text_size(dp(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(brand_mark(t))
            .child("Affogato");
        let steps = div()
            .id("steps")
            .role(gpui::Role::ProgressIndicator)
            .aria_label(format!("Step {} of {STEPS}", w.step + 1))
            .flex()
            .gap(dp(6.))
            .mb(dp(28.))
            .children((0..STEPS).map(|i| {
                div().flex_1().h(dp(4.)).rounded(dp(2.)).bg(if i <= w.step {
                    t.accent
                } else {
                    t.line
                })
            }));
        let card = div()
            .w_full()
            .max_w(dp(560.))
            .child(brand)
            .child(steps)
            .child(body);
        let header = self
            .drag_area(div(), cx)
            .flex()
            .flex_none()
            .items_center()
            .h(dp(44.))
            .px(dp(8.))
            .children(self.window_buttons(true, t, window, cx))
            .child(div().flex_1())
            .children(self.window_buttons(false, t, window, cx));
        Some(
            div()
                .flex()
                .flex_col()
                .size_full()
                .rounded(frame::rounding(window))
                .bg(t.canvas)
                .child(header)
                .child(
                    scroller(format!("welcome-{}", w.step)).child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w_full()
                            .min_h_full()
                            .px(dp(20.))
                            .pt(dp(8.))
                            .pb(dp(52.))
                            .child(card),
                    ),
                ),
        )
    }

    fn back(&self, to: usize, t: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        large(button("back", None, "Back", Kind::Ghost, t))
            .on_click(cx.listener(move |s, _, window, cx| s.welcome_step(to, window, cx)))
    }

    fn forward(&self, to: usize, enabled: bool, t: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let next = large(button("continue", None, "Continue", Kind::Primary, t));
        if !enabled {
            return unavailable(next);
        }
        next.on_click(cx.listener(move |s, _, window, cx| s.welcome_step(to, window, cx)))
    }

    fn pick_hats(&self, w: &Welcome, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let own = w.picked.iter().map(|r| r.name.as_str());
        let own = own.filter(|name| !SUGGESTED.contains(name));
        let picks: Vec<_> = SUGGESTED
            .into_iter()
            .chain(own)
            .map(|name| {
                let on = w.is_picked(name);
                let toggled = name.to_string();
                let ink = if on { t.accent_ink } else { t.ink };
                pressable(
                    SharedString::from(format!("pick-{name}")),
                    name.to_string().into(),
                    t,
                )
                .aria_selected(on)
                .flex()
                .items_center()
                .gap(dp(8.))
                .h(dp(38.))
                .max_w_full()
                .px(dp(14.))
                .border_1()
                .border_color(if on { t.accent } else { t.line_strong })
                .rounded(dp(19.))
                .bg(if on { t.accent_soft } else { t.raised })
                .text_color(ink)
                .font_weight(FontWeight::MEDIUM)
                .when(!on, |d| d.hover(|s| s.border_color(t.ink_4)))
                .child(icon(if on { "check" } else { "plus" }, 15., ink))
                .child(div().min_w_0().truncate().child(name.to_string()))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(w) = &mut s.welcome {
                        if w.is_picked(&toggled) {
                            w.picked.retain(|r| r.name != toggled);
                        } else {
                            w.pick(&toggled);
                        }
                        cx.notify();
                    }
                }))
            })
            .collect();
        let add = button("add-custom", None, "Add", Kind::Normal, t).h(dp(36.));
        let add = if w.custom.read(cx).content.trim().is_empty() {
            unavailable(add)
        } else {
            add.on_click(cx.listener(|s, _, window, cx| s.add_custom_role(window, cx)))
        };
        let custom = div()
            .flex()
            .gap(dp(8.))
            .mt(dp(14.))
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" && is_typing(window) {
                    s.add_custom_role(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .w(dp(260.))
                    .child(field_box(&w.custom, 36., window, cx)),
            )
            .child(add);
        let rows: Vec<_> = w
            .picked
            .iter()
            .enumerate()
            .map(|(i, role)| {
                let levels = (1..=5).map(|p| {
                    let id = SharedString::from(format!("priority-{i}-{p}"));
                    segment(id, p.to_string(), role.priority == p, t)
                        .aria_label(format!("Priority {p} for {}", role.name))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            let w = s.welcome.as_mut();
                            if let Some(role) = w.and_then(|w| w.picked.get_mut(i)) {
                                role.priority = p;
                                cx.notify();
                            }
                        }))
                });
                hat_card(t)
                    .flex()
                    .items_center()
                    .gap(dp(12.))
                    .child(hat_name(&role.name))
                    .child(segmented(t).children(levels.collect::<Vec<_>>()))
            })
            .collect();
        let weights = (!rows.is_empty()).then(|| {
            div()
                .child(
                    lede(
                        "How much does each matter right now? You can change this any time.",
                        t,
                    )
                    .mt(dp(28.))
                    .text_size(dp(14.)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(dp(8.))
                        .mt(dp(22.))
                        .children(rows),
                )
        });
        div()
            .child(heading("What hats do you wear?"))
            .child(lede(
                "Pick the roles you juggle. Everything on your board gets sorted into one of them.",
                t,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(dp(8.))
                    .mt(dp(24.))
                    .children(picks),
            )
            .child(custom)
            .children(weights)
            .child(
                actions()
                    .child(
                        large(button("skip-setup", None, "Skip setup", Kind::Ghost, t))
                            .on_click(cx.listener(|s, _, window, cx| s.skip_welcome(window, cx))),
                    )
                    .child(div().flex_1())
                    .child(self.forward(1, !w.picked.is_empty(), t, cx)),
            )
    }

    fn describe_hats(&self, w: &Welcome, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let hats = w.picked.iter().filter_map(|role| {
            let details = w.details.get(&role.name)?;
            Some(
                hat_card(t)
                    .flex()
                    .flex_col()
                    .gap(dp(10.))
                    .child(hat_name(&role.name))
                    .child(field_box(&details.summary, 36., window, cx))
                    .child(area_box(&details.people, window, cx)),
            )
        });
        let hats: Vec<_> = hats.collect();
        div()
            .child(heading("Tell Affogato a little about each one"))
            .child(lede(
                "Optional, and you can add more later in Settings. It helps sort emails and notes into the right hat, and connect names to roles.",
                t,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(dp(16.))
                    .mt(dp(24.))
                    .children(hats),
            )
            .child(
                actions()
                    .child(self.back(0, t, cx))
                    .child(div().flex_1())
                    .child(self.forward(2, true, t, cx)),
            )
    }

    fn first_goal(&self, w: &Welcome, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let short = |input| div().w(dp(72.)).child(field_box(input, 36., window, cx));
        let cadence = div()
            .flex()
            .items_center()
            .gap(dp(10.))
            .text_color(t.ink_2)
            .child(short(&w.sessions))
            .child("× a week,")
            .child(short(&w.minutes))
            .child("min");
        let role = field(
            "Which hat",
            self.select("goal-hat", Menu::WelcomeRole, cx),
            t,
        );
        let titled = !w.goal.read(cx).content.trim().is_empty();
        let not_now = large(button("not-now", None, "Not now", Kind::Ghost, t)).on_click(
            cx.listener(|s, _, window, cx| {
                if let Some(w) = &s.welcome {
                    w.goal.update(cx, |i, cx| i.set("", window, cx));
                }
                s.welcome_step(3, window, cx);
            }),
        );
        div()
            .child(heading(
                "Is there something you keep meaning to make time for?",
            ))
            .child(lede(
                "Things without a deadline are the first to get pushed aside. Give one a regular slot and Affogato will keep room for it each week.",
                t,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(dp(16.))
                    .mt(dp(28.))
                    .child(field("The thing", field_box(&w.goal, 36., window, cx), t))
                    .child(
                        div()
                            .flex()
                            .gap(dp(16.))
                            .child(role.flex_1().min_w_0())
                            .child(field("How often", cadence, t).flex_1().min_w_0()),
                    ),
            )
            .child(
                actions()
                    .child(self.back(1, t, cx))
                    .child(div().flex_1())
                    .child(not_now)
                    .child(self.forward(3, titled, t, cx)),
            )
    }

    fn usual_day(&self, w: &Welcome, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let morning = field(
            "Morning board at",
            field_box(&w.morning, 36., window, cx),
            t,
        );
        let hours = field(
            "Hours for work on a normal day",
            field_box(&w.hours, 36., window, cx),
            t,
        );
        let zone = ai::zone_name().replace('_', " ");
        div()
            .child(heading("How does your day usually run?"))
            .child(lede(
                "Your board is ready each morning at this time, and deadlines are judged against the hours you actually have.",
                t,
            ))
            .child(
                div()
                    .flex()
                    .gap(dp(16.))
                    .mt(dp(28.))
                    .child(morning.flex_1().min_w_0())
                    .child(hours.flex_1().min_w_0()),
            )
            .child(page_sub(format!("Timezone: {zone}"), t).mt(dp(14.)))
            .child(
                actions()
                    .child(self.back(2, t, cx))
                    .child(div().flex_1())
                    .child(self.forward(4, true, t, cx)),
            )
    }

    fn connect_email(&self, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let skip = large(button("skip-email", None, "Skip for now", Kind::Ghost, t))
            .on_click(cx.listener(|s, _, window, cx| s.finish_welcome(window, cx)));
        div()
            .child(heading("Want Affogato to read your email?"))
            .child(lede(
                "It picks out the emails that ask something of you and suggests them as tasks. You confirm each one. Affogato only reads: it never sends, archives, or replies.",
                t,
            ))
            .child(
                page_sub(
                    "Gmail isn't available in the desktop app yet, so you can skip this for now.",
                    t,
                )
                .mt(dp(18.)),
            )
            .child(
                actions()
                    .child(self.back(3, t, cx))
                    .child(div().flex_1())
                    .child(skip)
                    .child(unavailable(large(button(
                        "connect-gmail",
                        Some("mail"),
                        "Connect Gmail",
                        Kind::Primary,
                        t,
                    )))),
            )
    }
}

fn heading(text: &'static str) -> Div {
    div()
        .text_size(dp(26.))
        .line_height(relative(1.2))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn lede(text: &'static str, t: Theme) -> Div {
    div()
        .mt(dp(8.))
        .text_size(dp(15.))
        .line_height(relative(1.55))
        .text_color(t.ink_2)
        .child(text)
}

fn actions() -> Div {
    div().flex().items_center().gap(dp(8.)).mt(dp(32.))
}

fn hat_card(t: Theme) -> Div {
    div()
        .px(dp(12.))
        .py(dp(10.))
        .border_1()
        .border_color(t.line)
        .rounded(RADIUS_M)
        .bg(t.raised)
}

fn hat_name(name: &str) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .font_weight(FontWeight::MEDIUM)
        .child(name.to_string())
}

fn large(button: Stateful<Div>) -> Stateful<Div> {
    button
        .h(dp(40.))
        .px(dp(18.))
        .rounded(RADIUS_M)
        .text_size(dp(14.5))
}

/// A button that can't be used right now.
fn unavailable(button: Stateful<Div>) -> Stateful<Div> {
    button.opacity(0.5).cursor_default().tab_stop(false)
}
