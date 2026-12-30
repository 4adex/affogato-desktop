mod ai;
mod around;
mod context;
mod draft;
mod frame;
mod glass;
mod inbox;
mod review;
mod role_context;
mod settings;
mod today;
mod week;
mod welcome;
mod when;
mod widgets;

pub use widgets::Theme;

use crate::input::TextInput;
use affogato_gpui::{
    scheduler::{self, PlanInput, PlanItem},
    store::{Action, Item, Role, Snapshot, Store},
    theme::{ThemeId, role_color},
};
use anyhow::Result;
use chrono::Local;
use context::ContextPage;
use draft::Draft;
use gpui::{prelude::*, *};
use review::Dialog;
use role_context::RoleContextDraft;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use welcome::Welcome;
use widgets::*;

actions!(
    affogato,
    [FocusNext, FocusPrevious, IndentPointer, OutdentPointer]
);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Today,
    Inbox,
    Week,
    Context,
    Settings,
}

/// Which task form a control belongs to.
#[derive(Clone, Debug, PartialEq)]
enum Form {
    Quick,
    Edit(String),
    NewGoal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Role,
    Kind,
    Due,
    Effort,
    /// The threads and people it is about; several can be ticked.
    Pages,
}

/// The one popover that can be open at a time.
#[derive(Clone, Debug, PartialEq)]
enum Menu {
    Snooze(String),
    More(String),
    Log(String),
    Goal(String),
    Field(Form, Field),
    WeekStart,
    NewPageRole,
    WelcomeRole,
}

struct Toast {
    id: usize,
    text: SharedString,
    undo: Option<Undo>,
}

/// What a toast's Undo takes back.
#[derive(Clone)]
enum Undo {
    /// A task to take off the board again.
    Added(String),
    /// An item to reopen.
    Item(String),
    /// A task made recurring or the other way: the original with its status, and what
    /// it became.
    Conversion {
        original: String,
        status: String,
        made: String,
    },
    /// A pointer whose old text was kept, by its history entry.
    Replaced(String),
    /// An accepted note: the tasks it made, and the batch of changes to Context.
    Capture { batch: String, tasks: Vec<String> },
}

/// A row that was acted on: checked for a beat, then folding away.
#[derive(Clone, Copy, PartialEq)]
enum Leaving {
    Checked,
    Folding,
}

pub struct AppView {
    store: Store,
    data: Snapshot,
    board: Vec<PlanItem>,
    /// Ids that answer "What now?", most urgent first.
    picks: Vec<String>,
    theme: ThemeId,
    text_size: usize,
    glass: glass::Glass,
    /// The header is pressed, and moves the window once the pointer moves.
    dragging: bool,
    work_hours: f64,
    week_starts_on: u32,

    page: Page,
    role_filter: Option<i64>,
    /// Where Back in Context's sidebar goes.
    back: (Page, Option<i64>),
    window_minutes: Option<i64>,
    focus: FocusHandle,

    menu: Option<Menu>,
    menu_index: usize,
    /// Lets a click on an open menu's trigger close it instead of reopening it.
    dismissed: Option<(Menu, Instant)>,
    log_minutes: Entity<TextInput>,
    due_date: Entity<TextInput>,
    due_time: Entity<TextInput>,
    due_error: Option<String>,

    quick: Draft,
    quick_open: bool,
    edits: HashMap<String, Draft>,
    leaving: HashMap<String, Leaving>,

    new_goal: Option<Draft>,
    logging: HashMap<String, Entity<TextInput>>,

    new_role: Entity<TextInput>,
    role_names: HashMap<i64, (Entity<TextInput>, Subscription)>,
    hours_input: Entity<TextInput>,
    week_start_choice: u32,

    ai: ai::Ai,
    morning_input: Entity<TextInput>,
    tone_input: Entity<TextInput>,
    role_context: Option<RoleContextDraft>,
    pages: ContextPage,
    around_collapsed: bool,
    /// Reviews put off with Later.
    later: HashSet<String>,
    dialog: Option<Dialog>,
    dialog_focus: FocusHandle,
    /// What had focus before the dialog opened.
    dialog_return: Option<FocusHandle>,

    /// First-run setup, shown instead of the app.
    welcome: Option<Welcome>,

    toasts: Vec<Toast>,
    toast_seq: usize,
    /// Closing the window leaves the app in the top bar.
    pub keep_running: bool,
    _window: Vec<Subscription>,
}

fn text_input(
    value: &str,
    placeholder: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextInput> {
    let input = cx.new(|cx| TextInput::new(placeholder, cx));
    input.update(cx, |i, cx| i.set(value, window, cx));
    input
}

fn number(input: &Entity<TextInput>, what: &str, cx: &App) -> Result<i64> {
    input
        .read(cx)
        .content
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("Enter a whole number for {what}."))
}

fn is_typing(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|c| c.contains("TextInput"))
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrevious, None),
        KeyBinding::new("tab", IndentPointer, Some("Pointer > TextInput")),
        KeyBinding::new("shift-tab", OutdentPointer, Some("Pointer > TextInput")),
    ]);
}

impl AppView {
    pub fn new(store: Store, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pref = |key: &str| store.pref(key).ok().flatten();
        let theme = ThemeId::from_name(&pref("theme").unwrap_or_default());
        let work_hours = pref("work_hours")
            .and_then(|v| v.parse().ok())
            .unwrap_or(6.0);
        let week_starts_on = pref("week_starts_on")
            .and_then(|v| v.parse().ok())
            .filter(|d| (1..=7).contains(d))
            .unwrap_or(1);
        let text_size = TEXT_SIZES
            .iter()
            .position(|(name, _)| Some(*name) == pref("text_size").as_deref())
            .unwrap_or(1);
        Theme::apply(theme, window, cx);
        let focus = cx.focus_handle();

        let around_collapsed = pref("around_collapsed").as_deref() == Some("1");
        let ai = ai::Ai::load(&store, window, cx);

        let mut view = Self {
            data: Snapshot::default(),
            board: vec![],
            picks: vec![],
            theme,
            text_size,
            glass: Default::default(),
            dragging: false,
            work_hours,
            week_starts_on,
            page: Page::Today,
            role_filter: None,
            back: (Page::Today, None),
            window_minutes: None,
            focus,
            menu: None,
            menu_index: 0,
            dismissed: None,
            log_minutes: text_input("", "", window, cx),
            due_date: text_input("", "YYYY-MM-DD", window, cx),
            due_time: text_input("", "HH:MM", window, cx),
            due_error: None,
            quick: Draft::quick(None, ai.ready(), window, cx),
            quick_open: false,
            edits: HashMap::new(),
            leaving: HashMap::new(),
            new_goal: None,
            logging: HashMap::new(),
            new_role: text_input("", "Add a role, e.g. Intern", window, cx),
            role_names: HashMap::new(),
            hours_input: text_input(&work_hours.to_string(), "6", window, cx),
            week_start_choice: week_starts_on,
            morning_input: text_input(&ai.morning, "07:30", window, cx),
            tone_input: role_context::text_area(
                &ai.tone,
                "Short and direct. Remind me gently about reading, I tend to skip it.",
                3,
                window,
                cx,
            ),
            ai,
            role_context: None,
            pages: ContextPage::new(window, cx),
            around_collapsed,
            later: HashSet::new(),
            dialog: None,
            dialog_focus: cx.focus_handle(),
            dialog_return: None,
            welcome: Welcome::wanted(&store).then(|| Welcome::new(window, cx)),
            toasts: vec![],
            toast_seq: 0,
            keep_running: store.keeps_running(),
            _window: vec![],
            store,
        };
        if let Err(e) = view.recover_captures() {
            view.toast(format!("Couldn't bring back a note: {e:#}"), None, cx);
        }
        view.reload(cx);
        view.attach(window, cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                let refreshed = this.update(cx, |view, cx| {
                    // Leave a folding row alone; its own timer reloads right after.
                    if view.leaving.is_empty() {
                        view.reload(cx);
                    }
                    view.run_due_work(cx);
                });
                if refreshed.is_err() {
                    break;
                }
            }
        })
        .detach();
        view
    }

    /// Moves into a window: the first one, or a new one after the last was closed.
    pub fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.set_rem_size(px(16. * TEXT_SIZES[self.text_size].1));
        Theme::apply(self.theme, window, cx);
        self._window = vec![
            cx.observe_window_appearance(window, |view, window, cx| {
                Theme::apply(view.theme, window, cx);
                view.retone_glass(window, cx);
                view.refresh_glass(window, cx);
            }),
            // The sidebar shows the wallpaper behind it, so it follows the window.
            cx.observe_window_bounds(window, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |view, window, cx| {
                view.refresh_glass(window, cx);
                cx.notify();
            }),
        ];
        // These watch for focus leaving them, in the window they were made in.
        self.commit_pointer(cx);
        self.role_names.clear();
        self.menu = None;
        self.dragging = false;
        let focus = match self.dialog {
            Some(_) => &self.dialog_focus,
            None => &self.focus,
        };
        window.focus(focus, cx);
        self.refresh_glass(window, cx);
        cx.notify();
    }

    /// Opens Today ready to type a task.
    pub fn start_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.welcome.is_some() || self.dialog.is_some() {
            return;
        }
        self.go(Page::Today, None, window, cx);
        self.quick_open = true;
        window.focus(&self.quick.title.focus_handle(cx), cx);
        cx.notify();
    }

    // ── data ──

    fn reload(&mut self, cx: &mut Context<Self>) {
        match self.store.snapshot() {
            Ok(data) => self.data = data,
            Err(e) => self.toast(format!("Couldn't refresh: {e:#}"), None, cx),
        }
        self.rank();
        let top = self.board.iter().take(3).map(|p| p.item.title.clone());
        crate::shell::show_top(top.collect(), cx);
        cx.notify();
    }

    /// Picks up tasks added from the command line.
    pub fn show_added(&mut self, cx: &mut Context<Self>) {
        let known: HashSet<_> = self.data.items.iter().map(|i| i.id.clone()).collect();
        self.reload(cx);
        let new = self.data.items.iter().filter(|i| !known.contains(&i.id));
        let new: Vec<_> = new.map(|i| (i.id.clone(), i.title.clone())).collect();
        for (id, title) in new {
            self.ai.refresh_notes_soon();
            self.toast(format!("Added “{title}”"), Some(Undo::Added(id)), cx);
        }
    }

    fn rank(&mut self) {
        let Snapshot {
            roles,
            items,
            sessions,
            skipped,
            entities,
            ..
        } = &self.data;
        let input = PlanInput {
            now: Local::now(),
            week_starts_on: self.week_starts_on,
            work_hours_per_day: self.work_hours,
            roles,
            items,
            sessions,
            skipped,
            last_activity: scheduler::last_activity(roles, items, sessions),
            threads: scheduler::thread_dates(entities, &Local),
        };
        let mut plan = scheduler::build_plan(&input, scheduler::WHAT_NOW_LIMIT);
        self.picks = match self.window_minutes {
            Some(m) => scheduler::what_now(&plan, m)
                .into_iter()
                .map(|p| p.item.id)
                .collect(),
            None => vec![],
        };
        plan.truncate(scheduler::BOARD_LIMIT);
        self.board = plan;
    }

    /// Reloads after a change, or says what went wrong. Returns whether it worked.
    fn applied(&mut self, result: Result<()>, cx: &mut Context<Self>) -> bool {
        match result {
            Ok(()) => {
                self.reload(cx);
                true
            }
            Err(e) => {
                self.toast(format!("{e:#}"), None, cx);
                false
            }
        }
    }

    /// The change is saved straight away; the row then checks and folds before the
    /// board re-ranks.
    fn leave(
        &mut self,
        id: &str,
        result: Result<()>,
        toast: String,
        can_undo: bool,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = result {
            self.toast(format!("{e:#}"), None, cx);
            return;
        }
        self.toast(toast, can_undo.then(|| Undo::Item(id.to_owned())), cx);
        self.edits.remove(id);
        self.leaving.insert(id.to_owned(), Leaving::Checked);
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(520))
                .await;
            this.update(cx, |view, cx| {
                if let Some(phase) = view.leaving.get_mut(&id) {
                    *phase = Leaving::Folding;
                    cx.notify();
                }
            })
            .ok();
            cx.background_executor()
                .timer(Duration::from_millis(320))
                .await;
            this.update(cx, |view, cx| {
                if view.leaving.remove(&id).is_some() {
                    view.reload(cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn role(&self, id: Option<i64>) -> Option<(&Role, Hsla)> {
        let index = self.data.roles.iter().position(|r| Some(r.id) == id)?;
        let role = &self.data.roles[index];
        Some((role, color(role_color(role.color.as_deref(), index).1)))
    }

    // ── toasts ──

    fn toast(&mut self, text: impl Into<SharedString>, undo: Option<Undo>, cx: &mut Context<Self>) {
        self.toast_seq += 1;
        let id = self.toast_seq;
        self.toasts.push(Toast {
            id,
            text: text.into(),
            undo,
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            this.update(cx, |view, cx| {
                view.toasts.retain(|t| t.id != id);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn render_toasts(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let toasts = self.toasts.iter().map(|toast| {
            let id = toast.id;
            let undo = toast.undo.clone().map(|undo| {
                div()
                    .id(("undo", id))
                    .role(gpui::Role::Button)
                    .aria_label("Undo")
                    .tab_index(0)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .h(dp(30.))
                    .px(dp(12.))
                    .rounded(dp(15.))
                    .bg(t.surface.opacity(0.16))
                    .hover(|s| s.bg(t.surface.opacity(0.26)))
                    .text_size(dp(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Undo")
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.toasts.retain(|t| t.id != id);
                        let result = match &undo {
                            Undo::Item(item) => {
                                s.leaving.remove(item);
                                s.store.action(item, Action::Restore)
                            }
                            Undo::Conversion {
                                original,
                                status,
                                made,
                            } => {
                                s.edits.remove(made);
                                s.store.undo_conversion(original, made, status)
                            }
                            Undo::Added(id) => s.store.action(id, Action::Dismiss),
                            Undo::Replaced(old) => s.store.undo_replace(old),
                            Undo::Capture { batch, tasks } => s.store.undo_capture(batch, tasks),
                        };
                        s.applied(result, cx);
                    }))
            });
            div()
                .occlude()
                .flex()
                .items_center()
                .gap(dp(14.))
                .min_h(dp(42.))
                .max_w(dp(560.))
                .py(dp(6.))
                .pl(dp(16.))
                .pr(dp(if undo.is_some() { 8. } else { 16. }))
                .rounded(dp(21.))
                .bg(t.ink)
                .text_color(t.surface)
                .text_size(dp(13.5))
                .font_weight(FontWeight::MEDIUM)
                .shadow(t.shadow_pop())
                .child(div().min_w_0().child(toast.text.clone()))
                .children(undo)
        });
        div()
            .absolute()
            .bottom(dp(24.))
            .left_0()
            .right_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(dp(8.))
            .children(toasts)
    }

    // ── menus ──

    fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        let just_closed = self
            .dismissed
            .take()
            .is_some_and(|(m, at)| m == menu && at.elapsed() < Duration::from_millis(500));
        if just_closed || self.menu.as_ref() == Some(&menu) {
            self.menu = None;
        } else {
            self.menu_index = self
                .options(&menu)
                .iter()
                .position(|(_, selected)| *selected)
                .unwrap_or(0);
            self.menu = Some(menu);
        }
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
    }

    /// Wraps a menu card so a press anywhere else closes it.
    fn dismissable(&self, card: Div, cx: &mut Context<Self>) -> Div {
        card.on_mouse_down_out(cx.listener(|s, _, _, cx| {
            s.dismissed = s.menu.take().map(|m| (m, Instant::now()));
            cx.notify();
        }))
    }

    /// Choices of a list menu, and which one is current. Empty for other menus.
    fn options(&self, menu: &Menu) -> Vec<(String, bool)> {
        match menu {
            Menu::Field(form, Field::Pages) => self.page_options(form),
            Menu::Field(form, field) => self
                .draft(form)
                .map(|d| d.options(*field, &self.data.roles))
                .unwrap_or_default(),
            Menu::WeekStart => settings::WEEK_STARTS
                .iter()
                .map(|(day, name)| (name.to_string(), *day == self.week_start_choice))
                .collect(),
            Menu::NewPageRole => self.new_page_roles(),
            Menu::WelcomeRole => self.welcome_roles(),
            _ => vec![],
        }
    }

    fn choose(&mut self, menu: &Menu, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        match menu {
            Menu::Field(form, Field::Pages) => {
                // Stays open: a task can have several.
                self.menu_index = index;
                self.toggle_page(form, index);
                cx.notify();
                return;
            }
            Menu::Field(form, field) => {
                let roles: Vec<_> = self.data.roles.iter().map(|r| r.id).collect();
                if let Some(draft) = self.draft_mut(form) {
                    draft.choose(*field, index, &roles, window, cx);
                }
            }
            Menu::WeekStart => self.week_start_choice = settings::WEEK_STARTS[index].0,
            Menu::NewPageRole => self.choose_new_page_role(index),
            Menu::WelcomeRole => self.choose_welcome_role(index),
            _ => {}
        }
        self.close_menu(cx);
    }

    fn choice_menu(&self, menu: Menu, t: Theme, cx: &mut Context<Self>) -> Div {
        let options = self.options(&menu);
        let rows = options
            .into_iter()
            .enumerate()
            .map(|(i, (label, selected))| {
                let menu = menu.clone();
                let ink = if selected { t.accent_ink } else { t.ink_2 };
                div()
                    .id(("choice", i))
                    .role(gpui::Role::ListBoxOption)
                    .aria_label(label.clone())
                    .aria_selected(selected)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(dp(16.))
                    .px(dp(10.))
                    .py(dp(8.))
                    .rounded(RADIUS_S)
                    .text_size(dp(13.))
                    .text_color(ink)
                    .when(i == self.menu_index, |d| d.bg(t.hover))
                    .when(selected, |d| d.bg(t.accent_soft))
                    .hover(move |s| s.bg(t.hover).text_color(t.ink))
                    .child(label)
                    .children(selected.then(|| icon("check", 14., ink)))
                    .on_click(cx.listener(move |s, _, window, cx| s.choose(&menu, i, window, cx)))
            });
        let list = div()
            .id("choices")
            .flex()
            .flex_col()
            .max_h(dp(280.))
            .overflow_y_scroll()
            .children(rows);
        self.dismissable(menu_card(t).border_color(t.line_strong).child(list), cx)
    }

    // ── keyboard ──

    /// Runs before the focused control, so an open menu gets the keys first.
    fn menu_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.clone() else {
            return;
        };
        let count = self.options(&menu).len();
        match event.keystroke.key.as_str() {
            "escape" => self.close_menu(cx),
            "enter" if count > 0 => self.choose(&menu, self.menu_index, window, cx),
            "enter" if is_typing(window) => match menu {
                Menu::Log(id) => self.log_from_board(&id, cx),
                Menu::Field(form, Field::Due) => self.apply_due(&form, cx),
                _ => return,
            },
            "down" if count > 0 => self.menu_index = (self.menu_index + 1) % count,
            "up" if count > 0 => self.menu_index = (self.menu_index + count - 1) % count,
            "home" if count > 0 => self.menu_index = 0,
            "end" if count > 0 => self.menu_index = count - 1,
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn page_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        match keys.key.as_str() {
            "n" if self.page == Page::Today
                && self.welcome.is_none()
                && !is_typing(window)
                && !keys.modifiers.control
                && !keys.modifiers.platform
                && !keys.modifiers.alt =>
            {
                self.quick_open = true;
                window.focus(&self.quick.title.focus_handle(cx), cx);
                // Otherwise the "n" itself would land in the field.
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }
            "escape" => {
                window.focus(&self.focus, cx);
                cx.notify();
            }
            _ => {}
        }
    }

    // ── shell ──

    fn go(&mut self, page: Page, role: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_pointer(cx);
        if page == Page::Context && self.page != page {
            self.back = (self.page, self.role_filter);
        }
        self.page = page;
        self.menu = None;
        self.pages.selected = None;
        if self.role_filter != role {
            self.role_filter = role;
            self.quick.item.role = role;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn sidebar(&self, t: Theme, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let brand = self
            .drag_area(div(), cx)
            .flex()
            .flex_none()
            .items_center()
            .gap(dp(9.))
            .pt(dp(4.))
            .px(dp(10.))
            .pb(dp(20.))
            .text_size(dp(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(brand_mark(t))
            .child(div().flex_1().child("Affogato"))
            .children(self.window_buttons(true, t, window, cx));
        let shell = div()
            .id("sidebar")
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .gap(dp(2.))
            .w(dp(244.))
            .m(px(8.))
            .pt(dp(14.))
            .px(dp(12.))
            .pb(dp(14.))
            .child(self.glass_layers(px(12.), t))
            .child(brand);
        if self.page == Page::Context {
            self.context_nav(shell, t, window, cx)
        } else {
            self.main_nav(shell, t, cx)
        }
    }

    /// Context's own list takes over the sidebar, with a way back.
    fn context_nav(
        &self,
        shell: Stateful<Div>,
        t: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (page, role) = self.back;
        // A role removed since then can't be returned to.
        let role = role.filter(|id| self.role(Some(*id)).is_some());
        let name = match (page, self.role(role)) {
            (_, Some((role, _))) => role.name.clone(),
            (page, None) => format!("{page:?}"),
        };
        let back = pressable("back", format!("Back to {name}").into(), t)
            .flex()
            .flex_none()
            .items_center()
            .gap(dp(6.))
            .h(dp(32.))
            .px(dp(6.))
            .mb(dp(10.))
            .rounded(RADIUS_S)
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.ink_2)
            .hover(|s| s.bg(t.ink.opacity(0.05)).text_color(t.ink))
            .child(icon("chevron-left", 17., t.ink_3))
            .child("Back")
            .on_click(cx.listener(move |s, _, window, cx| s.go(page, role, window, cx)));
        shell.child(back).child(
            // Room at the sides, so focus rings aren't cut off.
            scroller("context-list")
                .mx(dp(-6.))
                .px(dp(6.))
                .child(self.context_list(window, cx)),
        )
    }

    fn main_nav(&self, shell: Stateful<Div>, t: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        // See-through, so the glass shows under the current page too.
        let (hover, press) = (t.ink.opacity(0.05), t.ink.opacity(0.09));
        let link = |id: SharedString,
                    mark: AnyElement,
                    label: SharedString,
                    count: Option<usize>,
                    current: bool| {
            div()
                .id(id)
                .role(gpui::Role::Link)
                .aria_label(label.clone())
                .aria_selected(current)
                .tab_index(0)
                .cursor_pointer()
                .flex()
                .flex_none()
                .items_center()
                .gap(dp(10.))
                .h(dp(32.))
                .px(dp(10.))
                .rounded(RADIUS_S)
                .font_weight(FontWeight::MEDIUM)
                .text_color(if current { t.ink } else { t.ink_2 })
                .when(current, |d| d.bg(press))
                .when(!current, |d| {
                    d.hover(move |s| s.bg(hover).text_color(t.ink))
                })
                .focus_visible(|s| s.border_1().border_color(t.accent))
                .child(mark)
                .child(div().flex_1().min_w_0().truncate().child(label))
                .children(count.map(|n| {
                    div()
                        .text_size(dp(12.))
                        .text_color(t.ink_3)
                        .child(n.to_string())
                }))
        };
        let page =
            |page: Page, name: &'static str, icon_name: &'static str, cx: &mut Context<Self>| {
                let current = self.page == page && self.role_filter.is_none();
                let mark = icon(icon_name, 17., if current { t.accent } else { t.ink_3 });
                let count = match page {
                    Page::Today => Some(self.board.len()),
                    Page::Inbox => Some(self.data.merges.len()).filter(|n| *n > 0),
                    _ => None,
                };
                link(
                    name.into(),
                    mark.into_any_element(),
                    name.into(),
                    count,
                    current,
                )
                .on_click(cx.listener(move |s, _, window, cx| s.go(page, None, window, cx)))
            };
        let roles: Vec<_> = self
            .data
            .roles
            .iter()
            .map(|r| {
                let id = r.id;
                let mark = div()
                    .mx(dp(4.))
                    .child(dot(9., self.role(Some(id)).unwrap().1));
                let count = self
                    .board
                    .iter()
                    .filter(|i| i.item.role == Some(id))
                    .count();
                link(
                    format!("nav-role-{id}").into(),
                    mark.into_any_element(),
                    r.name.clone().into(),
                    (count > 0).then_some(count),
                    self.role_filter == Some(id),
                )
                .on_click(
                    cx.listener(move |s, _, window, cx| s.go(Page::Today, Some(id), window, cx)),
                )
            })
            .collect();
        shell
            .child(page(Page::Today, "Today", "sun", cx))
            .child(page(Page::Inbox, "Inbox", "inbox", cx))
            .child(page(Page::Week, "Week", "calendar-range", cx))
            .child(page(Page::Context, "Context", "waypoints", cx))
            .children((!roles.is_empty()).then(|| {
                div()
                    .mt(dp(22.))
                    .mx(dp(10.))
                    .mb(dp(6.))
                    .text_size(dp(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink_3)
                    .child("Roles")
            }))
            .child(
                div()
                    .id("nav-roles")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(dp(2.))
                    .overflow_y_scroll()
                    .children(roles),
            )
            .child(page(Page::Settings, "Settings", "settings-2", cx))
    }

    /// Whether the app is at least this wide, in the design's pixels.
    fn fits(&self, width: f32, window: &Window) -> bool {
        frame::inner_width(window) >= window.rem_size() * (width / 16.)
    }

    fn header(&self, t: Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        self.drag_area(div(), cx)
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .h(dp(44.))
            .px(dp(8.))
            .children(self.window_buttons(false, t, window, cx))
    }

    /// The element everything is drawn in: type, colors and app-wide keys.
    fn root(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        div()
            .size_full()
            .relative()
            .flex()
            .bg(t.surface)
            .text_color(t.ink)
            .font_family("Geist")
            .font_features(FontFeatures(std::sync::Arc::new(vec![
                ("ss01".into(), 1),
                ("cv11".into(), 1),
            ])))
            .text_size(dp(14.))
            .line_height(relative(1.5))
            .track_focus(&self.focus)
            .on_action(cx.listener(|s, _: &FocusNext, window, cx| s.move_focus(true, window, cx)))
            .on_action(
                cx.listener(|s, _: &FocusPrevious, window, cx| s.move_focus(false, window, cx)),
            )
            .capture_key_down(cx.listener(Self::menu_keys))
            .on_key_down(cx.listener(Self::page_keys))
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        if let Some(welcome) = self.render_welcome(window, cx) {
            let app = self
                .root(t, cx)
                .child(welcome)
                .child(self.render_toasts(t, cx));
            return frame::frame(app, t, window);
        }
        self.sync_dialog(window, cx);
        let mut rail = None;
        let content = match self.page {
            Page::Today => {
                let filtered = self.role(self.role_filter).is_some();
                let around = self
                    .around()
                    .filter(|_| !filtered && self.fits(1180., window));
                rail = around.map(|a| self.around_rail(a, t, cx));
                self.today(window, cx)
            }
            Page::Week => self.week(window, cx),
            Page::Settings => {
                self.sync_key_hint(cx);
                self.settings(window, cx)
            }
            Page::Inbox => self.inbox(cx),
            Page::Context => {
                self.sync_context(window, cx);
                self.context_page(window, cx)
            }
        };
        let selected = self.pages.selected.as_deref().unwrap_or_default();
        let scroll_id = format!("main-{:?}-{:?}-{selected}", self.page, self.role_filter);
        // Window buttons belong to whatever reaches the right edge.
        let own_header = match rail {
            Some(_) => self.drag_area(div(), cx).flex_none().h(dp(44.)),
            None => self.header(t, window, cx),
        };
        let rail = rail.map(|rail| {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .h_full()
                .border_l_1()
                .border_color(t.line)
                .rounded_r(frame::rounding(window))
                .bg(t.canvas)
                .child(self.header(t, window, cx))
                .child(scroller("around").child(rail))
        });
        let dialog = self.render_dialog(t, window, cx);
        let app = self
            .root(t, cx)
            .child(self.sidebar(t, window, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(own_header)
                    .child(scroller(scroll_id).child(content)),
            )
            .children(rail)
            .children(self.review_reminder(t, cx))
            .children(dialog)
            .child(self.render_toasts(t, cx));
        frame::frame(app, t, window)
    }
}

/// The part of a column that scrolls, under its header.
fn scroller(id: impl Into<SharedString>) -> Stateful<Div> {
    div().id(id.into()).flex_1().min_h_0().overflow_y_scroll()
}
