//! Port of `packages/ai/src/capture.ts`: turns a jotted note into task and context
//! suggestions for the user to review.
use super::{context_ops as ops, *};
use crate::{
    context::{Candidate, CapturedTask, Change, Kind, PageRef, Review, local_timestamp},
    role_context,
    store::Role,
};
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone};
use serde::Deserialize;

pub const MAX_NOTE: usize = 2000;

pub struct Capture<Tz: TimeZone> {
    text: String,
    now: DateTime<Tz>,
    zone_name: String,
    roles: Vec<Role>,
    known: Vec<Candidate>,
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    tasks: Vec<TaskOp>,
    #[serde(default)]
    context: Vec<ops::EntityOp>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskOp {
    title: String,
    #[serde(default)]
    role_id: Option<String>,
    #[serde(default)]
    horizon: String,
    #[serde(default)]
    due_at: Option<String>,
    #[serde(default)]
    effort_minutes: Option<f64>,
    #[serde(default)]
    priority: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    thread: Option<String>,
    #[serde(default)]
    people: Vec<String>,
}

impl<Tz: TimeZone> Capture<Tz>
where
    Tz::Offset: std::fmt::Display,
{
    pub fn new(
        text: &str,
        now: DateTime<Tz>,
        zone_name: String,
        roles: &[Role],
        known: &[Candidate],
    ) -> Self {
        Self {
            text: text.into(),
            now,
            zone_name,
            roles: roles.to_vec(),
            known: ops::in_handle_order(known),
        }
    }

    pub fn request(&self) -> Request {
        let task = object(json!({
            "title": text("Short imperative, keeping names and specifics: 'Mail Ananya the footfall numbers'"),
            "roleId": optional_text("The matching role's id, or null if unclear"),
            "horizon": one_of(&["daily", "short", "long"], "How far out it sits"),
            "dueAt": optional_text("local date-time in the person's timezone, formatted YYYY-MM-DDTHH:mm with no offset, only if the note states or clearly implies a time"),
            "effortMinutes": {"type": ["integer", "null"], "description": "Rough estimate of the work itself"},
            "priority": one_of(&["normal", "high"], "high only if the note says it's urgent or a priority"),
            "notes": optional_text("Details the note gives that the title, date and effort don't show, or null. Usually null"),
            "thread": optional_text("Handle of the thread the note is plainly about (E1, N1...). Null for an everyday task that only shares a word with one"),
            "people": {
                "type": "array",
                "description": "Handles of the people the task is with or for, usually none",
                "items": {"type": "string"},
            },
        }));
        let prompt = [
            format!(
                "Now: {} local time, {} (timezone {})",
                self.now.format("%Y-%m-%dT%H:%M"),
                self.now.format("%A"),
                self.zone_name
            ),
            ops::calendar_line(&self.now),
            format!(
                "Roles (with what the person has told you about each):\n{}",
                role_context::render_all(&self.roles)
            ),
            ops::render_known(&self.known, &self.roles),
            "<note>".into(),
            clip(&self.text, MAX_NOTE),
            "</note>".into(),
        ];
        Request {
            name: "capture",
            system: include_str!("prompts/capture.md").into(),
            prompt: prompt.join("\n\n"),
            schema: object(json!({"tasks": array(task), "context": ops::schema()})),
            timeout: CAPTURE_TIMEOUT,
        }
    }

    /// Checks the model's answer and turns it into a review. A note the model found
    /// nothing in is kept as a plain task.
    pub fn read(&self, reply: Value) -> Result<Review> {
        let mut reply: Reply = serde_json::from_value(reply)
            .context("The model's answer wasn't in the expected form.")?;
        for op in &mut reply.context {
            ops::tidy_facts(op, &self.text);
        }
        let today = self.now.date_naive();
        let mut changes = ops::validate(reply.context, &self.known, &self.roles, today);
        let titles: Vec<_> = reply.tasks.iter().map(|t| t.title.clone()).collect();
        ops::drop_task_echoes(&mut changes, &titles);
        let tasks: Vec<_> = reply
            .tasks
            .into_iter()
            .filter(|t| !t.title.trim().is_empty())
            .take(5)
            .map(|t| self.task(t, &changes))
            .collect();
        if tasks.is_empty() && changes.is_empty() {
            return Ok(fallback(&self.text));
        }
        link_existing(&tasks, &mut changes, &self.known);
        Ok(Review {
            version: 1,
            text: self.text.clone(),
            used_ai: true,
            tasks,
            changes,
            looked: self.known.iter().map(|e| e.title.clone()).collect(),
        })
    }

    fn task(&self, t: TaskOp, changes: &[Change]) -> CapturedTask {
        let horizon = t.horizon.to_lowercase();
        let page = |handle: &str, kind| ops::page_ref(handle, kind, changes, &self.known);
        let people = t.people.iter().take(4);
        let mut people: Vec<_> = people.filter_map(|p| page(p, Kind::Person)).collect();
        people.dedup();
        let thread = t.thread.as_deref().and_then(|t| page(t, Kind::Thread));
        // Models often name the page and forget the role that comes with it.
        let role_of = |page: &PageRef| match page {
            PageRef::ExistingId(id) => {
                let page = self.known.iter().find(|k| k.id == *id)?;
                page.roles.first().copied()
            }
            PageRef::NewRef(new) => {
                let page = changes.iter().find(|c| c.r#ref == *new)?;
                page.role_ids.first().copied()
            }
        };
        let role = ops::known_role(t.role_id.as_deref(), &self.roles);
        let role = role.or_else(|| thread.iter().chain(&people).find_map(role_of));
        let notes = clip(t.notes.unwrap_or_default().trim(), 10_000);
        CapturedTask {
            title: clip(t.title.trim(), 500),
            role_id: role,
            horizon: match horizon.as_str() {
                "short" | "long" => horizon,
                _ => "daily".into(),
            },
            due_at: t
                .due_at
                .and_then(|due| parse_local(&due, &self.now.timezone())),
            effort_minutes: t
                .effort_minutes
                .map(|m| m.round() as i64)
                .filter(|m| (1..=43_200).contains(m)),
            high_priority: t.priority.eq_ignore_ascii_case("high"),
            notes: (!notes.is_empty()).then_some(notes),
            thread,
            people,
        }
    }
}

/// Linking a task to an existing page is a change too, even with no new facts, so it
/// is listed for approval like the others.
fn link_existing(tasks: &[CapturedTask], changes: &mut Vec<Change>, known: &[Candidate]) {
    for page in tasks.iter().flat_map(CapturedTask::pages) {
        let PageRef::ExistingId(id) = page else {
            continue;
        };
        if changes.iter().any(|c| c.target_id.as_ref() == Some(id)) {
            continue;
        }
        if let Some(target) = known.iter().find(|k| k.id == *id) {
            changes.push(Change {
                r#ref: format!("link:{id}"),
                target_id: Some(id.clone()),
                target_title: Some(target.title.clone()),
                kind: target.kind,
                title: target.title.clone(),
                role_ids: vec![],
                date: None,
                key_dates: vec![],
                pointers: vec![],
                replaces: vec![],
                previous_date: target.span.clone(),
            });
        }
    }
}

/// Prompts ask for wall-clock time; an offset the model adds anyway is respected.
fn parse_local<Tz: TimeZone>(value: &str, zone: &Tz) -> Option<i64> {
    let value = value.trim();
    for format in ["%Y-%m-%dT%H:%M:%S%.f%#z", "%Y-%m-%dT%H:%M%#z"] {
        if let Ok(at) = DateTime::parse_from_str(value, format) {
            return Some(at.timestamp());
        }
    }
    let formats = ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M"];
    let at = formats
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(value, f).ok())
        .or_else(|| {
            let day = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
            day.and_hms_opt(0, 0, 0)
        })?;
    Some(local_timestamp(at, zone))
}

/// Without a model the note becomes one plain task.
pub fn fallback(text: &str) -> Review {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut letters = clean.chars();
    let title: String = letters
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .chain(letters)
        .take(500)
        .collect();
    let urgent = ["urgent", "asap", "priority", "important"];
    let lower = clean.to_lowercase();
    let high_priority = lower
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|w| urgent.contains(&w));
    Review {
        version: 1,
        text: text.into(),
        used_ai: false,
        tasks: vec![CapturedTask {
            title,
            role_id: None,
            horizon: "daily".into(),
            due_at: None,
            effort_minutes: None,
            high_priority,
            notes: None,
            thread: None,
            people: vec![],
        }],
        changes: vec![],
        looked: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn capture() -> Capture<FixedOffset> {
        let now = DateTime::parse_from_rfc3339("2026-09-24T10:00:00+05:30").unwrap();
        let known = ops::tests::known();
        let text = "mail ananya the footfall numbers by tomorrow 6pm and book the seminar hall";
        Capture::new(
            text,
            now,
            "Asia/Kolkata".into(),
            &ops::tests::roles(),
            &known,
        )
    }
    fn at(text: &str) -> Option<i64> {
        Some(DateTime::parse_from_rfc3339(text).unwrap().timestamp())
    }

    #[test]
    fn the_request_carries_the_note_time_roles_and_context() {
        let request = capture().request();
        for part in [
            "Now: 2026-09-24T10:00 local time, Thursday (timezone Asia/Kolkata)",
            "Calendar: today Thu 2026-09-24",
            "- 1: Club",
            "E2 thread \"Mid-sems\"",
            "<note>\n\nmail ananya",
        ] {
            assert!(request.prompt.contains(part), "{part}");
        }
        assert!(request.system.contains("## Context: threads and people"));
    }

    #[test]
    fn schemas_stay_within_what_strict_providers_accept() {
        fn walk(v: &Value, unions: &mut usize) {
            if let Some(map) = v.as_object() {
                if map.get("type") == Some(&json!("object")) {
                    assert_eq!(map["additionalProperties"], json!(false));
                    let names: Vec<_> = map["properties"].as_object().unwrap().keys().collect();
                    let required: Vec<_> = map["required"].as_array().unwrap().iter().collect();
                    assert_eq!(names.len(), required.len());
                }
                let nullable = map.get("type").is_some_and(Value::is_array);
                *unions += (nullable || map.contains_key("anyOf")) as usize;
                for unsupported in ["minimum", "maximum", "maxItems", "oneOf", "not"] {
                    assert!(!map.contains_key(unsupported));
                }
                map.values().for_each(|v| walk(v, unions));
            } else if let Some(list) = v.as_array() {
                list.iter().for_each(|v| walk(v, unions));
            }
        }
        let mut unions = 0;
        walk(&capture().request().schema, &mut unions);
        assert!(unions <= 16, "{unions}");
    }

    #[test]
    fn a_note_splits_into_tasks_with_valid_roles_and_dates() {
        let review = capture()
            .read(json!({"context": [], "tasks": [
                {"title": "Mail Ananya the footfall numbers", "roleId": "1", "horizon": "short", "dueAt": "2026-09-25T18:00:00+05:30", "effortMinutes": 15, "priority": "high", "notes": null, "thread": null},
                {"title": " Book the seminar hall ", "roleId": "ghost", "horizon": "daily", "dueAt": "soon", "effortMinutes": null, "priority": "normal", "notes": " ", "thread": "E1", "people": ["E3", "E1", "N7"]},
            ]}))
            .unwrap();
        let [mail, book] = &review.tasks[..] else {
            panic!()
        };
        assert_eq!((mail.role_id, mail.high_priority), (Some(1), true));
        assert_eq!(mail.due_at, at("2026-09-25T12:30:00Z"));
        assert_eq!(book.title, "Book the seminar hall");
        assert_eq!(
            (book.role_id, book.due_at, &book.notes),
            (Some(1), None, &None),
            "an unknown role gives way to the thread's"
        );
        // The link to a known thread waits for approval like any other change.
        assert_eq!(review.changes.len(), 2);
        assert!(review.changes.iter().all(|c| book.belongs_to(c)));
        assert_eq!(book.people, [PageRef::ExistingId("kar".into())]);
    }

    #[test]
    fn a_task_without_a_role_takes_its_threads() {
        let reply = json!({
            "tasks": [
                {"title": "Revise OS", "thread": "E2"},
                {"title": "Mail the vendor", "thread": "N1"},
                {"title": "Buy milk"},
            ],
            "context": [{"ref": "N1", "kind": "thread", "title": "Banners", "roleId": "1"}],
        });
        let review = capture().read(reply).unwrap();
        let roles: Vec<_> = review.tasks.iter().map(|t| t.role_id).collect();
        assert_eq!(roles, [Some(2), Some(1), None]);
    }

    #[test]
    fn due_times_are_read_in_the_local_zone() {
        let zone = FixedOffset::east_opt(19_800).unwrap();
        let due = |text| parse_local(text, &zone);
        assert_eq!(due("2026-09-25T18:00"), at("2026-09-25T12:30:00Z"));
        assert_eq!(due("2026-09-25T18:00:00Z"), at("2026-09-25T18:00:00Z"));
        assert_eq!(due("2026-09-25T18:00+02:00"), at("2026-09-25T16:00:00Z"));
        assert_eq!(due("2026-09-25"), at("2026-09-24T18:30:00Z"));
        assert_eq!(due("not a date"), None);
    }

    #[test]
    fn without_an_answer_the_note_is_one_plain_task() {
        let review = fallback("  call  the bank ");
        assert_eq!(review.tasks[0].title, "Call the bank");
        assert!(!review.used_ai && !review.tasks[0].high_priority);
        assert!(fallback("urgent: renew passport").tasks[0].high_priority);
        let empty = capture().read(json!({"tasks": [], "context": []})).unwrap();
        assert!(!empty.used_ai);
        assert!(capture().read(json!({"tasks": "none"})).is_err());
    }
}
