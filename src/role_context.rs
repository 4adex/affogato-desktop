//! Port of `packages/core/src/role-context.ts`: what the user has told us about each
//! hat, rendered into prompts as text.
use crate::store::Role;
use serde::{Deserialize, Serialize};

/// Keeps prompts small: each role's rendered context is capped.
pub const PROMPT_CHARS: usize = 700;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleContext {
    pub summary: String,
    pub people: Vec<Entry>,
    pub projects: Vec<Entry>,
    pub keywords: Vec<String>,
    pub notes: String,
}

impl RoleContext {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The source's limits, so a context never grows past what a prompt can use.
    pub fn check(&self) -> Result<(), &'static str> {
        let long = |text: &str, max| text.chars().count() > max;
        let entries = |items: &[Entry]| items.len() > 50;
        if long(&self.summary, 1000)
            || long(&self.notes, 2000)
            || entries(&self.people)
            || entries(&self.projects)
            || self.keywords.len() > 40
            || self.keywords.iter().any(|k| long(k, 60))
        {
            return Err("Couldn't save. Some entries may be too long.");
        }
        Ok(())
    }

    /// "2 people, 1 project", for the button that opens the editor.
    pub fn size(&self) -> Option<String> {
        let count = |n: usize, one: &str, many: &str| {
            (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
        };
        let parts: Vec<_> = [
            count(self.people.len(), "person", "people"),
            count(self.projects.len(), "project", "projects"),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !parts.is_empty() {
            Some(parts.join(", "))
        } else {
            (!self.is_empty()).then(|| "Added".into())
        }
    }
}

fn entries(items: &[Entry]) -> String {
    let one = |e: &Entry| match &e.note {
        Some(note) => format!("{} ({note})", e.name),
        None => e.name.clone(),
    };
    items.iter().map(one).collect::<Vec<_>>().join("; ")
}

pub fn render(id: i64, name: &str, context: &RoleContext) -> String {
    let c = context;
    let mut text = format!("- {id}: {name}");
    if !c.summary.is_empty() {
        text += &format!(". {}", c.summary);
    }
    let keywords = c.keywords.join(", ");
    let notes = c.notes.split_whitespace().collect::<Vec<_>>().join(" ");
    for (label, value) in [
        ("People", entries(&c.people)),
        ("Projects and commitments", entries(&c.projects)),
        ("Keywords", keywords),
        ("Notes", notes),
    ] {
        if !value.is_empty() {
            text += &format!("\n  {label}: {value}");
        }
    }
    if text.chars().count() > PROMPT_CHARS {
        text = text.chars().take(PROMPT_CHARS - 1).collect();
        text.push('…');
    }
    text
}

pub fn render_all(roles: &[Role]) -> String {
    if roles.is_empty() {
        return "(none)".into();
    }
    let one = |r: &Role| render(r.id, &r.name, &r.context);
    roles.iter().map(one).collect::<Vec<_>>().join("\n")
}

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// "Name: note" per line, for simple text editing.
pub fn parse_lines(text: &str) -> Vec<Entry> {
    let mark = |c: char| matches!(c, ':' | '—' | '–' | '-');
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let split = line.char_indices().find(|(i, c)| {
                mark(*c) && line[i + c.len_utf8()..].starts_with(char::is_whitespace)
            });
            match split.filter(|(i, _)| *i > 0) {
                None => Entry {
                    name: clip(line, 120),
                    note: None,
                },
                Some((i, c)) => {
                    let note = line[i + c.len_utf8()..]
                        .trim_start_matches(|c: char| c.is_whitespace() || mark(c));
                    Entry {
                        name: clip(line[..i].trim(), 120),
                        note: (!note.is_empty()).then(|| clip(note, 300)),
                    }
                }
            }
        })
        .collect()
}

pub fn format_lines(items: &[Entry]) -> String {
    let one = |e: &Entry| match &e.note {
        Some(note) => format!("{}: {note}", e.name),
        None => e.name.clone(),
    };
    items.iter().map(one).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(name: &str, note: Option<&str>) -> Entry {
        Entry {
            name: name.into(),
            note: note.map(Into::into),
        }
    }

    #[test]
    fn renders_a_compact_block() {
        let context = RoleContext {
            summary: "B.Tech CSE, 5th semester.".into(),
            people: vec![
                entry("Prof. Rao", Some("OS lab")),
                entry("Karan", Some("networks TA")),
            ],
            projects: vec![entry("DBMS course", None)],
            keywords: vec!["moodle".into(), "viva".into()],
            ..Default::default()
        };
        assert_eq!(
            render(1, "Student", &context),
            "- 1: Student. B.Tech CSE, 5th semester.\n  People: Prof. Rao (OS lab); Karan (networks TA)\n  Projects and commitments: DBMS course\n  Keywords: moodle, viva"
        );
        assert_eq!(context.size().as_deref(), Some("2 people, 1 project"));
        let long = RoleContext {
            notes: "a ".repeat(900),
            ..Default::default()
        };
        assert_eq!(render(2, "X", &long).chars().count(), PROMPT_CHARS);
        assert_eq!(long.size().as_deref(), Some("Added"));
        assert_eq!(RoleContext::default().size(), None);
    }

    #[test]
    fn parses_and_formats_one_entry_per_line() {
        let parsed = parse_lines("Prof. Rao: OS lab\nKaran - networks TA\n\nAnanya");
        assert_eq!(
            parsed,
            [
                entry("Prof. Rao", Some("OS lab")),
                entry("Karan", Some("networks TA")),
                entry("Ananya", None)
            ]
        );
        assert_eq!(
            format_lines(&parsed),
            "Prof. Rao: OS lab\nKaran: networks TA\nAnanya"
        );
    }
}
