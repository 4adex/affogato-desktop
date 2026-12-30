//! Port of `packages/ai/src/commentary.ts`: short notes on a board the scheduler has
//! already ranked. The model can't add, drop or reorder anything.
use super::*;
use crate::{
    role_context,
    scheduler::{PlanItem, Reason},
    store::Role,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

const MAX_NOTE: usize = 240;
/// How many of the first items the summary is about.
const TOP: usize = 3;

/// What the model wrote about the board, kept until what it was written about changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Commentary {
    day: String,
    summary: Option<String>,
    /// The items the summary is about, by [`stamp`].
    top: Vec<String>,
    /// By item key.
    notes: HashMap<String, Written>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Written {
    /// The [`stamp`] of the item it was written for.
    of: String,
    /// Empty when the model had nothing to say, so it isn't asked again.
    text: String,
}

/// Stands for everything a note rests on. Reasons that count time make it last a day.
fn stamp(item: &PlanItem, day: &str, tone: &str) -> String {
    let mut hash = DefaultHasher::new();
    (
        item.key(),
        &item.item.title,
        item.item.role,
        item.estimate(),
    )
        .hash(&mut hash);
    tone.trim().hash(&mut hash);
    for r in &item.reasons {
        match r {
            // Only says that it suits the time picked in What now.
            Reason::FitsWindow { .. } => continue,
            Reason::Pinned
            | Reason::HighPriority
            | Reason::QuickWin { .. }
            | Reason::QuotaOnTrack => {}
            _ => day.hash(&mut hash),
        }
        reason(r)["code"].as_str().hash(&mut hash);
    }
    format!("{:x}", hash.finish())
}

fn top(board: &[PlanItem], day: &str, tone: &str) -> Vec<String> {
    let top = board.iter().take(TOP);
    top.map(|i| stamp(i, day, tone)).collect()
}

impl Commentary {
    pub fn note(&self, item: &PlanItem, day: &str, tone: &str) -> Option<&str> {
        let note = self.notes.get(&item.key())?;
        (note.of == stamp(item, day, tone) && !note.text.is_empty()).then_some(&note.text)
    }

    /// Today's summary, as long as the item it leads with is still on the board.
    pub fn summary(&self, board: &[PlanItem], day: &str, tone: &str) -> Option<&str> {
        let first = self.top.first()?;
        let there = board.iter().any(|i| stamp(i, day, tone) == *first);
        self.summary.as_deref().filter(|_| self.day == day && there)
    }

    /// The items to ask the model about: those without a note, and the first few when the
    /// summary no longer fits. Empty when everything is written already.
    pub fn missing(&self, board: &[PlanItem], day: &str, tone: &str) -> Vec<PlanItem> {
        let stale = self.day != day || self.top != top(board, day, tone);
        let written = |i: &PlanItem| {
            let note = self.notes.get(&i.key());
            note.is_some_and(|n| n.of == stamp(i, day, tone))
        };
        let items = board.iter().enumerate();
        let items = items.filter(|(at, i)| !written(i) || stale && *at < TOP);
        items.map(|(_, i)| i.clone()).collect()
    }

    /// Adds the model's answer about `asked`, keeping the notes that still hold.
    pub fn read(
        &self,
        reply: Value,
        asked: &[PlanItem],
        board: &[PlanItem],
        day: &str,
        tone: &str,
    ) -> Result<Self> {
        let reply: Reply = serde_json::from_value(reply)
            .context("The model's answer wasn't in the expected form.")?;
        let mut new = self.clone();
        for item in asked {
            let key = item.key();
            let note = reply.items.iter().find(|n| n.key == key);
            let text = note.map_or("", |n| n.text.trim());
            let written = Written {
                of: stamp(item, day, tone),
                text: clip(first_sentences(text, 2), MAX_NOTE),
            };
            new.notes.insert(key, written);
        }
        let now = top(board, day, tone);
        if new.day != day || new.top != now {
            new.summary = grounded_summary(&reply.summary, board);
            (new.day, new.top) = (day.into(), now);
        }
        Ok(new)
    }

    /// Forgets notes for items that are gone.
    pub fn keep(&mut self, still_there: impl Fn(&str) -> bool) {
        self.notes.retain(|key, _| still_there(key));
    }
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    summary: String,
    #[serde(default)]
    items: Vec<Note>,
}
#[derive(Deserialize)]
struct Note {
    key: String,
    text: String,
}

/// `now` is an ISO time, and `zone` the name of the user's timezone.
pub fn request(now: &str, zone: &str, tone: &str, roles: &[Role], items: &[PlanItem]) -> Request {
    let role_name = |id: Option<i64>| {
        let role = roles.iter().find(|r| Some(r.id) == id);
        role.map_or("unassigned", |r| &r.name)
    };
    let lines = items.iter().enumerate().map(|(i, item)| {
        json!({
            "key": item.key(),
            "rank": i + 1,
            "kind": if item.is_goal() { "goal_session" } else { "task" },
            "title": item.item.title,
            "role": role_name(item.item.role),
            "reasons": item.reasons.iter().map(reason).collect::<Vec<_>>(),
        })
        .to_string()
    });
    let mut prompt = vec![
        format!("Now: {now} (timezone {zone})"),
        format!("Their roles:\n{}", role_context::render_all(roles)),
    ];
    if !tone.trim().is_empty() {
        prompt.push(format!("How they like to be spoken to: {}", tone.trim()));
    }
    let lines = lines.collect::<Vec<_>>().join("\n");
    prompt.push(format!("Items, in ranked order:\n{lines}"));
    Request {
        name: "commentary",
        system: include_str!("prompts/commentary.md").into(),
        prompt: prompt.join("\n\n"),
        schema: object(json!({
            "summary": text("One short sentence, or two at most, under 30 words in all, spoken to the person: what deserves attention first and why, naming it. Never describe the board or these notes."),
            "items": array(object(json!({
                "key": text("The item's exact key"),
                "text": text("One short sentence, under 15 words."),
            }))),
        })),
        timeout: FAST_TIMEOUT,
    }
}

/// Reasons as the source's scheduler names them.
fn reason(r: &Reason) -> Value {
    match r {
        Reason::Pinned => json!({"code": "pinned"}),
        Reason::HighPriority => json!({"code": "high_priority"}),
        Reason::Overdue { hours } => json!({"code": "overdue", "hoursOverdue": hours}),
        Reason::DeadlineNear { hours } => json!({"code": "deadline_near", "hoursLeft": hours}),
        Reason::DeadlineTight { slack_hours } => {
            json!({"code": "deadline_tight", "slackHours": slack_hours})
        }
        Reason::ThreadSoon { title, hours } => {
            json!({"code": "thread_soon", "threadTitle": title, "hoursLeft": hours})
        }
        Reason::QuotaBehind {
            done,
            target,
            days_left,
        } => json!({"code": "quota_behind", "done": done, "target": target, "daysLeft": days_left}),
        Reason::QuotaOnTrack => json!({"code": "quota_on_track"}),
        Reason::QuickWin { minutes } => json!({"code": "quick_win", "effortMinutes": minutes}),
        Reason::Lingering { days } => json!({"code": "lingering", "daysOld": days}),
        Reason::LongTermUntouched { days } => {
            json!({"code": "long_term_untouched", "daysSinceTouched": days})
        }
        Reason::RoleNeglected { role, days } => {
            json!({"code": "role_neglected", "roleName": role, "daysSince": days})
        }
        Reason::FitsWindow { minutes } => json!({"code": "fits_window", "minutes": minutes}),
    }
}

/// Keeps the summary only if it names at least one of the top items; weaker models drift
/// into generic lines about "your items", and the template beats that.
fn grounded_summary(summary: &str, items: &[PlanItem]) -> Option<String> {
    let text = clip(summary.trim(), 1000);
    let lower = text.to_lowercase();
    let named = items.iter().take(3).any(|i| {
        let title = i.item.title.to_lowercase();
        let mut words = title.split(|c: char| !c.is_alphanumeric());
        words.any(|w| w.chars().count() >= 4 && lower.contains(w))
    });
    named.then(|| first_sentences(&text, 2).to_string())
}

/// The first `most` sentences. The dot in "Dr. Rao" doesn't end one.
fn first_sentences(text: &str, most: usize) -> &str {
    let mut ends = text.char_indices().filter(|(i, c)| {
        let after = &text[i + c.len_utf8()..];
        let word = text[..*i].rsplit(char::is_whitespace).next();
        let title = ["dr", "mr", "mrs", "ms", "prof", "st", "no", "vs"];
        let short = title.contains(&word.unwrap_or_default().to_lowercase().as_str());
        let end = matches!(c, '.' | '!' | '?') && after.starts_with(char::is_whitespace);
        end && !(short && *c == '.')
    });
    match ends.nth(most - 1) {
        Some((i, _)) => &text[..=i],
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Item;

    fn board() -> Vec<PlanItem> {
        let item = Item {
            id: "a".into(),
            title: "DBMS assignment".into(),
            effort: Some(10),
            ..Item::default()
        };
        vec![PlanItem {
            item,
            score: 1.0,
            reasons: vec![Reason::QuickWin { minutes: 10 }],
        }]
    }

    #[test]
    fn the_request_lists_items_with_their_reasons() {
        let r = request("2026-09-24T10:00", "Asia/Kolkata", "Short.", &[], &board());
        assert!(r.prompt.contains("\"key\":\"task:a\""));
        assert!(r.prompt.contains("\"code\":\"quick_win\""));
        assert!(r.prompt.contains("How they like to be spoken to: Short."));
    }

    fn reply(note: &str) -> Value {
        json!({
            "summary": "The DBMS assignment is quick. Two. Three.",
            "items": [
                {"key": "task:a", "text": note},
                {"key": "task:invented", "text": "Do this too."},
            ],
        })
    }

    #[test]
    fn answers_are_kept_short_and_to_the_board() {
        let (b, day) = (board(), "2026-09-24");
        let none = Commentary::default();
        let c = none
            .read(reply(" Ask Dr. Rao. Quick one. Third. "), &b, &b, day, "")
            .unwrap();
        assert_eq!(c.notes.len(), 1);
        assert_eq!(c.note(&b[0], day, ""), Some("Ask Dr. Rao. Quick one."));
        let summary = c.summary(&b, day, "");
        assert_eq!(summary, Some("The DBMS assignment is quick. Two."));
        assert_eq!(c.summary(&[], day, ""), None);
        assert_eq!(grounded_summary("A light day.", &b), None);
    }

    #[test]
    fn only_what_changed_is_asked_about_again() {
        let (monday, tuesday) = ("2026-09-28", "2026-09-29");
        let named = |id: &str, reasons: &[Reason]| {
            let mut item = board().remove(0);
            item.item.id = id.into();
            item.reasons = reasons.to_vec();
            item
        };
        let near = |hours| Reason::DeadlineNear { hours };
        let quick = Reason::QuickWin { minutes: 10 };
        let mut b = vec![
            named("a", std::slice::from_ref(&quick)),
            named("b", &[near(20.0)]),
            named("c", std::slice::from_ref(&quick)),
            named("d", std::slice::from_ref(&quick)),
        ];
        let keys = |c: &Commentary, b: &[PlanItem], day| {
            let items = c.missing(b, day, "").into_iter();
            items.map(|i| i.item.id).collect::<String>()
        };
        let none = Commentary::default();
        assert_eq!(keys(&none, &b, monday), "abcd");
        let c = none.read(reply("Note."), &b, &b, monday, "").unwrap();
        assert_eq!(keys(&c, &b, monday), "");
        // Hours passing, or a time picked in What now, change nothing.
        b[1].reasons = vec![near(12.0), Reason::FitsWindow { minutes: 30 }];
        assert_eq!(keys(&c, &b, monday), "");
        // A new task further down asks about that one alone.
        b.push(named("e", std::slice::from_ref(&quick)));
        assert_eq!(keys(&c, &b, monday), "e");
        let c = c.read(reply("Note."), &b[4..], &b, monday, "").unwrap();
        assert_eq!(keys(&c, &b, monday), "");
        assert!(c.note(&b[0], monday, "").is_some());
        // A renamed task loses its note, and the next day only wants the first few.
        b[3].item.title = "Renamed".into();
        assert_eq!(c.note(&b[3], monday, ""), None);
        assert_eq!(keys(&c, &b, monday), "d");
        assert_eq!(keys(&c, &b, tuesday), "abcd");
        assert_eq!(c.missing(&b, monday, "Blunt").len(), 5);
    }
}
