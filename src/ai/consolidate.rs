//! Port of `packages/ai/src/consolidate.ts` and the nightly job around it. Code picks
//! likely duplicates and long threads; the model only judges them. Merges come back as
//! proposals, summaries are written directly.
use super::{context_ops::when, *};
use crate::{
    context::{Candidate, Entity, Kind, acronym, describe},
    store::{Item, Merge, Role},
};
use chrono::NaiveDate;
use serde::Deserialize;
use std::collections::HashSet;

const MAX_PAIRS: usize = 8;
const MAX_SUMMARIES: usize = 5;
const SUMMARY_MIN_POINTERS: usize = 6;

/// Merges to propose, and summaries by entity id.
pub type Findings = (Vec<Merge>, Vec<(String, String)>);

pub struct Consolidation {
    pairs: Vec<(Candidate, Candidate)>,
    summarize: Vec<Candidate>,
    roles: Vec<Role>,
    today: NaiveDate,
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    pairs: Vec<PairOp>,
    #[serde(default)]
    summaries: Vec<SummaryOp>,
}
#[derive(Deserialize)]
struct PairOp {
    pair: String,
    same: bool,
    #[serde(default)]
    keep: String,
    #[serde(default)]
    why: String,
}
#[derive(Deserialize)]
struct SummaryOp {
    thread: String,
    summary: String,
}

impl Consolidation {
    /// Looks at what changed since the last pass. `None` when nothing did.
    pub fn plan(
        entities: &[Entity],
        items: &[Item],
        roles: &[Role],
        since: i64,
        settled: &[(String, String)],
        today: NaiveDate,
    ) -> Option<Self> {
        let live: Vec<_> = entities.iter().filter(|e| !e.is_archived()).collect();
        let changed: Vec<_> = live.iter().filter(|e| e.touched >= since).collect();
        if changed.is_empty() {
            return None;
        }
        let mut pairs: Vec<(&Entity, &Entity)> = Vec::new();
        for a in &changed {
            for b in &live {
                let is = |x: &str, y: &str| (x == a.id && y == b.id) || (x == b.id && y == a.id);
                let seen = settled.iter().any(|(x, y)| is(x, y))
                    || pairs.iter().any(|(x, y)| is(&x.id, &y.id));
                let overlap = a.kind == Kind::Person
                    || a.roles.is_empty()
                    || b.roles.is_empty()
                    || a.roles.iter().any(|r| b.roles.contains(r));
                if a.id != b.id
                    && !seen
                    && overlap
                    && pairs.len() < MAX_PAIRS
                    && might_be_same(a, b)
                {
                    pairs.push((a, b));
                }
            }
        }
        let model_view = |e: &Entity| describe(e, items, 20, 6);
        let long = changed
            .iter()
            .filter(|e| e.kind == Kind::Thread && e.pointers.len() >= SUMMARY_MIN_POINTERS);
        Some(Self {
            pairs: pairs
                .into_iter()
                .map(|(a, b)| (model_view(a), model_view(b)))
                .collect(),
            summarize: long.take(MAX_SUMMARIES).map(|e| model_view(e)).collect(),
            roles: roles.to_vec(),
            today,
        })
    }

    /// Whether there is anything to ask the model.
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty() && self.summarize.is_empty()
    }

    pub fn request(&self) -> Request {
        let show = |e: &Candidate| render(e, &self.roles);
        let pairs = self.pairs.iter().enumerate();
        let pairs = pairs.map(|(i, (a, b))| format!("P{}\nA: {}\nB: {}", i + 1, show(a), show(b)));
        let pairs = pairs.collect::<Vec<_>>().join("\n\n");
        let long = self.summarize.iter().enumerate();
        let long = long.map(|(i, e)| format!("S{}: {}", i + 1, show(e)));
        let long = long.collect::<Vec<_>>().join("\n\n");
        let part = |title: &str, body: String| match body.is_empty() {
            true => format!("{title}: none."),
            false => format!("{title}:\n{body}"),
        };
        let prompt = [
            format!("Today: {}", self.today),
            part("Possible duplicates", pairs),
            part("Threads to summarize", long),
        ];
        Request {
            name: "consolidate",
            system: include_str!("prompts/consolidate.md").into(),
            prompt: prompt.join("\n\n"),
            schema: object(json!({
                "pairs": array(object(json!({
                    "pair": text("The pair's handle, P1, P2..."),
                    "same": {"type": "boolean", "description": "true only if both entries are clearly the same real-world thing or person"},
                    "keep": one_of(&["A", "B"], "Which entry to keep: the better name, or the one with more on it"),
                    "why": text("One short sentence the person will read, e.g. 'Both are the club's fest on Oct 27–28.'"),
                }))),
                "summaries": array(object(json!({
                    "thread": text("The thread's handle, S1, S2..."),
                    "summary": text("One line, under 140 characters"),
                }))),
            })),
            timeout: REASONING_TIMEOUT,
        }
    }

    pub fn read(&self, reply: Value) -> Result<Findings> {
        let reply: Reply = serde_json::from_value(reply)
            .context("The model's answer wasn't in the expected form.")?;
        let mut seen = HashSet::new();
        let mut merges = Vec::new();
        for p in reply.pairs.iter().filter(|p| p.same) {
            let Some((a, b)) = handle_index(&p.pair).and_then(|i| self.pairs.get(i)) else {
                continue;
            };
            let (keep, drop) = if p.keep.eq_ignore_ascii_case("b") {
                (b, a)
            } else {
                (a, b)
            };
            // One merge per page at a time: chained merges are confusing to review.
            if seen.contains(&keep.id) || seen.contains(&drop.id) {
                continue;
            }
            seen.extend([keep.id.clone(), drop.id.clone()]);
            merges.push(Merge {
                id: String::new(),
                keep_id: keep.id.clone(),
                drop_id: drop.id.clone(),
                keep_title: keep.title.clone(),
                drop_title: drop.title.clone(),
                kind: keep.kind,
                why: clip(p.why.trim(), 300),
            });
        }
        let mut summaries = Vec::new();
        for s in &reply.summaries {
            let line = s.summary.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some(e) = handle_index(&s.thread).and_then(|i| self.summarize.get(i))
                && !line.is_empty()
            {
                summaries.push((e.id.clone(), clip(&line, 200)));
            }
        }
        Ok((merges, summaries))
    }
}

fn render(e: &Candidate, roles: &[Role]) -> String {
    let names: Vec<_> = roles
        .iter()
        .filter(|r| e.roles.contains(&r.id))
        .map(|r| r.name.as_str())
        .collect();
    let names = match names.is_empty() {
        true => "no role".into(),
        false => names.join(", "),
    };
    let date = e.span.as_ref().map_or("no date".into(), when);
    let mut out = format!("{} \"{}\" · {names} · {date}", e.kind.name(), e.title);
    let dates = e.key_dates.iter();
    let dates: Vec<_> = dates
        .map(|k| format!("{} {}", k.label, k.date.start))
        .collect();
    let pointers: Vec<_> = e.pointers.iter().map(|p| clip(&p.text, 200)).collect();
    for (label, value) in [
        ("key dates", dates.join("; ")),
        ("pointers", pointers.join(" | ")),
        ("open tasks", e.open_tasks.join(" | ")),
    ] {
        if !value.is_empty() {
            out += &format!("\n  {label}: {value}");
        }
    }
    out
}

/// Cheap similarity between two names, the gate before any model call. Catches
/// acronyms ("SE fest" / "Syntax Error"), extensions ("Kartik" / "Kartik Mehta")
/// and near-identical titles.
fn might_be_same(a: &Entity, b: &Entity) -> bool {
    if a.kind != b.kind {
        return false;
    }
    let tokens = |title: &str| {
        let mut out: Vec<String> = Vec::new();
        let lower = title.to_lowercase();
        for w in lower.split(|c: char| !c.is_alphanumeric()) {
            if w.chars().count() >= 2 && !out.iter().any(|x| x == w) {
                out.push(w.into());
            }
        }
        out
    };
    let (ta, tb) = (tokens(&a.title), tokens(&b.title));
    let (na, nb) = (ta.join(" "), tb.join(" "));
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    if na == nb || (na.len() >= 4 && nb.contains(&na)) || (nb.len() >= 4 && na.contains(&nb)) {
        return true;
    }
    let long = |t: &str| t.chars().count() >= 3;
    let shared = ta.iter().filter(|t| long(t) && tb.contains(t)).count();
    let all: HashSet<_> = ta.iter().chain(&tb).collect();
    if shared * 2 >= all.len() {
        return true;
    }
    if a.kind == Kind::Person {
        return ta[0] == tb[0] && long(&ta[0]);
    }
    let (ia, ib) = (acronym(&a.title), acronym(&b.title));
    (ia.len() >= 2 && tb.contains(&ia)) || (ib.len() >= 2 && ta.contains(&ib))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{Life, Pointer, parse_day};

    fn entity(id: &str, kind: Kind, title: &str, touched: i64) -> Entity {
        Entity {
            id: id.into(),
            kind,
            title: title.into(),
            roles: vec![],
            span: None,
            key_dates: vec![],
            pointers: vec![],
            summary: None,
            archived: false,
            keep: false,
            touched,
            open_tasks: 0,
            life: Life::Active,
        }
    }
    fn plan(all: &[Entity], since: i64, settled: &[(String, String)]) -> Option<Consolidation> {
        let today = parse_day("2026-09-27").unwrap();
        Consolidation::plan(all, &[], &[], since, settled, today)
    }

    #[test]
    fn similar_names_are_worth_asking_about() {
        let same = |kind, a, b| might_be_same(&entity("a", kind, a, 0), &entity("b", kind, b, 0));
        use Kind::*;
        assert!(same(Thread, "SE fest", "Syntax Error"));
        assert!(same(Person, "Kartik", "Kartik Mehta"));
        assert!(same(Person, "Kartik S", "Kartik Rao"));
        assert!(same(Thread, "Mid sems", "mid-sems!"));
        assert!(!same(Thread, "DBMS quiz", "Sponsor call"));
        assert!(!same(Person, "Ananya", "Kartik"));
    }

    #[test]
    fn only_what_changed_is_looked_at() {
        let mut all = vec![
            entity("a", Kind::Thread, "Syntax Error", 100),
            entity("b", Kind::Thread, "SE fest", 5),
            entity("c", Kind::Thread, "Tax", 5),
        ];
        assert!(plan(&all, 200, &[]).is_none());
        let p = plan(&all, 50, &[]).unwrap();
        assert_eq!((p.pairs.len(), p.summarize.len()), (1, 0));
        assert!(
            p.request()
                .prompt
                .contains("P1\nA: thread \"Syntax Error\" · no role")
        );
        assert!(
            plan(&all, 50, &[("b".into(), "a".into())])
                .unwrap()
                .is_empty()
        );
        let line = |i: i32| Pointer {
            id: i.to_string(),
            text: format!("Fact {i}"),
            ..Default::default()
        };
        all[0].pointers = (0..6).map(line).collect();
        assert_eq!(plan(&all, 50, &[]).unwrap().summarize.len(), 1);
    }

    #[test]
    fn verdicts_become_proposals() {
        let mut all = vec![
            entity("a", Kind::Thread, "Syntax Error", 9),
            entity("b", Kind::Thread, "SE fest", 9),
        ];
        all[0].pointers = vec![
            Pointer {
                id: "1".into(),
                text: "Fact".into(),
                ..Default::default()
            };
            6
        ];
        let reply = json!({
            "pairs": [
                {"pair": "P1", "same": true, "keep": "B", "why": " Same dates. "},
                {"pair": "P7", "same": true, "keep": "A", "why": "Made up"},
            ],
            "summaries": [{"thread": "S1", "summary": "The  club's fest."}, {"thread": "S0", "summary": "x"}],
        });
        let (merges, summaries) = plan(&all, 0, &[]).unwrap().read(reply).unwrap();
        assert_eq!(merges.len(), 1);
        assert_eq!((&*merges[0].keep_id, &*merges[0].drop_id), ("b", "a"));
        assert_eq!(merges[0].why, "Same dates.");
        assert_eq!(summaries, [("a".into(), "The club's fest.".into())]);
    }
}
