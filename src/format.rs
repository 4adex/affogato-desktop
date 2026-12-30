//! Port of the source's `apps/web/src/lib/format.ts`.
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Datelike, Duration, Local, LocalResult, NaiveDateTime, TimeZone};

pub fn minutes(m: i64) -> String {
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

pub fn horizon_label(horizon: &str) -> &'static str {
    match horizon {
        "daily" => "Grunt",
        "short" => "Short-term",
        _ => "Long-term",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Late,
    Soon,
    Calm,
}

/// "in 20 h", "tomorrow 18:00", "Fri 18:00", "2 d late".
pub fn due<Tz: TimeZone>(at: i64, now: &DateTime<Tz>) -> (String, Tone)
where
    Tz::Offset: std::fmt::Display,
{
    let hours = (at - now.timestamp()) as f64 / 3600.0;
    if hours < 0.0 {
        let late = -hours;
        let label = if late < 24.0 {
            format!("{} h late", late.round().max(1.0))
        } else {
            format!("{} d late", (late / 24.0).round())
        };
        return (label, Tone::Late);
    }
    if hours < 1.0 {
        return (
            format!("in {} min", (hours * 60.0).round().max(1.0)),
            Tone::Soon,
        );
    }
    if hours < 12.0 {
        return (format!("in {} h", hours.round()), Tone::Soon);
    }
    let day = now.timezone().timestamp_opt(at, 0).unwrap();
    let time = day.format("%H:%M");
    let days = (day.date_naive() - now.date_naive()).num_days();
    if days == 0 {
        (format!("today {time}"), Tone::Soon)
    } else if days == 1 {
        let tone = if hours < 36.0 { Tone::Soon } else { Tone::Calm };
        (format!("tomorrow {time}"), tone)
    } else if hours < 144.0 {
        (day.format("%a %H:%M").to_string(), Tone::Calm)
    } else {
        (day.format("%-d %b").to_string(), Tone::Calm)
    }
}

pub struct SnoozeTarget {
    pub label: &'static str,
    pub hint: String,
    pub until: i64,
}

fn morning(day: DateTime<Local>) -> i64 {
    Local
        .from_local_datetime(&day.date_naive().and_hms_opt(8, 0, 0).unwrap())
        .earliest()
        .unwrap_or(day)
        .timestamp()
}

pub fn snooze_targets(now: DateTime<Local>) -> [SnoozeTarget; 3] {
    let later = now + Duration::hours(3);
    let to_monday = 7 - now.weekday().num_days_from_monday() as i64;
    [
        SnoozeTarget {
            label: "Later today",
            hint: later.format("%H:%M").to_string(),
            until: later.timestamp(),
        },
        SnoozeTarget {
            label: "Tomorrow morning",
            hint: "8:00".into(),
            until: morning(now + Duration::days(1)),
        },
        SnoozeTarget {
            label: "Next week",
            hint: "Mon".into(),
            until: morning(now + Duration::days(to_monday)),
        },
    ]
}

pub fn local(at: i64) -> DateTime<Local> {
    Local.timestamp_opt(at, 0).unwrap()
}

/// Date and time fields of the due popover, in local time.
pub fn parse_due(date: &str, time: &str) -> Result<i64> {
    let text = format!("{} {}", date.trim(), time.trim());
    let date = NaiveDateTime::parse_from_str(&text, "%Y-%m-%d %H:%M")
        .context("Use YYYY-MM-DD for the date and HH:MM for the time.")?;
    match Local.from_local_datetime(&date) {
        LocalResult::Single(d) => Ok(d.timestamp()),
        _ => bail!("That local time doesn't exist or happens twice. Choose another time."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn minutes_read_like_the_source() {
        assert_eq!(
            [5, 60, 90, 480].map(minutes),
            ["5 min", "1 h", "1 h 30 min", "8 h"]
        );
    }

    #[test]
    fn due_labels_and_tones() {
        // Thursday 10:00.
        let now = Utc.with_ymd_and_hms(2026, 9, 24, 10, 0, 0).unwrap();
        let label = |minutes: i64| due(now.timestamp() + minutes * 60, &now);
        let expect = |minutes, text: &str, tone| assert_eq!(label(minutes), (text.into(), tone));
        expect(-10, "1 h late", Tone::Late);
        expect(-60 * 50, "2 d late", Tone::Late);
        expect(30, "in 30 min", Tone::Soon);
        expect(60 * 5, "in 5 h", Tone::Soon);
        expect(60 * 13, "today 23:00", Tone::Soon);
        expect(60 * 24, "tomorrow 10:00", Tone::Soon);
        expect(60 * 37, "tomorrow 23:00", Tone::Calm);
        expect(60 * 72, "Sun 10:00", Tone::Calm);
        expect(60 * 24 * 10, "4 Oct", Tone::Calm);
    }

    #[test]
    fn next_week_is_always_the_coming_monday() {
        for day in 21..=27 {
            let now = Local.with_ymd_and_hms(2026, 9, day, 12, 0, 0).unwrap();
            let target = local(snooze_targets(now)[2].until);
            assert_eq!(
                target.format("%Y-%m-%d %H:%M").to_string(),
                "2026-09-28 08:00"
            );
        }
    }

    #[test]
    fn due_fields_round_trip() {
        let at = parse_due("2026-12-30", "18:00").unwrap();
        assert_eq!(
            local(at).format("%Y-%m-%d %H:%M").to_string(),
            "2026-12-30 18:00"
        );
        assert!(parse_due("30/12/2026", "18:00").is_err());
    }
}
