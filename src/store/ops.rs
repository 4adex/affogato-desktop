//! Proposals and the log of what they changed. Port of the source's
//! `packages/api/src/capture-review.ts` and `ingest.ts`. Nothing a model suggests
//! reaches tasks or context until the user accepts it.
use super::*;
use crate::context::{CapturedTask, Change, Kind, PageRef, Review, Span};
use graph::check_text;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

const REVIEWED: &str = "This note has already been reviewed or is unavailable.";

#[derive(Clone, Debug)]
pub struct PendingReview {
    pub id: String,
    pub batch: String,
    pub review: Review,
}

/// Two pages that look like the same thing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Merge {
    #[serde(default, skip_serializing)]
    pub id: String,
    pub keep_id: String,
    pub drop_id: String,
    pub keep_title: String,
    pub drop_title: String,
    pub kind: Kind,
    pub why: String,
}

/// What accepting a review created.
#[derive(Debug)]
pub struct Resolved {
    pub batch: String,
    pub tasks: Vec<String>,
    pub contexts: usize,
}

/// What one change created, so Undo can take it back.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Applied {
    entity_id: String,
    created_entity: bool,
    key_date_ids: Vec<String>,
    pointer_ids: Vec<String>,
    /// History entries of the pointers it replaced.
    #[serde(default)]
    replaced: Vec<String>,
    /// The thread's dates before this change, when it replaced them.
    prev_date: Option<Option<Span>>,
    task_ids: Vec<String>,
}

struct Op<'a> {
    batch: &'a str,
    actor: &'a str,
    kind: &'a str,
    status: &'a str,
    entity: Option<&'a str>,
}

impl Store {
    fn log<T: Serialize>(&self, op: Op, payload: &T) -> Result<String> {
        let (id, now) = (Uuid::new_v4().to_string(), Utc::now().timestamp());
        let resolved = (op.status == "applied").then_some(now);
        self.db.execute(
            "INSERT INTO context_ops VALUES(?,?,?,?,?,?,?,?,?)",
            params![
                id,
                op.batch,
                op.actor,
                op.kind,
                op.status,
                op.entity,
                serde_json::to_string(payload)?,
                now,
                resolved
            ],
        )?;
        Ok(id)
    }

    /// Id, batch and payload of ops of one kind and status, oldest first. Payloads that
    /// can't be read are skipped.
    fn ops<T: DeserializeOwned>(
        &self,
        kind: &str,
        status: &str,
    ) -> Result<Vec<(String, String, T)>> {
        let mut found = self.db.prepare(
            "SELECT id,batch,payload FROM context_ops WHERE kind=? AND status=? ORDER BY created,rowid",
        )?;
        let rows = found.query_map([kind, status], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, batch, payload) = row?;
            if let Ok(payload) = serde_json::from_str(&payload) {
                out.push((id, batch, payload));
            }
        }
        Ok(out)
    }

    /// Moves a proposal on, once. False when something else already did.
    fn claim(&self, id: &str, from: &str, to: &str) -> Result<bool> {
        let changed = self.db.execute(
            "UPDATE context_ops SET status=?,resolved=? WHERE id=? AND status=?",
            params![to, Utc::now().timestamp(), id, from],
        )?;
        Ok(changed > 0)
    }

    // ── capture ──

    /// Keeps a note while the model reads it, so closing the app can't lose it.
    pub fn begin_capture(&self, text: &str) -> Result<String> {
        let batch = Uuid::new_v4().to_string();
        let op = Op {
            batch: &batch,
            actor: "capture",
            kind: "capture",
            status: "processing",
            entity: None,
        };
        self.log(op, &text)
    }

    /// Notes left over from a run that ended before the model answered.
    pub fn unfinished_captures(&self) -> Result<Vec<(String, String)>> {
        let ops = self.ops("capture", "processing")?;
        Ok(ops.into_iter().map(|(id, _, text)| (id, text)).collect())
    }

    /// The model's suggestions (or the plain-task fallback), now waiting for a review.
    pub fn stage_capture(&self, id: &str, review: &Review) -> Result<()> {
        self.db.execute(
            "UPDATE context_ops SET status='proposed',payload=? WHERE id=? AND status='processing'",
            [&serde_json::to_string(review)?, id],
        )?;
        Ok(())
    }

    pub fn reviews(&self) -> Result<Vec<PendingReview>> {
        let ops = self.ops("capture", "proposed")?;
        let review = |(id, batch, review)| PendingReview { id, batch, review };
        Ok(ops.into_iter().map(review).collect())
    }

    /// Applies the chosen tasks and context changes, or rejects the note when nothing
    /// is chosen. All of it happens, once, or none of it.
    pub fn resolve_capture(
        &self,
        id: &str,
        tasks: &[usize],
        contexts: &[usize],
    ) -> Result<Resolved> {
        let mut created: Vec<(String, &CapturedTask)> = Vec::new();
        let pending = self.reviews()?.into_iter().find(|r| r.id == id);
        let Some(PendingReview { batch, review, .. }) = pending else {
            bail!(REVIEWED)
        };
        let result = self.atomic(|| {
            let status = if tasks.is_empty() && contexts.is_empty() {
                "rejected"
            } else {
                "applied"
            };
            if !self.claim(id, "proposed", status)? {
                bail!(REVIEWED)
            }
            for i in tasks {
                let Some(task) = review.tasks.get(*i) else {
                    bail!("That suggestion isn't there anymore.")
                };
                created.push((self.insert_captured(task)?, task));
            }
            for i in contexts {
                let Some(change) = review.changes.get(*i) else {
                    bail!("That suggestion isn't there anymore.")
                };
                if let Some(target) = &change.target_id
                    && self.entity_span(target)?.is_none()
                {
                    bail!("One of the context pages has been removed. Reject that change and try again.")
                }
                self.apply_change(&batch, change, &created)?;
            }
            Ok(())
        });
        let ids: Vec<String> = created.into_iter().map(|(id, _)| id).collect();
        if let Err(e) = result {
            for id in ids {
                let _ = fs::remove_file(self.root.join("tasks").join(format!("{id}.md")));
            }
            return Err(e);
        }
        Ok(Resolved {
            batch,
            tasks: ids,
            contexts: contexts.len(),
        })
    }

    fn insert_captured(&self, task: &CapturedTask) -> Result<String> {
        let title = check_text(&task.title, 500, "a title")?;
        let (id, now) = (Uuid::new_v4().to_string(), Utc::now().timestamp());
        self.db.execute(
            "INSERT INTO items(id,title,role,kind,horizon,effort,due,priority,created,touched) VALUES(?1,?2,(SELECT id FROM roles WHERE id=?3 AND archived=0),'task',?4,?5,?6,?7,?8,?8)",
            params![id, title, task.role_id, task.horizon, task.effort_minutes, task.due_at, task.high_priority, now],
        )?;
        let notes = task.notes.as_deref().unwrap_or_default();
        fs::write(self.root.join("tasks").join(format!("{id}.md")), notes)?;
        Ok(id)
    }

    fn apply_change(
        &self,
        batch: &str,
        change: &Change,
        created: &[(String, &CapturedTask)],
    ) -> Result<()> {
        let linked: Vec<_> = created
            .iter()
            .filter(|(_, task)| task.belongs_to(change))
            .collect();
        let mut applied = Applied::default();
        match &change.target_id {
            None => {
                let mut roles = change.role_ids.clone();
                if roles.is_empty() {
                    roles.extend(linked.iter().find_map(|(_, task)| task.role_id));
                }
                applied.created_entity = true;
                applied.entity_id =
                    self.create_entity(change.kind, &change.title, &roles, change.date.as_ref())?;
            }
            Some(id) => {
                applied.entity_id = id.clone();
                let before = self.entity_span(id)?.flatten();
                if change.date.is_some() && change.date != before {
                    let edit = EntityEdit {
                        span: Some(change.date.clone()),
                        ..Default::default()
                    };
                    self.update_entity(id, &edit)?;
                    applied.prev_date = Some(before);
                }
            }
        }
        let entity = applied.entity_id.clone();
        for k in &change.key_dates {
            let known: bool = self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM entity_dates WHERE entity=? AND start_date=? AND lower(label)=lower(?))",
                [&entity, &k.date.start.to_string(), &k.label],
                |r| r.get(0),
            )?;
            if !known {
                let id = self.add_key_date(&entity, &k.label, &k.date)?;
                applied.key_date_ids.push(id);
            }
        }
        let mut pointers = change.pointers.clone();
        for r in &change.replaces {
            let known: bool = self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM pointers WHERE id=?)",
                [&r.pointer_id],
                |r| r.get(0),
            )?;
            // The old fact may have been removed while the note waited.
            match known {
                true => {
                    let old = self.replace_pointer(&r.pointer_id, &r.text, "ai")?;
                    applied.replaced.push(old);
                }
                false => pointers.push(r.text.clone()),
            }
        }
        applied.pointer_ids = self.append_pointers(&entity, &pointers)?;
        for (task, _) in linked {
            self.db.execute(
                "INSERT OR IGNORE INTO item_links VALUES(?,?)",
                [task, &entity],
            )?;
            applied.task_ids.push(task.clone());
        }
        let op = Op {
            batch,
            actor: "capture",
            kind: "change",
            status: "applied",
            entity: Some(&entity),
        };
        self.log(op, &applied)?;
        Ok(())
    }

    /// Takes back an accepted note: its tasks leave the board and its changes to
    /// context are reverted.
    pub fn undo_capture(&self, batch: &str, tasks: &[String]) -> Result<()> {
        self.atomic(|| {
            for id in tasks {
                self.action(id, Action::Dismiss)?;
            }
            let ops = self.ops::<Applied>("change", "applied")?;
            for (id, op_batch, a) in ops.into_iter().rev() {
                if op_batch != batch {
                    continue;
                }
                if a.created_entity {
                    self.remove_entity(&a.entity_id)?;
                } else {
                    for id in &a.key_date_ids {
                        self.remove_key_date(id)?;
                    }
                    for id in &a.pointer_ids {
                        self.db.execute("DELETE FROM pointers WHERE id=?", [id])?;
                    }
                    for old in a.replaced.iter().rev() {
                        self.undo_replace(old)?;
                    }
                    for id in &a.task_ids {
                        self.db.execute(
                            "DELETE FROM item_links WHERE item=? AND entity=?",
                            [id, &a.entity_id],
                        )?;
                    }
                    if let Some(span) = a.prev_date
                        && self.entity_span(&a.entity_id)?.is_some()
                    {
                        let edit = EntityEdit {
                            span: Some(span),
                            ..Default::default()
                        };
                        self.update_entity(&a.entity_id, &edit)?;
                    }
                }
                self.claim(&id, "applied", "undone")?;
            }
            Ok(())
        })
    }

    // ── consolidation ──

    fn merge_ops(&self, status: &str) -> Result<Vec<Merge>> {
        let ops = self.ops::<Merge>("merge", status)?;
        let merge = |(id, _, merge)| Merge { id, ..merge };
        Ok(ops.into_iter().map(merge).collect())
    }

    pub fn merges(&self) -> Result<Vec<Merge>> {
        self.merge_ops("proposed")
    }

    /// Pairs not to suggest again: turned down before, or still waiting.
    pub fn settled_pairs(&self) -> Result<Vec<(String, String)>> {
        let mut all = self.merge_ops("rejected")?;
        all.extend(self.merges()?);
        Ok(all.into_iter().map(|m| (m.keep_id, m.drop_id)).collect())
    }

    /// When the last pass over the context finished.
    pub fn last_consolidation(&self) -> Result<Option<i64>> {
        let sql = "SELECT max(created) FROM context_ops WHERE actor='consolidate' AND kind='run'";
        Ok(self.db.query_row(sql, [], |r| r.get(0))?)
    }

    pub fn save_consolidation(
        &self,
        merges: &[Merge],
        summaries: &[(String, String)],
    ) -> Result<()> {
        let batch = format!("consolidate:{}", today());
        let op = |kind, status, entity| Op {
            batch: &batch,
            actor: "consolidate",
            kind,
            status,
            entity,
        };
        self.atomic(|| {
            for m in merges {
                // Either page may have gone while the model was reading.
                if self.entity_span(&m.keep_id)?.is_some()
                    && self.entity_span(&m.drop_id)?.is_some()
                {
                    self.log(op("merge", "proposed", Some(&m.keep_id)), m)?;
                }
            }
            for (id, summary) in summaries {
                if self.entity_span(id)?.is_some() {
                    self.set_summary(id, Some(summary))?;
                    self.log(op("summary", "applied", Some(id)), summary)?;
                }
            }
            self.log(op("run", "applied", None), &(merges.len(), summaries.len()))?;
            Ok(())
        })
    }

    /// Merges two pages the user agreed are the same.
    pub fn accept_merge(&self, merge: &Merge) -> Result<()> {
        let merged = self.atomic(|| {
            if !self.claim(&merge.id, "proposed", "applied")? {
                bail!("That suggestion isn't there anymore.")
            }
            if !self.merge_entities(&merge.keep_id, &merge.drop_id)? {
                return Ok(false);
            }
            for other in self.merges()? {
                if other.keep_id == merge.drop_id || other.drop_id == merge.drop_id {
                    self.claim(&other.id, "proposed", "rejected")?;
                }
            }
            // Notes still waiting for a review now mean the kept page.
            for PendingReview { id, mut review, .. } in self.reviews()? {
                if retarget(&mut review, merge) {
                    self.db.execute(
                        "UPDATE context_ops SET payload=? WHERE id=?",
                        [serde_json::to_string(&review)?, id],
                    )?;
                }
            }
            Ok(true)
        })?;
        if !merged {
            self.reject_merge(&merge.id)?;
            bail!("One of those pages isn't there anymore.")
        }
        Ok(())
    }

    pub fn reject_merge(&self, id: &str) -> Result<()> {
        self.db.execute(
            "UPDATE context_ops SET status='rejected',resolved=? WHERE id=?",
            params![Utc::now().timestamp(), id],
        )?;
        Ok(())
    }
}

/// Points a review at the page that was kept. Returns whether anything changed.
fn retarget(review: &mut Review, merge: &Merge) -> bool {
    let mut changed = false;
    for change in &mut review.changes {
        if change.target_id.as_ref() == Some(&merge.drop_id) {
            change.target_id = Some(merge.keep_id.clone());
            change.target_title = Some(merge.keep_title.clone());
            changed = true;
        }
    }
    for task in &mut review.tasks {
        for page in task.thread.iter_mut().chain(&mut task.people) {
            if let PageRef::ExistingId(id) = page
                && *id == merge.drop_id
            {
                *id = merge.keep_id.clone();
                changed = true;
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::super::tests::Fixture;
    use super::*;
    use crate::context::{DatedLabel, Pointer, Replace, parse_day};

    fn day(text: &str) -> Span {
        Span::day(parse_day(text).unwrap())
    }
    fn task() -> CapturedTask {
        CapturedTask {
            title: "Prepare slides".into(),
            role_id: None,
            horizon: "short".into(),
            due_at: Some(1_793_709_000),
            effort_minutes: Some(30),
            high_priority: false,
            notes: Some("Use the new template".into()),
            thread: Some(PageRef::NewRef("N1".into())),
            people: vec![],
        }
    }
    fn change() -> Change {
        Change {
            r#ref: "N1".into(),
            target_id: None,
            target_title: None,
            kind: Kind::Thread,
            title: "Demo workshop".into(),
            role_ids: vec![],
            date: Some(day("2026-11-04")),
            key_dates: vec![],
            pointers: vec!["Bring the draft.".into()],
            replaces: vec![],
            previous_date: None,
        }
    }
    fn stage(s: &Store, tasks: Vec<CapturedTask>, changes: Vec<Change>) -> String {
        let text = "Demo workshop Wednesday; prepare slides.";
        let id = s.begin_capture(text).unwrap();
        let review = Review {
            version: 1,
            text: text.into(),
            used_ai: true,
            tasks,
            changes,
            looked: vec![],
        };
        s.stage_capture(&id, &review).unwrap();
        id
    }
    fn entities(s: &Store) -> Vec<Entity> {
        s.entities(&s.items().unwrap(), &Local::now()).unwrap()
    }
    fn open_tasks(s: &Store) -> Vec<Item> {
        let mut items = s.items().unwrap();
        items.retain(|i| i.status == "open");
        items
    }

    #[test]
    fn staging_changes_nothing_and_rejecting_applies_nothing() {
        let f = Fixture::new();
        let s = f.open();
        let id = s.begin_capture("typed").unwrap();
        assert_eq!(s.unfinished_captures().unwrap(), [(id, "typed".into())]);
        let id = stage(&s, vec![task()], vec![change()]);
        assert!(open_tasks(&s).is_empty() && entities(&s).is_empty());
        assert_eq!(s.reviews().unwrap()[0].review.tasks, [task()]);
        let done = s.resolve_capture(&id, &[], &[]).unwrap();
        assert!(done.tasks.is_empty() && done.contexts == 0);
        assert!(open_tasks(&s).is_empty() && entities(&s).is_empty());
        assert!(s.reviews().unwrap().is_empty());
        assert!(s.resolve_capture(&id, &[0], &[]).is_err());
    }

    #[test]
    fn tasks_and_context_are_accepted_separately() {
        let f = Fixture::new();
        let s = f.open();
        let id = stage(&s, vec![task()], vec![change()]);
        let done = s.resolve_capture(&id, &[0], &[]).unwrap();
        let item = open_tasks(&s).remove(0);
        assert!(item.entities.is_empty());
        assert_eq!(item.due, task().due_at);
        assert_eq!(s.notes(&done.tasks[0]).unwrap(), "Use the new template");
        assert!(entities(&s).is_empty());

        let id = stage(&s, vec![task()], vec![change()]);
        s.resolve_capture(&id, &[], &[0]).unwrap();
        assert_eq!((open_tasks(&s).len(), entities(&s).len()), (1, 1));
    }

    #[test]
    fn accepted_context_links_its_tasks_and_undo_takes_it_back() {
        let f = Fixture::new();
        let s = f.open();
        let id = stage(&s, vec![task()], vec![change()]);
        let done = s.resolve_capture(&id, &[0], &[0]).unwrap();
        let e = entities(&s).remove(0);
        assert_eq!(open_tasks(&s)[0].entities, std::slice::from_ref(&e.id));
        assert_eq!((e.open_tasks, e.span), (1, change().date));
        assert_eq!(e.pointers[0].text, "Bring the draft.");
        s.undo_capture(&done.batch, &done.tasks).unwrap();
        assert!(open_tasks(&s).is_empty() && entities(&s).is_empty());
    }

    #[test]
    fn undo_restores_a_page_that_was_only_added_to() {
        let f = Fixture::new();
        let s = f.open();
        let span = day("2026-11-01");
        let id = s
            .create_entity(Kind::Thread, "Existing", &[], Some(&span))
            .unwrap();
        let update = Change {
            target_id: Some(id.clone()),
            target_title: Some("Existing".into()),
            key_dates: vec![DatedLabel {
                label: "Pitch".into(),
                date: day("2026-11-02"),
            }],
            ..change()
        };
        let review = stage(&s, vec![], vec![update]);
        let done = s.resolve_capture(&review, &[], &[0]).unwrap();
        let e = entities(&s).remove(0);
        assert_eq!((e.span, e.key_dates.len()), (change().date, 1));
        s.undo_capture(&done.batch, &done.tasks).unwrap();
        let e = entities(&s).remove(0);
        assert_eq!((e.id, e.span), (id, Some(span)));
        assert!(e.key_dates.is_empty() && e.pointers.is_empty());
    }

    #[test]
    fn a_bad_selection_rolls_everything_back() {
        let f = Fixture::new();
        let s = f.open();
        let id = stage(&s, vec![task()], vec![change()]);
        assert!(s.resolve_capture(&id, &[0], &[9]).is_err());
        assert!(open_tasks(&s).is_empty());
        assert_eq!(s.reviews().unwrap().len(), 1);
        assert_eq!(fs::read_dir(f.0.join("tasks")).unwrap().count(), 0);

        let page = s
            .create_entity(Kind::Thread, "Existing", &[], None)
            .unwrap();
        let update = Change {
            target_id: Some(page.clone()),
            ..change()
        };
        let id = stage(&s, vec![], vec![update]);
        s.remove_entity(&page).unwrap();
        let error = s.resolve_capture(&id, &[], &[0]).unwrap_err();
        assert!(error.to_string().contains("has been removed"));
    }

    #[test]
    fn merging_moves_everything_and_rewrites_links() {
        let f = Fixture::new();
        let s = f.open();
        s.add_role("Club", "green").unwrap();
        let role = s.roles().unwrap()[0].id;
        let make =
            |kind, title, roles: &[i64], span| s.create_entity(kind, title, roles, span).unwrap();
        let keep = make(Kind::Thread, "Syntax Error", &[], None);
        let date = day("2026-10-27");
        let drop = make(Kind::Thread, "SE fest", &[role], Some(&date));
        let person = make(Kind::Person, "Kartik", &[], None);
        let pointer = |text: &str| Pointer {
            id: String::new(),
            text: text.into(),
            ..Default::default()
        };
        s.save_pointers(&keep, &[pointer("Need sponsors")]).unwrap();
        s.save_pointers(&drop, &[pointer("Venue: LHC")]).unwrap();
        s.save_pointers(&person, &[pointer("Runs [[se fest]]")])
            .unwrap();
        let merge = |keep: &str, drop: &str| Merge {
            id: String::new(),
            keep_id: keep.into(),
            drop_id: drop.into(),
            keep_title: "Syntax Error".into(),
            drop_title: "SE fest".into(),
            kind: Kind::Thread,
            why: "Same dates.".into(),
        };
        s.save_consolidation(
            &[merge(&keep, &drop), merge(&drop, &keep)],
            &[(keep.clone(), "The club's fest.".into())],
        )
        .unwrap();
        assert!(s.last_consolidation().unwrap().is_some());
        let proposed = s.merges().unwrap();
        assert_eq!(proposed.len(), 2);
        s.accept_merge(&proposed[0]).unwrap();
        assert!(s.merges().unwrap().is_empty());
        let all = entities(&s);
        assert_eq!(all.len(), 2);
        let texts: Vec<_> = all[0].pointers.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["Need sponsors", "Venue: LHC"]);
        assert_eq!(
            (&all[0].roles[..], &all[0].span),
            (&[role][..], &Some(date))
        );
        assert_eq!(all[0].summary.as_deref(), Some("The club's fest."));
        assert_eq!(all[1].pointers[0].text, "Runs [[Syntax Error]]");
        assert!(all[1].links_to(&keep));
        assert!(s.accept_merge(&proposed[1]).is_err());
    }

    #[test]
    fn pages_can_be_renamed_linked_and_reordered() {
        let f = Fixture::new();
        let s = f.open();
        let page = s.create_entity(Kind::Thread, "Quiz", &[99], None).unwrap();
        let pointer = |id: &str, text: &str| Pointer {
            id: id.into(),
            text: text.into(),
            ..Default::default()
        };
        s.save_pointers(
            &page,
            &[pointer("", "Ask [[Rao]]"), pointer("", "Room 204")],
        )
        .unwrap();
        let ask = entities(&s)[0].pointers[0].id.clone();
        let follow = |name| s.follow_link(&ask, name, &[]).unwrap();
        let Follow::Page(rao) = follow("Rao") else {
            panic!()
        };
        assert_eq!(follow(" rao "), Follow::Page(rao.clone()));
        let edit = EntityEdit {
            title: Some("Prof. Rao".into()),
            ..Default::default()
        };
        s.update_entity(&rao, &edit).unwrap();
        let e = entities(&s).remove(0);
        assert!(e.roles.is_empty());
        assert_eq!(e.pointers[0].text, "Ask [[Prof. Rao]]");
        let swapped = [e.pointers[1].clone(), e.pointers[0].clone()];
        s.save_pointers(&page, &swapped).unwrap();
        assert_eq!(entities(&s)[0].pointers, swapped);
        assert!(entities(&s)[0].links_to(&rao));
        assert!(s.save_pointers("missing", &swapped).is_err());
        assert!(s.create_entity(Kind::Thread, "  ", &[], None).is_err());
    }

    #[test]
    fn two_people_can_share_a_name() {
        let f = Fixture::new();
        let s = f.open();
        let add = |title: &str| s.create_entity(Kind::Person, title, &[], None).unwrap();
        let write = |page: &str, text: &str| {
            let mut all = entities(&s);
            all.retain(|e| e.id == page);
            let mut pointers = all.remove(0).pointers;
            pointers.push(Pointer {
                text: text.into(),
                ..Default::default()
            });
            s.save_pointers(page, &pointers).unwrap();
        };
        let links = |page: &str| {
            let all = entities(&s);
            let e = all.iter().find(|e| e.id == page).unwrap();
            let links = e.pointers.iter().map(|p| p.target("Kartik").cloned());
            links.collect::<Vec<_>>()
        };
        let fest = s.create_entity(Kind::Thread, "Fest", &[], None).unwrap();
        // Written before the page exists: linked once it does.
        write(&fest, "Ask [[Kartik]]");
        assert_eq!(links(&fest), [None]);
        let first = add("Kartik");
        assert_eq!(links(&fest), [Some(first.clone())]);

        // A second one doesn't take over the old link, and a new link waits for a choice.
        let second = add("kartik");
        write(&fest, "Lights: [[Kartik]]");
        assert_eq!(links(&fest), [Some(first.clone()), None]);
        let lights = entities(&s)[0].pointers[1].id.clone();
        let both = Follow::Which(vec![first.clone(), second.clone()]);
        assert_eq!(s.follow_link(&lights, "Kartik", &[]).unwrap(), both);
        s.set_link(&lights, "Kartik", &second).unwrap();

        // A rename follows only that person's links, across a restart too.
        let edit = EntityEdit {
            title: Some("Kartik Rao".into()),
            ..Default::default()
        };
        s.update_entity(&second, &edit).unwrap();
        let s = f.open();
        let e = entities(&s).remove(0);
        let texts: Vec<_> = e.pointers.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["Ask [[Kartik]]", "Lights: [[Kartik Rao]]"]);
        assert_eq!(e.pointers[1].target("kartik rao"), Some(&second));
        assert!(e.links_to(&first) && e.links_to(&second));
        s.remove_entity(&second).unwrap();
        assert!(!entities(&s)[0].links_to(&second));
    }

    #[test]
    fn a_task_can_belong_to_a_thread_and_a_person() {
        let f = Fixture::new();
        let mut s = f.open();
        let person = Change {
            r#ref: "N2".into(),
            kind: Kind::Person,
            title: "Kartik".into(),
            date: None,
            ..change()
        };
        let mut both = task();
        both.people.push(PageRef::NewRef("N2".into()));
        let id = stage(&s, vec![both], vec![change(), person]);
        let done = s.resolve_capture(&id, &[0], &[0, 1]).unwrap();
        let ids: Vec<_> = entities(&s).into_iter().map(|e| e.id).collect();
        let mut item = open_tasks(&s).remove(0);
        assert_eq!(item.entities, ids);
        assert!(entities(&s).iter().all(|e| e.open_tasks == 1));

        // Made recurring, it keeps its pages without holding the thread open.
        let (task_id, notes) = (item.id.clone(), "");
        item.kind = "goal".into();
        let made = s.save(&item, notes).unwrap();
        let goal = open_tasks(&s).remove(0);
        assert_eq!((&goal.id, &goal.entities), (&made, &ids));
        assert!(entities(&s).iter().all(|e| e.open_tasks == 0));
        s.undo_conversion(&task_id, &made, "open").unwrap();

        // Merging the pages it is on leaves it on the kept one once.
        assert!(s.merge_entities(&ids[0], &ids[1]).unwrap());
        assert_eq!(open_tasks(&s)[0].entities, [ids[0].clone()]);
        s.undo_capture(&done.batch, &done.tasks).unwrap();
        assert!(entities(&s).is_empty());
    }

    #[test]
    fn a_replaced_fact_is_kept_and_undo_brings_it_back() {
        let f = Fixture::new();
        let s = f.open();
        let page = s.create_entity(Kind::Thread, "Quiz", &[], None).unwrap();
        let room = Pointer {
            text: "Room 204".into(),
            ..Default::default()
        };
        s.save_pointers(&page, &[room]).unwrap();
        let before = entities(&s).remove(0).pointers;
        let update = |pointer_id: &str| Change {
            target_id: Some(page.clone()),
            target_title: Some("Quiz".into()),
            date: None,
            pointers: vec![],
            replaces: vec![Replace {
                pointer_id: pointer_id.into(),
                before: "Room 204".into(),
                text: "Room 310".into(),
            }],
            ..change()
        };
        let id = stage(&s, vec![], vec![update(&before[0].id)]);
        let done = s.resolve_capture(&id, &[], &[0]).unwrap();
        let after = entities(&s).remove(0).pointers;
        assert_eq!((after.len(), after[0].text.as_str()), (1, "Room 310"));
        assert_eq!(after[0].earlier[0].text, "Room 204");
        s.undo_capture(&done.batch, &done.tasks).unwrap();
        assert_eq!(entities(&s).remove(0).pointers, before);

        // The old fact went while the note waited: the new one is still added.
        let id = stage(&s, vec![], vec![update("gone")]);
        s.resolve_capture(&id, &[], &[0]).unwrap();
        assert_eq!(entities(&s)[0].pointers.len(), 2);
        assert!(s.replace_pointer("gone", "x", "user").is_err());
    }
}
