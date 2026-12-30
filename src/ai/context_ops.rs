//! Port of `packages/ai/src/context-ops.ts`: what the model sees of the user's
//! context, and the checks on what it returns. Existing pages go by short handles
//! (E1, E2...), which models copy more reliably than ids; new ones are N1, N2...
use super::*;
use crate::{
    context::{Candidate, Change, DatedLabel, Kind, PageRef, Replace, Span, clean_time, parse_day},
    store::Role,
};
use chrono::{DateTime, NaiveDate, TimeZone};
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Clone, Debug, Default, Deserialize)]
pub struct DateOp {
    #[serde(default)]
    pub start: String,
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default)]
    pub time: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct KeyDateOp {
    pub label: String,
    pub date: DateOp,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityOp {
    pub r#ref: String,
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub role_id: Option<String>,
    #[serde(default)]
    pub date: Option<DateOp>,
    #[serde(default)]
    pub key_dates: Vec<KeyDateOp>,
    #[serde(default)]
    pub pointers: Vec<String>,
    #[serde(default)]
    pub replaces: Vec<ReplaceOp>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct ReplaceOp {
    pub pointer: String,
    pub text: String,
}

pub fn schema() -> Value {
    let date = || {
        object(json!({
            "start": text("YYYY-MM-DD, the person's local date"),
            "end": optional_text("YYYY-MM-DD for a multi-day span, else null"),
            "time": optional_text("HH:mm local, only for a single day with a stated time, else null"),
        }))
    };
    array(object(json!({
        "ref": text("An existing handle (E1, E2...) to add to it, or a new handle (N1, N2...) to create it"),
        "kind": one_of(&["thread", "person"], "What it is"),
        "title": text("For new entities: a short name. Threads: a noun phrase for the thing ('Linear Algebra quiz'). People: their name as written"),
        "roleId": optional_text("Role id for a new entity, or null to keep an existing one's roles"),
        "date": {
            "anyOf": [date(), {"type": "null"}],
            "description": "The thread's OWN day or range. For an existing thread, null unless the whole thing is rescheduled. A moment inside it (one paper, one meeting) goes in keyDates, never here",
        },
        "keyDates": {
            "type": "array",
            "description": "Dated moments inside a broader thread, at most 6",
            "items": object(json!({
                "label": text("What happens: 'DBMS paper', 'Sponsor pitch meet'"),
                "date": date(),
            })),
        },
        "pointers": {
            "type": "array",
            "description": "New facts worth remembering, one short line each, at most 4",
            "items": {"type": "string"},
        },
        "replaces": {
            "type": "array",
            "description": "Listed pointers of an existing entity that this note makes untrue, usually none",
            "items": object(json!({
                "pointer": text("The pointer's handle under that entity (P1, P2...)"),
                "text": text("What is true now, one short line that stands on its own"),
            })),
        },
    })))
}

pub fn when(span: &Span) -> String {
    match (span.end, &span.time) {
        (Some(end), _) => format!("{} to {end}", span.start),
        (None, Some(time)) => format!("{} {time}", span.start),
        (None, None) => span.start.to_string(),
    }
}

/// Threads first, then people: E1 is the first of these.
pub fn in_handle_order(known: &[Candidate]) -> Vec<Candidate> {
    let of = |kind| known.iter().filter(move |e| e.kind == kind).cloned();
    of(Kind::Thread).chain(of(Kind::Person)).collect()
}

pub fn render_known(known: &[Candidate], roles: &[Role]) -> String {
    if known.is_empty() {
        return "Known context: nothing yet.".into();
    }
    let role = |id: &i64| {
        let name = roles.iter().find(|r| r.id == *id).map(|r| r.name.as_str());
        format!("{} ({id})", name.unwrap_or("role"))
    };
    let mut lines = vec!["Known context (use the handle to add to one):".to_string()];
    let mut kind = None;
    for (i, e) in known.iter().enumerate() {
        if kind != Some(e.kind) {
            kind = Some(e.kind);
            lines.push(match e.kind {
                Kind::Thread => "Threads:".into(),
                Kind::Person => "People:".into(),
            });
        }
        let roles = e.roles.iter().map(role).collect::<Vec<_>>().join(", ");
        let roles = if roles.is_empty() { "no role" } else { &roles };
        let mut head = format!("- E{} {} \"{}\" · {roles}", i + 1, e.kind.name(), e.title);
        if let Some(span) = &e.span {
            head += &format!(" · {}", when(span));
        }
        lines.push(head);
        let dates = e.key_dates.iter();
        let dates: Vec<_> = dates
            .map(|k| format!("{} {}", k.label, when(&k.date)))
            .collect();
        let pointers = e.pointers.iter().enumerate();
        let pointers = pointers.map(|(i, p)| format!("P{} {}", i + 1, clip(&p.text, 160)));
        let tasks = e.open_tasks.iter().map(|t| clip(t, 100));
        for (label, value) in [
            ("key dates", dates.join("; ")),
            ("pointers", pointers.collect::<Vec<_>>().join(" | ")),
            ("open tasks", tasks.collect::<Vec<_>>().join(" | ")),
        ] {
            if !value.is_empty() {
                lines.push(format!("    {label}: {value}"));
            }
        }
    }
    lines.join("\n")
}

/// The next two weeks as "Mon 2026-09-28", so weekday arithmetic isn't left to the model.
pub fn calendar_line<Tz: TimeZone>(now: &DateTime<Tz>) -> String {
    let days = now.date_naive().iter_days().take(14).enumerate();
    let days = days.map(|(i, day)| {
        let day = day.format("%a %Y-%m-%d");
        match i {
            0 => format!("today {day}"),
            1 => format!("tomorrow {day}"),
            _ => day.to_string(),
        }
    });
    format!("Calendar: {}", days.collect::<Vec<_>>().join(", "))
}

/// Accepts "2026-10-15", "2026-10-15T09:30" or "2026-10-15 09:30"; models mix these up.
fn split_date(text: &str) -> Option<(NaiveDate, Option<String>)> {
    let text = text.trim();
    let day = parse_day(text.get(..10)?)?;
    let time = text[10..].strip_prefix(['T', ' ']).and_then(leading_time);
    Some((day, time))
}

/// The "9:30" at the start of "9:30:00" or "9:30+05:30".
fn leading_time(text: &str) -> Option<String> {
    let text = text.trim();
    let (hour, rest) = text.split_once(':')?;
    clean_time(&format!("{hour}:{}", rest.get(..2)?))
}

fn clean_date(date: &DateOp) -> Option<Span> {
    let (start, start_time) = split_date(&date.start)?;
    let end = date.end.as_deref().and_then(split_date).map(|(day, _)| day);
    let end = end.filter(|end| *end > start);
    let time = date.time.as_deref().and_then(leading_time).or(start_time);
    Some(Span {
        start,
        end,
        time: time.filter(|_| end.is_none()),
    })
}

fn norm(text: &str) -> String {
    let lower = text.to_lowercase();
    let words = lower.split(|c: char| !c.is_alphanumeric());
    words
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn known_role(id: Option<&str>, roles: &[Role]) -> Option<i64> {
    let id: i64 = id?.trim().parse().ok()?;
    roles.iter().any(|r| r.id == id).then_some(id)
}

/// Models sometimes start a fact with a handle, as in "P3 Idea: a talks page". It means
/// nothing to the person, unless their own note says it too, like a "P1" bug.
pub fn without_handle(fact: &str, note: &str) -> String {
    let fact = fact.trim();
    let (first, rest) = fact.split_once(char::is_whitespace).unwrap_or((fact, ""));
    let word = first.trim_matches(|c: char| !c.is_alphanumeric());
    let digits = word.strip_prefix(['P', 'E', 'N']).unwrap_or_default();
    let handle = matches!(digits.len(), 1 | 2) && digits.bytes().all(|b| b.is_ascii_digit());
    let mut said = note.split(|c: char| !c.is_alphanumeric());
    if handle && !said.any(|w| w.eq_ignore_ascii_case(word)) {
        rest.trim_start_matches([':', '-', '–', ' ']).into()
    } else {
        fact.into()
    }
}

/// Cleans the facts of an answer to `note`. Some models write "replaces:P2: ..." among
/// the new facts instead of filling in `replaces`.
pub fn tidy_facts(op: &mut EntityOp, note: &str) {
    // A mark on a line of its own is about the fact after it.
    let mut marked: Option<String> = None;
    for fact in std::mem::take(&mut op.pointers) {
        let fact = fact.trim();
        let marks = ["replaces:", "replace:"].iter();
        let rest = marks.filter_map(|m| fact.strip_prefix(m)).next();
        let (handle, text) = match rest.map(str::trim) {
            Some(rest) => rest.split_once([':', ' ']).unwrap_or((rest, "")),
            None => ("-", fact),
        };
        let is_handle = without_handle(handle, "").is_empty();
        if is_handle && text.trim().is_empty() {
            marked = Some(handle.trim().into());
        } else if let Some(pointer) = marked.take().or(is_handle.then(|| handle.trim().into())) {
            let text = text.trim().into();
            op.replaces.push(ReplaceOp { pointer, text });
        } else {
            op.pointers.push(without_handle(fact, note));
        }
    }
    for r in &mut op.replaces {
        r.text = without_handle(&r.text, note);
    }
}

/// The entry a handle like E2 or P1 stands for.
fn numbered<'a, T>(handle: &str, letter: char, list: &'a [T]) -> Option<&'a T> {
    let number = handle.trim().to_uppercase();
    let number: usize = number.strip_prefix(letter)?.parse().ok()?;
    list.get(number.checked_sub(1)?)
}
fn by_handle<'a>(handle: &str, known: &'a [Candidate]) -> Option<&'a Candidate> {
    numbered(handle, 'E', known)
}

/// Turns the model's operations into changes: resolves handles, drops unknown roles and
/// bad dates, folds a "new" page into one with the same name, and drops pointers that
/// are already there. `known` must be in handle order.
pub fn validate(
    ops: Vec<EntityOp>,
    known: &[Candidate],
    roles: &[Role],
    today: NaiveDate,
) -> Vec<Change> {
    let mut out = Vec::new();
    for op in ops.into_iter().take(6) {
        let kind = Kind::from_name(&op.kind);
        let title = clip(op.title.trim(), 200);
        let named = |e: &&Candidate| e.kind == kind && norm(&e.title) == norm(&title);
        let target = by_handle(&op.r#ref, known)
            .filter(|e| e.kind == kind)
            .or_else(|| known.iter().find(named).filter(|_| !title.is_empty()));
        if target.is_none() && title.is_empty() {
            continue;
        }
        let previous_date = target.and_then(|t| t.span.clone());
        let mut date = op.date.as_ref().and_then(clean_date);
        // A single day can't replace a known range (or the reverse): that's a moment
        // inside the thread mistaken for its date.
        if let (Some(before), Some(after)) = (&previous_date, &date)
            && before.end.is_some() != after.end.is_some()
        {
            date = None;
        }
        // Said again, not changed.
        date = date.filter(|d| Some(d) != previous_date.as_ref());
        let mut key_dates = Vec::new();
        for k in op.key_dates.iter().take(6) {
            let label = clip(k.label.trim(), 200);
            // Nothing new to record about moments that are already over.
            if let Some(date) = clean_date(&k.date)
                && date.last_day() >= today
                && !label.is_empty()
            {
                key_dates.push(DatedLabel { label, date });
            }
        }
        let mut seen: HashSet<String> = target
            .into_iter()
            .flat_map(|t| t.pointers.iter().map(|p| norm(&p.text)))
            .collect();
        let mut pointers = Vec::new();
        let mut replaces: Vec<Replace> = Vec::new();
        for r in op.replaces.iter().take(4) {
            let text = clip(r.text.trim(), 500);
            if text.is_empty() || !seen.insert(norm(&text)) {
                continue;
            }
            let old = target.and_then(|t| numbered(&r.pointer, 'P', &t.pointers));
            match old.filter(|p| !replaces.iter().any(|r| r.pointer_id == p.id)) {
                Some(p) => replaces.push(Replace {
                    pointer_id: p.id.clone(),
                    before: p.text.clone(),
                    text,
                }),
                // Still worth knowing, even if it isn't clear what it replaces.
                None => pointers.push(text),
            }
        }
        for p in op.pointers.iter().take(4) {
            let p = clip(p.trim(), 500);
            if !p.is_empty() && seen.insert(norm(&p)) {
                pointers.push(p);
            }
        }
        if kind == Kind::Person {
            date = None;
            key_dates.clear();
        }
        // A new thread about something already over isn't worth creating.
        let over = date.as_ref().is_some_and(|d| d.last_day() < today);
        if target.is_none() && over && key_dates.is_empty() {
            continue;
        }
        out.push(Change {
            r#ref: op.r#ref.trim().into(),
            target_id: target.map(|t| t.id.clone()),
            target_title: target.map(|t| t.title.clone()),
            kind,
            title: target.map_or(title, |t| t.title.clone()),
            role_ids: match target {
                Some(_) => vec![],
                None => known_role(op.role_id.as_deref(), roles)
                    .into_iter()
                    .collect(),
            },
            date,
            key_dates,
            pointers,
            replaces,
            previous_date,
        });
    }
    out
}

/// Drops pointers that only restate a task from the same note.
pub fn drop_task_echoes(changes: &mut [Change], titles: &[String]) {
    let words = |text: &str| -> HashSet<String> {
        let text = norm(text);
        let words = text.split(' ').filter(|w| w.chars().count() >= 3);
        words.map(Into::into).collect()
    };
    let tasks: Vec<_> = titles.iter().map(|t| words(t)).collect();
    for change in changes {
        change.pointers.retain(|p| {
            let w = words(p);
            let echoes = |t: &HashSet<String>| w.intersection(t).count() * 4 >= w.len() * 3;
            w.is_empty() || !tasks.iter().any(echoes)
        });
    }
}

/// The page a task's handle points at, if it is of the right kind.
pub fn page_ref(
    handle: &str,
    kind: Kind,
    changes: &[Change],
    known: &[Candidate],
) -> Option<PageRef> {
    let handle = handle.trim();
    if let Some(change) = changes.iter().find(|c| c.r#ref == handle) {
        return (change.kind == kind).then(|| match &change.target_id {
            Some(id) => PageRef::ExistingId(id.clone()),
            None => PageRef::NewRef(handle.into()),
        });
    }
    by_handle(handle, known)
        .filter(|e| e.kind == kind)
        .map(|e| PageRef::ExistingId(e.id.clone()))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::context::Fact;

    pub fn role(id: i64, name: &str) -> Role {
        Role {
            id,
            name: name.into(),
            priority: 3,
            color: None,
            created: 0,
            context: Default::default(),
        }
    }
    pub fn roles() -> Vec<Role> {
        vec![role(1, "Club"), role(2, "Student")]
    }
    pub fn known() -> Vec<Candidate> {
        let entity =
            |id: &str, kind, title: &str, role, span: Option<(&str, &str)>, p: &[&str]| Candidate {
                id: id.into(),
                kind,
                title: title.into(),
                roles: vec![role],
                span: span.map(|(a, b)| Span::parse(a, Some(b), "").unwrap()),
                key_dates: vec![],
                pointers: p
                    .iter()
                    .map(|p| Fact {
                        id: format!("{id}-pointer"),
                        text: p.to_string(),
                    })
                    .collect(),
                open_tasks: vec![],
            };
        let fest = Some(("2026-10-27", "2026-10-28"));
        let exams = Some(("2026-10-12", "2026-10-18"));
        vec![
            entity(
                "syn",
                Kind::Thread,
                "Syntax Error",
                1,
                fest,
                &["Need more sponsors"],
            ),
            entity("mid", Kind::Thread, "Mid-sems", 2, exams, &[]),
            entity("kar", Kind::Person, "Kartik", 1, None, &[]),
        ]
    }
    fn op(value: Value) -> EntityOp {
        let mut full = json!({"ref": "N1", "kind": "thread"});
        full.as_object_mut()
            .unwrap()
            .extend(value.as_object().unwrap().clone());
        serde_json::from_value(full).unwrap()
    }
    fn check(value: Value) -> Vec<Change> {
        let today = parse_day("2026-09-27").unwrap();
        validate(vec![op(value)], &known(), &roles(), today)
    }

    #[test]
    fn known_pages_are_listed_under_handles() {
        let text = render_known(&known(), &roles());
        assert!(text.contains(
            "- E1 thread \"Syntax Error\" · Club (1) · 2026-10-27 to 2026-10-28\n    pointers: P1 Need more sponsors"
        ));
        assert!(text.contains("People:\n- E3 person \"Kartik\""));
    }

    #[test]
    fn handles_resolve_and_repeats_are_dropped() {
        let c = check(json!({"ref": "E1", "pointers": ["need more sponsors", "Venue: LHC"]}));
        assert_eq!(c[0].target_id.as_deref(), Some("syn"));
        assert_eq!(c[0].pointers, ["Venue: LHC"]);
        let c = check(json!({"kind": "person", "title": "kartik", "pointers": ["Treasurer"]}));
        assert_eq!(c[0].target_id.as_deref(), Some("kar"));
        assert_eq!(c[0].title, "Kartik");
    }

    #[test]
    fn handles_are_kept_out_of_facts() {
        let clean = |fact| without_handle(fact, "fix the P1 bug before the demo");
        assert_eq!(clean("P3 Idea: add a talks page"), "Idea: add a talks page");
        assert_eq!(clean("(E2): moved to lab 4"), "moved to lab 4");
        assert_eq!(clean("P2"), "");
        assert_eq!(clean("P1 bug blocks the demo"), "P1 bug blocks the demo");
        assert_eq!(clean("Paper on the 13th"), "Paper on the 13th");
        assert_eq!(clean("P100 is the target"), "P100 is the target");

        let facts = ["replaces:P1: Venue: main hall", "replaces: the old one"];
        let mut op = op(json!({"ref": "E1", "pointers": facts}));
        tidy_facts(&mut op, "");
        assert_eq!(op.pointers, ["replaces: the old one"]);
        assert_eq!(op.replaces[0].pointer, "P1");
        assert_eq!(op.replaces[0].text, "Venue: main hall");
        op.pointers = vec![
            "replaces:P1".into(),
            "Room: Main hall".into(),
            "Free".into(),
        ];
        tidy_facts(&mut op, "");
        assert_eq!(op.pointers, ["Free"]);
        assert_eq!(op.replaces[1].text, "Room: Main hall");
    }

    #[test]
    fn a_fact_can_replace_a_listed_one() {
        let replace = |handle: &str, text: &str| {
            let replaces = json!([{"pointer": handle, "text": text}]);
            check(json!({"ref": "E1", "replaces": replaces})).remove(0)
        };
        let c = replace("P1", "Sponsors are settled");
        assert_eq!(c.replaces[0].pointer_id, "syn-pointer");
        assert_eq!(c.replaces[0].before, "Need more sponsors");
        assert_eq!(c.replaces[0].text, "Sponsors are settled");
        // An unknown one is added instead, and repeating what is there does nothing.
        let c = replace("P7", "Sponsors are settled");
        assert_eq!((c.replaces.len(), c.pointers.len()), (0, 1));
        let c = replace("P1", "need more sponsors");
        assert!(c.replaces.is_empty() && c.pointers.is_empty());
    }

    #[test]
    fn a_single_day_never_replaces_a_range() {
        let c = check(json!({"ref": "E2", "date": {"start": "2026-10-15", "time": "09:30"}}));
        assert_eq!(c[0].date, None);
        let c = check(json!({"ref": "E2", "date": {"start": "2026-10-14", "end": "2026-10-20"}}));
        let moved = Span::parse("2026-10-14", Some("2026-10-20"), "").unwrap();
        assert_eq!(c[0].date, Some(moved));
        assert!(c[0].previous_date.is_some());
    }

    #[test]
    fn odd_dates_and_roles_are_cleaned() {
        let c = check(json!({
            "title": "LA quiz", "roleId": "ghost",
            "date": {"start": "2026-09-28T9:30:00+05:30", "end": null, "time": null},
            "keyDates": [{"label": "Old", "date": {"start": "2026-09-01", "end": null, "time": null}}],
        }));
        let date = Span::parse("2026-09-28", None, "09:30").unwrap();
        assert_eq!(c[0].date, Some(date));
        assert!(c[0].key_dates.is_empty() && c[0].role_ids.is_empty());
        assert_eq!(
            check(json!({"title": "LA quiz", "roleId": "2"}))[0].role_ids,
            [2]
        );
        let over =
            json!({"title": "Yesterday's sync", "date": {"start": "2026-09-25", "time": "16:00"}});
        assert!(check(over).is_empty());
        for bad in ["soon", "2026-13-40", "é026-09-28", ""] {
            assert_eq!(split_date(bad), None);
        }
    }

    #[test]
    fn pointers_that_restate_a_task_are_dropped() {
        let mut c = check(json!({
            "title": "Advisor meeting",
            "pointers": ["Bring the event calendar", "Room 204, Dean's block"],
        }));
        let task = "Bring the event calendar to the faculty advisor meeting";
        drop_task_echoes(&mut c, &[task.into()]);
        assert_eq!(c[0].pointers, ["Room 204, Dean's block"]);
    }

    #[test]
    fn tasks_point_at_pages_of_the_right_kind() {
        let changes = check(json!({"title": "LA quiz", "date": {"start": "2026-09-28"}}));
        let find = |handle| page_ref(handle, Kind::Thread, &changes, &known());
        let person = |handle| page_ref(handle, Kind::Person, &changes, &known());
        assert_eq!(find("N1"), Some(PageRef::NewRef("N1".into())));
        assert_eq!(find("E1"), Some(PageRef::ExistingId("syn".into())));
        assert_eq!(person("E3"), Some(PageRef::ExistingId("kar".into())));
        assert_eq!((person("E1"), person("N1")), (None, None));
        assert_eq!(find("E3"), None);
        assert_eq!(find("N9"), None);
    }

    #[test]
    fn the_calendar_names_the_next_days() {
        let now = DateTime::parse_from_rfc3339("2026-09-27T11:00:00+05:30").unwrap();
        assert!(calendar_line(&now).starts_with(
            "Calendar: today Sun 2026-09-27, tomorrow Mon 2026-09-28, Tue 2026-09-29"
        ));
    }
}
