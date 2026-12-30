//! Port of Affogato's `packages/core/src/scheduler` (plan, quota, reasons, time)
//! and the template summary from `packages/api/src/board.ts`, at 53aab7a.
//! Pure: same input, same plan.
use crate::context::Entity;
use crate::store::{Item, Role, Session};
use chrono::{DateTime, Datelike, Duration, TimeZone};
use std::collections::HashMap;

pub const BOARD_LIMIT: usize = 12;
/// What now looks past the visible board, as the source's `loadWhatNow` does.
pub const WHAT_NOW_LIMIT: usize = 50;

const DEADLINE_WINDOW_HOURS: f64 = 72.0;
const ROLE_NEGLECTED_DAYS: i64 = 5;

#[derive(Clone, Debug, PartialEq)]
pub enum Reason {
    Pinned,
    HighPriority,
    Overdue {
        hours: f64,
    },
    DeadlineNear {
        hours: f64,
    },
    DeadlineTight {
        slack_hours: f64,
    },
    /// No due date of its own, but its context thread is coming up.
    ThreadSoon {
        title: String,
        hours: f64,
    },
    QuotaBehind {
        done: i64,
        target: i64,
        days_left: i64,
    },
    QuotaOnTrack,
    QuickWin {
        minutes: i64,
    },
    Lingering {
        days: i64,
    },
    LongTermUntouched {
        days: i64,
    },
    RoleNeglected {
        role: String,
        days: i64,
    },
    FitsWindow {
        minutes: i64,
    },
}

fn plural(n: i64, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn format_hours(hours: f64) -> String {
    if hours < 1.0 {
        plural(((hours * 60.0).round() as i64).max(1), "minute")
    } else if hours < 48.0 {
        plural(hours.round() as i64, "hour")
    } else {
        plural((hours / 24.0).round() as i64, "day")
    }
}

impl Reason {
    pub fn describe(&self) -> String {
        match self {
            Self::Pinned => "You pinned this.".into(),
            Self::HighPriority => "You marked this as a priority.".into(),
            Self::Overdue { hours } => format!("Overdue by {}.", format_hours(*hours)),
            Self::DeadlineNear { hours } => format!("Due in {}.", format_hours(*hours)),
            Self::DeadlineTight { slack_hours } if *slack_hours < 0.0 => {
                "Needs more time than you have before it's due.".into()
            }
            Self::DeadlineTight { .. } => "Not much slack left before the deadline.".into(),
            Self::ThreadSoon { title, hours } if *hours < 1.0 => {
                format!("{title} is starting now.")
            }
            Self::ThreadSoon { title, hours } => format!("{title} is in {}.", format_hours(*hours)),
            Self::QuotaBehind {
                done,
                target,
                days_left,
            } => {
                let left = target - done;
                let days = plural(*days_left, "day");
                if left > *days_left {
                    format!(
                        "{left} to go and {days} left, so the week's target is out of reach. A sitting today still counts."
                    )
                } else if left == *days_left {
                    format!(
                        "{left} to go and {days} left, so a sitting today keeps the week on track."
                    )
                } else {
                    format!("{left} to go with {days} left. Today would be a good day for one.")
                }
            }
            Self::QuotaOnTrack => {
                "On track for the week. A sitting today is a bonus, not a must.".into()
            }
            Self::QuickWin { minutes } => {
                format!("Quick one, about {}.", plural(*minutes, "minute"))
            }
            Self::Lingering { days } => format!("Has been sitting for {}.", plural(*days, "day")),
            Self::LongTermUntouched { days } => {
                format!("Untouched for {}.", plural(*days, "day"))
            }
            Self::RoleNeglected { role, days } => {
                format!("Nothing done as {role} in {}.", plural(*days, "day"))
            }
            Self::FitsWindow { minutes } => {
                format!("Fits in your {}.", plural(*minutes, "minute"))
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlanItem {
    pub item: Item,
    pub score: f64,
    pub reasons: Vec<Reason>,
}

impl PlanItem {
    pub fn is_goal(&self) -> bool {
        self.item.kind == "goal"
    }
    pub fn key(&self) -> String {
        format!("{}:{}", self.item.kind, self.item.id)
    }
    pub fn estimate(&self) -> Option<i64> {
        if self.is_goal() {
            Some(self.item.duration)
        } else {
            self.item.effort
        }
    }
    pub fn note(&self) -> String {
        if self.reasons.is_empty() {
            return "On your list.".into();
        }
        self.reasons
            .iter()
            .take(2)
            .map(Reason::describe)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

pub struct PlanInput<'a, Tz: TimeZone> {
    pub now: DateTime<Tz>,
    /// ISO weekday, 1 = Monday.
    pub week_starts_on: u32,
    pub work_hours_per_day: f64,
    pub roles: &'a [Role],
    pub items: &'a [Item],
    pub sessions: &'a [Session],
    /// Goals skipped for today.
    pub skipped: &'a [String],
    pub last_activity: HashMap<i64, i64>,
    /// Name and start of each dated context thread, by id.
    pub threads: HashMap<String, (String, i64)>,
}

fn hours_between(from: i64, to: i64) -> f64 {
    (to - from) as f64 / 3600.0
}
fn days_between(from: i64, to: i64) -> i64 {
    (to - from).div_euclid(86_400)
}

fn role_multiplier(role: Option<i64>, roles: &[Role]) -> f64 {
    role.and_then(|id| roles.iter().find(|r| r.id == id))
        .map_or(1.0, |r| 0.7 + r.priority as f64 * 0.1)
}

fn score_task<Tz: TimeZone>(task: &Item, input: &PlanInput<Tz>) -> (f64, Vec<Reason>) {
    let now = input.now.timestamp();
    let mut score = 0.0;
    let mut reasons = Vec::new();
    if let Some(due) = task.due {
        let left = hours_between(now, due);
        if left < 0.0 {
            score += 500.0 + (-left).min(72.0);
            reasons.push(Reason::Overdue { hours: -left });
        } else {
            if left <= DEADLINE_WINDOW_HOURS {
                score += 300.0 * (1.0 - left / DEADLINE_WINDOW_HOURS);
                reasons.push(Reason::DeadlineNear { hours: left });
            }
            if let Some(effort) = task.effort.filter(|m| *m > 0) {
                let effort = effort as f64 / 60.0;
                let slack_hours = left / 24.0 * input.work_hours_per_day - effort;
                if slack_hours < effort {
                    score += 150.0;
                    reasons.push(Reason::DeadlineTight { slack_hours });
                }
            }
        }
    }
    // No deadline of its own: the thread's date stands in for one, a little softer,
    // since the work may be due some time before the thing itself.
    // With several threads, the first one coming up counts.
    let threads = task.entities.iter().filter_map(|id| input.threads.get(id));
    let soonest = threads
        .map(|(title, at)| (title, hours_between(now, *at)))
        .filter(|(_, hours)| (0.0..=DEADLINE_WINDOW_HOURS).contains(hours))
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let (None, Some((title, hours))) = (task.due, soonest) {
        score += 240.0 * (1.0 - hours / DEADLINE_WINDOW_HOURS);
        reasons.push(Reason::ThreadSoon {
            title: title.clone(),
            hours,
        });
    }
    match task.horizon.as_str() {
        "daily" => {
            score += 80.0;
            let days = days_between(task.created, now);
            if days >= 2 {
                score += (days as f64 * 10.0).min(60.0);
                reasons.push(Reason::Lingering { days });
            }
        }
        "short" => score += 60.0,
        _ => {
            score += 30.0;
            let days = days_between(task.touched, now);
            if days >= 7 {
                score += 60.0;
                reasons.push(Reason::LongTermUntouched { days });
            }
        }
    }
    if let Some(minutes) = task.effort.filter(|m| *m <= 15) {
        score += 40.0;
        reasons.push(Reason::QuickWin { minutes });
    }
    if task.priority {
        score += 220.0;
        reasons.insert(0, Reason::HighPriority);
    }
    score *= role_multiplier(task.role, input.roles);
    if task.pinned {
        score += 1000.0;
        reasons.insert(0, Reason::Pinned);
    }
    (score, reasons)
}

pub fn build_plan<Tz: TimeZone>(input: &PlanInput<Tz>, limit: usize) -> Vec<PlanItem> {
    let now = input.now.timestamp();
    let mut plan = Vec::new();
    for item in input.items.iter().filter(|i| i.status == "open") {
        let (score, reasons) = if item.kind == "goal" {
            if input.skipped.contains(&item.id) {
                continue;
            }
            let week = goal_week(item, input.sessions, &input.now, input.week_starts_on);
            // One sitting a day is enough unless the week can't be finished otherwise.
            if week.remaining == 0 || (week.done_today && week.pressure <= 1.0) {
                continue;
            }
            let reason = if week.pressure >= 0.75 {
                Reason::QuotaBehind {
                    done: week.done,
                    target: week.target,
                    days_left: week.days_left,
                }
            } else {
                Reason::QuotaOnTrack
            };
            let score = week.pressure.min(1.0) * 200.0 * role_multiplier(item.role, input.roles);
            (score, vec![reason])
        } else {
            if item.snoozed.is_some_and(|until| until > now) {
                continue;
            }
            score_task(item, input)
        };
        plan.push(PlanItem {
            item: item.clone(),
            score,
            reasons,
        });
    }
    boost_neglected_roles(&mut plan, input);
    plan.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.is_goal().cmp(&a.is_goal()))
            .then_with(|| a.item.id.cmp(&b.item.id))
    });
    plan.truncate(limit);
    plan
}

/// Boost the top item of any role the user hasn't acted in for a while.
fn boost_neglected_roles<Tz: TimeZone>(plan: &mut [PlanItem], input: &PlanInput<Tz>) {
    for role in input.roles {
        let Some(last) = input.last_activity.get(&role.id) else {
            continue;
        };
        let days = days_between(*last, input.now.timestamp());
        if days < ROLE_NEGLECTED_DAYS {
            continue;
        }
        let mut top: Option<&mut PlanItem> = None;
        for item in plan.iter_mut().filter(|i| i.item.role == Some(role.id)) {
            if top.as_ref().is_none_or(|t| item.score > t.score) {
                top = Some(item);
            }
        }
        if let Some(top) = top {
            top.score += 50.0;
            top.reasons.push(Reason::RoleNeglected {
                role: role.name.clone(),
                days,
            });
        }
    }
}

/// Last time each role saw a completed task or session, from the role's creation on.
pub fn last_activity(roles: &[Role], items: &[Item], sessions: &[Session]) -> HashMap<i64, i64> {
    let mut last: HashMap<i64, i64> = roles.iter().map(|r| (r.id, r.created)).collect();
    let mut bump = |role: Option<i64>, at: i64| {
        if let Some(entry) = role.and_then(|r| last.get_mut(&r)) {
            *entry = (*entry).max(at);
        }
    };
    for item in items.iter().filter(|i| i.kind == "task") {
        if let Some(at) = item.completed {
            bump(item.role, at);
        }
    }
    for session in sessions {
        let goal = items
            .iter()
            .find(|i| i.id == session.item && matches!(i.status.as_str(), "open" | "paused"));
        bump(goal.and_then(|g| g.role), session.at);
    }
    last
}

/// Dates of the threads tasks can belong to. Ones the user archived don't count.
pub fn thread_dates<Tz: TimeZone>(
    entities: &[Entity],
    zone: &Tz,
) -> HashMap<String, (String, i64)> {
    entities
        .iter()
        .filter(|e| !e.archived)
        .filter_map(|e| {
            let at = e.span.as_ref()?.starts_at(zone);
            Some((e.id.clone(), (e.title.clone(), at)))
        })
        .collect()
}

/// "I have N minutes": must-dos that don't fit, then what fits, then unknown effort.
pub fn what_now(plan: &[PlanItem], minutes: i64) -> Vec<PlanItem> {
    let (mut must, mut fits, mut unknown) = (Vec::new(), Vec::new(), Vec::new());
    for item in plan {
        let urgent = item.reasons.iter().any(|r| {
            matches!(
                r,
                Reason::Overdue { .. } | Reason::Pinned | Reason::HighPriority
            )
        });
        match item.estimate() {
            None => unknown.push(item.clone()),
            Some(m) if m <= minutes => {
                let mut item = item.clone();
                item.reasons.push(Reason::FitsWindow { minutes });
                fits.push(item);
            }
            Some(_) if urgent => must.push(item.clone()),
            Some(_) => {}
        }
    }
    must.extend(fits);
    must.extend(unknown);
    must.truncate(3);
    must
}

#[derive(Clone, Debug, PartialEq)]
pub struct GoalWeek {
    pub start: i64,
    pub done: i64,
    pub target: i64,
    pub remaining: i64,
    pub days_left: i64,
    pub pressure: f64,
    pub done_today: bool,
}

/// Start and end of the local week, and days left including today.
pub fn week_bounds<Tz: TimeZone>(now: &DateTime<Tz>, week_starts_on: u32) -> (i64, i64, i64) {
    let offset = (now.weekday().number_from_monday() + 7 - week_starts_on) % 7;
    let start = now.date_naive() - Duration::days(offset as i64);
    let midnight = |day: chrono::NaiveDate| {
        let zone = now.timezone();
        // Some zones skip midnight when clocks change; take the first valid hour.
        (0..24)
            .find_map(|h| {
                zone.from_local_datetime(&day.and_hms_opt(h, 0, 0).unwrap())
                    .earliest()
            })
            .expect("every local day has a valid hour")
            .timestamp()
    };
    (
        midnight(start),
        midnight(start + Duration::days(7)),
        7 - offset as i64,
    )
}

pub fn same_day<Tz: TimeZone>(at: i64, now: &DateTime<Tz>) -> bool {
    now.timezone()
        .timestamp_opt(at, 0)
        .single()
        .is_some_and(|d| d.date_naive() == now.date_naive())
}

pub fn goal_week<Tz: TimeZone>(
    goal: &Item,
    sessions: &[Session],
    now: &DateTime<Tz>,
    week_starts_on: u32,
) -> GoalWeek {
    let (start, end, days_left) = week_bounds(now, week_starts_on);
    let this_week: Vec<_> = sessions
        .iter()
        .filter(|s| s.item == goal.id && s.at >= start && s.at < end)
        .collect();
    let done = this_week.len() as i64;
    let remaining = (goal.frequency - done).max(0);
    GoalWeek {
        start,
        done,
        target: goal.frequency,
        remaining,
        days_left,
        pressure: remaining as f64 / days_left as f64,
        done_today: this_week.iter().any(|s| same_day(s.at, now)),
    }
}

const WEEK: i64 = 7 * 86_400;

#[derive(Clone, Debug, PartialEq)]
pub struct WeekRecord {
    pub start: i64,
    pub done: i64,
    pub met: bool,
}

/// The last `count` completed weeks, oldest first. The current week is excluded.
pub fn recent_weeks<Tz: TimeZone>(
    goal: &Item,
    sessions: &[Session],
    now: &DateTime<Tz>,
    week_starts_on: u32,
    count: i64,
) -> Vec<WeekRecord> {
    let (current, ..) = week_bounds(now, week_starts_on);
    (1..=count)
        .rev()
        .map(|i| {
            let start = current - i * WEEK;
            let done = sessions
                .iter()
                .filter(|s| s.item == goal.id && s.at >= start && s.at < start + WEEK)
                .count() as i64;
            WeekRecord {
                start,
                done,
                met: done >= goal.frequency,
            }
        })
        .collect()
}

/// Suggest a lower cadence after two missed weeks in a row.
pub fn renegotiation(goal: &Item, weeks: &[WeekRecord]) -> Option<i64> {
    let tracked: Vec<_> = weeks
        .iter()
        .filter(|w| w.start >= goal.created - WEEK)
        .collect();
    let last_two = tracked.iter().rev().take(2);
    if tracked.len() < 2 || last_two.clone().any(|w| w.met) {
        return None;
    }
    Some((goal.frequency - 1).max(1))
}

/// Plain overview of the day, built from the scheduler's reasons.
pub fn template_summary(items: &[PlanItem]) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    let is_overdue = |i: &&PlanItem| {
        i.reasons
            .iter()
            .any(|r| matches!(r, Reason::Overdue { .. }))
    };
    let mut hats: Vec<_> = items.iter().filter_map(|i| i.item.role).collect();
    hats.sort_unstable();
    hats.dedup();
    let late = items.iter().filter(is_overdue).count();
    let soon = items
        .iter()
        .filter(|i| {
            !is_overdue(i)
                && i.reasons
                    .iter()
                    .any(|r| matches!(r, Reason::DeadlineNear { .. }))
        })
        .count();
    let goal = items.iter().find(|i| {
        i.is_goal()
            && i.reasons
                .iter()
                .any(|r| matches!(r, Reason::QuotaBehind { .. }))
    });
    let flagged = items
        .iter()
        .find(|i| i.reasons.contains(&Reason::HighPriority));

    let count = plural(items.len() as i64, "thing");
    let mut parts = vec![if hats.len() > 1 {
        format!("{count} across {} of your hats.", hats.len())
    } else {
        format!("{count} on your board.")
    }];
    let verb = |n: usize| if n == 1 { "is" } else { "are" };
    let mut urgent = Vec::new();
    if late > 0 {
        urgent.push(format!("{late} {} past due", verb(late)));
    }
    if soon > 0 {
        urgent.push(format!("{soon} {} due soon", verb(soon)));
    }
    if !urgent.is_empty() {
        let those = if late + soon == 1 {
            "that's"
        } else {
            "those are"
        };
        parts.push(format!(
            "{}, so {those} worth a look first.",
            urgent.join(" and ")
        ));
    } else if let Some(flagged) = flagged {
        parts.push(format!(
            "{} is the one you marked as a priority, so start there.",
            flagged.item.title
        ));
    }
    if let Some(goal) = goal {
        parts.push(format!("{} could use a sitting today.", goal.item.title));
    } else if urgent.is_empty() && flagged.is_none() {
        parts.push("Nothing is pressing, so pick whatever you feel like.".into());
    }
    parts.truncate(2);
    Some(parts.join(" "))
}

/// Cases carried over from the source's plan.test.ts and board.test.ts.
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    const STUDENT: i64 = 1;
    const DEV: i64 = 2;
    const CLUB: i64 = 3;

    fn at(utc: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(utc)
            .unwrap()
            .with_timezone(&FixedOffset::east_opt(19_800).unwrap())
    }
    /// Thursday 2026-09-24, 10:00 IST.
    fn now() -> DateTime<FixedOffset> {
        at("2026-09-24T04:30:00Z")
    }
    fn hours(h: i64) -> i64 {
        now().timestamp() + h * 3600
    }
    fn roles() -> Vec<Role> {
        [
            (STUDENT, "Student", 4),
            (DEV, "Developer", 3),
            (CLUB, "Club secretary", 2),
        ]
        .map(|(id, name, priority)| Role {
            id,
            name: name.into(),
            priority,
            color: None,
            created: hours(0),
            context: Default::default(),
        })
        .to_vec()
    }
    fn task(id: &str) -> Item {
        Item {
            id: id.into(),
            title: id.into(),
            created: hours(0),
            touched: hours(0),
            ..Item::default()
        }
    }
    fn reading() -> Item {
        Item {
            kind: "goal".into(),
            horizon: "long".into(),
            role: Some(DEV),
            title: "Read DDIA".into(),
            ..task("reading")
        }
    }
    fn session(when: i64) -> Session {
        Session {
            item: "reading".into(),
            at: when,
            minutes: 60,
        }
    }
    struct Case {
        now: DateTime<FixedOffset>,
        items: Vec<Item>,
        sessions: Vec<Session>,
        activity: HashMap<i64, i64>,
        threads: HashMap<String, (String, i64)>,
    }
    impl Case {
        fn new(items: Vec<Item>) -> Self {
            Self {
                now: now(),
                items,
                sessions: vec![],
                activity: HashMap::new(),
                threads: HashMap::new(),
            }
        }
        fn at(mut self, now: DateTime<FixedOffset>) -> Self {
            self.now = now;
            self
        }
        fn plan_up_to(&self, limit: usize) -> Vec<PlanItem> {
            build_plan(
                &PlanInput {
                    now: self.now,
                    week_starts_on: 1,
                    work_hours_per_day: 6.0,
                    roles: &roles(),
                    items: &self.items,
                    sessions: &self.sessions,
                    skipped: &[],
                    last_activity: self.activity.clone(),
                    threads: self.threads.clone(),
                },
                limit,
            )
        }
        fn plan(&self) -> Vec<PlanItem> {
            self.plan_up_to(BOARD_LIMIT)
        }
        fn order(&self) -> Vec<String> {
            self.plan().into_iter().map(|i| i.item.id).collect()
        }
    }

    #[test]
    fn near_deadline_beats_routine_work() {
        let case = Case::new(vec![
            Item {
                role: Some(CLUB),
                effort: Some(10),
                ..task("reply-sponsor")
            },
            Item {
                role: Some(STUDENT),
                horizon: "short".into(),
                due: Some(hours(20)),
                effort: Some(120),
                ..task("dbms")
            },
        ]);
        assert_eq!(case.order(), ["dbms", "reply-sponsor"]);
        assert_eq!(
            case.plan()[0].reasons[0],
            Reason::DeadlineNear { hours: 20.0 }
        );
    }

    #[test]
    fn pinned_then_overdue_first() {
        let short = |id, h| Item {
            horizon: "short".into(),
            due: Some(hours(h)),
            ..task(id)
        };
        let pinned = Item {
            horizon: "long".into(),
            pinned: true,
            ..task("pinned")
        };
        let case = Case::new(vec![short("soon", 2), short("late", -5), pinned]);
        assert_eq!(case.order(), ["pinned", "late", "soon"]);
    }

    #[test]
    fn skips_done_and_snoozed() {
        let case = Case::new(vec![
            Item {
                status: "done".into(),
                ..task("done")
            },
            Item {
                snoozed: Some(hours(24)),
                ..task("snoozed")
            },
            Item {
                snoozed: Some(hours(-1)),
                ..task("snooze-over")
            },
        ]);
        assert_eq!(case.order(), ["snooze-over"]);
    }

    #[test]
    fn impossible_deadline_says_so() {
        let case = Case::new(vec![Item {
            horizon: "short".into(),
            due: Some(hours(24)),
            effort: Some(480),
            ..task("big")
        }]);
        let note = case.plan()[0].note();
        assert_eq!(
            note,
            "Due in 24 hours. Needs more time than you have before it's due."
        );
    }

    #[test]
    fn a_thread_coming_up_lifts_its_tasks() {
        let linked = |due| Item {
            entities: vec!["later".into(), "quiz".into()],
            due,
            ..task("revise")
        };
        let plan = |item, h| {
            let mut case = Case::new(vec![task("other"), item]);
            case.threads = [("quiz".into(), ("LA quiz".into(), hours(h)))].into();
            case.plan()
        };
        let soon = plan(linked(None), 20);
        assert_eq!(soon[0].item.id, "revise");
        assert!(soon[0].note().contains("LA quiz is in 20 hours."));
        assert!(
            plan(linked(None), 0)[0]
                .note()
                .contains("LA quiz is starting now.")
        );
        // Its own deadline, a past thread and a far one leave the thread out of it.
        for (due, h) in [(Some(hours(30)), 20), (None, -2), (None, 100)] {
            for item in plan(linked(due), h) {
                assert!(!item.note().contains("LA quiz"));
            }
        }
    }

    #[test]
    fn long_term_untouched_is_explained() {
        let case = Case::new(vec![Item {
            horizon: "long".into(),
            touched: hours(-240),
            ..task("portfolio")
        }]);
        assert_eq!(case.plan()[0].note(), "Untouched for 10 days.");
    }

    #[test]
    fn goal_pressure_rises_through_the_week() {
        let thursday = Case::new(vec![reading()]).plan();
        assert_eq!(
            thursday[0].reasons,
            [Reason::QuotaBehind {
                done: 0,
                target: 3,
                days_left: 4
            }]
        );
        let monday = Case::new(vec![reading()])
            .at(at("2026-09-21T04:30:00Z"))
            .plan();
        assert_eq!(monday[0].reasons, [Reason::QuotaOnTrack]);
        assert!(monday[0].score < thursday[0].score);
    }

    #[test]
    fn one_sitting_a_day_when_there_is_room() {
        let mut case = Case::new(vec![reading()]);
        case.sessions = vec![session(hours(-1))];
        assert!(case.plan().is_empty());
    }

    #[test]
    fn priority_beats_a_goal_out_of_reach() {
        let sunday = at("2026-09-27T05:30:00Z");
        let t = sunday.timestamp();
        let work = |id, effort, priority| Item {
            role: Some(DEV),
            horizon: "short".into(),
            effort: Some(effort),
            priority,
            created: t,
            touched: t,
            ..task(id)
        };
        let case = Case::new(vec![
            reading(),
            work("send-workflow", 45, true),
            work("ocr", 180, false),
        ])
        .at(sunday);
        assert_eq!(case.order(), ["send-workflow", "reading", "ocr"]);
        assert!(case.plan()[1].note().contains("out of reach"));
    }

    #[test]
    fn met_quota_leaves_the_board() {
        let mut case = Case::new(vec![reading()]);
        case.sessions = [21, 22, 23]
            .map(|d| session(at(&format!("2026-09-{d}T12:00:00Z")).timestamp()))
            .to_vec();
        assert!(case.plan().is_empty());
        let week = goal_week(&reading(), &case.sessions, &now(), 1);
        assert_eq!((week.done, week.remaining), (3, 0));
    }

    #[test]
    fn neglected_role_is_boosted() {
        let minutes = Item {
            role: Some(CLUB),
            ..task("minutes")
        };
        let refactor = Item {
            role: Some(DEV),
            ..task("refactor")
        };
        let mut case = Case::new(vec![minutes, refactor]);
        assert_eq!(case.order()[0], "refactor");
        case.activity = HashMap::from([(DEV, hours(-2)), (CLUB, hours(-24 * 8))]);
        let plan = case.plan();
        assert_eq!(plan[0].item.id, "minutes");
        assert_eq!(plan[0].note(), "Nothing done as Club secretary in 8 days.");
    }

    #[test]
    fn activity_counts_completions_and_sessions() {
        let done = Item {
            role: Some(CLUB),
            status: "done".into(),
            completed: Some(hours(5)),
            ..task("a")
        };
        let last = last_activity(&roles(), &[done, reading()], &[session(hours(7))]);
        assert_eq!(last[&CLUB], hours(5));
        assert_eq!(last[&DEV], hours(7));
        assert_eq!(last[&STUDENT], hours(0));
    }

    #[test]
    fn ties_are_deterministic_and_plain_tasks_get_a_note() {
        let case = Case::new(vec![task("b"), task("a")]);
        assert_eq!(case.order(), ["a", "b"]);
        assert_eq!(case.plan()[0].note(), "On your list.");
    }

    #[test]
    fn lingering_counts_whole_days() {
        let aged = |h| {
            Case::new(vec![Item {
                created: hours(h),
                ..task("x")
            }])
            .plan()[0]
                .clone()
        };
        assert_eq!(aged(-49).score, aged(-71).score);
        assert_eq!(aged(-71).note(), "Has been sitting for 2 days.");
    }

    #[test]
    fn what_now_prefers_what_fits() {
        let dbms = Item {
            horizon: "short".into(),
            due: Some(hours(20)),
            effort: Some(120),
            ..task("dbms")
        };
        let reply = Item {
            effort: Some(10),
            ..task("reply")
        };
        let picks = what_now(&Case::new(vec![reading(), dbms, reply]).plan(), 30);
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].item.id, "reply");
        assert_eq!(
            picks[0].reasons.last(),
            Some(&Reason::FitsWindow { minutes: 30 })
        );
    }

    #[test]
    fn what_now_orders_must_do_fits_unknown() {
        let urgent = Item {
            effort: Some(90),
            priority: true,
            ..task("urgent")
        };
        let fit = Item {
            effort: Some(15),
            ..task("fit")
        };
        let picks = what_now(&Case::new(vec![task("unknown"), fit, urgent]).plan(), 15);
        let ids: Vec<_> = picks.iter().map(|p| p.item.id.as_str()).collect();
        assert_eq!(ids, ["urgent", "fit", "unknown"]);
    }

    #[test]
    fn what_now_sees_past_the_visible_board() {
        let mut items: Vec<_> = (0..12)
            .map(|i| Item {
                horizon: "short".into(),
                due: Some(hours(10)),
                effort: Some(120),
                ..task(&format!("big-{i:02}"))
            })
            .collect();
        items.push(Item {
            effort: Some(10),
            ..task("small")
        });
        let case = Case::new(items);
        assert!(!case.order().contains(&"small".to_string()));
        let picks = what_now(&case.plan_up_to(WHAT_NOW_LIMIT), 15);
        assert_eq!(picks[0].item.id, "small");
    }

    #[test]
    fn quota_counts_only_the_local_week() {
        let sessions =
            ["2026-09-20T12:00:00Z", "2026-09-22T12:00:00Z"].map(|d| session(at(d).timestamp()));
        let week = goal_week(&reading(), &sessions, &now(), 1);
        assert_eq!((week.done, week.remaining, week.days_left), (1, 2, 4));
        // With weeks starting on Sunday, the 20th belongs to this week.
        let week = goal_week(&reading(), &sessions, &now(), 7);
        assert_eq!((week.done, week.days_left), (2, 3));
    }

    #[test]
    fn describes_quota_and_hours_like_the_source() {
        let behind = |done, days_left| {
            Reason::QuotaBehind {
                done,
                target: 3,
                days_left,
            }
            .describe()
        };
        assert_eq!(
            behind(1, 2),
            "2 to go and 2 days left, so a sitting today keeps the week on track."
        );
        assert_eq!(
            behind(0, 4),
            "3 to go with 4 days left. Today would be a good day for one."
        );
        let due = |hours| Reason::DeadlineNear { hours }.describe();
        assert_eq!(due(0.5), "Due in 30 minutes.");
        assert_eq!(due(1.0), "Due in 1 hour.");
        assert_eq!(due(60.0), "Due in 3 days.");
    }

    #[test]
    fn renegotiates_after_two_missed_weeks() {
        let created = |d: &str| Item {
            created: at(d).timestamp(),
            ..reading()
        };
        let old = created("2026-08-01T00:00:00Z");
        let weeks = recent_weeks(&old, &[], &now(), 1, 4);
        assert_eq!(weeks.len(), 4);
        assert_eq!(renegotiation(&old, &weeks), Some(2));
        let met = [15, 16, 17].map(|d| session(at(&format!("2026-09-{d}T12:00:00Z")).timestamp()));
        assert_eq!(
            renegotiation(&old, &recent_weeks(&old, &met, &now(), 1, 4)),
            None
        );
        let new = created("2026-09-20T00:00:00Z");
        assert_eq!(renegotiation(&new, &weeks), None);
    }

    #[test]
    fn summary_matches_the_source_voice() {
        let item = |id: &str, role, reasons| PlanItem {
            item: Item {
                role: Some(role),
                ..task(id)
            },
            score: 1.0,
            reasons,
        };
        let goal = PlanItem {
            item: reading(),
            score: 1.0,
            reasons: vec![Reason::QuotaBehind {
                done: 0,
                target: 3,
                days_left: 3,
            }],
        };
        let items = [
            item("a", STUDENT, vec![Reason::Overdue { hours: 3.0 }]),
            item("b", DEV, vec![Reason::DeadlineNear { hours: 10.0 }]),
            goal,
        ];
        assert_eq!(
            template_summary(&items).unwrap(),
            "3 things across 2 of your hats. 1 is past due and 1 is due soon, so those are worth a look first."
        );
        assert_eq!(
            template_summary(&[item("a", STUDENT, vec![])]).unwrap(),
            "1 thing on your board. Nothing is pressing, so pick whatever you feel like."
        );
        assert_eq!(template_summary(&[]), None);
    }
}
