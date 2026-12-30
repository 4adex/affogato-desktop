//! Port of Affogato's context model at 53aab7a: `packages/core/src/context.ts`, the
//! labels from `apps/web/src/lib/context-format.ts` and candidate picking from
//! `packages/db/src/context-repo.ts`. Pure: callers pass the time in the user's zone.
use crate::store::Item;
use chrono::{DateTime, Datelike, LocalResult, NaiveDate, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const AUTO_ARCHIVE_AFTER_DAYS: i64 = 7;
pub const STALE_AFTER_DAYS: i64 = 30;
pub const AROUND_HORIZON_DAYS: i64 = 10;
pub const AROUND_LATER_DAYS: i64 = 35;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Thread,
    Person,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Thread => "thread",
            Self::Person => "person",
        }
    }
    pub fn from_name(name: &str) -> Self {
        if name.eq_ignore_ascii_case("person") {
            Self::Person
        } else {
            Self::Thread
        }
    }
}

/// A local day or range of days, optionally with a time of day ("17:00").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub start: NaiveDate,
    #[serde(default)]
    pub end: Option<NaiveDate>,
    #[serde(default)]
    pub time: Option<String>,
}

impl Span {
    pub fn day(start: NaiveDate) -> Self {
        Self {
            start,
            end: None,
            time: None,
        }
    }
    pub fn last_day(&self) -> NaiveDate {
        self.end.unwrap_or(self.start)
    }

    /// The date, end date and time fields of the date editor.
    pub fn parse(start: &str, end: Option<&str>, time: &str) -> Result<Self, &'static str> {
        const DATE: &str = "Use YYYY-MM-DD for dates.";
        let start = parse_day(start).ok_or(DATE)?;
        if let Some(end) = end {
            let end = parse_day(end).ok_or(DATE)?;
            if end < start {
                return Err("The end is before the start.");
            }
            return Ok(Self {
                start,
                end: Some(end).filter(|end| *end > start),
                time: None,
            });
        }
        let time = match time.trim() {
            "" => None,
            time => Some(clean_time(time).ok_or("Use HH:MM for the time.")?),
        };
        Ok(Self {
            start,
            end: None,
            time,
        })
    }

    /// The moment it begins: its time, or 09:00 when it has none.
    pub fn starts_at<Tz: TimeZone>(&self, zone: &Tz) -> i64 {
        let time = self
            .time
            .as_deref()
            .and_then(|t| NaiveTime::parse_from_str(t, "%H:%M").ok())
            .unwrap_or(NaiveTime::from_hms_opt(9, 0, 0).unwrap());
        local_timestamp(self.start.and_time(time), zone)
    }

    /// "Today 17:00", "Tomorrow", "Thu", "27 Oct–28".
    pub fn label(&self, today: NaiveDate) -> String {
        let short = |d: NaiveDate| d.format("%-d %b").to_string();
        if let Some(end) = self.end {
            let end = if end.month() == self.start.month() {
                end.day().to_string()
            } else {
                short(end)
            };
            return format!("{}–{end}", short(self.start));
        }
        let day = match days_until(today, self.start) {
            0 => "Today".into(),
            1 => "Tomorrow".into(),
            -1 => "Yesterday".into(),
            2..=6 => self.start.format("%a").to_string(),
            _ => short(self.start),
        };
        match &self.time {
            Some(time) => format!("{day} {time}"),
            None => day,
        }
    }

    /// "in 30 days", "on now", "past", or nothing when the label already says it.
    pub fn distance(&self, today: NaiveDate) -> Option<String> {
        let n = days_until(today, self.start);
        let over = days_until(today, self.last_day()) < 0;
        if self.end.is_some() && n <= 0 && !over {
            Some("on now".into())
        } else if over {
            Some("past".into())
        } else if n <= 1 {
            None
        } else {
            Some(format!("in {n} days"))
        }
    }
}

pub fn parse_day(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok()
}

/// "9:30" becomes "09:30"; anything that isn't a time of day is dropped.
pub fn clean_time(text: &str) -> Option<String> {
    NaiveTime::parse_from_str(text.trim(), "%H:%M")
        .ok()
        .map(|t| t.format("%H:%M").to_string())
}

/// A wall-clock time in `zone`. A time skipped by a clock change moves an hour on.
pub fn local_timestamp<Tz: TimeZone>(at: chrono::NaiveDateTime, zone: &Tz) -> i64 {
    match zone.from_local_datetime(&at) {
        LocalResult::Single(d) | LocalResult::Ambiguous(d, _) => d.timestamp(),
        LocalResult::None => zone
            .from_local_datetime(&(at + chrono::Duration::hours(1)))
            .earliest()
            .map_or(at.and_utc().timestamp(), |d| d.timestamp()),
    }
}

pub fn days_until(from: NaiveDate, to: NaiveDate) -> i64 {
    (to - from).num_days()
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyDate {
    pub id: String,
    pub label: String,
    pub span: Span,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pointer {
    /// Empty until it is saved.
    pub id: String,
    pub text: String,
    pub indent: bool,
    /// The page each `[[Name]]` in the text means, by [`link_key`].
    pub links: HashMap<String, String>,
    /// What it said before it was replaced, newest first.
    pub earlier: Vec<Earlier>,
}

/// A fact that was true until a newer one replaced it.
#[derive(Clone, Debug, PartialEq)]
pub struct Earlier {
    pub text: String,
    pub until: i64,
}

impl Pointer {
    /// The page a `[[Name]]` in it means, unless that isn't settled.
    pub fn target(&self, name: &str) -> Option<&String> {
        self.links.get(&link_key(name))
    }
}

/// Pointers typed as text, one per line. A line that starts with a space or tab goes under
/// the one before it.
pub fn read_pointers(text: &str) -> Vec<Pointer> {
    let lines = text.lines().filter(|l| !l.trim().is_empty());
    lines
        .enumerate()
        .map(|(i, line)| Pointer {
            id: String::new(),
            text: line.trim().into(),
            indent: i > 0 && line.starts_with([' ', '\t']),
            ..Default::default()
        })
        .collect()
}

/// A thread (something going on) or a person, with everything attached to it.
#[derive(Clone, Debug)]
pub struct Entity {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub roles: Vec<i64>,
    pub span: Option<Span>,
    pub key_dates: Vec<KeyDate>,
    pub pointers: Vec<Pointer>,
    pub summary: Option<String>,
    pub archived: bool,
    /// Opts the thread out of automatic archiving (restored, or "Keep it").
    pub keep: bool,
    pub touched: i64,
    pub open_tasks: usize,
    pub life: Life,
}

impl Entity {
    pub fn is_archived(&self) -> bool {
        matches!(self.life, Life::Archived { .. })
    }
    pub fn links_to(&self, id: &str) -> bool {
        let mut links = self.pointers.iter().flat_map(|p| p.links.values());
        links.any(|to| to == id)
    }
    pub fn matches(&self, query: &str) -> bool {
        let has = |text: &str| text.to_lowercase().contains(query);
        has(&self.title) || self.pointers.iter().any(|p| has(&p.text))
    }
    pub fn next_date(&self, today: NaiveDate) -> Option<&Span> {
        self.span.as_ref().or_else(|| {
            self.key_dates
                .iter()
                .map(|k| &k.span)
                .find(|s| s.start >= today)
        })
    }
}

pub fn link_key(name: &str) -> String {
    name.trim().to_lowercase()
}
pub fn same_name(a: &str, b: &str) -> bool {
    link_key(a) == link_key(b)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Life {
    Active,
    /// Its date is behind it, but follow-ups are still open. Stays until they're done.
    Past {
        days_ago: i64,
        open: usize,
    },
    /// A multi-day thread that ended recently. Asks once, then archives itself.
    Over {
        days_ago: i64,
        open: usize,
        archives_in: Option<i64>,
    },
    /// Undated and untouched for a while. Asks "Still on?".
    Stale {
        days: i64,
    },
    Archived {
        by_you: bool,
    },
}

pub fn lifecycle<Tz: TimeZone>(t: &Entity, now: &DateTime<Tz>) -> Life {
    let today = now.date_naive();
    if t.archived {
        return Life::Archived { by_you: true };
    }
    if t.kind == Kind::Person || t.keep {
        return Life::Active;
    }
    let open = t.open_tasks;
    if let Some(span) = &t.span {
        let days_ago = days_until(span.last_day(), today);
        return if days_ago <= 0 {
            Life::Active
        } else if span.end.is_none() {
            if open > 0 {
                Life::Past { days_ago, open }
            } else {
                Life::Archived { by_you: false }
            }
        } else if open == 0 && days_ago > AUTO_ARCHIVE_AFTER_DAYS {
            Life::Archived { by_you: false }
        } else {
            Life::Over {
                days_ago,
                open,
                archives_in: (open == 0).then_some(AUTO_ARCHIVE_AFTER_DAYS - days_ago + 1),
            }
        };
    }
    // Recurring threads live on their key dates: active while one is ahead.
    if t.key_dates.iter().any(|k| k.span.start >= today) {
        return Life::Active;
    }
    let touched = now
        .timezone()
        .timestamp_opt(t.touched, 0)
        .single()
        .map_or(today, |d| d.date_naive());
    let days = days_until(touched, today);
    if days >= STALE_AFTER_DAYS {
        Life::Stale { days }
    } else {
        Life::Active
    }
}

/// One dated thing on the Around you rail: a thread's own date, or one of its key dates.
#[derive(Clone, Debug)]
pub struct Moment {
    pub key: String,
    pub thread: String,
    pub thread_title: String,
    pub role: Option<i64>,
    /// None for the thread's own date; the key date's label otherwise.
    pub label: Option<String>,
    pub span: Span,
    /// Open tasks on the thread, only on the thread's own moment.
    pub open_tasks: usize,
    pub ongoing: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Around {
    pub today: Vec<Moment>,
    pub upcoming: Vec<Moment>,
}

/// Today's moments (including multi-day threads in progress), the next ten days, and
/// threads a bit further out while they still have open work.
pub fn around_you(entities: &[Entity], today: NaiveDate) -> Around {
    let mut all = Vec::new();
    for t in entities
        .iter()
        .filter(|t| t.kind == Kind::Thread && !t.is_archived())
    {
        let mut add = |key: String, label: Option<String>, span: &Span, open_tasks| {
            all.push(Moment {
                key,
                thread: t.id.clone(),
                thread_title: t.title.clone(),
                role: t.roles.first().copied(),
                label,
                ongoing: span.end.is_some() && span.start <= today && span.last_day() >= today,
                span: span.clone(),
                open_tasks,
            })
        };
        if let Some(span) = &t.span {
            add(t.id.clone(), None, span, t.open_tasks);
        }
        for k in &t.key_dates {
            let key = format!("{}:{}", t.id, k.id);
            add(key, Some(k.label.clone()), &k.span, 0);
        }
    }
    all.sort_by_key(|m| (m.span.start, m.span.time.clone().unwrap_or("00:00".into())));
    let until = |m: &Moment| days_until(today, m.span.start);
    let (now, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|m| m.ongoing || until(m) == 0);
    let (mut upcoming, later): (Vec<_>, Vec<_>) = rest
        .into_iter()
        .filter(|m| until(m) > 0 && until(m) <= AROUND_LATER_DAYS)
        .partition(|m| until(m) <= AROUND_HORIZON_DAYS);
    upcoming.extend(
        later
            .into_iter()
            .filter(|m| m.label.is_none() && m.open_tasks > 0),
    );
    Around {
        today: now,
        upcoming,
    }
}

/// A pointer split into plain text and `[[Name]]` links.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part<'a> {
    Text(&'a str),
    Link(&'a str),
}

pub fn link_parts(text: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut rest = text;
    // How far into `rest` the plain text runs so far.
    let mut plain = 0;
    while let Some(open) = rest[plain..].find("[[").map(|i| i + plain) {
        let inner = &rest[open + 2..];
        let name = inner
            .find(']')
            .filter(|end| inner[*end..].starts_with("]]"));
        match name.filter(|end| !inner[..*end].trim().is_empty()) {
            Some(end) => {
                if open > 0 {
                    parts.push(Part::Text(&rest[..open]));
                }
                parts.push(Part::Link(inner[..end].trim()));
                rest = &inner[end + 2..];
                plain = 0;
            }
            None => plain = open + 2,
        }
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest));
    }
    parts
}

pub fn link_names(text: &str) -> Vec<&str> {
    link_parts(text)
        .into_iter()
        .filter_map(|p| match p {
            Part::Link(name) => Some(name),
            Part::Text(_) => None,
        })
        .collect()
}

/// Rewrites `[[Old]]` to `[[New]]`, ignoring case, after a rename.
pub fn rename_links(text: &str, from: &str, to: &str) -> String {
    link_parts(text)
        .into_iter()
        .map(|p| match p {
            Part::Text(text) => text.to_string(),
            Part::Link(name) if same_name(name, from) => format!("[[{to}]]"),
            Part::Link(name) => format!("[[{name}]]"),
        })
        .collect()
}

/// The text with `[[Name]]` shown as just the name.
pub fn plain(text: &str) -> String {
    link_parts(text)
        .into_iter()
        .map(|p| match p {
            Part::Text(t) | Part::Link(t) => t,
        })
        .collect()
}

pub fn initials(name: &str) -> String {
    let name = name.trim();
    let title = name.split_whitespace().next().unwrap_or_default();
    let known = ["prof", "dr", "mr", "ms", "mrs"];
    let is_title = known.contains(&title.trim_end_matches('.').to_lowercase().as_str());
    let rest = if is_title && name.len() > title.len() {
        &name[title.len()..]
    } else {
        name
    };
    rest.split_whitespace()
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect()
}

// ── proposals ──

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DatedLabel {
    pub label: String,
    pub date: Span,
}

/// A validated change to the context, ready to propose or apply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub r#ref: String,
    /// Set when it adds to something that already exists.
    pub target_id: Option<String>,
    pub target_title: Option<String>,
    pub kind: Kind,
    pub title: String,
    pub role_ids: Vec<i64>,
    pub date: Option<Span>,
    pub key_dates: Vec<DatedLabel>,
    pub pointers: Vec<String>,
    /// Facts that are no longer true, with what is true now.
    #[serde(default)]
    pub replaces: Vec<Replace>,
    pub previous_date: Option<Span>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Replace {
    pub pointer_id: String,
    pub before: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PageRef {
    ExistingId(String),
    NewRef(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturedTask {
    pub title: String,
    pub role_id: Option<i64>,
    pub horizon: String,
    pub due_at: Option<i64>,
    pub effort_minutes: Option<i64>,
    pub high_priority: bool,
    pub notes: Option<String>,
    pub thread: Option<PageRef>,
    #[serde(default)]
    pub people: Vec<PageRef>,
}

impl CapturedTask {
    /// The thread and people it is about.
    pub fn pages(&self) -> impl Iterator<Item = &PageRef> {
        self.thread.iter().chain(&self.people)
    }
    pub fn belongs_to(&self, change: &Change) -> bool {
        self.pages().any(|page| match page {
            PageRef::ExistingId(id) => Some(id) == change.target_id.as_ref(),
            PageRef::NewRef(r) => *r == change.r#ref,
        })
    }
}

/// What a jotted note turned into. Nothing in it is applied until the user accepts it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub version: u8,
    pub text: String,
    pub used_ai: bool,
    pub tasks: Vec<CapturedTask>,
    pub changes: Vec<Change>,
    /// Names of the pages the model was shown.
    #[serde(default)]
    pub looked: Vec<String>,
}

// ── candidates ──

/// What the model is shown about one thread or person.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub roles: Vec<i64>,
    pub span: Option<Span>,
    pub key_dates: Vec<DatedLabel>,
    pub pointers: Vec<Fact>,
    pub open_tasks: Vec<String>,
}

/// A pointer as the model sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub id: String,
    pub text: String,
}

const STOP: &str = "the and for with this that from have has had are was were will would should could about into your you our their them they then than there here what when where which who whom how why all any can not but get got just also some more most very been being its it's i'm i've we're let's need needs next last week today tomorrow tonight please thanks regards dear hi hello mail email sent reply re fwd";

/// Words worth matching on, plus acronyms ("LA", "SE", "OS") kept from the original casing.
pub fn match_tokens(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let lower = text.to_lowercase();
    let word = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "'.-".contains(c);
    for w in lower.split(|c| !word(c)) {
        let w = w.trim_matches(['\'', '.', '-']);
        if w.len() >= 3 && !STOP.split(' ').any(|s| s == w) {
            out.insert(w.to_string());
        }
    }
    for w in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if (2..=5).contains(&w.len()) && w.chars().all(|c| c.is_ascii_uppercase()) {
            out.insert(w.to_lowercase());
        }
    }
    out
}

/// First letters of the words in a title, for matching acronyms.
pub fn acronym(title: &str) -> String {
    title
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// How strongly a piece of text points at an entity.
pub fn relevance<'a>(
    text: &str,
    tokens: &HashSet<String>,
    kind: Kind,
    title: &str,
    pointers: impl Iterator<Item = &'a str>,
) -> f64 {
    let lower_title = title.to_lowercase();
    let mut score = 0.0;
    if lower_title.chars().count() >= 3 && text.to_lowercase().contains(&lower_title) {
        score += 6.0;
    }
    score += 3.0 * match_tokens(title).intersection(tokens).count() as f64;
    let ini = acronym(title);
    if ini.len() >= 2 && (tokens.contains(&ini) || tokens.contains(&ini[..2])) {
        score += 3.0;
    }
    if kind == Kind::Person {
        let first = lower_title.split_whitespace().next().unwrap_or_default();
        let letters: String = first.chars().filter(char::is_ascii_lowercase).collect();
        if first.len() >= 3 && tokens.contains(&letters) {
            score += 4.0;
        }
    }
    let from_pointers: usize = pointers
        .map(|p| match_tokens(p).intersection(tokens).count())
        .sum();
    score + (from_pointers as f64 * 0.5).min(2.0)
}

/// An entity as the model sees it.
pub fn describe(e: &Entity, items: &[Item], pointers: usize, tasks: usize) -> Candidate {
    Candidate {
        id: e.id.clone(),
        kind: e.kind,
        title: e.title.clone(),
        roles: e.roles.clone(),
        span: e.span.clone(),
        key_dates: e
            .key_dates
            .iter()
            .map(|k| DatedLabel {
                label: k.label.clone(),
                date: k.span.clone(),
            })
            .collect(),
        pointers: e
            .pointers
            .iter()
            .take(pointers)
            .map(|p| Fact {
                id: p.id.clone(),
                text: p.text.clone(),
            })
            .collect(),
        open_tasks: items
            .iter()
            .filter(|i| i.entities.contains(&e.id) && i.status == "open")
            .take(tasks)
            .map(|i| i.title.clone())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, FixedOffset};

    fn now() -> DateTime<FixedOffset> {
        // Sunday 11:00 IST.
        DateTime::parse_from_rfc3339("2026-09-27T11:00:00+05:30").unwrap()
    }
    fn day(offset: i64) -> NaiveDate {
        now().date_naive() + Duration::days(offset)
    }
    fn on(offset: i64) -> Option<Span> {
        Some(Span::day(day(offset)))
    }
    fn at(offset: i64, time: &str) -> Option<Span> {
        Some(Span {
            time: Some(time.into()),
            ..Span::day(day(offset))
        })
    }
    fn range(from: i64, to: i64) -> Option<Span> {
        Some(Span {
            end: Some(day(to)),
            ..Span::day(day(from))
        })
    }
    fn key(id: &str, span: Option<Span>) -> KeyDate {
        KeyDate {
            id: id.into(),
            label: id.into(),
            span: span.unwrap(),
        }
    }
    fn thread(id: &str, span: Option<Span>) -> Entity {
        Entity {
            id: id.into(),
            kind: Kind::Thread,
            title: id.into(),
            roles: vec![],
            span,
            key_dates: vec![],
            pointers: vec![],
            summary: None,
            archived: false,
            keep: false,
            touched: now().timestamp(),
            open_tasks: 0,
            life: Life::Active,
        }
    }
    fn life(t: Entity) -> Life {
        lifecycle(&t, &now())
    }

    #[test]
    fn one_day_threads_archive_when_over_unless_work_is_open() {
        assert_eq!(life(thread("t", on(-1))), Life::Archived { by_you: false });
        assert_eq!(life(thread("t", at(0, "17:00"))), Life::Active);
        let open = Entity {
            open_tasks: 1,
            ..thread("t", on(-1))
        };
        assert_eq!(
            life(open),
            Life::Past {
                days_ago: 1,
                open: 1
            }
        );
    }

    #[test]
    fn multi_day_threads_ask_once_then_archive_after_a_week() {
        let over = |open, archives_in| Life::Over {
            days_ago: 2,
            open,
            archives_in,
        };
        assert_eq!(life(thread("t", range(-4, -2))), over(0, Some(6)));
        let open = Entity {
            open_tasks: 1,
            ..thread("t", range(-4, -2))
        };
        assert_eq!(life(open), over(1, None));
        assert_eq!(
            life(thread("t", range(-12, -9))),
            Life::Archived { by_you: false }
        );
        assert_eq!(life(thread("t", range(-1, 1))), Life::Active);
    }

    #[test]
    fn quiet_undated_threads_ask_but_recurring_ones_do_not() {
        let quiet = Entity {
            touched: (now() - Duration::days(41)).timestamp(),
            ..thread("t", None)
        };
        assert_eq!(life(quiet.clone()), Life::Stale { days: 41 });
        let recurring = Entity {
            key_dates: vec![key("Weekly meet", on(7))],
            ..quiet
        };
        assert_eq!(life(recurring), Life::Active);
    }

    #[test]
    fn archive_keep_and_people_come_first() {
        let archived = Entity {
            archived: true,
            ..thread("t", on(5))
        };
        assert_eq!(life(archived), Life::Archived { by_you: true });
        let kept = Entity {
            keep: true,
            ..thread("t", on(-3))
        };
        assert_eq!(life(kept), Life::Active);
        let person = Entity {
            kind: Kind::Person,
            touched: 0,
            ..thread("t", None)
        };
        assert_eq!(life(person), Life::Active);
    }

    #[test]
    fn around_shows_today_ten_days_and_busy_threads_further_out() {
        let threads = [
            Entity {
                key_dates: vec![key("a", on(-7)), key("b", at(0, "17:00"))],
                ..thread("meets", None)
            },
            thread("standup", at(0, "11:30")),
            thread("quiz", on(1)),
            Entity {
                open_tasks: 2,
                key_dates: vec![key("c", on(6))],
                ..thread("syntax", range(30, 31))
            },
            thread("far", on(30)),
            Entity {
                life: Life::Archived { by_you: true },
                ..thread("gone", on(0))
            },
            thread("midsems", range(-1, 3)),
        ];
        let around = around_you(&threads, day(0));
        let keys = |m: &[Moment]| m.iter().map(|m| m.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&around.today), ["midsems", "standup", "meets:b"]);
        assert!(around.today[0].ongoing);
        assert_eq!(keys(&around.upcoming), ["quiz", "syntax:c", "syntax"]);
    }

    #[test]
    fn typed_lines_become_pointers() {
        let read = read_pointers("Venue: LHC\n\n  ask Rao \n\tRoom 204\nBudget");
        let read: Vec<_> = read.iter().map(|p| (p.text.as_str(), p.indent)).collect();
        let want = [
            ("Venue: LHC", false),
            ("ask Rao", true),
            ("Room 204", true),
            ("Budget", false),
        ];
        assert_eq!(read, want);
    }

    #[test]
    fn links_are_found_and_renamed() {
        let text = "confirm with [[Kartik]] and [[ Syntax Error ]]";
        assert_eq!(link_names(text), ["Kartik", "Syntax Error"]);
        assert_eq!(plain(text), "confirm with Kartik and Syntax Error");
        assert_eq!(
            rename_links("ask [[kartik]] today", "Kartik", "Kartik Mehta"),
            "ask [[Kartik Mehta]] today"
        );
        for odd in ["a [[ b", "[[]] x", "[[a] b]]", "é [[", "]] [["] {
            assert_eq!(link_parts(odd), [Part::Text(odd)]);
        }
    }

    #[test]
    fn labels_match_the_source() {
        let label = |s: Option<Span>| s.unwrap().label(day(0));
        assert_eq!(label(at(0, "17:00")), "Today 17:00");
        assert_eq!(label(on(1)), "Tomorrow");
        assert_eq!(label(on(-1)), "Yesterday");
        assert_eq!(label(on(4)), "Thu");
        assert_eq!(label(range(30, 31)), "27 Oct–28");
        assert_eq!(label(range(0, 10)), "27 Sep–7 Oct");
        let distance = |s: Option<Span>| s.unwrap().distance(day(0));
        assert_eq!(distance(on(30)).as_deref(), Some("in 30 days"));
        assert_eq!(distance(range(-1, 2)).as_deref(), Some("on now"));
        assert_eq!(distance(on(-2)).as_deref(), Some("past"));
        assert_eq!(distance(on(1)), None);
    }

    #[test]
    fn date_fields_are_checked() {
        let ok = Span::parse("2026-10-12", Some("2026-10-18"), "09:00").unwrap();
        assert_eq!((ok.end, ok.time), (parse_day("2026-10-18"), None));
        assert_eq!(
            Span::parse("2026-10-12", None, "9:30").unwrap().time,
            Some("09:30".into())
        );
        assert!(Span::parse("2026-10-12", Some("2026-10-01"), "").is_err());
        assert!(Span::parse("12/10/2026", None, "").is_err());
        assert!(Span::parse("2026-10-12", None, "25:00").is_err());
        assert_eq!(
            Span::parse("2026-09-27", None, "")
                .unwrap()
                .starts_at(&now().timezone()),
            now().timestamp() - 2 * 3600
        );
    }

    #[test]
    fn relevance_matches_names_words_and_acronyms() {
        let score = |text: &str, kind, title, pointers: &[&str]| {
            let pointers = pointers.iter().copied();
            relevance(text, &match_tokens(text), kind, title, pointers)
        };
        use Kind::*;
        assert!(score("mail kartik about the venue", Person, "Kartik", &[]) >= 3.);
        assert!(
            score(
                "LA quiz shifted to Tuesday",
                Thread,
                "Linear Algebra quiz",
                &[]
            ) >= 3.
        );
        assert!(score("sponsors for syntax error?", Thread, "Syntax Error", &[]) >= 6.);
        assert!(score("SE budget due friday", Thread, "Syntax Error", &[]) >= 3.);
        assert_eq!(
            score("call the bank tomorrow please", Thread, "Syntax Error", &[]),
            0.
        );
        assert_eq!(score("reply to the email", Thread, "Mid-sems", &[]), 0.);
        let pointers = ["Venue: LHC, confirm with [[Kartik]]"];
        assert_eq!(
            score("book LHC for the event", Thread, "Syntax Error", &pointers),
            0.5
        );
    }

    #[test]
    fn initials_skip_titles() {
        assert_eq!(initials("Prof. Anil Rao"), "AR");
        assert_eq!(initials("kartik"), "K");
        assert_eq!(initials("Dr"), "D");
    }
}
