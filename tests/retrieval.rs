//! How well the lookup finds the pages a note is about, on made-up pages and notes.
//! The lookup it replaced, names and upcoming dates only, found 25 of 61 and 9 of 29.
//! `cargo test --test retrieval -- --nocapture` prints the scores and what was missed.
#[path = "retrieval/world.rs"]
mod world;

use affogato_gpui::context::{Candidate, Entity, parse_day};
use affogato_gpui::search::{Lookup, Parts};
use std::collections::{BTreeMap, HashMap};
use world::world;

type Find<'a> = &'a dyn Fn(&str) -> Vec<Candidate>;

/// Prints and returns how many of the expected pages are found.
fn score(
    what: &str,
    notes: &str,
    entities: &[Entity],
    find: Find,
    verbose: bool,
) -> (usize, usize) {
    let mut scores: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let (mut missed, mut count, mut shown, mut first) = (vec![], 0, 0, 0);
    for line in notes
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let part: Vec<_> = line.split('|').map(str::trim).collect();
        let found = find(part[1]);
        let s = scores.entry(part[0]).or_default();
        count += 1;
        shown += found.len();
        for want in part[2].split(';').map(str::trim) {
            assert!(entities.iter().any(|e| e.title == want), "{want}");
            s.1 += 1;
            match found.iter().position(|c| c.title == want) {
                Some(at) => {
                    s.0 += 1;
                    first += (at < 5) as usize;
                }
                None => missed.push(format!("    {}: {} -> {want}", part[0], part[1])),
            }
        }
    }
    let total = scores.values().fold((0, 0), |a, s| (a.0 + s.0, a.1 + s.1));
    let by: Vec<_> = scores
        .iter()
        .map(|(how, s)| format!("{how} {}/{}", s.0, s.1))
        .collect();
    let shown = shown as f64 / count as f64;
    println!(
        "{what:22} {}/{} ({first} in the first 5, {shown:.1} shown)  {}",
        total.0,
        total.1,
        by.join("  ")
    );
    if verbose {
        println!("{}", missed.join("\n"));
    }
    total
}

#[test]
fn notes_find_their_pages() {
    let (entities, items) = world();
    let today = parse_day("2026-09-27").unwrap();
    let sets = [
        ("notes", include_str!("retrieval/notes.txt"), 58),
        ("held back", include_str!("retrieval/held_back.txt"), 28),
    ];
    let none = HashMap::new();
    let find = |parts: Parts, text: &str| {
        let lookup = Lookup {
            text,
            entities: &entities,
            items: &items,
            notes: &none,
            today,
            parts,
        };
        lookup.run()
    };
    let part = |words, meaning, links| Parts {
        words,
        meaning,
        links,
    };
    for (name, notes, least) in sets {
        println!("== {name}");
        let score = |what, parts, all| score(what, notes, &entities, &|t| find(parts, t), all);
        score("words, links", part(true, false, true), false);
        score("words, meaning", part(true, true, false), false);
        score("meaning, links", part(false, true, true), false);
        let (found, _) = score("all", Parts::default(), true);
        assert!(found >= least, "{name}: {found}");
    }
}
