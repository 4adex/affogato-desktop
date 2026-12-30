//! `affogato add` and `affogato list`: the board from a terminal, for scripts and AI
//! agents. They write to the same data folder as the app and tell a running copy.
use affogato_gpui::{
    context::{self, Kind},
    format::{self, parse_due},
    store::{Item, Snapshot, Store},
};
use anyhow::{Context as _, Result, bail};
use chrono::{Days, Local};
use std::{fmt::Write as _, path::PathBuf};

const HELP: &str = "\
Usage:
  affogato                     Open the app
  affogato add TITLE [options] Add a task
  affogato list                Show roles, threads, people and open tasks

Options for add:
  --due WHEN       YYYY-MM-DD, today or tomorrow, with HH:MM after it if there is a
                   time (18:00 otherwise)
  --role NAME      One of the roles from `affogato list`
  --about NAME     A thread or person from `affogato list`; can be repeated
  --effort MIN     How long it takes, in minutes
  --notes TEXT     Details that don't fit the title
  --priority       Mark it as a priority
  --short-term     Near-term work without a date (one with a date is short-term already)
  --weekly N       Recurring work, N times a week
  --minutes MIN    How long one sitting of recurring work is (60 otherwise)
";

/// Runs a command, if there is one. `None` means the app should open.
pub fn run(args: &[String], root: PathBuf) -> Result<Option<String>> {
    let Some(command) = args.first() else {
        return Ok(None);
    };
    let done = match command.as_str() {
        "add" => {
            if args[1..].iter().any(|a| a == "--help" || a == "-h") {
                return Ok(Some(HELP.into()));
            }
            let mut store = Store::open(root.clone())?;
            let done = add(&args[1..], &mut store)?;
            crate::shell::tell(&root, crate::shell::Ask::Reload);
            done
        }
        "list" => list(&Store::open(root)?.snapshot()?),
        "help" | "--help" | "-h" => HELP.into(),
        flag if flag.starts_with("--") => return Ok(None),
        other => bail!("There is no command \"{other}\". See affogato help."),
    };
    Ok(Some(done))
}

fn add(args: &[String], store: &mut Store) -> Result<String> {
    let data = store.snapshot()?;
    let mut item = Item::default();
    let (mut title, mut notes) = (vec![], String::new());
    let (mut minutes, mut short) = (None, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .with_context(|| format!("{arg} needs a value after it."))
        };
        match arg.as_str() {
            "--due" => item.due = Some(when(value()?)?),
            "--role" => item.role = Some(role(value()?, &data)?),
            "--about" => {
                let page = page(value()?, &data)?;
                if !item.entities.contains(&page) {
                    item.entities.push(page);
                }
            }
            "--effort" => item.effort = Some(number(arg, value()?, 1..=43_200)?),
            "--notes" => notes = value()?.clone(),
            "--priority" => item.priority = true,
            "--short-term" => short = true,
            "--weekly" => {
                item.frequency = number(arg, value()?, 1..=14)?;
                item.kind = "goal".into();
            }
            "--minutes" => minutes = Some(number(arg, value()?, 5..=600)?),
            flag if flag.starts_with("--") => {
                bail!("There is no option {flag}. See affogato help.")
            }
            word => title.push(word),
        }
    }
    item.title = title.join(" ");
    let recurring = item.kind == "goal";
    if minutes.is_some() && !recurring {
        bail!("--minutes goes with --weekly. For a single task use --effort.")
    }
    if recurring && (item.priority || item.effort.is_some() || short) {
        bail!("Recurring work has no --priority, --effort or --short-term.")
    }
    item.duration = minutes.unwrap_or(item.duration);
    item.horizon = match (recurring, short || item.due.is_some()) {
        (true, _) => "long",
        (_, true) => "short",
        _ => "daily",
    }
    .into();
    // The role of the page it is about, unless one was named.
    let pages = data
        .entities
        .iter()
        .filter(|e| item.entities.contains(&e.id));
    item.role = item
        .role
        .or_else(|| pages.flat_map(|e| e.roles.clone()).next());
    store.save(&item, &notes)?;
    let saved = store.items()?.into_iter().find(|i| i.id == item.id);
    let saved = saved.context("The task wasn't saved.")?;
    Ok(format!("Added: {}\n", line(&saved, &data)))
}

fn number(flag: &str, text: &str, range: std::ops::RangeInclusive<i64>) -> Result<i64> {
    let number = text.trim().parse().ok().filter(|n| range.contains(n));
    let (least, most) = (range.start(), range.end());
    number.with_context(|| format!("{flag} needs a whole number from {least} to {most}."))
}

/// "2026-12-31", "2026-12-31 18:00", "2026-12-31T18:00", "tomorrow 9:00".
fn when(text: &str) -> Result<i64> {
    let mut text = text.trim().to_lowercase();
    if text.starts_with(|c: char| c.is_ascii_digit()) {
        text = text.replace('t', " ");
    }
    let (day, time) = text.split_once(' ').unwrap_or((&text, "18:00"));
    let today = Local::now().date_naive();
    let day = match day {
        "today" => today.to_string(),
        "tomorrow" => (today + Days::new(1)).to_string(),
        day => day.to_string(),
    };
    parse_due(&day, time).with_context(|| format!("Couldn't read the date \"{text}\"."))
}

/// The one name that matches: exactly, or else as the only one that contains it.
fn find<'a, T>(name: &str, all: &'a [T], title: impl Fn(&T) -> &str) -> Result<&'a T> {
    let wanted = context::link_key(name);
    let titles = |test: &dyn Fn(&str) -> bool| -> Vec<&'a T> {
        let all = all.iter();
        all.filter(|t| test(&title(t).to_lowercase())).collect()
    };
    let mut found = titles(&|t| t.trim() == wanted);
    if found.is_empty() && !wanted.is_empty() {
        found = titles(&|t| t.contains(&wanted));
    }
    match found[..] {
        [one] => Ok(one),
        [] => {
            let all: Vec<_> = all.iter().map(title).collect();
            bail!("\"{name}\" isn't one of: {}.", all.join(", "))
        }
        _ => {
            let found: Vec<_> = found.into_iter().map(title).collect();
            bail!("\"{name}\" could be any of: {}.", found.join(", "))
        }
    }
}

fn role(name: &str, data: &Snapshot) -> Result<i64> {
    let role = find(name, &data.roles, |r| &r.name).context("Couldn't find that role.")?;
    Ok(role.id)
}

fn page(name: &str, data: &Snapshot) -> Result<String> {
    let live: Vec<_> = data.entities.iter().filter(|e| !e.is_archived()).collect();
    let page = find(name, &live, |e| &e.title).context("Couldn't find that thread or person.")?;
    Ok(page.id.clone())
}

/// A task on one line: its title, then what is set on it.
fn line(item: &Item, data: &Snapshot) -> String {
    let mut out = item.title.clone();
    let mut part = |text: String| write!(out, " · {text}").unwrap_or_default();
    if let Some(role) = data.roles.iter().find(|r| Some(r.id) == item.role) {
        part(role.name.clone());
    }
    if item.kind == "goal" {
        let length = format::minutes(item.duration);
        part(format!("{} times a week, {length} each", item.frequency));
    }
    if let Some(due) = item.due {
        part(format!(
            "due {}",
            format::local(due).format("%a %-d %b %Y, %H:%M")
        ));
    }
    if let Some(effort) = item.effort {
        part(format::minutes(effort));
    }
    if item.priority {
        part("priority".into());
    }
    let pages = data
        .entities
        .iter()
        .filter(|e| item.entities.contains(&e.id));
    let pages: Vec<_> = pages.map(|e| e.title.as_str()).collect();
    if !pages.is_empty() {
        part(format!("about {}", pages.join(", ")));
    }
    out
}

fn list(data: &Snapshot) -> String {
    let mut out = String::new();
    let mut section = |title: &str, lines: Vec<String>| {
        let lines = match lines.is_empty() {
            true => "- none".into(),
            false => format!("- {}", lines.join("\n- ")),
        };
        writeln!(out, "{title}:\n{lines}").unwrap_or_default();
    };
    section("Roles", data.roles.iter().map(|r| r.name.clone()).collect());
    let today = Local::now().date_naive();
    for (title, kind) in [("Threads", Kind::Thread), ("People", Kind::Person)] {
        let live = data.entities.iter();
        let live = live.filter(|e| e.kind == kind && !e.is_archived());
        let named = live.map(|e| match &e.span {
            Some(span) => format!("{} ({})", e.title, span.label(today)),
            None => e.title.clone(),
        });
        section(title, named.collect());
    }
    let open = data.items.iter().filter(|i| i.status == "open");
    section("Open tasks", open.map(|i| line(i, data)).collect());
    out
}

#[cfg(test)]
mod tests {
    use super::{Kind, PathBuf, Store, run, when};

    #[test]
    fn a_task_is_added_with_everything_said_about_it() {
        let root = std::env::temp_dir().join(format!("affogato-cli-{}", std::process::id()));
        let store = Store::open(root.clone()).unwrap();
        store.add_role("Club", "green").unwrap();
        store.add_role("Student", "blue").unwrap();
        let club = store.roles().unwrap()[0].id;
        let page = |kind, title| store.create_entity(kind, title, &[club], None).unwrap();
        let fest = page(Kind::Thread, "Syntax Error");
        let person = page(Kind::Person, "Kartik");
        let cli = |args: &[&str]| {
            let args: Vec<_> = args.iter().map(|a| a.to_string()).collect();
            run(&args, PathBuf::from(&root)).map(Option::unwrap_or_default)
        };
        let said = cli(&[
            "add",
            "Call about chairs",
            "--due",
            "2026-12-31 09:30",
            "--about",
            "syntax",
            "--about",
            "Kartik",
            "--effort",
            "10",
            "--priority",
            "--notes",
            "Ask for 200",
        ])
        .unwrap();
        assert_eq!(
            said,
            "Added: Call about chairs · Club · due Thu 31 Dec 2026, 09:30 · 10 min · priority · about Syntax Error, Kartik\n"
        );
        let item = store.items().unwrap().remove(0);
        assert_eq!((item.role, item.horizon.as_str()), (Some(club), "short"));
        assert_eq!(item.entities, [fest, person]);
        assert_eq!(store.notes(&item.id).unwrap(), "Ask for 200");
        // Words without quotes still make one title.
        cli(&[
            "add", "Read", "papers", "--weekly", "3", "--role", "student",
        ])
        .unwrap();
        let listed = cli(&["list"]).unwrap();
        assert!(listed.contains("- Read papers · Student · 3 times a week, 1 h each"));
        assert!(listed.starts_with("Roles:\n- Club\n- Student\nThreads:\n- Syntax Error\n"));

        // Mistakes add nothing and say what would work.
        let wrong = |args: &[&str]| format!("{:#}", cli(args).unwrap_err());
        assert!(wrong(&["add", "x", "--role", "Boss"]).contains("isn't one of: Club, Student"));
        assert!(wrong(&["add", "x", "--role", "u"]).contains("could be any of"));
        assert!(wrong(&["add", "x", "--due", "soon"]).contains("Use YYYY-MM-DD"));
        assert!(wrong(&["add", "x", "--due"]).contains("needs a value"));
        assert!(wrong(&["add", "x", "--later"]).contains("no option --later"));
        assert!(wrong(&["add", "x", "--weekly", "99"]).contains("from 1 to 14"));
        assert!(wrong(&["ad", "x"]).contains("no command"));
        assert!(cli(&["add"]).is_err());
        assert_eq!(store.items().unwrap().len(), 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn days_can_be_named() {
        assert_eq!(
            when("2026-12-31T18:00").unwrap(),
            when("2026-12-31").unwrap()
        );
        assert!(when("Tomorrow 9:00").unwrap() > when("today 09:00").unwrap());
        assert!(when("tomorrow at nine").is_err());
    }
}
