//! Tries a real model on made-up notes: does each become the right tasks and context?
//! Needs a model, costs a little, and isn't part of `cargo test`:
//!
//! ```sh
//! AFFOGATO_TEST_URL=http://localhost:11434/v1 AFFOGATO_TEST_MODEL=some-model \
//!   cargo test --test model -- --ignored --nocapture < key.txt
//! ```
#[path = "retrieval/world.rs"]
mod world;

use affogato_gpui::{
    ai::{ModelSettings, Provider, capture::Capture, commentary, generate},
    context::{CapturedTask, Change, PageRef, Review, parse_day},
    scheduler::{PlanItem, Reason},
    search::{Lookup, Parts},
    store::{Item, Role},
};
use anyhow::Result;
use chrono::DateTime;
use std::{collections::HashMap, time::Instant};

struct Model {
    settings: ModelSettings,
    key: Option<String>,
}

fn model() -> Model {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let mut key = String::new();
    std::io::stdin().read_line(&mut key).unwrap();
    let key = key.trim().to_string();
    Model {
        settings: ModelSettings {
            provider: Provider::Compatible,
            model: var("AFFOGATO_TEST_MODEL"),
            base_url: var("AFFOGATO_TEST_URL"),
        },
        key: (!key.is_empty()).then_some(key),
    }
}

fn roles() -> Vec<Role> {
    let role = |(i, name): (usize, &&str)| Role {
        id: i as i64 + 1,
        name: name.to_string(),
        priority: 3,
        color: None,
        created: 0,
        context: Default::default(),
    };
    world::ROLES.iter().enumerate().map(role).collect()
}

fn read_note(model: &Model, note: &str) -> Result<Review> {
    let (entities, items) = world::world();
    let now = DateTime::parse_from_rfc3339(world::NOW)?;
    let known = Lookup {
        text: note,
        entities: &entities,
        items: &items,
        notes: &HashMap::new(),
        today: now.date_naive(),
        parts: Parts::default(),
    }
    .run();
    let note = Capture::new(note, now, "Asia/Kolkata".into(), &roles(), &known);
    note.read(generate(
        &model.settings,
        model.key.as_deref(),
        &note.request(),
    )?)
}

/// Whether the answer has what the case asks for.
fn holds(want: &str, r: &Review) -> bool {
    let (what, rest) = want.split_once(' ').unwrap_or((want, ""));
    let zone = DateTime::parse_from_rfc3339(world::NOW).unwrap().timezone();
    let local = |t: &CapturedTask| {
        let at = DateTime::from_timestamp(t.due_at?, 0)?.with_timezone(&zone);
        Some(at.format("%Y-%m-%dT%H:%M").to_string())
    };
    let any = |test: &dyn Fn(&CapturedTask) -> bool| r.tasks.iter().any(test);
    let named = |c: &Change| c.title.to_lowercase().contains(&rest.to_lowercase());
    match what {
        "tasks" => {
            let (least, most) = rest.split_once('-').unwrap_or((rest, rest));
            (least.parse().unwrap()..=most.parse().unwrap()).contains(&r.tasks.len())
        }
        "role" => r.tasks.iter().all(|t| {
            let role = t.role_id.and_then(|id| world::ROLES.get(id as usize - 1));
            role == Some(&rest)
        }),
        "due" => any(&|t| local(t).as_deref() == Some(rest)),
        "dueby" => any(&|t| local(t).is_some_and(|d| *d <= *rest)),
        "nodue" => r.tasks.iter().all(|t| t.due_at.is_none()),
        "effort" => any(&|t| t.effort_minutes == rest.parse().ok()),
        "high" => any(&|t| t.high_priority),
        "nonotes" => r.tasks.iter().all(|t| t.notes.is_none()),
        "keeps" => {
            let mut all = r.changes.iter().flat_map(|c| &c.replaces);
            all.any(|p| p.text.to_lowercase().contains(rest))
        }
        "unlinked" => !any(&|t| t.pages().any(|p| *p == PageRef::ExistingId(rest.into()))),
        "nochange" => r.changes.is_empty(),
        "newpage" => r.changes.iter().any(|c| c.target_id.is_none() && named(c)),
        "page" => {
            let id = PageRef::ExistingId(rest.into());
            r.changes
                .iter()
                .any(|c| c.target_id.as_deref() == Some(rest))
                || any(&|t| t.pages().any(|p| *p == id))
                || facts(r).any(|f| f.contains(&format!("[[{rest}]]")))
        }
        "replaces" => {
            let mut all = r.changes.iter().flat_map(|c| &c.replaces);
            all.any(|p| p.before.contains(rest) && !p.text.is_empty())
        }
        "date" => {
            let (title, day) = rest.rsplit_once(' ').unwrap();
            let day = parse_day(day).unwrap();
            let title = title.to_lowercase();
            let on = |c: &&Change| c.title.to_lowercase().contains(&title);
            r.changes.iter().filter(on).any(|c| {
                let spans = c.date.iter().chain(c.key_dates.iter().map(|k| &k.date));
                spans.into_iter().any(|s| s.start == day)
            })
        }
        other => panic!("unknown check {other}"),
    }
}

fn facts(r: &Review) -> impl Iterator<Item = &String> {
    let changes = r.changes.iter();
    changes.flat_map(|c| c.pointers.iter().chain(c.replaces.iter().map(|r| &r.text)))
}

fn show(r: &Review) -> String {
    let mut out = String::new();
    for t in &r.tasks {
        out += &format!("\n    task {t:?}");
    }
    for c in &r.changes {
        let kind = if c.target_id.is_some() { "on" } else { "new" };
        out += &format!(
            "\n    {kind} {:?} {} date {:?} key {:?} facts {:?} replaces {:?}",
            c.kind, c.title, c.date, c.key_dates, c.pointers, c.replaces
        );
    }
    out
}

#[test]
#[ignore = "asks a real model"]
fn notes_become_the_right_tasks() {
    let model = &model();
    let cases = include_str!("model/cases.txt").lines();
    let cases: Vec<_> = cases.filter(|l| !l.starts_with('#')).collect();
    let mut failed = 0;
    for some in cases.chunks(24) {
        let answers = std::thread::scope(|s| {
            let ask = |line: &&'static str| {
                let line = *line;
                s.spawn(move || {
                    let (note, wants) = line.split_once(" | ").unwrap();
                    let start = Instant::now();
                    (note, wants, read_note(model, note), start.elapsed())
                })
            };
            let running: Vec<_> = some.iter().map(ask).collect();
            let done = running.into_iter().map(|h| h.join().unwrap());
            done.collect::<Vec<_>>()
        });
        for (note, wants, answer, took) in answers {
            let took = took.as_secs();
            match answer {
                Err(e) => {
                    failed += 1;
                    println!("ERROR {took}s {note}\n    {e:#}");
                }
                Ok(r) => {
                    let wants = wants.split(';').map(str::trim);
                    let missed: Vec<_> = wants.filter(|w| !holds(w, &r)).collect();
                    failed += !missed.is_empty() as usize;
                    let mark = if missed.is_empty() { "ok" } else { "MISSED" };
                    println!("{mark} {took}s {note} {missed:?}{}", show(&r));
                }
            }
        }
    }
    println!("{} of {} right", cases.len() - failed, cases.len());

    let item = |id: &str, title: &str, reasons: Vec<Reason>| PlanItem {
        item: Item {
            id: id.into(),
            title: title.into(),
            role: Some(1),
            effort: Some(90),
            ..Item::default()
        },
        score: 1.0,
        reasons,
    };
    let board = [
        item(
            "a",
            "Finish the DBMS assignment",
            vec![Reason::DeadlineNear { hours: 9.0 }],
        ),
        item(
            "b",
            "Submit hostel form",
            vec![Reason::Overdue { hours: 40.0 }],
        ),
        item(
            "c",
            "Clean up the tax folder",
            vec![Reason::Lingering { days: 12 }],
        ),
    ];
    let request = commentary::request(world::NOW, "Asia/Kolkata", "", &roles(), &board);
    let reply = generate(&model.settings, model.key.as_deref(), &request).unwrap();
    println!("raw notes {reply}");
    let day = "2026-09-27";
    let notes = commentary::Commentary::default();
    let notes = notes.read(reply, &board, &board, day, "").unwrap();
    println!("summary {:?}", notes.summary(&board, day, ""));
    for i in &board {
        println!("{}: {:?}", i.item.title, notes.note(i, day, ""));
    }
}
