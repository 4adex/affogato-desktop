mod graph;
mod ops;

pub use graph::{EntityEdit, Follow};
pub use ops::{Merge, PendingReview, Resolved};

use crate::{context::Entity, role_context::RoleContext};
use anyhow::{Result, anyhow, bail};
use chrono::{Local, Utc};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct Role {
    pub id: i64,
    pub name: String,
    pub priority: i64,
    pub color: Option<String>,
    pub created: i64,
    pub context: RoleContext,
}
#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub role: Option<i64>,
    pub kind: String,
    pub horizon: String,
    pub status: String,
    pub effort: Option<i64>,
    pub due: Option<i64>,
    pub priority: bool,
    pub pinned: bool,
    pub snoozed: Option<i64>,
    pub created: i64,
    pub touched: i64,
    pub completed: Option<i64>,
    pub frequency: i64,
    pub duration: i64,
    /// When the user last answered "Keep" to a lower-cadence suggestion.
    pub kept: Option<i64>,
    /// The threads and people it is about.
    pub entities: Vec<String>,
}
impl Default for Item {
    fn default() -> Self {
        let now = Utc::now().timestamp();
        Self {
            id: Uuid::new_v4().to_string(),
            title: String::new(),
            role: None,
            kind: "task".into(),
            horizon: "daily".into(),
            status: "open".into(),
            effort: None,
            due: None,
            priority: false,
            pinned: false,
            snoozed: None,
            created: now,
            touched: now,
            completed: None,
            frequency: 3,
            duration: 60,
            kept: None,
            entities: vec![],
        }
    }
}
/// What first-run setup collected.
pub struct Setup {
    pub roles: Vec<SetupRole>,
    pub goal: Option<SetupGoal>,
    pub morning: String,
    pub work_hours: f64,
}
pub struct SetupRole {
    pub name: String,
    pub priority: i64,
    pub color: &'static str,
    pub context: RoleContext,
}
pub struct SetupGoal {
    pub title: String,
    /// Position in [`Setup::roles`].
    pub role: Option<usize>,
    pub frequency: i64,
    pub duration: i64,
}
impl SetupGoal {
    pub fn check(&self) -> Result<()> {
        clean_title(&self.title)?;
        check_schedule(self.frequency, self.duration)
    }
}
#[derive(Clone, Debug)]
pub struct Session {
    pub item: String,
    pub at: i64,
    pub minutes: i64,
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Done,
    Dismiss,
    Restore,
    TogglePin,
    TogglePriority,
    TogglePause,
}

/// Everything the board and the other pages read, loaded together.
#[derive(Default)]
pub struct Snapshot {
    pub roles: Vec<Role>,
    pub items: Vec<Item>,
    /// Open work that has notes.
    pub noted: HashSet<String>,
    pub sessions: Vec<Session>,
    pub skipped: Vec<String>,
    pub entities: Vec<Entity>,
    pub reviews: Vec<PendingReview>,
    pub merges: Vec<Merge>,
}

pub struct Store {
    db: Connection,
    pub root: PathBuf,
}

const SCHEMA_V1: &str = "
CREATE TABLE IF NOT EXISTS roles(id INTEGER PRIMARY KEY, name TEXT NOT NULL, priority INTEGER NOT NULL DEFAULT 3 CHECK(priority BETWEEN 1 AND 5));
CREATE TABLE IF NOT EXISTS items(id TEXT PRIMARY KEY,title TEXT NOT NULL,role INTEGER REFERENCES roles(id),kind TEXT NOT NULL CHECK(kind IN ('task','goal')),horizon TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'open',effort INTEGER,due INTEGER,priority INTEGER NOT NULL DEFAULT 0,pinned INTEGER NOT NULL DEFAULT 0,snoozed INTEGER,created INTEGER NOT NULL,touched INTEGER NOT NULL,frequency INTEGER NOT NULL DEFAULT 3,duration INTEGER NOT NULL DEFAULT 60);
CREATE TABLE IF NOT EXISTS sessions(id TEXT PRIMARY KEY,item TEXT NOT NULL REFERENCES items(id),at INTEGER NOT NULL,minutes INTEGER NOT NULL CHECK(minutes>0));
CREATE TABLE IF NOT EXISTS skips(item TEXT NOT NULL REFERENCES items(id),day TEXT NOT NULL, PRIMARY KEY(item,day));";

/// Adds completion times, role colors/archiving/creation, and preferences.
/// Only adds columns and tables, so the first preview build can still open the file.
fn migrate_v2(tx: &Transaction) -> Result<()> {
    let now = Utc::now().timestamp();
    tx.execute_batch(
        "ALTER TABLE items ADD COLUMN completed INTEGER;
        ALTER TABLE items ADD COLUMN kept INTEGER;
        ALTER TABLE roles ADD COLUMN color TEXT;
        ALTER TABLE roles ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE roles ADD COLUMN created INTEGER;
        CREATE TABLE prefs(key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    )?;
    // Best known times: a done task was last touched when it was completed, and an
    // existing role counts from today so it isn't reported as neglected.
    tx.execute(
        "UPDATE items SET completed=touched WHERE status='done' AND kind='task'",
        [],
    )?;
    tx.execute("UPDATE roles SET created=?", [now])?;
    Ok(())
}

/// Adds threads, people, their dates and pointers, role context, and the log of
/// proposed and applied changes. Additive too: older builds keep working on the file.
fn migrate_v3(tx: &Transaction) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE entities(id TEXT PRIMARY KEY,kind TEXT NOT NULL CHECK(kind IN ('thread','person')),title TEXT NOT NULL,start_date TEXT,end_date TEXT,start_time TEXT,summary TEXT,keep INTEGER NOT NULL DEFAULT 0,archived INTEGER,created INTEGER NOT NULL,touched INTEGER NOT NULL);
        CREATE TABLE entity_roles(entity TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,role INTEGER NOT NULL REFERENCES roles(id) ON DELETE CASCADE,PRIMARY KEY(entity,role));
        CREATE TABLE entity_dates(id TEXT PRIMARY KEY,entity TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,label TEXT NOT NULL,start_date TEXT NOT NULL,end_date TEXT,start_time TEXT);
        CREATE TABLE pointers(id TEXT PRIMARY KEY,entity TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,text TEXT NOT NULL,indent INTEGER NOT NULL DEFAULT 0,position INTEGER NOT NULL,source TEXT NOT NULL DEFAULT 'user',created INTEGER NOT NULL);
        CREATE TABLE context_ops(id TEXT PRIMARY KEY,batch TEXT NOT NULL,actor TEXT NOT NULL,kind TEXT NOT NULL,status TEXT NOT NULL,entity TEXT REFERENCES entities(id) ON DELETE SET NULL,payload TEXT NOT NULL,created INTEGER NOT NULL,resolved INTEGER);
        CREATE INDEX context_ops_status ON context_ops(status,kind);
        ALTER TABLE items ADD COLUMN entity TEXT REFERENCES entities(id) ON DELETE SET NULL;
        ALTER TABLE roles ADD COLUMN context TEXT;",
    )?;
    Ok(())
}

/// Adds links that point at a page rather than a name, tasks on several pages, and what
/// pointers said before they were replaced. `items.entity` stays, unused, for older builds.
fn migrate_v4(tx: &Transaction) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE links(pointer TEXT NOT NULL REFERENCES pointers(id) ON DELETE CASCADE,name TEXT NOT NULL,entity TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,PRIMARY KEY(pointer,name));
        CREATE INDEX links_entity ON links(entity);
        CREATE TABLE pointer_history(id TEXT PRIMARY KEY,pointer TEXT NOT NULL REFERENCES pointers(id) ON DELETE CASCADE,text TEXT NOT NULL,source TEXT NOT NULL,created INTEGER NOT NULL,until INTEGER NOT NULL);
        CREATE TABLE item_links(item TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,entity TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,PRIMARY KEY(item,entity));
        INSERT INTO item_links SELECT id,entity FROM items WHERE entity IS NOT NULL;",
    )?;
    Ok(())
}

fn check_schedule(frequency: i64, duration: i64) -> Result<()> {
    if !(1..=14).contains(&frequency) || !(5..=600).contains(&duration) {
        bail!("Use 1–14 sessions per week and 5–600 minutes per session.")
    }
    Ok(())
}

impl Store {
    pub fn open(root: PathBuf) -> Result<Self> {
        fs::create_dir_all(root.join("tasks"))?;
        let mut db = Connection::open(root.join("affogato.sqlite3"))?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL;")?;
        db.execute_batch(SCHEMA_V1)?;
        // Checked by content, not user_version: older builds reset that.
        let has = |sql: &str| db.query_row(sql, [], |r| r.get::<_, bool>(0));
        let v2 = has("SELECT count(*)>0 FROM pragma_table_info('items') WHERE name='completed'")?;
        let v3 = has("SELECT count(*)>0 FROM sqlite_master WHERE name='context_ops'")?;
        let v4 = has("SELECT count(*)>0 FROM sqlite_master WHERE name='item_links'")?;
        if !v4 {
            let used = has("SELECT EXISTS(SELECT 1 FROM items) OR EXISTS(SELECT 1 FROM roles)")?;
            let from = 1 + v2 as u8 + v3 as u8;
            let backup = root.join(format!("affogato.v{from}-backup.sqlite3"));
            if used && !backup.exists() {
                db.execute("VACUUM INTO ?", [backup.to_string_lossy()])?;
            }
            let tx = db.transaction()?;
            if !v2 {
                migrate_v2(&tx)?;
            }
            if !v3 {
                migrate_v3(&tx)?;
            }
            migrate_v4(&tx)?;
            tx.commit()?;
        }
        db.execute_batch("PRAGMA user_version=4;")?;
        let store = Self { db, root };
        store.settle_links()?;
        Ok(store)
    }

    /// Runs `work` in a transaction, or as part of the one already open.
    fn atomic<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        if !self.db.is_autocommit() {
            return work();
        }
        // Rolls back when dropped without a commit.
        let tx = self.db.unchecked_transaction()?;
        let done = work()?;
        tx.commit()?;
        Ok(done)
    }

    pub fn snapshot(&self) -> Result<Snapshot> {
        let items = self.items()?;
        Ok(Snapshot {
            roles: self.roles()?,
            entities: self.entities(&items, &Local::now())?,
            reviews: self.reviews()?,
            merges: self.merges()?,
            noted: self.noted(&items),
            items,
            sessions: self.sessions()?,
            skipped: self.skipped()?,
        })
    }

    pub fn pref(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row("SELECT value FROM prefs WHERE key=?", [key], |r| r.get(0))
            .optional()?)
    }
    /// Whether closing the window leaves the app in the top bar.
    pub fn keeps_running(&self) -> bool {
        self.pref("keep_running").ok().flatten().as_deref() != Some("0")
    }
    pub fn set_pref(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO prefs VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    /// Saves first-run setup, all of it or none, so trying again never doubles a role.
    pub fn set_up(&self, setup: &Setup) -> Result<()> {
        self.atomic(|| {
            let mut ids = vec![];
            for role in &setup.roles {
                self.add_role(&role.name, role.color)?;
                let id = self.db.last_insert_rowid();
                self.set_role_priority(id, role.priority)?;
                self.set_role_context(id, &role.context)?;
                ids.push(id);
            }
            if let Some(goal) = &setup.goal {
                goal.check()?;
                let role = goal.role.and_then(|i| ids.get(i));
                let now = Utc::now().timestamp();
                self.db.execute(
                    "INSERT INTO items(id,title,role,kind,horizon,created,touched,frequency,duration) VALUES(?1,?2,?3,'goal','long',?4,?4,?5,?6)",
                    params![
                        Uuid::new_v4().to_string(),
                        clean_title(&goal.title)?,
                        role,
                        now,
                        goal.frequency,
                        goal.duration
                    ],
                )?;
            }
            self.set_pref("morning_board_at", &setup.morning)?;
            self.set_pref("work_hours", &setup.work_hours.to_string())?;
            self.set_pref("onboarded", "1")
        })
    }

    pub fn roles(&self) -> Result<Vec<Role>> {
        let mut s = self.db.prepare(
            "SELECT id,name,priority,color,coalesce(created,0),context FROM roles WHERE archived=0 ORDER BY id",
        )?;
        Ok(s.query_map([], |r| {
            Ok(Role {
                id: r.get(0)?,
                name: r.get(1)?,
                priority: r.get(2)?,
                color: r.get(3)?,
                created: r.get(4)?,
                context: r
                    .get::<_, Option<String>>(5)?
                    .and_then(|json| serde_json::from_str(&json).ok())
                    .unwrap_or_default(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn add_role(&self, name: &str, color: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO roles(name,color,created) VALUES(?,?,?)",
            params![role_name(name)?, color, Utc::now().timestamp()],
        )?;
        Ok(())
    }
    pub fn rename_role(&self, id: i64, name: &str) -> Result<()> {
        self.db.execute(
            "UPDATE roles SET name=? WHERE id=?",
            params![role_name(name)?, id],
        )?;
        Ok(())
    }
    pub fn set_role_priority(&self, id: i64, priority: i64) -> Result<()> {
        self.db.execute(
            "UPDATE roles SET priority=? WHERE id=?",
            params![priority, id],
        )?;
        Ok(())
    }
    pub fn set_role_color(&self, id: i64, color: &str) -> Result<()> {
        self.db
            .execute("UPDATE roles SET color=? WHERE id=?", params![color, id])?;
        Ok(())
    }
    pub fn set_role_context(&self, id: i64, context: &RoleContext) -> Result<()> {
        context.check().map_err(|e| anyhow!(e))?;
        let json = match context.is_empty() {
            true => None,
            false => Some(serde_json::to_string(context)?),
        };
        self.db
            .execute("UPDATE roles SET context=? WHERE id=?", params![json, id])?;
        Ok(())
    }
    pub fn archive_role(&self, id: i64) -> Result<()> {
        self.db
            .execute("UPDATE roles SET archived=1 WHERE id=?", [id])?;
        Ok(())
    }

    pub fn items(&self) -> Result<Vec<Item>> {
        let mut links: HashMap<String, Vec<String>> = HashMap::new();
        let mut found = self
            .db
            .prepare("SELECT item,entity FROM item_links ORDER BY rowid")?;
        for row in found.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))? {
            let (item, entity) = row?;
            links.entry(item).or_default().push(entity);
        }
        let mut s = self.db.prepare(
            "SELECT id,title,role,kind,horizon,status,effort,due,priority,pinned,snoozed,created,touched,completed,frequency,duration,kept FROM items ORDER BY created,id",
        )?;
        Ok(s.query_map([], |r| {
            let id: String = r.get(0)?;
            Ok(Item {
                entities: links.remove(&id).unwrap_or_default(),
                id,
                title: r.get(1)?,
                role: r.get(2)?,
                kind: r.get(3)?,
                horizon: r.get(4)?,
                status: r.get(5)?,
                effort: r.get(6)?,
                due: r.get(7)?,
                priority: r.get(8)?,
                pinned: r.get(9)?,
                snoozed: r.get(10)?,
                created: r.get(11)?,
                touched: r.get(12)?,
                completed: r.get(13)?,
                frequency: r.get(14)?,
                duration: r.get(15)?,
                kept: r.get(16)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn notes(&self, id: &str) -> Result<String> {
        Uuid::parse_str(id)?;
        match fs::read_to_string(self.root.join("tasks").join(format!("{id}.md"))) {
            Ok(s) => Ok(s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(e.into()),
        }
    }
    fn noted(&self, items: &[Item]) -> HashSet<String> {
        let open = items.iter().filter(|i| i.status == "open");
        let noted = open.filter(|i| {
            let file = self.root.join("tasks").join(format!("{}.md", i.id));
            fs::metadata(file).is_ok_and(|f| f.len() > 0)
        });
        noted.map(|i| i.id.clone()).collect()
    }
    /// The notes of tasks that are on a page, by task. Ones that can't be read are left out.
    pub fn page_notes(&self, items: &[Item]) -> HashMap<String, String> {
        let on_page = |i: &&Item| !i.entities.is_empty() && i.status != "dismissed";
        let notes = items.iter().filter(on_page).filter_map(|i| {
            let notes = self.notes(&i.id).ok()?;
            Some((i.id.clone(), notes))
        });
        notes.filter(|(_, notes)| !notes.is_empty()).collect()
    }
    /// Returns the id it was saved under, which is new when a task becomes a goal or back.
    pub fn save(&mut self, item: &Item, notes: &str) -> Result<String> {
        Uuid::parse_str(&item.id)?;
        let title = clean_title(&item.title)?;
        if notes.chars().count() > 10_000 {
            bail!("Task notes must be 10,000 characters or fewer.")
        }
        check_schedule(item.frequency, item.duration)?;
        let path = self.root.join("tasks").join(format!("{}.md", item.id));
        let old = match fs::read(&path) {
            Ok(v) => Some(v),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let now = Utc::now().timestamp();
        let tx = self.db.transaction()?;
        // Conversion matches tasks.makeRecurring: preserve original as dismissed, create a goal.
        // Turning a goal back works the same way, so its sessions stay with it.
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT kind,status FROM items WHERE id=?",
                [&item.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let mut actual = item.clone();
        if item.kind == "goal" {
            // Goals carry neither flag; a stale one would skew What now.
            actual.pinned = false;
            actual.priority = false;
            actual.effort = None;
        }
        if let Some((kind, status)) = &existing
            && *kind != item.kind
        {
            if status != "open" && !(kind == "goal" && status == "paused") {
                bail!("This {kind} is no longer open. Refresh and try again.")
            }
            tx.execute(
                "UPDATE items SET status='dismissed',touched=? WHERE id=?",
                params![now, item.id],
            )?;
            actual.id = Uuid::new_v4().to_string();
            actual.status = "open".into();
            actual.created = now;
            actual.snoozed = None;
        }
        tx.execute("INSERT INTO items(id,title,role,kind,horizon,status,effort,due,priority,pinned,snoozed,created,touched,frequency,duration) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15) ON CONFLICT(id) DO UPDATE SET title=excluded.title,role=excluded.role,kind=excluded.kind,horizon=excluded.horizon,effort=excluded.effort,due=excluded.due,priority=excluded.priority,touched=excluded.touched,frequency=excluded.frequency,duration=excluded.duration",params![actual.id,title,actual.role,actual.kind,actual.horizon,actual.status,actual.effort,actual.due,actual.priority,actual.pinned,actual.snoozed,actual.created,now,actual.frequency,actual.duration])?;
        tx.execute("DELETE FROM item_links WHERE item=?", [&actual.id])?;
        for entity in &actual.entities {
            tx.execute(
                "INSERT OR IGNORE INTO item_links SELECT ?,id FROM entities WHERE id=?",
                [&actual.id, entity],
            )?;
        }
        let actual_path = self.root.join("tasks").join(format!("{}.md", actual.id));
        let temp = actual_path.with_extension("md.tmp");
        fs::write(&temp, notes)?;
        fs::rename(&temp, &actual_path)?;
        if let Err(e) = tx.commit() {
            if actual.id != item.id || old.is_none() {
                let _ = fs::remove_file(actual_path);
            } else if let Some(old) = old {
                let _ = fs::write(path, old);
            }
            return Err(e.into());
        }
        Ok(actual.id)
    }
    /// Takes back a change between task and goal: what was made goes, and the original
    /// returns with the status it had.
    pub fn undo_conversion(&self, original: &str, made: &str, status: &str) -> Result<()> {
        self.atomic(|| {
            let now = Utc::now().timestamp();
            let removed = self.db.execute(
                "UPDATE items SET status='dismissed',touched=? WHERE id=? AND status IN ('open','paused')",
                params![now, made],
            )?;
            let restored = self.db.execute(
                "UPDATE items SET status=?,touched=? WHERE id=? AND status='dismissed'",
                params![status, now, original],
            )?;
            if (removed, restored) != (1, 1) {
                bail!("That changed since, so it can't be undone.")
            }
            Ok(())
        })
    }
    pub fn action(&self, id: &str, action: Action) -> Result<()> {
        let change = match action {
            Action::Done => "status='done',completed=?1",
            Action::Dismiss => "status='dismissed'",
            Action::Restore => "status='open',completed=NULL",
            Action::TogglePin => "pinned=NOT pinned",
            Action::TogglePriority => "priority=NOT priority",
            Action::TogglePause => "status=CASE status WHEN 'paused' THEN 'open' ELSE 'paused' END",
        };
        let changed = self.db.execute(
            &format!("UPDATE items SET {change},touched=?1 WHERE id=?2"),
            params![Utc::now().timestamp(), id],
        )?;
        if changed == 0 {
            bail!("That item no longer exists.")
        }
        Ok(())
    }
    pub fn snooze(&self, id: &str, until: i64) -> Result<()> {
        self.db.execute(
            "UPDATE items SET snoozed=?,touched=? WHERE id=?",
            params![until, Utc::now().timestamp(), id],
        )?;
        Ok(())
    }
    pub fn set_cadence(&self, id: &str, frequency: i64, duration: i64) -> Result<()> {
        check_schedule(frequency, duration)?;
        self.db.execute(
            "UPDATE items SET frequency=?,duration=? WHERE id=? AND kind='goal'",
            params![frequency, duration, id],
        )?;
        Ok(())
    }
    pub fn keep_cadence(&self, id: &str) -> Result<()> {
        self.db.execute(
            "UPDATE items SET kept=? WHERE id=?",
            params![Utc::now().timestamp(), id],
        )?;
        Ok(())
    }
    pub fn sessions(&self) -> Result<Vec<Session>> {
        let mut s = self.db.prepare("SELECT item,at,minutes FROM sessions")?;
        Ok(s.query_map([], |r| {
            Ok(Session {
                item: r.get(0)?,
                at: r.get(1)?,
                minutes: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn log_session(&self, id: &str, minutes: i64) -> Result<()> {
        if !(1..=600).contains(&minutes) {
            bail!("Enter 1–600 minutes.")
        }
        self.db.execute(
            "INSERT INTO sessions VALUES(?,?,?,?)",
            params![
                Uuid::new_v4().to_string(),
                id,
                Utc::now().timestamp(),
                minutes
            ],
        )?;
        Ok(())
    }
    pub fn skip(&self, id: &str) -> Result<()> {
        self.db.execute(
            "INSERT OR IGNORE INTO skips VALUES(?,?)",
            params![id, today()],
        )?;
        Ok(())
    }
    pub fn skipped(&self) -> Result<Vec<String>> {
        let mut s = self.db.prepare("SELECT item FROM skips WHERE day=?")?;
        Ok(s.query_map([today()], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
}

fn today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

fn clean_title(title: &str) -> Result<String> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() || title.chars().count() > 500 {
        bail!("Enter a title (1–500 characters).");
    }
    Ok(title)
}

fn role_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        bail!("Enter a role name (1–100 characters).")
    }
    Ok(name)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(super) struct Fixture(pub PathBuf);
    impl Fixture {
        pub fn new() -> Self {
            Self(std::env::temp_dir().join(format!("affogato-test-{}", Uuid::new_v4())))
        }
        pub fn open(&self) -> Store {
            Store::open(self.0.clone()).unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn titled(title: &str) -> Item {
        Item {
            title: title.into(),
            ..Item::default()
        }
    }
    #[test]
    fn persists_tasks_and_markdown_across_reopen() {
        let f = Fixture::new();
        let mut s = f.open();
        s.add_role("Developer", "blue").unwrap();
        let mut item = titled("  Ship \n prototype ");
        item.role = Some(s.roles().unwrap()[0].id);
        let notes = "# Task details\n\nUse local files.";
        s.save(&item, notes).unwrap();
        drop(s);
        let s = f.open();
        assert_eq!(s.items().unwrap()[0].title, "Ship prototype");
        assert_eq!(s.notes(&item.id).unwrap(), notes);
        s.action(&item.id, Action::Done).unwrap();
        let done = s.items().unwrap().remove(0);
        assert_eq!(done.status, "done");
        assert!(done.completed.is_some());
        s.action(&item.id, Action::Restore).unwrap();
        let open = s.items().unwrap().remove(0);
        assert_eq!((open.status.as_str(), open.completed), ("open", None));
    }
    #[test]
    fn setup_is_saved_whole_or_not_at_all() {
        let f = Fixture::new();
        let s = f.open();
        let role = |name: &str, priority| SetupRole {
            name: name.into(),
            priority,
            color: "coral",
            context: RoleContext {
                summary: "5th semester".into(),
                ..Default::default()
            },
        };
        let mut setup = Setup {
            roles: vec![role("Student", 4), role("Club", 2)],
            goal: Some(SetupGoal {
                title: "Read more".into(),
                role: Some(1),
                frequency: 99,
                duration: 45,
            }),
            morning: "08:15".into(),
            work_hours: 4.5,
        };
        assert!(s.set_up(&setup).is_err());
        assert!(s.roles().unwrap().is_empty());
        assert_eq!(s.pref("onboarded").unwrap(), None);

        setup.goal.as_mut().unwrap().frequency = 2;
        s.set_up(&setup).unwrap();
        let roles = s.roles().unwrap();
        let saved: Vec<_> = roles
            .iter()
            .map(|r| (r.name.as_str(), r.priority, r.context.summary.as_str()))
            .collect();
        assert_eq!(
            saved,
            [("Student", 4, "5th semester"), ("Club", 2, "5th semester")]
        );
        let goal = s.items().unwrap().remove(0);
        assert_eq!((goal.kind.as_str(), goal.role), ("goal", Some(roles[1].id)));
        assert_eq!((goal.frequency, goal.duration), (2, 45));
        assert_eq!(goal.status, "open");
        assert_eq!(s.pref("work_hours").unwrap().as_deref(), Some("4.5"));
        assert_eq!(s.pref("onboarded").unwrap().as_deref(), Some("1"));
    }
    #[test]
    fn conversion_preserves_original_and_creates_one_goal() {
        let f = Fixture::new();
        let mut s = f.open();
        let mut item = titled("Read");
        item.priority = true;
        s.save(&item, "Keep these notes").unwrap();
        item.kind = "goal".into();
        item.horizon = "long".into();
        s.save(&item, "Keep these notes").unwrap();
        let items = s.items().unwrap();
        assert_eq!(items.len(), 2);
        let original = items.iter().find(|i| i.id == item.id).unwrap();
        assert_eq!(original.status, "dismissed");
        let goal = items.iter().find(|i| i.kind == "goal").unwrap();
        assert_eq!((goal.frequency, goal.priority), (3, false));
        assert_eq!(s.notes(&goal.id).unwrap(), "Keep these notes");
        // The original is no longer open, so it can't be converted twice.
        assert!(s.save(&item, "").is_err());
        assert_eq!(s.items().unwrap().len(), 2);
    }
    #[test]
    fn undoing_a_conversion_brings_the_task_back_as_it_was() {
        let f = Fixture::new();
        let mut s = f.open();
        let mut task = titled("Read");
        (task.priority, task.effort) = (true, Some(30));
        s.save(&task, "Notes").unwrap();
        s.action(&task.id, Action::TogglePin).unwrap();
        let before = s.items().unwrap().remove(0);
        let mut goal = before.clone();
        (goal.kind, goal.horizon) = ("goal".into(), "long".into());
        let made = s.save(&goal, "Notes").unwrap();
        assert_ne!(made, task.id);
        s.undo_conversion(&task.id, &made, "open").unwrap();
        let find = |id: &str| s.items().unwrap().into_iter().find(|i| i.id == id).unwrap();
        let after = Item {
            touched: before.touched,
            ..find(&task.id)
        };
        assert_eq!(format!("{after:?}"), format!("{before:?}"));
        assert_eq!(s.notes(&task.id).unwrap(), "Notes");
        assert_eq!(find(&made).status, "dismissed");
        // Only once, and a refused undo changes nothing.
        assert!(s.undo_conversion(&task.id, &made, "open").is_err());
        assert_eq!(find(&task.id).status, "open");
    }
    #[test]
    fn a_goal_turns_back_into_one_task_and_keeps_its_sessions() {
        let f = Fixture::new();
        let mut s = f.open();
        let goal = Item {
            kind: "goal".into(),
            horizon: "long".into(),
            due: Some(2_000_000_000),
            ..titled("Read")
        };
        s.save(&goal, "Notes").unwrap();
        s.log_session(&goal.id, 25).unwrap();
        s.action(&goal.id, Action::TogglePause).unwrap();
        let mut task = s.items().unwrap().remove(0);
        (task.kind, task.horizon) = ("task".into(), "short".into());
        task.effort = Some(60);
        let made = s.save(&task, "Notes").unwrap();
        // No longer active, so it can't be turned back twice.
        assert!(s.save(&task, "").is_err());
        let find = |id: &str| s.items().unwrap().into_iter().find(|i| i.id == id).unwrap();
        let new = find(&made);
        assert_eq!((new.kind.as_str(), new.status.as_str()), ("task", "open"));
        assert_eq!((new.due, new.effort), (goal.due, Some(60)));
        assert_eq!(s.notes(&made).unwrap(), "Notes");
        assert_eq!(find(&goal.id).kind, "goal");
        assert_eq!(find(&goal.id).status, "dismissed");
        assert_eq!(s.sessions().unwrap()[0].item, goal.id);
        assert_eq!(s.items().unwrap().len(), 2);
        s.undo_conversion(&goal.id, &made, "paused").unwrap();
        assert_eq!(find(&goal.id).status, "paused");
        assert_eq!(find(&made).status, "dismissed");
    }
    #[test]
    fn editing_a_goal_keeps_it_the_same_goal() {
        let f = Fixture::new();
        let mut s = f.open();
        let goal = Item {
            kind: "goal".into(),
            horizon: "long".into(),
            ..titled("Read")
        };
        s.save(&goal, "").unwrap();
        s.action(&goal.id, Action::TogglePause).unwrap();
        let mut edited = s.items().unwrap().remove(0);
        edited.title = "Read more".into();
        (edited.frequency, edited.duration) = (2, 45);
        assert_eq!(s.save(&edited, "").unwrap(), goal.id);
        let saved = s.items().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!((saved[0].frequency, saved[0].duration), (2, 45));
        assert_eq!(
            (saved[0].title.as_str(), saved[0].status.as_str()),
            ("Read more", "paused")
        );
        edited.frequency = 99;
        assert!(s.save(&edited, "").is_err());
        assert_eq!(s.items().unwrap()[0].frequency, 2);
    }
    #[test]
    fn new_goals_never_carry_a_priority_flag() {
        let f = Fixture::new();
        let mut s = f.open();
        let goal = Item {
            kind: "goal".into(),
            horizon: "long".into(),
            priority: true,
            ..titled("Read")
        };
        s.save(&goal, "").unwrap();
        assert!(!s.items().unwrap()[0].priority);
    }
    #[test]
    fn validates_before_writing() {
        let f = Fixture::new();
        let mut s = f.open();
        assert!(s.save(&Item::default(), "x").is_err());
        assert!(s.items().unwrap().is_empty());
        assert!(s.notes("../bad").is_err());
        let item = Item {
            frequency: 0,
            ..titled("Invalid cadence")
        };
        assert!(s.save(&item, "").is_err());
        assert!(s.action("missing", Action::Done).is_err());
    }
    #[test]
    fn session_and_cadence_limits_match_the_source() {
        let f = Fixture::new();
        let mut s = f.open();
        let goal = Item {
            kind: "goal".into(),
            ..titled("Read")
        };
        s.save(&goal, "").unwrap();
        assert!(s.log_session(&goal.id, 601).is_err());
        s.log_session(&goal.id, 600).unwrap();
        assert!(s.set_cadence(&goal.id, 15, 60).is_err());
        s.set_cadence(&goal.id, 2, 45).unwrap();
        let saved = s.items().unwrap().remove(0);
        assert_eq!((saved.frequency, saved.duration), (2, 45));
    }
    #[test]
    fn skips_and_snoozes_are_stored() {
        let f = Fixture::new();
        let mut s = f.open();
        let task = titled("Later");
        s.save(&task, "").unwrap();
        s.snooze(&task.id, 42).unwrap();
        s.skip(&task.id).unwrap();
        s.skip(&task.id).unwrap();
        assert_eq!(s.items().unwrap()[0].snoozed, Some(42));
        assert_eq!(s.skipped().unwrap(), [task.id]);
    }
    #[test]
    fn archived_roles_leave_the_list_but_keep_their_tasks() {
        let f = Fixture::new();
        let mut s = f.open();
        s.add_role("Club", "green").unwrap();
        let role = s.roles().unwrap().remove(0);
        let task = Item {
            role: Some(role.id),
            ..titled("Minutes")
        };
        s.save(&task, "").unwrap();
        s.rename_role(role.id, "Society").unwrap();
        s.set_role_color(role.id, "teal").unwrap();
        let renamed = s.roles().unwrap().remove(0);
        assert_eq!(renamed.name, "Society");
        assert_eq!(renamed.color.as_deref(), Some("teal"));
        s.archive_role(role.id).unwrap();
        assert!(s.roles().unwrap().is_empty());
        assert_eq!(s.items().unwrap()[0].role, Some(role.id));
    }
    #[test]
    fn failed_foreign_key_does_not_write_markdown() {
        let f = Fixture::new();
        let mut s = f.open();
        let item = Item {
            role: Some(999),
            ..titled("Invalid role")
        };
        assert!(s.save(&item, "Do not save").is_err());
        assert!(!f.0.join("tasks").join(format!("{}.md", item.id)).exists());
        assert!(s.items().unwrap().is_empty());
    }
    #[test]
    fn first_preview_data_survives_migration() {
        let f = Fixture::new();
        fs::create_dir_all(&f.0).unwrap();
        let db = Connection::open(f.0.join("affogato.sqlite3")).unwrap();
        db.execute_batch(SCHEMA_V1).unwrap();
        db.execute_batch("INSERT INTO roles(name,priority) VALUES('Student',4);
            INSERT INTO items(id,title,role,kind,horizon,status,created,touched) VALUES('a','Quiz',1,'task','short','done',10,20);
            PRAGMA user_version=1;").unwrap();
        drop(db);
        for _ in 0..2 {
            let s = f.open();
            assert_eq!(s.items().unwrap()[0].completed, Some(20));
            let role = s.roles().unwrap().remove(0);
            assert_eq!((role.name.as_str(), role.priority), ("Student", 4));
            assert!(role.created > 0);
            // The first build resets the version whenever it opens the file.
            s.db.execute_batch("PRAGMA user_version=1;").unwrap();
        }
        assert!(f.0.join("affogato.v1-backup.sqlite3").exists());
        assert!(!f.0.join("affogato.v2-backup.sqlite3").exists());
    }
    #[test]
    fn a_version_2_file_gains_context_and_keeps_its_data() {
        let f = Fixture::new();
        fs::create_dir_all(&f.0).unwrap();
        let mut db = Connection::open(f.0.join("affogato.sqlite3")).unwrap();
        db.execute_batch(SCHEMA_V1).unwrap();
        let tx = db.transaction().unwrap();
        migrate_v2(&tx).unwrap();
        tx.commit().unwrap();
        db.execute_batch("INSERT INTO roles(name,created) VALUES('Student',5);
            INSERT INTO items(id,title,role,kind,horizon,status,created,touched) VALUES('a','Quiz',1,'task','short','open',10,20);").unwrap();
        drop(db);
        let s = f.open();
        assert_eq!(s.items().unwrap()[0].title, "Quiz");
        assert!(s.items().unwrap()[0].entities.is_empty());
        assert!(s.roles().unwrap()[0].context.is_empty());
        assert!(f.0.join("affogato.v2-backup.sqlite3").exists());
        // What the previous build runs when it saves a task.
        s.db.execute_batch("INSERT INTO items(id,title,kind,horizon,created,touched) VALUES('b','Old build','task','daily',1,1);").unwrap();
        assert_eq!(s.items().unwrap().len(), 2);
    }
    #[test]
    fn role_context_is_checked_and_stored() {
        let f = Fixture::new();
        let s = f.open();
        s.add_role("Student", "blue").unwrap();
        let id = s.roles().unwrap()[0].id;
        let mut context = RoleContext {
            keywords: vec!["viva".into()],
            ..Default::default()
        };
        s.set_role_context(id, &context).unwrap();
        assert_eq!(s.roles().unwrap()[0].context, context);
        context.keywords = vec!["x".repeat(61)];
        assert!(s.set_role_context(id, &context).is_err());
        s.set_role_context(id, &RoleContext::default()).unwrap();
        assert!(s.roles().unwrap()[0].context.is_empty());
    }
    #[test]
    fn preferences_round_trip() {
        let f = Fixture::new();
        let s = f.open();
        assert_eq!(s.pref("theme").unwrap(), None);
        s.set_pref("theme", "Latte").unwrap();
        s.set_pref("theme", "Mocha").unwrap();
        assert_eq!(s.pref("theme").unwrap().as_deref(), Some("Mocha"));
    }
}
