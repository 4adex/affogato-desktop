//! Context: threads (what's going on), people, and what belongs to them.
use super::*;
use crate::input::Shape;
use affogato_gpui::{
    context::{
        self, KeyDate, Kind as EntityKind, Life, Part, Pointer, Span, days_until, same_name,
    },
    format,
    store::{EntityEdit, Follow},
};
use std::collections::HashSet;
use when::WhenDraft;

type ContextEntity = context::Entity;

/// What the Context page remembers while the app is open.
pub(super) struct ContextPage {
    people: bool,
    search: Entity<TextInput>,
    /// Groups whose past pages are shown, by role; people have their own.
    past: HashSet<Option<i64>>,
    past_people: bool,
    /// The page picked from the list or a link. Without one the first page shows.
    pub selected: Option<String>,
    /// A `[[Name]]` just written that several pages share, to ask about.
    pub ask: Option<(String, String)>,
    open: Option<OpenPage>,
}

/// What is typed in Add context.
pub(super) struct NewPage {
    title: Entity<TextInput>,
    kind: EntityKind,
    role: Option<i64>,
    when: Option<WhenDraft>,
    pointers: Entity<TextInput>,
    error: Option<String>,
}

/// Editing state of the page on the right.
struct OpenPage {
    id: String,
    editing: Option<Editing>,
    pointer: Entity<TextInput>,
    task: Entity<TextInput>,
    adding_task: bool,
    when: Option<(When, WhenDraft)>,
    show_earlier: bool,
    /// Pointers whose earlier text is shown.
    histories: HashSet<String>,
}

struct Editing {
    pointer: String,
    input: Entity<TextInput>,
    _blur: Subscription,
}

#[derive(Clone, PartialEq)]
enum When {
    Page,
    NewKeyDate,
    KeyDate(String),
}

fn wrapped(text: &str, placeholder: &str, window: &mut Window, cx: &mut App) -> Entity<TextInput> {
    let input = cx.new(|cx| TextInput::new(placeholder, cx).shaped(Shape::Wrap));
    input.update(cx, |i, cx| i.set(text, window, cx));
    input
}

impl ContextPage {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            people: false,
            search: text_input("", "Search threads and pointers", window, cx),
            past: HashSet::new(),
            past_people: false,
            selected: None,
            ask: None,
            open: None,
        }
    }
    fn query(&self, cx: &App) -> String {
        self.search.read(cx).content.trim().to_lowercase()
    }
}

impl AppView {
    // ── moving around ──

    pub(super) fn open_thread(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Page::Context, None, window, cx);
        self.pages.selected = Some(id.to_owned());
        // Opening a person, from a link say, switches the list to People.
        if let Some(e) = self.data.entities.iter().find(|e| e.id == id) {
            self.pages.people = e.kind == EntityKind::Person;
        }
    }

    /// The page to show: the one picked, or the first live one in the list.
    fn current_page(&self) -> Option<&ContextEntity> {
        let all = &self.data.entities;
        let picked = self.pages.selected.as_ref();
        let picked = picked.and_then(|id| all.iter().find(|e| e.id == *id));
        picked
            .or_else(|| {
                all.iter().find(|e| {
                    (e.kind == EntityKind::Person) == self.pages.people && !e.is_archived()
                })
            })
            .or(all.first())
    }

    /// Fresh fields whenever another page is shown.
    pub(super) fn sync_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hint = if self.pages.people {
            "Search people"
        } else {
            "Search threads and pointers"
        };
        self.pages
            .search
            .update(cx, |i, cx| i.set_placeholder(hint, cx));
        let current = self.current_page().map(|e| e.id.clone());
        if self.pages.open.as_ref().map(|o| &o.id) == current.as_ref() {
            return;
        }
        self.pages.open = current.map(|id| OpenPage {
            id,
            editing: None,
            pointer: wrapped(
                "",
                "Add a pointer. [[Name]] links a person or thread",
                window,
                cx,
            ),
            task: text_input("", "Add a task. It goes on your board too", window, cx),
            adding_task: false,
            when: None,
            show_earlier: false,
            histories: HashSet::new(),
        });
    }

    // ── the list, shown in the sidebar ──

    pub(super) fn context_list(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let pages = &self.pages;
        let query = pages.query(cx);
        let kind_of = |e: &&ContextEntity| (e.kind == EntityKind::Person) == pages.people;
        let found: Vec<_> = self
            .data
            .entities
            .iter()
            .filter(|e| query.is_empty() || e.matches(&query))
            .collect();
        let shown: Vec<_> = found.iter().copied().filter(kind_of).collect();
        let elsewhere = found.len() - shown.len();

        let tabs = [(false, "Threads"), (true, "People")].map(|(people, label)| {
            segment(label, label, pages.people == people, t)
                .flex_1()
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.pages.people = people;
                    cx.notify();
                }))
        });
        let search = {
            let focused = pages.search.focus_handle(cx).is_focused(window);
            div()
                .flex()
                .items_center()
                .gap(dp(8.))
                .h(dp(32.))
                .px(dp(10.))
                .border_1()
                .border_color(if focused { t.accent } else { t.line_strong })
                .rounded(RADIUS_S)
                .bg(t.raised)
                .text_size(dp(13.5))
                .when(focused, |d| d.shadow(t.focus_ring()))
                .child(icon("search", 14., t.ink_3))
                .child(div().flex_1().min_w_0().child(pages.search.clone()))
        };
        let rows = if pages.people {
            self.people_rows(&shown, !query.is_empty(), t, cx)
        } else {
            self.thread_rows(&shown, !query.is_empty(), t, cx)
        };
        let note =
            |text: &'static str| div().mt(dp(12.)).px(dp(6.)).text_color(t.ink_3).child(text);
        let empty = if !shown.is_empty() {
            None
        } else if !query.is_empty() {
            let other = if pages.people { "Threads" } else { "People" };
            let people = !pages.people;
            Some(
                note("Nothing matches here.").children((elsewhere > 0).then(|| {
                    div().flex().child(
                        text_link("other-tab", format!("{elsewhere} in {other}"), t).on_click(
                            cx.listener(move |s, _, _, cx| {
                                s.pages.people = people;
                                cx.notify();
                            }),
                        ),
                    )
                })),
            )
        } else if pages.people {
            Some(note(
                "No people yet. They show up as you mention them, or add someone you work with.",
            ))
        } else {
            Some(note(
                "No threads yet. They build up from what you jot down, or add one for something going on (an exam, an event, a project).",
            ))
        };
        div()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(dp(6.))
                    .mb(dp(18.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(dp(9.))
                            .text_size(dp(22.))
                            .line_height(dp(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(icon("waypoints", 21., t.accent))
                            .child("Context"),
                    )
                    .child(
                        icon_button("new-page", "plus", "Add context", t)
                            .on_click(cx.listener(|s, _, window, cx| s.open_new_page(window, cx))),
                    ),
            )
            .child(segmented(t).mb(dp(8.)).children(tabs))
            .child(search)
            .children(rows)
            .children(empty)
    }

    fn thread_rows(
        &self,
        shown: &[&ContextEntity],
        searching: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        // Roles in the user's order; anything without a role goes last.
        let groups = self.data.roles.iter().map(|r| Some(r.id)).chain([None]);
        let mut out = Vec::new();
        for role in groups {
            let inside = shown.iter().filter(|e| match role {
                Some(id) => e.roles.contains(&id),
                None => e.roles.is_empty(),
            });
            let (past, live): (Vec<&ContextEntity>, Vec<&ContextEntity>) =
                inside.partition(|e| e.is_archived());
            if past.is_empty() && live.is_empty() {
                continue;
            }
            let name = self
                .role(role)
                .map_or("No role".into(), |(r, _)| r.name.clone());
            let open = searching || self.pages.past.contains(&role);
            let key = role.unwrap_or(0);
            let link = |e: &ContextEntity, cx: &mut Context<Self>| self.thread_row(e, key, t, cx);
            let live: Vec<_> = live.into_iter().map(|e| link(e, cx)).collect();
            let toggle = (!past.is_empty()).then(|| {
                past_toggle(("past", key as usize), "Past", past.len(), open, t).on_click(
                    cx.listener(move |s, _, _, cx| {
                        if !s.pages.past.remove(&role) {
                            s.pages.past.insert(role);
                        }
                        cx.notify();
                    }),
                )
            });
            let past = past.into_iter().filter(|_| open);
            let past: Vec<_> = past.map(|e| link(e, cx)).collect();
            out.push(
                div()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(dp(7.))
                            .mt(dp(20.))
                            .mx(dp(6.))
                            .mb(dp(4.))
                            .text_size(dp(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink_3)
                            .child(dot(7., self.role_tint(role, t)))
                            .child(name),
                    )
                    .children(live)
                    .children(toggle)
                    .children(past),
            );
        }
        out
    }

    fn page_row(
        &self,
        e: &ContextEntity,
        group: i64,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let current = self.current_page().is_some_and(|c| c.id == e.id);
        let id = e.id.clone();
        let ink = if e.is_archived() { t.ink_3 } else { t.ink_2 };
        pressable(
            SharedString::from(format!("{group}-{id}")),
            e.title.clone().into(),
            t,
        )
        .role(gpui::Role::Link)
        .aria_selected(current)
        .flex()
        .items_center()
        .px(dp(8.))
        .rounded(RADIUS_S)
        .font_weight(FontWeight::MEDIUM)
        .text_color(if current { t.ink } else { ink })
        // See-through, like the sidebar's own links.
        .when(current, |d| d.bg(t.ink.opacity(0.09)))
        .when(!current, |d| {
            d.hover(|s| s.bg(t.ink.opacity(0.05)).text_color(t.ink))
        })
        .on_click(cx.listener(move |s, _, window, cx| s.open_thread(&id, window, cx)))
    }

    fn thread_row(
        &self,
        e: &ContextEntity,
        group: i64,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let today = Local::now().date_naive();
        let note = match e.life {
            Life::Past { open, .. } | Life::Over { open, .. } if open > 0 => {
                Some(format!("{open} open"))
            }
            Life::Past { .. } | Life::Over { .. } => Some("ended".into()),
            Life::Stale { .. } => Some("quiet".into()),
            Life::Archived { .. } => None,
            Life::Active => e.next_date(today).map(|span| span.label(today)),
        };
        self.page_row(e, group, t, cx)
            .gap(dp(9.))
            .h(dp(31.))
            .child(
                div()
                    .size(dp(5.))
                    .mx(dp(5.))
                    .flex_none()
                    .rounded(dp(1.5))
                    .bg(t.ink_4),
            )
            .child(div().flex_1().min_w_0().truncate().child(e.title.clone()))
            .children(note.map(|text| date_note(text, t)))
    }

    fn people_rows(
        &self,
        shown: &[&ContextEntity],
        searching: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let (past, mut live): (Vec<&ContextEntity>, Vec<&ContextEntity>) =
            shown.iter().partition(|e| e.is_archived());
        live.sort_by_key(|e| e.title.to_lowercase());
        let open = searching || self.pages.past_people;
        let row = |e: &ContextEntity, cx: &mut Context<Self>| {
            let tint = self.role_tint(e.roles.first().copied(), t);
            let roles = e.roles.iter().map(|r| dot(7., self.role_tint(Some(*r), t)));
            self.page_row(e, 0, t, cx)
                .gap(dp(10.))
                .h(dp(38.))
                .child(avatar(&e.title, 26., tint, t))
                .child(div().flex_1().min_w_0().truncate().child(e.title.clone()))
                .child(div().flex().flex_none().gap(dp(4.)).children(roles))
        };
        let live: Vec<_> = live.into_iter().map(|e| row(e, cx)).collect();
        let toggle = (!past.is_empty()).then(|| {
            past_toggle("past-people", "Archived", past.len(), open, t).on_click(cx.listener(
                |s, _, _, cx| {
                    s.pages.past_people = !s.pages.past_people;
                    cx.notify();
                },
            ))
        });
        let past = past.into_iter().filter(|_| open);
        let past: Vec<_> = past.map(|e| row(e, cx)).collect();
        vec![
            div()
                .mt(dp(10.))
                .children(live)
                .children(toggle)
                .children(past),
        ]
    }

    // ── a new page ──

    fn open_new_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let new = NewPage {
            title: text_input("", "", window, cx),
            kind: match self.pages.people {
                true => EntityKind::Person,
                false => EntityKind::Thread,
            },
            role: self.data.roles.first().map(|r| r.id),
            when: None,
            pointers: role_context::text_area(
                "",
                "One per line. [[Name]] links a person or thread",
                4,
                window,
                cx,
            ),
            error: None,
        };
        let title = new.title.focus_handle(cx);
        self.open_dialog(Dialog::NewPage(new), window, cx);
        window.focus(&title, cx);
        self.sync_new_page_hint(cx);
    }

    fn new_page(&mut self) -> Option<&mut NewPage> {
        match &mut self.dialog {
            Some(Dialog::NewPage(new)) => Some(new),
            _ => None,
        }
    }

    fn sync_new_page_hint(&self, cx: &mut Context<Self>) {
        if let Some(Dialog::NewPage(new)) = &self.dialog {
            let hint = match new.kind {
                EntityKind::Thread => "Syntax Error, mid-sems, OCR model",
                EntityKind::Person => "Their name",
            };
            new.title.update(cx, |i, cx| i.set_placeholder(hint, cx));
        }
    }

    pub(super) fn new_page_roles(&self) -> Vec<(String, bool)> {
        let picked = match &self.dialog {
            Some(Dialog::NewPage(new)) => new.role,
            _ => None,
        };
        let roles = self.data.roles.iter();
        std::iter::once(("No role".into(), picked.is_none()))
            .chain(roles.map(|r| (r.name.clone(), picked == Some(r.id))))
            .collect()
    }
    pub(super) fn choose_new_page_role(&mut self, index: usize) {
        let role = index.checked_sub(1).and_then(|i| self.data.roles.get(i));
        let role = role.map(|r| r.id);
        if let Some(new) = self.new_page() {
            new.role = role;
        }
    }

    pub(super) fn new_page_card(
        &self,
        new: &NewPage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = Theme::get(cx);
        let thread = new.kind == EntityKind::Thread;
        let kinds = [
            (EntityKind::Thread, "Thread"),
            (EntityKind::Person, "Person"),
        ];
        let kinds = kinds.map(|(kind, label)| {
            segment(label, label, new.kind == kind, t)
                .flex_1()
                .on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(new) = s.new_page() {
                        new.kind = kind;
                    }
                    s.sync_new_page_hint(cx);
                    cx.notify();
                }))
        });
        let when = thread.then(|| match &new.when {
            Some(draft) => self.when_fields(draft, window, cx).child(
                div().flex().child(
                    button("no-date", None, "Remove date", Kind::Ghost, t)
                        .ml(dp(-10.))
                        .on_click(cx.listener(|s, _, window, cx| {
                            if let Some(new) = s.new_page() {
                                new.when = None;
                                let title = new.title.focus_handle(cx);
                                window.focus(&title, cx);
                            }
                            cx.notify();
                        })),
                ),
            ),
            None => div().flex().child(
                button(
                    "add-date",
                    Some("calendar-plus"),
                    "Add a date",
                    Kind::Normal,
                    t,
                )
                .on_click(cx.listener(|s, _, window, cx| {
                    let draft = WhenDraft::new(None, None, window, cx);
                    if let Some(new) = s.new_page() {
                        new.when = Some(draft);
                    }
                    cx.notify();
                })),
            ),
        });
        let form = div()
            .id("new-page")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(dp(16.))
            .px(dp(24.))
            .pb(dp(20.))
            .child(segmented(t).children(kinds))
            .child(field("Name", field_box(&new.title, 36., window, cx), t))
            .child(field(
                "Role",
                self.select("new-page-role", Menu::NewPageRole, cx),
                t,
            ))
            .children(when)
            .child(
                field(
                    "What to remember (optional)",
                    area_box(&new.pointers, window, cx),
                    t,
                )
                .child(hint_text(
                    "Start a line with a space to put it under the one above.",
                    t,
                )),
            )
            .children(
                new.error
                    .clone()
                    .map(|e| div().text_size(dp(13.)).text_color(t.late).child(e)),
            );
        let blank = new.title.read(cx).content.trim().is_empty();
        div()
            .w(dp(480.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .pt(dp(18.))
                    .pb(dp(14.))
                    .pl(dp(24.))
                    .pr(dp(16.))
                    .text_size(dp(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Add context")
                    .child(
                        icon_button("close-new-page", "x", "Close", t)
                            .on_click(cx.listener(|s, _, window, cx| s.close_dialog(window, cx))),
                    ),
            )
            .child(form)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .gap(dp(8.))
                    .px(dp(24.))
                    .py(dp(14.))
                    .border_t_1()
                    .border_color(t.line)
                    .child(
                        button("cancel-page", None, "Cancel", Kind::Normal, t)
                            .on_click(cx.listener(|s, _, window, cx| s.close_dialog(window, cx))),
                    )
                    .child(
                        button("create-page", None, "Add", Kind::Primary, t)
                            .when(blank, |d| d.opacity(0.5))
                            .on_click(cx.listener(|s, _, window, cx| s.create_page(window, cx))),
                    ),
            )
    }

    pub(super) fn create_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::NewPage(new)) = &mut self.dialog else {
            return;
        };
        let title = new.title.read(cx).content.trim().to_string();
        if title.is_empty() {
            return;
        }
        let span = match &mut new.when {
            Some(draft) if new.kind == EntityKind::Thread => match draft.read(cx) {
                Some((span, _)) => Some(span),
                None => {
                    cx.notify();
                    return;
                }
            },
            _ => None,
        };
        let roles: Vec<_> = new.role.into_iter().collect();
        let pointers = context::read_pointers(&new.pointers.read(cx).content);
        match self
            .store
            .create_page(new.kind, &title, &roles, span.as_ref(), &pointers)
        {
            Ok(id) => {
                self.close_dialog(window, cx);
                self.reload(cx);
                self.open_thread(&id, window, cx);
            }
            Err(e) => {
                new.error = Some(format!("{e:#}"));
                cx.notify();
            }
        }
    }

    // ── a page ──

    fn edit_page(&mut self, id: &str, edit: EntityEdit, cx: &mut Context<Self>) {
        let result = self.store.update_entity(id, &edit);
        self.applied(result, cx);
    }

    fn page_button(
        &self,
        id: &'static str,
        icon_name: Option<&'static str>,
        label: &'static str,
        kind: Kind,
        edit: EntityEdit,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        button(id, icon_name, label, kind, Theme::get(cx)).on_click(cx.listener(
            move |s, _, _, cx| {
                if let Some(page) = s.pages.open.as_ref().map(|o| o.id.clone()) {
                    s.edit_page(&page, edit.clone(), cx);
                }
            },
        ))
    }

    /// One page of Context.
    pub(super) fn context_page(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let open = self.pages.open.as_ref();
        let found = open.and_then(|o| Some((o, self.data.entities.iter().find(|e| e.id == o.id)?)));
        let Some((open, e)) = found else {
            return page();
        };
        let when = |target: &When| {
            let draft = open.when.as_ref().filter(|(w, _)| w == target);
            draft.map(|(_, draft)| draft)
        };
        let main_when =
            when(&When::Page).map(|d| self.when_editor(d, e.span.is_some(), window, cx));
        let is_thread = e.kind == EntityKind::Thread;
        let summary = e.summary.clone().map(|s| {
            div()
                .mt(dp(14.))
                .max_w(dp(560.))
                .text_size(dp(14.5))
                .text_color(t.ink_2)
                .child(s)
        });
        page()
            .child(self.page_title_row(e, t, cx))
            .child(self.page_meta(e, t, cx))
            .children(main_when)
            .children(summary)
            .children(self.life_banner(e, t, cx))
            .child(self.pointer_list(open, e, t, cx))
            .children(is_thread.then(|| self.key_dates(open, e, window, cx)))
            .children(self.page_tasks(open, e, t, cx))
            .children(self.backlinks(e, t, cx))
    }

    fn page_title_row(&self, e: &ContextEntity, t: Theme, cx: &mut Context<Self>) -> Div {
        let archive = if e.is_archived() {
            let restore = EntityEdit {
                archived: Some(false),
                keep: Some(true),
                ..Default::default()
            };
            self.page_button(
                "restore",
                Some("archive-restore"),
                "Restore",
                Kind::Normal,
                restore,
                cx,
            )
        } else {
            let archive = EntityEdit {
                archived: Some(true),
                keep: Some(false),
                ..Default::default()
            };
            self.page_button(
                "archive-page",
                Some("archive"),
                "Archive",
                Kind::Ghost,
                archive,
                cx,
            )
        };
        let id = e.id.clone();
        let tint = self.role_tint(e.roles.first().copied(), t);
        let person = e.kind == EntityKind::Person;
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap(dp(16.))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(dp(10.))
                    .text_size(dp(28.))
                    .line_height(dp(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .children(person.then(|| avatar(&e.title, 38., tint, t)))
                    .child(div().flex_1().min_w_0().child(e.title.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(dp(4.))
                    .child(archive)
                    .child(
                        icon_button("delete-page", "trash-2", "Delete for good", t).on_click(
                            cx.listener(move |s, _, window, cx| {
                                s.open_dialog(review::Dialog::Delete(id.clone()), window, cx)
                            }),
                        ),
                    ),
            )
    }

    fn page_meta(&self, e: &ContextEntity, t: Theme, cx: &mut Context<Self>) -> Div {
        let today = Local::now().date_naive();
        let roles = e.roles.iter().filter_map(|r| self.role(Some(*r)));
        let roles: Vec<_> = roles
            .map(|(role, color)| {
                div()
                    .flex()
                    .items_center()
                    .gap(dp(6.))
                    .mr(dp(4.))
                    .child(dot(8., color))
                    .child(role.name.clone())
            })
            .collect();
        let pill = |icon_name| {
            div()
                .flex()
                .items_center()
                .gap(dp(6.))
                .h(dp(26.))
                .px(dp(9.))
                .border_1()
                .border_color(t.line)
                .rounded(dp(13.))
                .bg(t.raised)
                .text_size(dp(13.))
                .text_color(t.ink)
                .child(icon(icon_name, 14., t.ink_3))
        };
        let button = |pill: Div, label: &'static str, cx: &mut Context<Self>| {
            pill.id("page-when")
                .role(gpui::Role::Button)
                .aria_label(label)
                .tab_index(0)
                .cursor_pointer()
                .hover(|s| s.border_color(t.line_strong))
                .focus_visible(|s| s.border_color(t.accent))
                .on_click(cx.listener(|s, _, window, cx| s.edit_when(When::Page, window, cx)))
                .into_any_element()
        };
        let next = e.key_dates.iter().find(|k| k.span.start >= today);
        let when = if e.kind == EntityKind::Person {
            None
        } else if let Some(span) = &e.span {
            let distance = span.distance(today);
            let pill = pill("calendar-clock")
                .child(span.label(today))
                .children(distance.map(|d| div().text_color(t.ink_3).child(format!("· {d}"))));
            Some(button(pill, "Change date", cx))
        } else if let Some(next) = next {
            let text = format!("Next: {}", next.span.label(today));
            Some(pill("calendar-clock").child(text).into_any_element())
        } else {
            let pill = pill("calendar-plus")
                .border_dashed()
                .text_color(t.ink_3)
                .child("Add a date");
            Some(button(pill, "Add a date", cx))
        };
        let mut tasks = self.tasks_of(e);
        tasks.retain(|i| i.kind == "task");
        let open = tasks.iter().filter(|i| i.status == "open").count();
        let count = (!tasks.is_empty()).then(|| {
            div().text_color(t.ink_3).child(match open {
                0 => "· all done".to_string(),
                n => format!("· {n} open"),
            })
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(dp(6.))
            .mt(dp(8.))
            .text_color(t.ink_2)
            .children(roles)
            .children(when)
            .children(count)
    }

    /// What happens to this page next, said once, with the one action that fits.
    fn life_banner(&self, e: &ContextEntity, t: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let ago = |n: i64| match n {
            1 => "yesterday".to_string(),
            n => format!("{n} days ago"),
        };
        let banner = |text: String| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(dp(8.))
                .mt(dp(18.))
                .px(dp(12.))
                .py(dp(10.))
                .rounded(RADIUS_M)
                .bg(t.canvas)
                .text_size(dp(13.5))
                .text_color(t.ink_2)
                .child(div().flex_1().min_w(dp(240.)).child(text))
        };
        let archive = EntityEdit {
            archived: Some(true),
            ..Default::default()
        };
        let keep = EntityEdit {
            keep: Some(true),
            ..Default::default()
        };
        Some(match e.life {
            Life::Active => return None,
            Life::Past { days_ago, open } => {
                let (what, until) = match open {
                    1 => ("One follow-up is".to_string(), "it's"),
                    n => (format!("{n} follow-ups are"), "they're"),
                };
                let ago = ago(days_ago);
                banner(format!(
                    "This was {ago}. {what} still open, so it stays until {until} done."
                ))
            }
            Life::Over {
                days_ago,
                open,
                archives_in,
            } => {
                let next = match (open, archives_in) {
                    (_, Some(1)) => "It archives itself in 1 day.".to_string(),
                    (_, Some(n)) => format!("It archives itself in {n} days."),
                    (1, None) => "1 open task is left.".into(),
                    (n, None) => format!("{n} open tasks are left."),
                };
                let ago = ago(days_ago);
                banner(format!("{} ended {ago}. {next}", e.title))
                    .child(self.page_button(
                        "archive-now",
                        None,
                        "Archive now",
                        Kind::Primary,
                        archive,
                        cx,
                    ))
                    .child(self.page_button("keep-page", None, "Keep it", Kind::Ghost, keep, cx))
            }
            Life::Stale { days } => {
                let touch = EntityEdit::default();
                banner(format!(
                    "Nothing has changed here in {days} days. Still on?"
                ))
                .child(self.page_button("still-on", None, "Still on", Kind::Normal, touch, cx))
                .child(self.page_button(
                    "archive-stale",
                    None,
                    "Archive",
                    Kind::Ghost,
                    archive,
                    cx,
                ))
            }
            Life::Archived { by_you } => {
                let how = match by_you {
                    true => "You archived this.",
                    false => "Archived on its own once it was over and nothing was left open.",
                };
                banner(format!(
                    "{how} It's hidden from Today and the AI, but still searchable and linked."
                ))
                .bg(transparent_black())
                .border_1()
                .border_dashed()
                .border_color(t.line_strong)
            }
        })
    }

    // ── pointers ──

    fn pointer_list(
        &self,
        open: &OpenPage,
        e: &ContextEntity,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let row = |indent: bool, bullet: Div, body: AnyElement| {
            div()
                .relative()
                .py(dp(3.))
                .pl(dp(20.))
                .when(indent, |d| d.ml(dp(22.)))
                .child(
                    bullet
                        .absolute()
                        .left(dp(5.))
                        .top(dp(12.))
                        .size(dp(5.))
                        .rounded_full(),
                )
                .child(div().mx(dp(-6.)).child(body))
        };
        let ring = || div().border_1().border_color(t.ink_4);
        let input = |input: &Entity<TextInput>| {
            div()
                .px(dp(6.))
                .rounded(RADIUS_S)
                .bg(t.hover)
                .child(input.clone())
        };
        let pointers = e.pointers.iter().map(|p| {
            let editing = open.editing.as_ref().filter(|x| x.pointer == p.id);
            let body = match editing {
                Some(editing) => input(&editing.input)
                    .key_context("Pointer")
                    .on_action(
                        cx.listener(|s, _: &IndentPointer, _, cx| s.indent_pointer(true, cx)),
                    )
                    .on_action(
                        cx.listener(|s, _: &OutdentPointer, _, cx| s.indent_pointer(false, cx)),
                    )
                    .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                        match event.keystroke.key.as_str() {
                            "enter" if event.keystroke.modifiers.control => s.replace_pointer(cx),
                            "enter" => s.commit_pointer(cx),
                            "escape" => {
                                if let Some(open) = &mut s.pages.open {
                                    open.editing = None;
                                }
                            }
                            _ => return,
                        }
                        window.focus(&s.focus, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .into_any_element(),
                None => self.pointer_text(p, t, cx),
            };
            let below = match editing {
                Some(_) => Some(self.replace_row(t, cx)),
                None => self.earlier(open, p, t, cx),
            };
            let body = div().child(body).children(below).into_any_element();
            let bullet = match p.indent {
                true => ring(),
                false => div().bg(t.ink_4),
            };
            row(p.indent, bullet, body)
        });
        let pointers: Vec<_> = pointers.collect();
        let new = &open.pointer;
        let new = div()
            .px(dp(6.))
            .rounded(RADIUS_S)
            .child(new.clone())
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" {
                    s.add_pointer(window, cx);
                    cx.stop_propagation();
                }
            }));
        div()
            .mt(dp(28.))
            .text_size(dp(15.))
            .line_height(dp(23.))
            .children(pointers)
            .child(row(false, ring().border_dashed(), new.into_any_element()))
    }

    /// A pointer with its `[[links]]` shown as names. A click on a link follows it; a
    /// click anywhere else edits the pointer.
    fn pointer_text(&self, p: &Pointer, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut shown = String::new();
        let mut links = Vec::new();
        for part in context::link_parts(&p.text) {
            match part {
                Part::Text(text) => shown += text,
                Part::Link(name) => {
                    let start = shown.len();
                    shown += name;
                    links.push((start..shown.len(), name.to_string()));
                }
            }
        }
        let highlights: Vec<_> = links
            .iter()
            .map(|(range, name)| {
                let known = p.target(name).is_some();
                let shared = !known && self.shares_name(name);
                let ink = match (known, shared) {
                    (true, _) => t.accent_ink,
                    (_, true) => t.soon,
                    _ => t.ink_2,
                };
                let style = HighlightStyle {
                    color: Some(ink),
                    font_weight: Some(FontWeight::MEDIUM),
                    underline: Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(ink.opacity(0.4)),
                        wavy: shared,
                    }),
                    ..Default::default()
                };
                (range.clone(), style)
            })
            .collect();
        let text = StyledText::new(shown.clone()).with_highlights(highlights);
        let layout = text.layout().clone();
        let pointer = p.clone();
        div()
            .id(SharedString::from(p.id.clone()))
            .role(gpui::Role::Button)
            .aria_label(format!("Edit pointer: {shown}"))
            .tab_index(0)
            .cursor(CursorStyle::IBeam)
            .px(dp(6.))
            .rounded(RADIUS_S)
            .hover(|s| s.bg(t.hover))
            .focus_visible(|s| s.bg(t.press))
            .child(text)
            .on_click(cx.listener(move |s, event: &ClickEvent, window, cx| {
                let at = match event.is_keyboard() {
                    true => None,
                    false => layout.index_for_position(event.position()).ok(),
                };
                let link = at.and_then(|at| links.iter().find(|(range, _)| range.contains(&at)));
                match link {
                    Some((_, name)) => s.follow_link(&pointer.id, name, window, cx),
                    None => s.edit_pointer(&pointer, window, cx),
                }
            }))
            .into_any_element()
    }

    /// A name with no page yet gets a new person page.
    fn follow_link(
        &mut self,
        pointer: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let roles = self.current_page().map_or(vec![], |e| e.roles.clone());
        match self.store.follow_link(pointer, name, &roles) {
            Ok(Follow::Page(id)) => {
                self.reload(cx);
                self.open_thread(&id, window, cx);
            }
            Ok(Follow::Which(_)) => {
                let ask = Dialog::WhichPage(pointer.to_owned(), name.to_owned());
                self.open_dialog(ask, window, cx);
            }
            Err(e) => self.toast(format!("{e:#}"), None, cx),
        }
    }

    fn edit_pointer(&mut self, p: &Pointer, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_pointer(cx);
        let input = wrapped(&p.text, "", window, cx);
        let handle = input.focus_handle(cx);
        window.focus(&handle, cx);
        let blur = cx.on_blur(&handle, window, |s, _, cx| s.commit_pointer(cx));
        if let Some(open) = &mut self.pages.open {
            open.editing = Some(Editing {
                pointer: p.id.clone(),
                input,
                _blur: blur,
            });
        }
        cx.notify();
    }

    fn pointers_of(&self, id: &str) -> Vec<Pointer> {
        let page = self.data.entities.iter().find(|e| e.id == id);
        page.map_or(vec![], |e| e.pointers.clone())
    }

    fn shares_name(&self, name: &str) -> bool {
        let all = self.data.entities.iter();
        all.filter(|e| same_name(&e.title, name)).count() > 1
    }

    /// A page's name, with its role when another page has the same one.
    pub(super) fn page_name(&self, e: &ContextEntity) -> String {
        let role = e.roles.iter().find_map(|r| self.role(Some(*r)));
        match role.filter(|_| self.shares_name(&e.title)) {
            Some((role, _)) => format!("{} ({})", e.title, role.name),
            None => e.title.clone(),
        }
    }

    /// Asks which page is meant when a pointer just written has a name several share.
    /// Older pointers wait until their link is followed.
    fn ask_about_links(&mut self, pointer: &str) {
        let mut all = self.data.entities.iter().flat_map(|e| &e.pointers);
        let Some(p) = all.find(|p| p.id == pointer) else {
            return;
        };
        let mut names = context::link_names(&p.text).into_iter();
        let open = names.find(|n| p.target(n).is_none() && self.shares_name(n));
        self.pages.ask = open.map(|name| (p.id.clone(), name.to_string()));
    }

    pub(super) fn which_page_card(
        &self,
        pointer: &str,
        name: &str,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let all = self.data.entities.iter();
        let pages = all.filter(|e| same_name(&e.title, name));
        let pages = pages.enumerate().map(|(i, e)| {
            let (pointer, name, id) = (pointer.to_owned(), name.to_owned(), e.id.clone());
            let roles = e.roles.iter().filter_map(|r| self.role(Some(*r)));
            let mut about: Vec<_> = roles.map(|(r, _)| r.name.clone()).collect();
            if about.is_empty() {
                about.push("No role".into());
            }
            about.extend(e.pointers.first().map(|p| context::plain(&p.text)));
            pressable(
                ("which", i),
                format!("{}, {}", e.title, about.join(", ")).into(),
                t,
            )
            .flex()
            .items_center()
            .gap(dp(10.))
            .px(dp(10.))
            .py(dp(9.))
            .rounded(RADIUS_S)
            .hover(|s| s.bg(t.hover))
            .child(icon(mark(e.kind), 16., t.ink_3))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(e.title.clone())
                    .child(hint_text(about.join(" · "), t).truncate()),
            )
            .on_click(cx.listener(move |s, _, window, cx| {
                s.close_dialog(window, cx);
                let result = s.store.set_link(&pointer, &name, &id);
                if s.applied(result, cx) {
                    s.ask_about_links(&pointer);
                }
            }))
        });
        let pages: Vec<_> = pages.collect();
        let mut pointers = self.data.entities.iter().flat_map(|e| &e.pointers);
        let text = pointers.find(|p| p.id == pointer);
        let text = text.map(|p| hint_text(format!("“{}”", context::plain(&p.text)), t));
        let (new_pointer, new_name) = (pointer.to_owned(), name.to_owned());
        div()
            .w(dp(420.))
            .p(dp(24.))
            .gap(dp(4.))
            .child(
                div()
                    .text_size(dp(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Which {name} do you mean?")),
            )
            .child(div().mb(dp(8.)).children(text))
            .children(pages)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .mt(dp(12.))
                    .child(
                        button("someone-new", Some("plus"), "Someone new", Kind::Ghost, t)
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.close_dialog(window, cx);
                                let roles = s.current_page().map_or(vec![], |e| e.roles.clone());
                                let made = s.store.link_new_person(&new_pointer, &new_name, &roles);
                                if s.applied(made.map(|_| ()), cx) {
                                    s.ask_about_links(&new_pointer);
                                }
                            })),
                    )
                    .child(
                        button("which-later", None, "Later", Kind::Normal, t)
                            .on_click(cx.listener(|s, _, window, cx| s.close_dialog(window, cx))),
                    ),
            )
    }

    /// Under a pointer being edited: a way to keep what it said.
    fn replace_row(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .px(dp(6.))
            .pt(dp(4.))
            .child(
                pressable("replace-pointer", "Replace, keep the old one".into(), t)
                    .flex()
                    .items_center()
                    .gap(dp(6.))
                    .text_size(dp(12.5))
                    .line_height(dp(18.))
                    .text_color(t.ink_3)
                    .hover(|s| s.text_color(t.accent_ink))
                    .child(icon("history", 13., t.ink_3))
                    .child("Replace, keep the old one")
                    .child(div().text_color(t.ink_4).child("Ctrl+Enter"))
                    // Before the press takes focus from the field, which would save the edit.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            s.replace_pointer(cx);
                        }),
                    ),
            )
            .into_any_element()
    }

    /// What a pointer said before, folded behind a count.
    fn earlier(
        &self,
        open: &OpenPage,
        p: &Pointer,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shown = open.histories.contains(&p.id);
        let id = p.id.clone();
        let toggle = past_toggle(
            SharedString::from(format!("earlier-{id}")),
            "Earlier",
            p.earlier.len(),
            shown,
            t,
        )
        .on_click(cx.listener(move |s, _, _, cx| {
            if let Some(open) = &mut s.pages.open
                && !open.histories.remove(&id)
            {
                open.histories.insert(id.clone());
            }
            cx.notify();
        }));
        let old = p.earlier.iter().filter(|_| shown).map(|old| {
            let until = format::local(old.until).format("%-d %b");
            div()
                .flex()
                .gap(dp(10.))
                .px(dp(8.))
                .py(dp(2.))
                .text_size(dp(13.))
                .line_height(dp(19.))
                .text_color(t.ink_3)
                .child(div().min_w_0().child(context::plain(&old.text)))
                .child(
                    div()
                        .flex_none()
                        .text_color(t.ink_4)
                        .child(format!("until {until}")),
                )
        });
        let old: Vec<_> = old.collect();
        (!p.earlier.is_empty()).then(|| {
            div()
                .child(div().flex().child(toggle))
                .children(old)
                .into_any_element()
        })
    }

    /// Saves the edit as a newer fact and keeps the old text as history.
    fn replace_pointer(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &mut self.pages.open else {
            return;
        };
        let Some(editing) = open.editing.take() else {
            return;
        };
        let id = open.id.clone();
        let text = editing.input.read(cx).content.trim().to_string();
        let before = self.pointers_of(&id);
        let same = |p: &Pointer| p.id == editing.pointer && p.text == text;
        if text.is_empty() || before.iter().any(same) {
            cx.notify();
            return;
        }
        match self.store.replace_pointer(&editing.pointer, &text, "user") {
            Ok(old) => {
                self.reload(cx);
                self.ask_about_links(&editing.pointer);
                let text = "Replaced. The old one is under Earlier.";
                self.toast(text, Some(Undo::Replaced(old)), cx);
            }
            Err(e) => {
                if let Some(open) = &mut self.pages.open {
                    open.editing = Some(editing);
                }
                self.toast(format!("{e:#}"), None, cx);
            }
        }
    }

    /// Saves the pointer being edited; an emptied one is removed.
    pub(super) fn commit_pointer(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &mut self.pages.open else {
            return;
        };
        let Some(editing) = open.editing.take() else {
            return;
        };
        let id = open.id.clone();
        let text = editing.input.read(cx).content.trim().to_string();
        let before = self.pointers_of(&id);
        let mut after = before.clone();
        after.retain(|p| p.id != editing.pointer || !text.is_empty());
        if let Some(p) = after.iter_mut().find(|p| p.id == editing.pointer) {
            p.text = text;
        }
        if after != before {
            let result = self.store.save_pointers(&id, &after);
            if self.applied(result, cx) {
                self.ask_about_links(&editing.pointer);
            } else if let Some(open) = &mut self.pages.open
                && open.id == id
            {
                // Keep what was typed.
                open.editing = Some(editing);
            }
        }
        cx.notify();
    }

    fn indent_pointer(&mut self, indent: bool, cx: &mut Context<Self>) {
        let Some(open) = &self.pages.open else {
            return;
        };
        let Some(editing) = &open.editing else {
            return;
        };
        let (id, pointer) = (open.id.clone(), editing.pointer.clone());
        let mut pointers = self.pointers_of(&id);
        for p in pointers.iter_mut().filter(|p| p.id == pointer) {
            p.indent = indent;
        }
        let result = self.store.save_pointers(&id, &pointers);
        self.applied(result, cx);
    }

    fn add_pointer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.pages.open else {
            return;
        };
        let (id, input) = (open.id.clone(), open.pointer.clone());
        let text = input.read(cx).content.trim().to_string();
        if text.is_empty() {
            return;
        }
        let mut pointers = self.pointers_of(&id);
        pointers.push(Pointer {
            id: String::new(),
            text,
            ..Default::default()
        });
        let result = self.store.save_pointers(&id, &pointers);
        if self.applied(result, cx) {
            input.update(cx, |i, cx| i.set("", window, cx));
            if let Some(new) = self.pointers_of(&id).last() {
                self.ask_about_links(&new.id);
            }
        }
    }

    // ── dates ──

    fn edit_when(&mut self, target: When, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.current_page() else {
            return;
        };
        let mut dates = page.key_dates.iter();
        let (name, span) = match &target {
            When::Page => (None, page.span.clone()),
            When::NewKeyDate => (Some(String::new()), None),
            When::KeyDate(id) => match dates.find(|k| k.id == *id) {
                Some(k) => (Some(k.label.clone()), Some(k.span.clone())),
                None => return,
            },
        };
        let draft = WhenDraft::new(name.as_deref(), span.as_ref(), window, cx);
        if let Some(open) = &mut self.pages.open {
            open.when = Some((target, draft));
        }
        cx.notify();
    }

    pub(super) fn when_draft(&mut self) -> Option<&mut WhenDraft> {
        if let Some(Dialog::NewPage(new)) = &mut self.dialog {
            return new.when.as_mut();
        }
        let when = self.pages.open.as_mut()?.when.as_mut();
        when.map(|(_, draft)| draft)
    }

    pub(super) fn close_when(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.pages.open {
            open.when = None;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn save_when(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.pages.open else {
            return;
        };
        let Some((target, draft)) = &mut open.when else {
            return;
        };
        let Some((span, name)) = draft.read(cx) else {
            cx.notify();
            return;
        };
        let id = &open.id;
        let result = match target {
            When::Page => {
                let edit = EntityEdit {
                    span: Some(Some(span)),
                    ..Default::default()
                };
                self.store.update_entity(id, &edit)
            }
            When::NewKeyDate => self.store.add_key_date(id, &name, &span).map(|_| ()),
            When::KeyDate(date) => self.store.update_key_date(id, date, &name, &span),
        };
        if self.applied(result, cx) {
            self.close_when(window, cx);
        }
    }

    pub(super) fn clear_when(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.pages.open else {
            return;
        };
        let result = match &open.when {
            Some((When::Page, _)) => {
                let edit = EntityEdit {
                    span: Some(None),
                    ..Default::default()
                };
                self.store.update_entity(&open.id, &edit)
            }
            Some((When::KeyDate(date), _)) => self.store.remove_key_date(date),
            _ => return,
        };
        if self.applied(result, cx) {
            self.close_when(window, cx);
        }
    }

    fn key_dates(
        &self,
        open: &OpenPage,
        e: &ContextEntity,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = Theme::get(cx);
        let adding = open.when.as_ref().filter(|(w, _)| *w == When::NewKeyDate);
        let start =
            cx.listener(|s, _: &ClickEvent, window, cx| s.edit_when(When::NewKeyDate, window, cx));
        if e.key_dates.is_empty() && adding.is_none() {
            let label = "Add a key date: a meet, exam, or deadline inside this";
            return div()
                .flex()
                .child(add_row("add-key-date", "calendar-plus", label, t).on_click(start));
        }
        let today = Local::now().date_naive();
        let is_past = |k: &&KeyDate| days_until(today, k.span.start) < 0;
        let (earlier, ahead): (Vec<_>, Vec<_>) = e.key_dates.iter().partition(is_past);
        let count = earlier.len();
        let toggle = (count > 0).then(|| {
            past_toggle("earlier", "Earlier", count, open.show_earlier, t)
                .ml(dp(-8.))
                .on_click(cx.listener(|s, _, _, cx| {
                    if let Some(open) = &mut s.pages.open {
                        open.show_earlier = !open.show_earlier;
                    }
                    cx.notify();
                }))
        });
        let shown = earlier
            .into_iter()
            .filter(|_| open.show_earlier)
            .chain(ahead);
        let rows =
            shown.map(|k| {
                let target = When::KeyDate(k.id.clone());
                match &open.when {
                    Some((w, draft)) if *w == target => {
                        self.when_editor(draft, true, window, cx).into_any_element()
                    }
                    _ => {
                        let mut when = k.span.label(today);
                        if let Some(distance) = k.span.distance(today) {
                            when += &format!(" · {distance}");
                        }
                        let past = k.span.start < today;
                        pressable(
                            SharedString::from(k.id.clone()),
                            format!("{}, {when}", k.label).into(),
                            t,
                        )
                        .flex()
                        .items_center()
                        .gap(dp(10.))
                        .mx(dp(-8.))
                        .px(dp(8.))
                        .py(dp(6.))
                        .rounded(RADIUS_S)
                        .text_color(if past { t.ink_3 } else { t.ink })
                        .hover(|s| s.bg(t.hover))
                        .child(icon("calendar-clock", 15., t.ink_3))
                        .child(div().flex_1().min_w_0().child(k.label.clone()))
                        .child(date_note(when, t))
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.edit_when(target.clone(), window, cx)
                        }))
                        .into_any_element()
                    }
                }
            });
        let rows: Vec<_> = rows.collect();
        let add = adding.is_none().then(|| {
            pressable("new-key-date", "Add a key date".into(), t)
                .flex()
                .items_center()
                .gap(dp(5.))
                .text_color(t.accent_ink)
                .child(icon("calendar-plus", 14., t.accent_ink))
                .child("Add")
                .on_click(start)
        });
        div()
            .child(section_title("Key dates", t).children(add))
            .children(toggle)
            .children(rows)
            .children(adding.map(|(_, draft)| self.when_editor(draft, false, window, cx)))
    }

    // ── tasks and links ──

    fn tasks_of(&self, e: &ContextEntity) -> Vec<&Item> {
        let mine = |i: &&Item| i.entities.contains(&e.id);
        let mut tasks: Vec<_> = self.data.items.iter().filter(mine).collect();
        tasks.retain(|i| i.status == "open" || i.status == "done");
        tasks.sort_by_key(|i| i.created);
        tasks
    }

    fn page_tasks(
        &self,
        open: &OpenPage,
        e: &ContextEntity,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let tasks = self.tasks_of(e);
        if tasks.is_empty() && !open.adding_task {
            let label = match e.kind {
                EntityKind::Thread => "Add a task for this",
                EntityKind::Person => "Add a task with them",
            };
            return Some(
                div()
                    .flex()
                    .child(
                        add_row("add-page-task", "plus", label, t).on_click(cx.listener(
                            |s, _, window, cx| {
                                if let Some(open) = &mut s.pages.open {
                                    open.adding_task = true;
                                    window.focus(&open.task.focus_handle(cx), cx);
                                }
                                cx.notify();
                            },
                        )),
                    ),
            );
        }
        let today = Local::now().date_naive();
        let rows = tasks.into_iter().map(|item| {
            let done = item.status == "done";
            let id = item.id.clone();
            let goal = item.kind == "goal";
            let due = item.due.filter(|_| !goal).map(|at| {
                let at = format::local(at);
                let span = Span {
                    time: Some(at.format("%H:%M").to_string()),
                    ..Span::day(at.date_naive())
                };
                span.label(today)
            });
            let due = due.or(goal.then(|| match item.frequency {
                1 => "once a week".into(),
                n => format!("{n} times a week"),
            }));
            let check = SharedString::from(format!("done-{id}"));
            // Recurring work isn't ticked off; its sessions are logged on Today and Week.
            let check = if goal {
                div()
                    .size(dp(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("repeat", 15., t.ink_3))
                    .into_any_element()
            } else {
                check_box(check, format!("Complete {}", item.title), done, t)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let action = if done { Action::Restore } else { Action::Done };
                        let result = s.store.action(&id, action);
                        s.applied(result, cx);
                    }))
                    .into_any_element()
            };
            div()
                .flex()
                .items_center()
                .gap(dp(12.))
                .py(dp(7.))
                .child(check)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(dp(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .when(done, |d| {
                            d.text_color(t.ink_3)
                                .line_through()
                                .text_decoration_color(t.ink_4)
                        })
                        .child(item.title.clone()),
                )
                .children(due.map(|due| date_note(due, t)))
        });
        let rows: Vec<_> = rows.collect();
        let new = div()
            .flex()
            .items_center()
            .gap(dp(12.))
            .py(dp(7.))
            .text_size(dp(15.))
            .child(
                check_mark(false, 20., t)
                    .border_dashed()
                    .bg(transparent_black()),
            )
            .child(div().flex_1().min_w_0().child(open.task.clone()))
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => s.add_page_task(window, cx),
                    "escape" => {
                        if let Some(open) = &mut s.pages.open {
                            open.adding_task = false;
                            open.task.update(cx, |i, cx| i.set("", window, cx));
                        }
                        window.focus(&s.focus, cx);
                        cx.notify();
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }));
        Some(
            div()
                .child(section_title("Tasks", t))
                .children(rows)
                .child(new),
        )
    }

    fn add_page_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(open), Some(page)) = (&self.pages.open, self.current_page()) else {
            return;
        };
        let input = open.task.clone();
        let title = input.read(cx).content.trim().to_string();
        if title.is_empty() {
            return;
        }
        let item = Item {
            title,
            role: page.roles.first().copied(),
            entities: vec![page.id.clone()],
            ..Item::default()
        };
        let result = self.store.save(&item, "").map(|_| ());
        if self.applied(result, cx) {
            self.ai.refresh_notes_soon();
            input.update(cx, |i, cx| i.set("", window, cx));
        }
    }

    fn backlinks(&self, e: &ContextEntity, t: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let others = self.data.entities.iter().filter(|o| o.id != e.id);
        let rows: Vec<_> = others
            .filter(|o| o.links_to(&e.id))
            .map(|o| {
                let id = o.id.clone();
                let roles = o.roles.iter().filter_map(|r| self.role(Some(*r)));
                let roles: Vec<_> = roles.map(|(r, _)| r.name.as_str()).collect();
                let link = SharedString::from(format!("from-{id}"));
                div()
                    .flex()
                    .items_center()
                    .gap(dp(10.))
                    .py(dp(6.))
                    .child(icon(mark(o.kind), 15., t.ink_3))
                    .child(
                        div().flex_1().min_w_0().flex().child(
                            text_link(link, o.title.clone(), t)
                                .text_color(t.ink)
                                .on_click(cx.listener(move |s, _, window, cx| {
                                    s.open_thread(&id, window, cx)
                                })),
                        ),
                    )
                    .child(date_note(roles.join(", "), t))
            })
            .collect();
        let title = match e.kind {
            EntityKind::Person => "Appears in",
            EntityKind::Thread => "Mentioned in",
        };
        (!rows.is_empty()).then(|| div().child(section_title(title, t)).children(rows))
    }
}

/// The icon that stands for a thread or a person.
pub(super) fn mark(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Person => "user-round",
        EntityKind::Thread => "waypoints",
    }
}

fn date_note(text: String, t: Theme) -> Div {
    div()
        .flex_none()
        .text_size(dp(12.))
        .font_weight(FontWeight::NORMAL)
        .text_color(t.ink_3)
        .child(text)
}

fn past_toggle(
    id: impl Into<ElementId>,
    label: &str,
    count: usize,
    open: bool,
    t: Theme,
) -> Stateful<Div> {
    let label = format!("{label} · {count}");
    let chevron = if open {
        "chevron-down"
    } else {
        "chevron-right"
    };
    pressable(id, label.clone().into(), t)
        .aria_expanded(open)
        .flex()
        .items_center()
        .gap(dp(6.))
        .h(dp(28.))
        .mt(dp(2.))
        .px(dp(8.))
        .rounded(RADIUS_S)
        .text_size(dp(12.5))
        .text_color(t.ink_3)
        .hover(|s| s.bg(t.ink.opacity(0.05)).text_color(t.ink_2))
        .child(icon(chevron, 14., t.ink_3))
        .child(label)
}

fn add_row(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    t: Theme,
) -> Stateful<Div> {
    pressable(id, label.into(), t)
        .flex()
        .min_w_0()
        .items_center()
        .gap(dp(7.))
        .mt(dp(14.))
        .text_size(dp(13.5))
        .text_color(t.ink_3)
        .hover(|s| s.text_color(t.accent_ink))
        .child(icon(icon_name, 14., t.ink_3))
        .child(div().flex_1().min_w_0().child(label))
}
