//! Model settings and the work done with a model in the background: sorting notes,
//! writing board notes and looking for doubles in Context.
use super::*;
use affogato_gpui::{
    ai::{
        self, ModelSettings, Provider,
        capture::{self, Capture},
        commentary::{self, Commentary},
        consolidate::Consolidation,
    },
    context,
    search::{Lookup, Parts},
};
use anyhow::{Context as _, anyhow, bail};
use chrono::Timelike;
use serde_json::Value;
use std::collections::HashSet;

/// Board notes wait this long after a change, so a few in a row make one request.
const SETTLE: Duration = Duration::from_secs(60);
const RETRY: Duration = Duration::from_secs(3600);
/// The hour Context is tidied, or the first time the app is open after it.
const TIDY_HOUR: u32 = 3;

pub(super) struct Ai {
    settings: ModelSettings,
    provider: Provider,
    model: Entity<TextInput>,
    base_url: Entity<TextInput>,
    key: Entity<TextInput>,
    saving: bool,
    /// Notes the model is reading, by capture id.
    captures: HashSet<String>,

    pub morning: String,
    pub tone: String,
    notes: Commentary,
    /// The last day whose morning notes were written.
    morning_done: String,
    writing_notes: bool,
    notes_due: Option<Instant>,
    notes_retry: Option<Instant>,
    tidying: bool,
    tidy_retry: Option<Instant>,
}

fn key_flag(settings: &ModelSettings) -> String {
    format!("key_saved:{}", settings.key_name())
}

pub(super) fn zone_name() -> String {
    iana_time_zone::get_timezone().unwrap_or_else(|_| Local::now().offset().to_string())
}

impl Ai {
    pub fn load(store: &Store, window: &mut Window, cx: &mut App) -> Self {
        let pref = |key: &str| store.pref(key).ok().flatten().unwrap_or_default();
        let settings = ModelSettings {
            provider: Provider::from_name(&pref("ai_provider")),
            model: pref("ai_model"),
            base_url: pref("ai_base_url"),
        };
        let morning = context::clean_time(&pref("morning_board_at"));
        Self {
            provider: settings.provider,
            model: text_input(&settings.model, "Model id", window, cx),
            base_url: text_input(&settings.base_url, "http://localhost:11434/v1", window, cx),
            key: cx.new(|cx| TextInput::new("", cx).secret()),
            settings,
            saving: false,
            captures: HashSet::new(),
            morning: morning.unwrap_or("07:30".into()),
            tone: pref("tone_notes"),
            notes: serde_json::from_str(&pref("board_notes")).unwrap_or_default(),
            morning_done: pref("morning_board_done"),
            writing_notes: false,
            notes_due: None,
            notes_retry: None,
            tidying: false,
            tidy_retry: None,
        }
    }

    pub fn ready(&self) -> bool {
        self.settings.provider != Provider::Off
    }
    pub fn sorting(&self) -> usize {
        self.captures.len()
    }
    pub fn refresh_notes_soon(&mut self) {
        self.notes_due = Some(Instant::now() + SETTLE);
    }
}

fn waiting(retry: Option<Instant>) -> bool {
    retry.is_some_and(|at| at > Instant::now())
}

impl AppView {
    fn key_saved(&self, settings: &ModelSettings) -> bool {
        let flag = self.store.pref(&key_flag(settings)).ok().flatten();
        flag.as_deref() == Some("1")
    }

    /// Asks the model from its own thread. The key is read from the keyring only now.
    fn ask(&self, request: ai::Request, cx: &App) -> Task<Result<Value>> {
        let settings = self.ai.settings.clone();
        let key = self
            .key_saved(&settings)
            .then(|| cx.read_credentials(&settings.key_name()));
        cx.spawn(async move |_| {
            let key = match key {
                None => None,
                Some(read) => {
                    let found = read
                        .await
                        .context("Couldn't read your API key from the system keyring.")?;
                    let (_, key) = found
                        .context("Your API key isn't in the system keyring anymore. Enter it again in Settings.")?;
                    Some(String::from_utf8(key).map_err(|_| anyhow!("The saved API key isn't valid text."))?)
                }
            };
            let (send, receive) = futures_channel::oneshot::channel();
            std::thread::Builder::new()
                .name("model".into())
                .spawn(move || {
                    let _ = send.send(ai::generate(&settings, key.as_deref(), &request));
                })?;
            receive.await.context("The request to the model stopped.")?
        })
    }

    // ── notes to sort ──

    /// Sends the typed note to the model and frees the box for the next one.
    pub(super) fn capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.quick.title.read(cx).content.trim().to_string();
        if text.chars().count() > capture::MAX_NOTE {
            let most = capture::MAX_NOTE;
            self.toast(
                format!("Keep a note under {most} characters. It's still in the box."),
                None,
                cx,
            );
            return;
        }
        let id = match self.store.begin_capture(&text) {
            Ok(id) => id,
            Err(e) => {
                let text = format!("Couldn't add that. It's still in the box. {e:#}");
                self.toast(text, None, cx);
                return;
            }
        };
        self.reset_quick(window, cx);
        window.focus(&self.quick.title.focus_handle(cx), cx);
        let now = Local::now();
        let known = Lookup {
            text: &text,
            entities: &self.data.entities,
            items: &self.data.items,
            notes: &self.store.page_notes(&self.data.items),
            today: now.date_naive(),
            parts: Parts::default(),
        }
        .run();
        let note = Capture::new(&text, now, zone_name(), &self.data.roles, &known);
        let answer = self.ask(note.request(), cx);
        self.ai.captures.insert(id.clone());
        cx.spawn(async move |this, cx| {
            let review = answer.await.and_then(|reply| note.read(reply));
            this.update(cx, |view, cx| {
                view.ai.captures.remove(&id);
                let review = review.unwrap_or_else(|e| {
                    view.toast(format!("{e:#}"), None, cx);
                    capture::fallback(&text)
                });
                let result = view.store.stage_capture(&id, &review);
                view.applied(result, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Notes the app was closed on wait for a review as plain tasks.
    pub(super) fn recover_captures(&self) -> Result<()> {
        for (id, text) in self.store.unfinished_captures()? {
            self.store.stage_capture(&id, &capture::fallback(&text))?;
        }
        Ok(())
    }

    // ── board notes ──

    pub(super) fn day_summary(&self) -> Option<String> {
        let today = Local::now().date_naive().to_string();
        let written = self.ai.notes.summary(&self.board, &today, &self.ai.tone);
        let written = written.map(Into::into);
        written.or_else(|| scheduler::template_summary(&self.board))
    }
    pub(super) fn board_note(&self, plan: &PlanItem) -> String {
        let today = Local::now().date_naive().to_string();
        let written = self.ai.notes.note(plan, &today, &self.ai.tone);
        written.map_or_else(|| plan.note(), Into::into)
    }

    /// Starts background work that has come due.
    pub(super) fn run_due_work(&mut self, cx: &mut Context<Self>) {
        if self.ai.ready() {
            self.write_board_notes(cx);
            self.tidy_context(cx);
        }
    }

    fn write_board_notes(&mut self, cx: &mut Context<Self>) {
        let now = Local::now();
        let today = now.date_naive().to_string();
        let after_morning = now.format("%H:%M").to_string() >= self.ai.morning;
        let morning = after_morning && self.ai.morning_done != today;
        let asked = self.ai.notes_due.is_some_and(|at| at <= Instant::now());
        if self.ai.writing_notes
            || waiting(self.ai.notes_retry)
            || self.board.is_empty()
            || !(morning || asked)
        {
            return;
        }
        self.ai.notes_due = None;
        let (board, tone) = (self.board.clone(), self.ai.tone.clone());
        let items = self.ai.notes.missing(&board, &today, &tone);
        if items.is_empty() {
            if morning && self.store.set_pref("morning_board_done", &today).is_ok() {
                self.ai.morning_done = today;
            }
            return;
        }
        self.ai.writing_notes = true;
        let at = now.format("%Y-%m-%dT%H:%M").to_string();
        let roles = &self.data.roles;
        let request = commentary::request(&at, &zone_name(), &tone, roles, &items);
        let answer = self.ask(request, cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |view, cx| {
                view.ai.writing_notes = false;
                let old = &view.ai.notes;
                let notes = answer.and_then(|r| old.read(r, &items, &board, &today, &tone));
                let saved = notes.and_then(|mut notes| {
                    let open = view.data.items.iter().filter(|i| i.status == "open");
                    let open: HashSet<_> = open.map(|i| format!("{}:{}", i.kind, i.id)).collect();
                    notes.keep(|key| open.contains(key));
                    let json = serde_json::to_string(&notes)?;
                    view.store.set_pref("board_notes", &json)?;
                    if after_morning {
                        view.store.set_pref("morning_board_done", &today)?;
                        view.ai.morning_done = today;
                    }
                    view.ai.notes = notes;
                    Ok(())
                });
                if let Err(e) = saved {
                    // The board still has its plain notes, so this isn't worth a message.
                    log::warn!("Couldn't write board notes: {e:#}");
                    view.ai.notes_retry = Some(Instant::now() + RETRY);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ── Context upkeep ──

    fn tidy_context(&mut self, cx: &mut Context<Self>) {
        let now = Local::now();
        let due = now.date_naive().and_hms_opt(TIDY_HOUR, 0, 0);
        let due = due.map(|at| context::local_timestamp(at, &Local));
        if self.ai.tidying || waiting(self.ai.tidy_retry) || now.hour() < TIDY_HOUR {
            return;
        }
        let planned = self.store.last_consolidation().and_then(|last| {
            if last >= due {
                return Ok(None);
            }
            let settled = self.store.settled_pairs()?;
            let Snapshot {
                entities,
                items,
                roles,
                ..
            } = &self.data;
            let since = last.unwrap_or(0);
            let plan =
                Consolidation::plan(entities, items, roles, since, &settled, now.date_naive());
            let plan = plan.filter(|p| !p.is_empty());
            if plan.is_none() {
                self.store.save_consolidation(&[], &[])?;
            }
            Ok(plan)
        });
        let plan = match planned {
            Ok(Some(plan)) => plan,
            Ok(None) => return,
            Err(e) => {
                log::warn!("Couldn't look over Context: {e:#}");
                self.ai.tidy_retry = Some(Instant::now() + RETRY);
                return;
            }
        };
        self.ai.tidying = true;
        let answer = self.ask(plan.request(), cx);
        cx.spawn(async move |this, cx| {
            let found = answer.await.and_then(|reply| plan.read(reply));
            this.update(cx, |view, cx| {
                view.ai.tidying = false;
                let saved = found.and_then(|(merges, summaries)| {
                    view.store.save_consolidation(&merges, &summaries)
                });
                match saved {
                    Ok(()) => view.reload(cx),
                    Err(e) => {
                        log::warn!("Couldn't look over Context: {e:#}");
                        view.ai.tidy_retry = Some(Instant::now() + RETRY);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    // ── settings ──

    /// What the form describes right now.
    fn typed_settings(&self, cx: &App) -> ModelSettings {
        let text = |i: &Entity<TextInput>| i.read(cx).content.trim().to_string();
        ModelSettings {
            provider: self.ai.provider,
            model: text(&self.ai.model),
            base_url: text(&self.ai.base_url),
        }
    }

    pub(super) fn ai_settings(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let cards = Provider::ALL.map(|provider| {
            let (name, about) = match provider {
                Provider::Off => (
                    "No AI",
                    "What you jot down becomes a plain task, exactly as typed.",
                ),
                Provider::Anthropic => {
                    ("My Anthropic key", "Billed to your own Anthropic account.")
                }
                Provider::OpenAi => ("My OpenAI key", "Billed to your own OpenAI account."),
                Provider::OpenRouter => (
                    "My OpenRouter key",
                    "One key for models from many companies, billed to your own OpenRouter account.",
                ),
                Provider::Compatible => (
                    "A local or self-hosted model",
                    "Ollama, vLLM, LM Studio, or any OpenAI-compatible server. Nothing leaves your machine if the server runs on it.",
                ),
            };
            let chosen = self.ai.provider == provider;
            pressable(provider.name(), name.into(), t)
                .role(gpui::Role::RadioButton)
                .aria_toggled(if chosen { Toggled::True } else { Toggled::False })
                .flex()
                .items_start()
                .gap(dp(12.))
                .px(dp(14.))
                .py(dp(13.))
                .border_1()
                .border_color(if chosen { t.accent } else { t.line })
                .rounded(RADIUS_M)
                .bg(t.raised)
                .when(!chosen, |d| d.hover(|s| s.border_color(t.line_strong)))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(dp(16.))
                        .mt(dp(3.))
                        .border(dp(1.6))
                        .border_color(if chosen { t.accent } else { t.ink_4 })
                        .rounded_full()
                        .children(chosen.then(|| dot(8., t.accent))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::MEDIUM).child(name))
                        .child(
                            div()
                                .text_size(dp(13.))
                                .text_color(t.ink_3)
                                .child(about),
                        ),
                )
                .on_click(cx.listener(move |s, _, window, cx| {
                    if s.ai.provider != provider {
                        s.ai.provider = provider;
                        // A model or key typed for one account is wrong for another.
                        let saved = s.ai.settings.provider == provider;
                        let model = if saved { &s.ai.settings.model } else { "" };
                        s.ai.model.update(cx, |i, cx| i.set(model, window, cx));
                        s.ai.key.update(cx, |i, cx| i.set("", window, cx));
                    }
                    cx.notify();
                }))
        });
        let provider = self.ai.provider;
        let local = provider == Provider::Compatible;
        let fields = (provider != Provider::Off).then(|| {
            let half = |f: Div| f.flex_1().min_w_0();
            let model = half(field(
                "Model",
                field_box(&self.ai.model, 36., window, cx),
                t,
            ));
            let key = field(
                if local {
                    "API key (optional)"
                } else {
                    "API key"
                },
                field_box(&self.ai.key, 36., window, cx),
                t,
            )
            .child(hint_text("Kept in your system's keyring.", t));
            let model = model.children((provider == Provider::OpenRouter).then(|| {
                hint_text(
                    "The id from openrouter.ai/models. It has to support structured outputs.",
                    t,
                )
            }));
            let row = div().flex().gap(dp(16.)).child(model);
            if local {
                let url = field_box(&self.ai.base_url, 36., window, cx);
                div()
                    .flex()
                    .flex_col()
                    .gap(dp(16.))
                    .child(row.child(half(field("Base URL", url, t))))
                    .child(key)
            } else {
                row.child(half(key))
            }
        });
        let label = if self.ai.saving { "Saving…" } else { "Save" };
        div()
            .flex()
            .flex_col()
            .gap(dp(16.))
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" && is_typing(window) {
                    s.save_ai(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(div().flex().flex_col().gap(dp(8.)).children(cards))
            .children(fields)
            .child(
                div().flex().child(
                    button("save-ai", None, label, Kind::Primary, t)
                        .on_click(cx.listener(|s, _, window, cx| s.save_ai(window, cx))),
                ),
            )
    }

    /// Says whether a key is already saved for what the form describes.
    pub(super) fn sync_key_hint(&self, cx: &mut Context<Self>) {
        let hint = if self.key_saved(&self.typed_settings(cx)) {
            "Saved. Enter a new one to replace it."
        } else {
            "Paste your key"
        };
        self.ai.key.update(cx, |i, cx| i.set_placeholder(hint, cx));
        let hint = match self.ai.provider {
            Provider::OpenRouter => "anthropic/claude-sonnet-5.6",
            _ => "Model id",
        };
        self.ai
            .model
            .update(cx, |i, cx| i.set_placeholder(hint, cx));
    }

    fn save_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai.saving {
            return;
        }
        let mut settings = self.typed_settings(cx);
        if settings.provider == Provider::Off {
            // Keeps the last model around, but not half-typed changes to it.
            settings = ModelSettings {
                provider: Provider::Off,
                ..self.ai.settings.clone()
            };
        }
        let key = self.ai.key.read(cx).content.trim().to_string();
        let checked = settings.check().and_then(|_| {
            if !key.chars().all(|c| c.is_ascii_graphic()) {
                bail!("That key has a space or an unusual character in it. Paste it again.")
            }
            let needs_key = settings.provider.needs_key();
            if needs_key && key.is_empty() && !self.key_saved(&settings) {
                bail!("Paste your API key.")
            }
            Ok(())
        });
        if let Err(e) = checked {
            self.toast(format!("{e:#}"), None, cx);
            return;
        }
        if key.is_empty() || settings.provider == Provider::Off {
            self.finish_saving_ai(settings, false, window, cx);
            return;
        }
        self.ai.saving = true;
        cx.notify();
        let write = cx.write_credentials(&settings.key_name(), "api-key", key.as_bytes());
        cx.spawn_in(window, async move |this, cx| {
            let written = write.await;
            this.update_in(cx, |view, window, cx| {
                view.ai.saving = false;
                match written {
                    Ok(()) => view.finish_saving_ai(settings, true, window, cx),
                    Err(e) => {
                        log::warn!("The system keyring refused the key: {e:#}");
                        view.toast(
                            "Couldn't save the key. Affogato keeps it in your system's keyring, which didn't answer or is locked.",
                            None,
                            cx,
                        );
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn finish_saving_ai(
        &mut self,
        settings: ModelSettings,
        new_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let set = |key: &str, value: &str| self.store.set_pref(key, value);
        let result = set("ai_provider", settings.provider.name())
            .and_then(|_| set("ai_model", &settings.model))
            .and_then(|_| set("ai_base_url", &settings.base_url))
            .and_then(|_| match new_key {
                true => set(&key_flag(&settings), "1"),
                false => Ok(()),
            });
        if !self.applied(result, cx) {
            return;
        }
        self.ai.settings = settings;
        self.ai.notes_retry = None;
        self.ai.tidy_retry = None;
        self.ai.key.update(cx, |i, cx| i.set("", window, cx));
        let hint = draft::quick_hint(self.ai.ready());
        self.quick
            .title
            .update(cx, |i, cx| i.set_placeholder(hint, cx));
        self.toast("Saved", None, cx);
    }
}
