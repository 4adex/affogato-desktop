//! What Affogato knows about one role, edited as plain text with one entry per line.
use super::*;
use crate::input::Shape;
use affogato_gpui::role_context::{RoleContext, format_lines, parse_lines};

pub(super) struct RoleContextDraft {
    pub role: i64,
    summary: Entity<TextInput>,
    people: Entity<TextInput>,
    projects: Entity<TextInput>,
    keywords: Entity<TextInput>,
    notes: Entity<TextInput>,
}

impl RoleContextDraft {
    pub fn new(role: &Role, window: &mut Window, cx: &mut App) -> Self {
        let c = &role.context;
        let mut area = |text: &str, placeholder: &str, min_rows| {
            text_area(text, placeholder, min_rows, window, cx)
        };
        let summary = area(
            &c.summary,
            "B.Tech CSE, 5th semester. Labs on Mon and Wed, end-sems in December.",
            2,
        );
        window.focus(&summary.focus_handle(cx), cx);
        let mut area = |text: &str, placeholder: &str, min_rows| {
            text_area(text, placeholder, min_rows, window, cx)
        };
        Self {
            role: role.id,
            summary,
            people: area(
                &format_lines(&c.people),
                "Prof. Rao: OS lab\nKaran: networks TA",
                4,
            ),
            projects: area(
                &format_lines(&c.projects),
                "DBMS: assignments on Moodle\nOS lab: viva in October",
                4,
            ),
            notes: area(&c.notes, "", 2),
            keywords: text_input(
                &c.keywords.join(", "),
                "moodle, viva, college.edu",
                window,
                cx,
            ),
        }
    }

    fn read(&self, cx: &App) -> RoleContext {
        let text = |i: &Entity<TextInput>| i.read(cx).content.trim().to_string();
        let keywords = text(&self.keywords);
        let keywords = keywords.split(',').map(str::trim);
        RoleContext {
            summary: text(&self.summary),
            people: parse_lines(&text(&self.people)),
            projects: parse_lines(&text(&self.projects)),
            keywords: keywords.filter(|k| !k.is_empty()).map(Into::into).collect(),
            notes: text(&self.notes),
        }
    }
}

pub(super) fn text_area(
    text: &str,
    placeholder: &str,
    min_rows: usize,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextInput> {
    let input = cx.new(|cx| TextInput::new(placeholder, cx).shaped(Shape::Area { min_rows }));
    input.update(cx, |i, cx| i.set(text, window, cx));
    input
}

impl AppView {
    /// "Add context", or how much there already is.
    pub(super) fn role_context_button(
        &self,
        role: &Role,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = role.id;
        let open = self.role_context.as_ref().is_some_and(|d| d.role == id);
        let label = role.context.size().unwrap_or("Add context".into());
        button("context", Some("book-open"), label, Kind::Ghost, t)
            .aria_expanded(open)
            .h(dp(30.))
            .px(dp(9.))
            .text_size(dp(12.5))
            .text_color(if open { t.ink } else { t.ink_3 })
            .when(open, |d| d.bg(t.press))
            .on_click(cx.listener(move |s, _, window, cx| {
                let role = s.data.roles.iter().find(|r| r.id == id).filter(|_| !open);
                s.role_context = role.map(|r| RoleContextDraft::new(r, window, cx));
                cx.notify();
            }))
    }

    pub(super) fn role_context_editor(
        &self,
        role: &Role,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let t = Theme::get(cx);
        let draft = self.role_context.as_ref().filter(|d| d.role == role.id)?;
        let area = |label: &'static str, input, hint: Option<&'static str>, cx: &App| {
            field(label, area_box(input, window, cx), t).children(hint.map(|h| hint_text(h, t)))
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(dp(14.))
                .pt(dp(16.))
                .pl(dp(36.))
                .pr(dp(16.))
                .pb(dp(18.))
                .border_t_1()
                .border_color(t.line)
                .bg(t.surface)
                .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        s.close_role_context(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(div().max_w(dp(540.)).text_size(dp(13.5)).text_color(t.ink_3).child(format!(
                    "What should Affogato know about your {} role? It uses this to sort your notes into the right role and to connect names and projects to what you write.",
                    role.name
                )))
                .child(area("What it involves", &draft.summary, None, cx))
                .child(
                    div()
                        .flex()
                        .gap(dp(16.))
                        .child(
                            area(
                                "People",
                                &draft.people,
                                Some("One per line, as Name: who they are."),
                                cx,
                            )
                            .flex_1()
                            .min_w_0(),
                        )
                        .child(
                            area(
                                "Projects and commitments",
                                &draft.projects,
                                Some("Courses, projects, events. One per line."),
                                cx,
                            )
                            .flex_1()
                            .min_w_0(),
                        ),
                )
                .child(
                    field("Keywords", field_box(&draft.keywords, 36., window, cx), t).child(
                        hint_text("Comma-separated words that usually mean this role.", t),
                    ),
                )
                .child(area("Anything else", &draft.notes, None, cx))
                .child(
                    div()
                        .flex()
                        .gap(dp(8.))
                        .child(
                            button("save-context", None, "Save context", Kind::Primary, t)
                                .on_click(cx.listener(|s, _, window, cx| {
                                    s.save_role_context(window, cx)
                                })),
                        )
                        .child(
                            button("cancel-context", None, "Cancel", Kind::Ghost, t).on_click(
                                cx.listener(|s, _, window, cx| s.close_role_context(window, cx)),
                            ),
                        ),
                ),
        )
    }

    fn close_role_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.role_context = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn save_role_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = &self.role_context else {
            return;
        };
        let result = self.store.set_role_context(draft.role, &draft.read(cx));
        if self.applied(result, cx) {
            self.close_role_context(window, cx);
        }
    }
}
