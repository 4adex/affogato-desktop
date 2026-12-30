//! Threads and people: their dates, pointers and links. Port of the source's
//! `packages/db/src/context-repo.ts`. `links` holds the page each `[[Name]]` in a
//! pointer means, so two people can share a name.
use super::*;
use crate::context::{
    Earlier, KeyDate, Kind, Life, Pointer, Span, lifecycle, link_key, link_names, parse_day,
    rename_links, same_name,
};
use chrono::{DateTime, TimeZone};
use rusqlite::Row;

/// Fields to change on a thread or person; `None` leaves one alone.
#[derive(Clone, Debug, Default)]
pub struct EntityEdit {
    pub title: Option<String>,
    pub span: Option<Option<Span>>,
    pub archived: Option<bool>,
    pub keep: Option<bool>,
}

/// Where a `[[Name]]` leads.
#[derive(Debug, PartialEq)]
pub enum Follow {
    Page(String),
    /// Several pages have that name, and the user hasn't said which is meant.
    Which(Vec<String>),
}

fn new_id() -> String {
    Uuid::new_v4().to_string()
}
fn now() -> i64 {
    Utc::now().timestamp()
}

/// Reads start date, end date and time from three columns.
fn span(r: &Row, at: usize) -> rusqlite::Result<Option<Span>> {
    let start: Option<String> = r.get(at)?;
    let end: Option<String> = r.get(at + 1)?;
    let time = r.get(at + 2)?;
    Ok(start.as_deref().and_then(parse_day).map(|start| Span {
        start,
        end: end.as_deref().and_then(parse_day),
        time,
    }))
}

type Columns = (Option<String>, Option<String>, Option<String>);
fn columns(span: Option<&Span>) -> Columns {
    match span {
        None => (None, None, None),
        Some(s) => (
            Some(s.start.to_string()),
            s.end.map(|d| d.to_string()),
            s.time.clone().filter(|_| s.end.is_none()),
        ),
    }
}

pub(super) fn check_text(text: &str, max: usize, what: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > max {
        bail!("Enter {what} (1–{max} characters).")
    }
    Ok(text.to_string())
}

impl Store {
    /// Every thread and person, oldest first, with what the pages and prompts need.
    pub fn entities<Tz: TimeZone>(
        &self,
        items: &[Item],
        now: &DateTime<Tz>,
    ) -> Result<Vec<Entity>> {
        let rows = |sql: &str| self.db.prepare(sql);
        let mut entities: Vec<Entity> = rows("SELECT id,kind,title,start_date,end_date,start_time,summary,keep,archived IS NOT NULL,touched FROM entities ORDER BY created,rowid")?
            .query_map([], |r| {
                Ok(Entity {
                    id: r.get(0)?,
                    kind: Kind::from_name(&r.get::<_, String>(1)?),
                    title: r.get(2)?,
                    roles: vec![],
                    span: span(r, 3)?,
                    key_dates: vec![],
                    pointers: vec![],
                    summary: r.get(6)?,
                    keep: r.get(7)?,
                    archived: r.get(8)?,
                    touched: r.get(9)?,
                    open_tasks: 0,
                    life: Life::Active,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let index: HashMap<_, _> = entities
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.clone(), i))
            .collect();
        let at = |r: &Row| r.get::<_, String>(0).map(|id| index[&id]);

        let mut found = rows(
            "SELECT entity,role FROM entity_roles JOIN roles ON id=role WHERE roles.archived=0 ORDER BY entity_roles.rowid",
        )?;
        for row in found.query_map([], |r| Ok((at(r)?, r.get(1)?)))? {
            let (i, role) = row?;
            entities[i].roles.push(role);
        }
        let mut found = rows(
            "SELECT entity,id,label,start_date,end_date,start_time FROM entity_dates ORDER BY start_date,start_time IS NULL,start_time,rowid",
        )?;
        for row in found.query_map([], |r| Ok((at(r)?, r.get(1)?, r.get(2)?, span(r, 3)?)))? {
            if let (i, id, label, Some(span)) = row? {
                entities[i].key_dates.push(KeyDate { id, label, span });
            }
        }
        let mut links: HashMap<String, HashMap<String, String>> = HashMap::new();
        let mut found = rows("SELECT pointer,name,entity FROM links")?;
        for row in found.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
            let (pointer, name, entity) = row?;
            links.entry(pointer).or_default().insert(name, entity);
        }
        let mut earlier: HashMap<String, Vec<Earlier>> = HashMap::new();
        let mut found =
            rows("SELECT pointer,text,until FROM pointer_history ORDER BY until DESC,rowid DESC")?;
        for row in found.query_map([], |r| {
            let old = Earlier {
                text: r.get(1)?,
                until: r.get(2)?,
            };
            Ok((r.get(0)?, old))
        })? {
            let (pointer, old) = row?;
            earlier.entry(pointer).or_default().push(old);
        }
        let mut found =
            rows("SELECT entity,id,text,indent FROM pointers ORDER BY position,created,rowid")?;
        for row in found.query_map([], |r| {
            let id: String = r.get(1)?;
            let pointer = Pointer {
                links: links.remove(&id).unwrap_or_default(),
                earlier: earlier.remove(&id).unwrap_or_default(),
                id,
                text: r.get(2)?,
                indent: r.get(3)?,
            };
            Ok((at(r)?, pointer))
        })? {
            let (i, pointer) = row?;
            entities[i].pointers.push(pointer);
        }
        // Recurring work is never finished, so it doesn't hold a thread open.
        let open = |i: &&Item| i.status == "open" && i.kind == "task";
        for id in items.iter().filter(open).flat_map(|i| &i.entities) {
            if let Some(i) = index.get(id) {
                entities[*i].open_tasks += 1;
            }
        }
        for e in &mut entities {
            e.life = lifecycle(e, now);
        }
        Ok(entities)
    }

    pub(super) fn entity_span(&self, id: &str) -> Result<Option<Option<Span>>> {
        let sql = "SELECT start_date,end_date,start_time FROM entities WHERE id=?";
        Ok(self.db.query_row(sql, [id], |r| span(r, 0)).optional()?)
    }

    pub fn create_entity(
        &self,
        kind: Kind,
        title: &str,
        roles: &[i64],
        span: Option<&Span>,
    ) -> Result<String> {
        let title = check_text(title, 200, "a name")?;
        let (start, end, time) = columns(span);
        let id = new_id();
        self.atomic(|| {
            self.db.execute(
                "INSERT INTO entities(id,kind,title,start_date,end_date,start_time,created,touched) VALUES(?1,?2,?3,?4,?5,?6,?7,?7)",
                params![id, kind.name(), title, start, end, time, now()],
            )?;
            self.set_entity_roles(&id, roles)?;
            self.settle_links()
        })?;
        Ok(id)
    }

    /// A page with its first pointers, all or nothing.
    pub fn create_page(
        &self,
        kind: Kind,
        title: &str,
        roles: &[i64],
        span: Option<&Span>,
        pointers: &[Pointer],
    ) -> Result<String> {
        self.atomic(|| {
            let id = self.create_entity(kind, title, roles, span)?;
            if !pointers.is_empty() {
                self.save_pointers(&id, pointers)?;
            }
            Ok(id)
        })
    }

    fn set_entity_roles(&self, id: &str, roles: &[i64]) -> Result<()> {
        self.db
            .execute("DELETE FROM entity_roles WHERE entity=?", [id])?;
        for role in roles {
            self.db.execute(
                "INSERT OR IGNORE INTO entity_roles SELECT ?,id FROM roles WHERE id=?",
                params![id, role],
            )?;
        }
        Ok(())
    }

    /// Changes a page. Even an empty edit counts as activity ("Still on").
    pub fn update_entity(&self, id: &str, edit: &EntityEdit) -> Result<()> {
        self.atomic(|| {
            let changed = self.db.execute(
                "UPDATE entities SET touched=? WHERE id=?",
                params![now(), id],
            )?;
            if changed == 0 {
                bail!("This page isn't there anymore.")
            }
            if let Some(span) = &edit.span {
                let (start, end, time) = columns(span.as_ref());
                self.db.execute(
                    "UPDATE entities SET start_date=?,end_date=?,start_time=? WHERE id=?",
                    params![start, end, time, id],
                )?;
            }
            if let Some(archived) = edit.archived {
                self.db.execute(
                    "UPDATE entities SET archived=? WHERE id=?",
                    params![archived.then(now), id],
                )?;
            }
            if let Some(keep) = edit.keep {
                self.db
                    .execute("UPDATE entities SET keep=? WHERE id=?", params![keep, id])?;
            }
            if let Some(title) = &edit.title {
                let title = check_text(title, 200, "a name")?;
                self.db
                    .execute("UPDATE entities SET title=? WHERE id=?", [&title, id])?;
                self.relink(id, id)?;
                self.settle_links()?;
            }
            Ok(())
        })
    }

    fn entity_title(&self, id: &str) -> Result<String> {
        let sql = "SELECT title FROM entities WHERE id=?";
        Ok(self.db.query_row(sql, [id], |r| r.get(0))?)
    }

    /// Moves the links of one page to another and writes them with that page's name.
    /// With the same page twice, its links follow a new name.
    fn relink(&self, from: &str, to: &str) -> Result<()> {
        let title = self.entity_title(to)?;
        let mut linked = self
            .db
            .prepare("SELECT pointer,name FROM links WHERE entity=?")?;
        let linked: Vec<(String, String)> = linked
            .query_map([from], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (pointer, name) in linked {
            // Read again: a pointer can link the page under two names.
            let text: String =
                self.db
                    .query_row("SELECT text FROM pointers WHERE id=?", [&pointer], |r| {
                        r.get(0)
                    })?;
            self.db.execute(
                "UPDATE pointers SET text=? WHERE id=?",
                [&rename_links(&text, &name, &title), &pointer],
            )?;
            self.db.execute(
                "DELETE FROM links WHERE pointer=? AND name=?",
                [&pointer, &name],
            )?;
            self.set_link(&pointer, &title, to)?;
        }
        Ok(())
    }

    /// Settles which page a `[[Name]]` in a pointer means.
    pub fn set_link(&self, pointer: &str, name: &str, entity: &str) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO links VALUES(?,?,?)",
            [pointer, &link_key(name), entity],
        )?;
        Ok(())
    }

    fn titles(&self) -> Result<Vec<(String, String)>> {
        let mut all = self
            .db
            .prepare("SELECT id,title FROM entities ORDER BY created,rowid")?;
        Ok(all
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Links every `[[Name]]` that only one page can mean, and forgets links whose name
    /// is no longer in the text. Names that several pages share wait for the user.
    pub(super) fn settle_links(&self) -> Result<()> {
        self.atomic(|| {
            let mut pages: HashMap<String, Vec<String>> = HashMap::new();
            for (id, title) in self.titles()? {
                pages.entry(link_key(&title)).or_default().push(id);
            }
            let mut texts = self.db.prepare(
                "SELECT id,text FROM pointers WHERE text LIKE '%[[%' OR id IN (SELECT pointer FROM links)",
            )?;
            let texts: Vec<(String, String)> = texts
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut known = self.db.prepare("SELECT name FROM links WHERE pointer=?")?;
            for (id, text) in texts {
                let names: Vec<_> = link_names(&text).into_iter().map(link_key).collect();
                let known: Vec<String> = known
                    .query_map([&id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                for gone in known.iter().filter(|name| !names.contains(name)) {
                    self.db
                        .execute("DELETE FROM links WHERE pointer=? AND name=?", [&id, gone])?;
                }
                for name in names.iter().filter(|name| !known.contains(name)) {
                    if let Some([page]) = pages.get(name).map(Vec::as_slice) {
                        self.set_link(&id, name, page)?;
                    }
                }
            }
            Ok(())
        })
    }

    pub fn remove_entity(&self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM entities WHERE id=?", [id])?;
        Ok(())
    }

    /// Follows a `[[link]]` in a pointer: the page it means, a choice between pages that
    /// share the name, or a new person page.
    pub fn follow_link(&self, pointer: &str, name: &str, roles: &[i64]) -> Result<Follow> {
        let sql = "SELECT entity FROM links WHERE pointer=? AND name=?";
        let known = self
            .db
            .query_row(sql, [pointer, &link_key(name)], |r| r.get(0))
            .optional()?;
        if let Some(page) = known {
            return Ok(Follow::Page(page));
        }
        let mut pages = self.titles()?;
        pages.retain(|(_, title)| same_name(title, name));
        if pages.is_empty() {
            let page = self.create_entity(Kind::Person, name, roles, None)?;
            return Ok(Follow::Page(page));
        }
        Ok(Follow::Which(pages.into_iter().map(|(id, _)| id).collect()))
    }

    /// Follows a name others share to a new person page.
    pub fn link_new_person(&self, pointer: &str, name: &str, roles: &[i64]) -> Result<String> {
        self.atomic(|| {
            let id = self.create_entity(Kind::Person, name, roles, None)?;
            self.set_link(pointer, name, &id)?;
            Ok(id)
        })
    }

    fn touch(&self, id: &str) -> Result<()> {
        self.update_entity(id, &EntityEdit::default())
    }

    /// Replaces the pointers on a page, keeping the ones that stayed.
    pub fn save_pointers(&self, entity: &str, pointers: &[Pointer]) -> Result<()> {
        if pointers.len() > 200 {
            bail!("A page holds up to 200 pointers.")
        }
        self.atomic(|| {
            self.touch(entity)?;
            let mut old = self.db.prepare("SELECT id FROM pointers WHERE entity=?")?;
            let old: Vec<String> = old
                .query_map([entity], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for id in old.iter().filter(|id| !pointers.iter().any(|p| p.id == **id)) {
                self.db.execute("DELETE FROM pointers WHERE id=?", [id])?;
            }
            for (position, p) in (0i64..).zip(pointers) {
                let text = check_text(&p.text, 2000, "a pointer")?;
                if old.contains(&p.id) {
                    self.db.execute(
                        "UPDATE pointers SET text=?,indent=?,position=? WHERE id=?",
                        params![text, p.indent, position, p.id],
                    )?;
                } else {
                    self.db.execute(
                        "INSERT INTO pointers(id,entity,text,indent,position,created) VALUES(?,?,?,?,?,?)",
                        params![new_id(), entity, text, p.indent, position, now()],
                    )?;
                }
            }
            self.settle_links()
        })
    }

    /// A newer fact takes the place of an old one, which is kept as history. Returns the
    /// history entry, for undo.
    pub fn replace_pointer(&self, id: &str, text: &str, source: &str) -> Result<String> {
        let text = check_text(text, 2000, "a pointer")?;
        let old = new_id();
        self.atomic(|| {
            let sql = "SELECT entity FROM pointers WHERE id=?";
            let entity: Option<String> = self.db.query_row(sql, [id], |r| r.get(0)).optional()?;
            let Some(entity) = entity else {
                bail!("That pointer isn't there anymore.")
            };
            self.db.execute(
                "INSERT INTO pointer_history SELECT ?,id,text,source,created,? FROM pointers WHERE id=?",
                params![old, now(), id],
            )?;
            self.db.execute(
                "UPDATE pointers SET text=?,source=?,created=? WHERE id=?",
                params![text, source, now(), id],
            )?;
            self.touch(&entity)?;
            self.settle_links()
        })?;
        Ok(old)
    }

    /// Takes back [`Store::replace_pointer`]. Nothing happens if the pointer has gone.
    pub fn undo_replace(&self, old: &str) -> Result<()> {
        self.atomic(|| {
            self.db.execute(
                "UPDATE pointers SET (text,source,created)=(SELECT text,source,created FROM pointer_history WHERE id=?1) WHERE id=(SELECT pointer FROM pointer_history WHERE id=?1)",
                [old],
            )?;
            self.db
                .execute("DELETE FROM pointer_history WHERE id=?", [old])?;
            self.settle_links()
        })
    }

    fn next_position(&self, entity: &str) -> Result<i64> {
        let sql = "SELECT coalesce(max(position),-1)+1 FROM pointers WHERE entity=?";
        Ok(self.db.query_row(sql, [entity], |r| r.get(0))?)
    }

    /// Adds pointers an accepted suggestion brought, at the end of a page.
    pub(super) fn append_pointers(&self, entity: &str, texts: &[String]) -> Result<Vec<String>> {
        let start = self.next_position(entity)?;
        let mut ids = Vec::new();
        for (i, text) in texts.iter().enumerate() {
            let id = new_id();
            self.db.execute(
                "INSERT INTO pointers(id,entity,text,position,source,created) VALUES(?,?,?,?,'ai',?)",
                params![id, entity, text, start + i as i64, now()],
            )?;
            ids.push(id);
        }
        if !ids.is_empty() {
            self.touch(entity)?;
            self.settle_links()?;
        }
        Ok(ids)
    }

    pub fn add_key_date(&self, entity: &str, label: &str, span: &Span) -> Result<String> {
        let label = check_text(label, 200, "what happens")?;
        let (start, end, time) = columns(Some(span));
        let id = new_id();
        self.atomic(|| {
            self.touch(entity)?;
            self.db.execute(
                "INSERT INTO entity_dates(id,entity,label,start_date,end_date,start_time) VALUES(?,?,?,?,?,?)",
                params![id, entity, label, start, end, time],
            )?;
            Ok(())
        })?;
        Ok(id)
    }

    pub fn update_key_date(&self, entity: &str, id: &str, label: &str, span: &Span) -> Result<()> {
        let label = check_text(label, 200, "what happens")?;
        let (start, end, time) = columns(Some(span));
        self.atomic(|| {
            self.touch(entity)?;
            self.db.execute(
                "UPDATE entity_dates SET label=?,start_date=?,end_date=?,start_time=? WHERE id=?",
                params![label, start, end, time, id],
            )?;
            Ok(())
        })
    }

    pub fn remove_key_date(&self, id: &str) -> Result<()> {
        self.db
            .execute("DELETE FROM entity_dates WHERE id=?", [id])?;
        Ok(())
    }

    pub fn set_summary(&self, id: &str, summary: Option<&str>) -> Result<()> {
        // Not the person's activity, so it doesn't touch the page.
        self.db.execute(
            "UPDATE entities SET summary=? WHERE id=?",
            params![summary, id],
        )?;
        Ok(())
    }

    /// Folds `drop` into `keep`: tasks, pointers, dates, roles and links move over, and
    /// the dropped page is deleted. False when either page is gone.
    pub(super) fn merge_entities(&self, keep: &str, drop: &str) -> Result<bool> {
        self.atomic(|| {
            let (Some(keep_span), Some(drop_span)) =
                (self.entity_span(keep)?, self.entity_span(drop)?)
            else {
                return Ok(false);
            };
            if keep == drop {
                return Ok(false);
            }
            let shift = self.next_position(keep)?;
            let ids = [keep, drop];
            self.db.execute(
                "INSERT OR IGNORE INTO item_links SELECT item,? FROM item_links WHERE entity=?",
                ids,
            )?;
            self.db
                .execute("UPDATE entity_dates SET entity=? WHERE entity=?", ids)?;
            self.db.execute(
                "UPDATE pointers SET entity=?,position=position+? WHERE entity=?",
                params![keep, shift, drop],
            )?;
            self.db.execute(
                "INSERT OR IGNORE INTO entity_roles SELECT ?,role FROM entity_roles WHERE entity=? ORDER BY rowid",
                ids,
            )?;
            if keep_span.is_none() && drop_span.is_some() {
                let edit = EntityEdit {
                    span: Some(drop_span),
                    ..Default::default()
                };
                self.update_entity(keep, &edit)?;
            }
            self.relink(drop, keep)?;
            self.remove_entity(drop)?;
            self.touch(keep)?;
            Ok(true)
        })
    }
}
