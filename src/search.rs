//! Finds the threads and people a note might be about, for the model to choose from.
//! Four signals are ranked together: names, words anywhere on a page, meaning, and
//! what the best pages are linked to. What is dated soon fills the rest.
use crate::{
    context::{
        Candidate, Entity, Fact, Kind, Span, days_until, describe, match_tokens, plain, relevance,
    },
    meaning::{closeness, vector},
    store::Item,
};
use anyhow::Result;
use chrono::NaiveDate;
use rusqlite::{Connection, params};
use std::collections::HashMap;

/// The most pages the model is shown.
pub const MOST: usize = 16;
/// How many each signal may bring, and how many they bring together.
const EACH: usize = 8;
const FOUND: usize = 10;
/// How many pages may come from links, and how many of the best are followed.
const LINKED: usize = 4;
const FOLLOWED: usize = 4;

/// How near the closest page's score another one has to be, chosen on the sample notes.
const NEAR: f32 = 0.6;
/// Pointers of a page the model sees.
const POINTERS: usize = 8;

pub struct Lookup<'a> {
    pub text: &'a str,
    pub entities: &'a [Entity],
    pub items: &'a [Item],
    /// Notes written on tasks, by task.
    pub notes: &'a HashMap<String, String>,
    pub today: NaiveDate,
    pub parts: Parts,
}

/// Parts that can be left out, to measure what each adds.
#[derive(Clone, Copy)]
pub struct Parts {
    pub words: bool,
    pub meaning: bool,
    pub links: bool,
}
impl Default for Parts {
    fn default() -> Self {
        Self {
            words: true,
            meaning: true,
            links: true,
        }
    }
}

/// The lines of a page that stand for its meaning.
fn passages(e: &Entity, items: &[Item]) -> Vec<String> {
    let line = |text: &str| format!("{}: {}", e.title, plain(text));
    let mut all = vec![e.title.clone()];
    all.extend(e.pointers.iter().map(|p| line(&p.text)));
    all.extend(tasks(e, items).map(|i| line(&i.title)));
    all
}

fn tasks<'a>(e: &'a Entity, items: &'a [Item]) -> impl Iterator<Item = &'a Item> {
    let on = |i: &&Item| i.entities.contains(&e.id) && i.status != "dismissed";
    items.iter().filter(on)
}

impl Lookup<'_> {
    pub fn run(&self) -> Vec<Candidate> {
        let live = |e: &&Entity| !e.is_archived();
        let names = self.by_name();
        let words = match self.parts.words {
            true => self.by_words().unwrap_or_default(),
            false => vec![],
        };
        let similar = match self.parts.meaning {
            true => self.by_meaning(),
            false => vec![],
        };

        // Reciprocal rank fusion: pages several signals agree on come first.
        let mut scores: Vec<(&Entity, f64)> = vec![];
        for list in [names, words, similar] {
            for (rank, e) in list.into_iter().enumerate() {
                let score = 1.0 / (20 + rank) as f64;
                match scores.iter_mut().find(|(p, _)| p.id == e.id) {
                    Some((_, total)) => *total += score,
                    None => scores.push((e, score)),
                }
            }
        }
        scores.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut picked: Vec<&Entity> = scores.iter().take(FOUND).map(|(e, _)| *e).collect();
        if self.parts.links {
            let linked: Vec<_> = picked
                .iter()
                .take(FOLLOWED)
                .flat_map(|e| self.neighbours(e))
                .collect();
            add(&mut picked, linked.into_iter().filter(live), LINKED);
        }
        add(&mut picked, self.soon(), EACH);
        picked
            .into_iter()
            .map(|e| {
                let mut c = describe(e, self.items, usize::MAX, 4);
                self.trim(&mut c.pointers);
                c.key_dates.retain(|k| k.date.last_day() >= self.today);
                c.key_dates.truncate(6);
                c
            })
            .collect()
    }

    /// Keeps the pointers closest to the note, in their own order.
    fn trim(&self, pointers: &mut Vec<Fact>) {
        if pointers.len() <= POINTERS {
            return;
        }
        let note = vector(self.text);
        let score = |p: &Fact| match (&note, vector(&plain(&p.text))) {
            (Some(note), Some(line)) => closeness(note, &line),
            _ => -1.0,
        };
        let scores: Vec<_> = pointers.iter().map(score).collect();
        let mut order: Vec<_> = (0..pointers.len()).collect();
        order.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]));
        order.truncate(POINTERS);
        let mut at = 0..;
        pointers.retain(|_| at.next().is_some_and(|i| order.contains(&i)));
    }

    fn page(&self, id: &str) -> Option<&Entity> {
        self.entities.iter().find(|e| e.id == id)
    }

    /// Names and the words in pointers. Archived pages only on an exact name.
    fn by_name(&self) -> Vec<&Entity> {
        let tokens = match_tokens(self.text);
        let score = |e: &Entity| {
            let pointers = e.pointers.iter().map(|p| p.text.as_str());
            relevance(self.text, &tokens, e.kind, &e.title, pointers)
        };
        let mut all: Vec<_> = self.entities.iter().map(|e| (score(e), e)).collect();
        all.retain(|(score, e)| *score >= if e.is_archived() { 6.0 } else { 3.0 });
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.into_iter().take(EACH).map(|(_, e)| e).collect()
    }

    /// Full-text search over everything on a page, finished tasks and task notes too.
    /// The index is built for each note, so it can never be out of date.
    fn by_words(&self) -> Result<Vec<&Entity>> {
        let mut words: Vec<_> = match_tokens(self.text).into_iter().collect();
        if words.is_empty() {
            return Ok(vec![]);
        }
        words.sort();
        let quoted = words
            .iter()
            .map(|w| format!("\"{}\"", w.replace('"', "")))
            .collect::<Vec<_>>();
        let db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE VIRTUAL TABLE pages USING fts5(title,pointers,tasks,notes,tokenize='porter unicode61 remove_diacritics 2')",
        )?;
        let mut insert =
            db.prepare("INSERT INTO pages(rowid,title,pointers,tasks,notes) VALUES(?,?,?,?,?)")?;
        for (row, e) in self.entities.iter().enumerate() {
            if e.is_archived() {
                continue;
            }
            let pointers = e.pointers.iter().map(|p| plain(&p.text));
            let pointers = pointers.chain(e.summary.clone()).collect::<Vec<_>>();
            let titles: Vec<_> = tasks(e, self.items).map(|i| i.title.as_str()).collect();
            let notes = tasks(e, self.items).filter_map(|i| self.notes.get(&i.id));
            let notes: Vec<_> = notes.map(String::as_str).collect();
            insert.execute(params![
                row as i64,
                e.title,
                pointers.join("\n"),
                titles.join("\n"),
                notes.join("\n")
            ])?;
        }
        let mut found = db.prepare(
            "SELECT rowid FROM pages WHERE pages MATCH ? ORDER BY bm25(pages,3,2,1.5,1) LIMIT ?",
        )?;
        let rows = found.query_map(params![quoted.join(" OR "), EACH as i64], |r| {
            r.get::<_, i64>(0)
        })?;
        let mut all = vec![];
        for row in rows {
            all.push(&self.entities[row? as usize]);
        }
        Ok(all)
    }

    /// The pages with a line closest in meaning, as long as they are near the best one.
    fn by_meaning(&self) -> Vec<&Entity> {
        let Some(note) = vector(self.text) else {
            return vec![];
        };
        let score = |e: &Entity| {
            let lines = passages(e, self.items);
            let lines = lines.iter().filter_map(|line| vector(line));
            lines
                .map(|line| closeness(&note, &line))
                .fold(0.0, f32::max)
        };
        let live = self.entities.iter().filter(|e| !e.is_archived());
        let mut all: Vec<_> = live.map(|e| (score(e), e)).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let least = all.first().map_or(0.0, |(best, _)| best * NEAR);
        all.retain(|(score, _)| *score > 0.0 && *score >= least);
        all.into_iter().take(EACH).map(|(_, e)| e).collect()
    }

    /// Pages one link away, in either direction, and pages that share an open task.
    fn neighbours(&self, e: &Entity) -> Vec<&Entity> {
        let out = e.pointers.iter().flat_map(|p| p.links.values());
        let out = out.filter_map(|id| self.page(id));
        let back = self.entities.iter().filter(|o| o.links_to(&e.id));
        let open = tasks(e, self.items).filter(|i| i.status == "open");
        let shared = open.flat_map(|i| &i.entities);
        let shared = shared.filter_map(|id| self.page(id));
        out.chain(back).chain(shared).collect()
    }

    /// Anything dated in the next three weeks, so "the quiz" can find Monday's quiz.
    fn soon(&self) -> impl Iterator<Item = &Entity> {
        let until = |day| days_until(self.today, day);
        let soon = move |s: &Span| until(s.last_day()) >= -1 && until(s.start) <= 21;
        self.entities
            .iter()
            .filter(|e| e.kind == Kind::Thread && !e.is_archived())
            .filter(move |e| {
                let dates = e.key_dates.iter().map(|k| &k.span);
                e.span.iter().chain(dates).any(soon)
            })
    }
}

fn add<'a>(picked: &mut Vec<&'a Entity>, from: impl Iterator<Item = &'a Entity>, most: usize) {
    let mut left = most;
    for e in from {
        if left == 0 || picked.len() >= MOST {
            break;
        }
        if !picked.iter().any(|p| p.id == e.id) {
            picked.push(e);
            left -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{Life, Pointer};

    fn page(title: &str, pointers: &[&str]) -> Entity {
        let pointers = pointers.iter().enumerate();
        Entity {
            id: title.into(),
            kind: Kind::Thread,
            title: title.into(),
            roles: vec![],
            span: None,
            key_dates: vec![],
            pointers: pointers
                .map(|(i, text)| Pointer {
                    id: i.to_string(),
                    text: text.to_string(),
                    ..Default::default()
                })
                .collect(),
            summary: None,
            archived: false,
            keep: false,
            touched: 0,
            open_tasks: 0,
            life: Life::Active,
        }
    }
    fn find(
        text: &str,
        entities: &[Entity],
        items: &[Item],
        notes: &[(&str, &str)],
    ) -> Vec<Candidate> {
        let notes = notes.iter().map(|(id, n)| (id.to_string(), n.to_string()));
        Lookup {
            text,
            entities,
            items,
            notes: &notes.collect(),
            today: crate::context::parse_day("2026-09-27").unwrap(),
            parts: Parts::default(),
        }
        .run()
    }
    fn ids(found: Vec<Candidate>) -> Vec<String> {
        found.into_iter().map(|c| c.id).collect()
    }

    #[test]
    fn names_come_first_and_archived_pages_only_by_name() {
        let archived = Entity {
            life: Life::Archived { by_you: true },
            ..page("Hackathon", &["Certificates are owed"])
        };
        let soon = crate::context::parse_day("2026-09-28").unwrap();
        let quiz = Entity {
            span: Some(Span::day(soon)),
            ..page("Linear Algebra quiz", &[])
        };
        let all = [page("Syntax Error", &[]), quiz, archived];
        let find = |text| ids(find(text, &all, &[], &[]));
        assert!(find("study tonight").contains(&"Linear Algebra quiz".into()));
        assert_eq!(find("syntax error sponsors")[0], "Syntax Error");
        assert_eq!(find("photos from the hackathon")[0], "Hackathon");
        assert!(!find("where are my certificates").contains(&"Hackathon".into()));
    }

    #[test]
    fn finished_tasks_and_their_notes_count() {
        let all = [page("Zed", &[]), page("Yak", &[])];
        let item = Item {
            id: "t".into(),
            title: "Submit".into(),
            status: "done".into(),
            entities: vec!["Zed".into()],
            ..Item::default()
        };
        let found = find(
            "the kerosene stove",
            &all,
            &[item],
            &[("t", "Bring kerosene")],
        );
        assert_eq!(ids(found)[0], "Zed");
        // Nothing to go on, and nothing that could break the search.
        assert!(find("", &all, &[], &[]).is_empty());
        find("\"' OR ( * NEAR", &all, &[], &[]);
    }

    #[test]
    fn a_long_page_shows_the_pointers_that_matter() {
        let mut lines = vec!["Colour of the banner"; 20];
        lines[17] = "Venue: Main Hall";
        let found = find(
            "the fest venue changed to LHC",
            &[page("Fest", &lines)],
            &[],
            &[],
        );
        assert_eq!(found[0].pointers.len(), POINTERS);
        assert!(
            found[0]
                .pointers
                .iter()
                .any(|p| p.text == "Venue: Main Hall")
        );
    }
}
