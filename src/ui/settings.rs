//! Your day, appearance and roles.
use super::*;
use affogato_gpui::theme::{DARK, LIGHT, ROLE_COLORS, Tokens};

pub(super) const WEEK_STARTS: [(u32, &str); 3] = [(1, "Monday"), (6, "Saturday"), (7, "Sunday")];

impl AppView {
    pub(super) fn settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        self.sync_role_names(window, cx);
        page()
            .child(page_head().child(page_title("settings-2", "Settings", t)))
            .child(section(
                "Your day",
                "When your board arrives, how much time a day you realistically have for work, and when your week starts.",
                true,
                self.your_day(window, cx),
                t,
            ))
            .child(section(
                "AI",
                "AI sorts what you jot down, looks for doubles in Context, and writes the notes on your board. The ranking itself never depends on it; without AI, notes are plainer.",
                false,
                self.ai_settings(window, cx),
                t,
            ))
            .child(section(
                "Appearance",
                "Four coffee themes from light to dark, or the default, which follows your system. Saved on this device.",
                false,
                div()
                    .flex()
                    .flex_col()
                    .gap(dp(24.))
                    .child(self.theme_picker(t, cx))
                    .child(self.text_size_picker(t, cx)),
                t,
            ))
            .child(section(
                "Roles",
                "The hats you wear. Priority decides how strongly each role competes for a spot on your board. Context tells Affogato who and what belongs to each role.",
                false,
                self.role_settings(window, cx),
                t,
            ))
            .child(section(
                "On this computer",
                "Affogato can stay in the top bar, so it's one click away and your morning board is ready when you are.",
                false,
                self.computer_settings(t, cx),
                t,
            ))
    }

    // ── your day ──

    fn your_day(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let hours = field(
            "Hours for work on a normal day",
            field_box(&self.hours_input, 36., window, cx),
            t,
        )
        .child(
            div()
                .text_size(dp(12.5))
                .text_color(t.ink_3)
                .child("Used to judge whether a deadline is tight."),
        );
        let morning = field(
            "Morning board at",
            field_box(&self.morning_input, 36., window, cx),
            t,
        );
        let tone = field(
            "How you like to be spoken to",
            area_box(&self.tone_input, window, cx),
            t,
        )
        .child(hint_text(
            "The notes on your board are written with this in mind.",
            t,
        ));
        let week = field(
            "Week starts on",
            self.select("week-start", Menu::WeekStart, cx),
            t,
        );
        div()
            .flex()
            .flex_col()
            .gap(dp(16.))
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" && is_typing(window) {
                    s.save_day(cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .gap(dp(16.))
                    .child(hours.flex_1().min_w_0())
                    .child(week.flex_1().min_w_0())
                    .child(morning.flex_1().min_w_0()),
            )
            .child(tone)
            .child(
                div().flex().child(
                    button("save-day", None, "Save", Kind::Primary, t)
                        .on_click(cx.listener(|s, _, _, cx| s.save_day(cx))),
                ),
            )
    }

    fn save_day(&mut self, cx: &mut Context<Self>) {
        let hours = self.hours_input.read(cx).content.trim().parse::<f64>();
        let Some(hours) = hours.ok().filter(|h| (0.5..=16.0).contains(h)) else {
            self.toast("Enter between 0.5 and 16 hours.", None, cx);
            return;
        };
        let morning = &self.morning_input.read(cx).content;
        let Some(morning) = affogato_gpui::context::clean_time(morning) else {
            self.toast("Use HH:MM for the morning board.", None, cx);
            return;
        };
        let tone = self.tone_input.read(cx).content.trim().to_string();
        if tone.chars().count() > 1000 {
            self.toast(
                "Keep how you like to be spoken to under 1000 characters.",
                None,
                cx,
            );
            return;
        }
        let result = self
            .store
            .set_pref("work_hours", &hours.to_string())
            .and_then(|_| self.store.set_pref("morning_board_at", &morning))
            .and_then(|_| self.store.set_pref("tone_notes", &tone))
            .and_then(|_| {
                self.store
                    .set_pref("week_starts_on", &self.week_start_choice.to_string())
            });
        if result.is_ok() {
            self.work_hours = hours;
            self.week_starts_on = self.week_start_choice;
            self.ai.morning = morning;
            if self.ai.tone != tone {
                self.ai.refresh_notes_soon();
            }
            self.ai.tone = tone;
        }
        if self.applied(result, cx) {
            self.toast("Saved", None, cx);
        }
    }

    // ── on this computer ──

    fn computer_settings(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let toggle = |id: &'static str, label: &'static str, about: &'static str, on: bool| {
            pressable(id, label.into(), t)
                .role(gpui::Role::CheckBox)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .flex()
                .items_start()
                .gap(dp(12.))
                .p(dp(4.))
                .rounded(RADIUS_S)
                .child(check_mark(on, 18., t).mt(dp(2.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::MEDIUM).child(label))
                        .child(hint_text(about, t)),
                )
        };
        let keep = self.keep_running;
        let about = if crate::shell::icon_shown(cx) {
            "Closing the window leaves an icon by the clock. Quit from its menu."
        } else {
            "Your desktop isn't showing an icon for Affogato, so closing the window quits for now."
        };
        let login = crate::shell::starts_at_login();
        div()
            .flex()
            .flex_col()
            .gap(dp(12.))
            .child(
                toggle("keep-running", "Keep running when closed", about, keep).on_click(
                    cx.listener(move |s, _, _, cx| {
                        let value = if keep { "0" } else { "1" };
                        let result = s.store.set_pref("keep_running", value);
                        if s.applied(result, cx) {
                            s.keep_running = !keep;
                        }
                    }),
                ),
            )
            .child(
                toggle(
                    "start-at-login",
                    "Start when I log in",
                    "Starts in the top bar, without opening the window.",
                    login,
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    let result = crate::shell::set_start_at_login(!login);
                    s.applied(result, cx);
                })),
            )
    }

    // ── appearance ──

    fn theme_picker(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let options = ThemeId::ALL.map(|id| {
            let current = self.theme == id;
            let swatch = div()
                .relative()
                .h(dp(72.))
                .w_full()
                .flex()
                .overflow_hidden()
                .rounded(RADIUS_M)
                .border_1()
                .border_color(if current { t.accent } else { t.line })
                .map(|d| match id {
                    // Default shows both halves: it follows the system.
                    ThemeId::Default => d
                        .child(swatch_half(&LIGHT, false).rounded_l(dp(8.)))
                        .child(swatch_half(&DARK, true).rounded_r(dp(8.))),
                    _ => d.child(swatch_half(id.tokens(false), false).rounded(dp(8.))),
                });
            div()
                .id(id.name())
                .role(gpui::Role::Button)
                .aria_label(id.name())
                .aria_selected(current)
                .tab_index(0)
                .cursor_pointer()
                .flex_1()
                .min_w(dp(96.))
                .flex()
                .flex_col()
                .gap(dp(8.))
                .child(
                    div()
                        .rounded(RADIUS_M)
                        .when(current, |d| {
                            d.shadow(vec![
                                BoxShadow::new(px(0.), px(0.), t.accent.opacity(0.35))
                                    .spread_radius(px(2.)),
                            ])
                        })
                        .child(swatch),
                )
                .child(
                    div()
                        .text_size(dp(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(id.name())
                        .child(
                            div()
                                .text_size(dp(12.))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(t.ink_3)
                                .child(id.note()),
                        ),
                )
                .focus_visible(|s| s.text_color(t.accent_ink))
                .on_click(cx.listener(move |s, _, window, cx| {
                    let result = s.store.set_pref("theme", id.name());
                    if s.applied(result, cx) {
                        s.theme = id;
                        Theme::apply(id, window, cx);
                        s.retone_glass(window, cx);
                    }
                }))
        });
        div().flex().flex_wrap().gap(dp(10.)).children(options)
    }

    fn text_size_picker(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let sizes = TEXT_SIZES.iter().enumerate().map(|(i, (name, scale))| {
            segment(*name, *name, self.text_size == i, t).on_click(cx.listener(
                move |s, _, window, cx| {
                    let result = s.store.set_pref("text_size", name);
                    if s.applied(result, cx) {
                        s.text_size = i;
                        window.set_rem_size(px(16. * scale));
                        window.refresh();
                    }
                },
            ))
        });
        let sizes = segmented(t).children(sizes.collect::<Vec<_>>());
        field("Text size", div().flex().child(sizes), t)
    }

    // ── roles ──

    /// One name field per role, saved when it loses focus.
    fn sync_role_names(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let roles: Vec<_> = self
            .data
            .roles
            .iter()
            .map(|r| (r.id, r.name.clone()))
            .collect();
        self.role_names
            .retain(|id, _| roles.iter().any(|(r, _)| r == id));
        for (id, name) in roles {
            if self.role_names.contains_key(&id) {
                continue;
            }
            let input = text_input(&name, "Role name", window, cx);
            let handle = input.focus_handle(cx);
            let blur = cx.on_blur(&handle, window, move |s, window, cx| {
                s.rename_role(id, window, cx)
            });
            self.role_names.insert(id, (input, blur));
        }
    }

    fn rename_role(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _)) = self.role_names.get(&id) else {
            return;
        };
        let input = input.clone();
        let name = input.read(cx).content.trim().to_string();
        let current = match self.data.roles.iter().find(|r| r.id == id) {
            Some(role) => role.name.clone(),
            None => return,
        };
        if name == current {
            return;
        }
        let result = if name.is_empty() {
            Ok(())
        } else {
            self.store.rename_role(id, &name)
        };
        let renamed = !name.is_empty() && result.is_ok();
        self.applied(result, cx);
        if !renamed {
            input.update(cx, |i, cx| i.set(&current, window, cx));
        }
    }

    fn role_settings(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let rows: Vec<_> = self
            .data
            .roles
            .iter()
            .enumerate()
            .map(|(i, role)| self.role_row(i, role, window, cx))
            .collect();
        let list = (!rows.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .border_1()
                .border_color(t.line)
                .rounded(RADIUS_M)
                .bg(t.raised)
                .children(rows)
        });
        div().flex().flex_col().gap(dp(16.)).children(list).child(
            div()
                .flex()
                .gap(dp(8.))
                .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "enter" && is_typing(window) {
                        s.add_role(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(
                    div()
                        .w(dp(280.))
                        .child(field_box(&self.new_role, 36., window, cx)),
                )
                .child(
                    button("add-role", Some("plus"), "Add", Kind::Normal, t)
                        .h(dp(36.))
                        .on_click(cx.listener(|s, _, window, cx| s.add_role(window, cx))),
                ),
        )
    }

    fn add_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_role.read(cx).content.trim().to_string();
        if name.is_empty() {
            return;
        }
        let color = ROLE_COLORS[self.data.roles.len() % ROLE_COLORS.len()].0;
        let result = self.store.add_role(&name, color);
        if self.applied(result, cx) {
            self.new_role.update(cx, |i, cx| i.set("", window, cx));
        }
    }

    fn role_row(
        &self,
        index: usize,
        role: &Role,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = Theme::get(cx);
        let id = role.id;
        let current = role_color(role.color.as_deref(), index).0;
        let name = self.role_names.get(&id).map(|(input, _)| {
            let focused = input.focus_handle(cx).is_focused(window);
            div()
                .flex_1()
                .min_w(dp(100.))
                .flex()
                .items_center()
                .h(dp(32.))
                .ml(dp(-6.))
                .px(dp(6.))
                .border_1()
                .rounded(RADIUS_S)
                .border_color(if focused {
                    t.accent
                } else {
                    transparent_black()
                })
                .when(focused, |d| d.bg(t.surface).shadow(t.focus_ring()))
                .when(!focused, |d| d.hover(|s| s.border_color(t.line)))
                .font_weight(FontWeight::MEDIUM)
                .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "enter" {
                        window.focus(&s.focus, cx);
                    }
                }))
                .child(input.clone())
        });
        let swatches = ROLE_COLORS.into_iter().take(6).map(|(name, value)| {
            let value = color(value);
            div()
                .id(name)
                .role(gpui::Role::Button)
                .aria_label(name)
                .aria_selected(name == current)
                .tab_index(0)
                .cursor_pointer()
                .size(dp(18.))
                .rounded_full()
                .bg(value)
                .when(name == current, |d| {
                    d.shadow(vec![
                        BoxShadow::new(px(0.), px(0.), value).spread_radius(px(3.5)),
                        BoxShadow::new(px(0.), px(0.), t.raised).spread_radius(px(2.)),
                    ])
                })
                .focus_visible(|s| s.shadow(t.focus_ring()))
                .on_click(cx.listener(move |s, _, _, cx| {
                    let result = s.store.set_role_color(id, name);
                    s.applied(result, cx);
                }))
        });
        let swatches: Vec<_> = swatches.collect();
        let priority = segmented(t).children((1..=5).map(|p| {
            segment(
                ("priority", p as usize),
                p.to_string(),
                role.priority == p,
                t,
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                let result = s.store.set_role_priority(id, p);
                s.applied(result, cx);
            }))
        }));
        let row =
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(dp(12.))
                .min_h(dp(52.))
                .py(dp(8.))
                .pl(dp(14.))
                .pr(dp(12.))
                .child(dot(9., color(role_color(role.color.as_deref(), index).1)))
                .children(name)
                .child(div().flex().flex_none().gap(dp(4.)).children(swatches))
                .child(priority)
                .child(
                    // Kept together, so a long label never leaves the bin on a line of its own.
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(dp(6.))
                        .ml_auto()
                        .child(self.role_context_button(role, t, cx))
                        .child(icon_button("archive", "trash-2", "Archive", t).on_click(
                            cx.listener(move |s, _, _, cx| {
                                let result = s.store.archive_role(id);
                                if s.applied(result, cx) && s.role_filter == Some(id) {
                                    s.role_filter = None;
                                    s.quick.item.role = None;
                                }
                            }),
                        )),
                );
        div()
            .id(("role", id as usize))
            .when(index > 0, |d| d.border_t_1().border_color(t.line))
            .child(row)
            .children(self.role_context_editor(role, window, cx))
    }
}

pub(super) fn section(
    title: &'static str,
    lede: &'static str,
    first: bool,
    body: Div,
    t: Theme,
) -> Div {
    div()
        .pb(dp(28.))
        .when(!first, |d| d.pt(dp(28.)).border_t_1().border_color(t.line))
        .child(
            div()
                .text_size(dp(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .mt(dp(4.))
                .max_w(dp(540.))
                .text_size(dp(13.5))
                .text_color(t.ink_3)
                .child(lede),
        )
        .child(body.mt(dp(20.)))
}

/// A tiny board in a theme's own colors: a card, two lines of text, an accent dot.
fn swatch_half(tokens: &Tokens, second: bool) -> Div {
    let bar = |top: f32, width: f32, height: f32, bg| {
        div()
            .absolute()
            .left(dp(9.))
            .top(dp(top))
            .w(relative(width))
            .h(dp(height))
            .rounded(dp(3.))
            .bg(bg)
    };
    div()
        .relative()
        .flex_1()
        .h_full()
        .bg(color(tokens.canvas))
        .child(
            div()
                .absolute()
                .top(dp(12.))
                .bottom(dp(12.))
                .right(dp(if second { 12. } else { 8. }))
                .left(dp(if second { 8. } else { 26. }))
                .rounded(dp(5.))
                .border_1()
                .border_color(color(tokens.line))
                .bg(color(tokens.surface))
                .child(bar(10., 0.58, 5., color(tokens.ink).opacity(0.85)))
                .child(bar(21., 0.38, 4., color(tokens.ink_3))),
        )
        .children((!second).then(|| {
            div()
                .absolute()
                .left(dp(10.))
                .top(dp(14.))
                .child(dot(9., color(tokens.accent)))
        }))
}
