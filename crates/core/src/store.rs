//! Local store. Every read the UI makes is answered from here.
use crate::{
    Result,
    doc::{Body, Doc, LOCAL_FILE, Line, Style, View},
    html, merge,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS nodes(
  id TEXT PRIMARY KEY, kind INTEGER NOT NULL, parent TEXT NOT NULL, name TEXT NOT NULL,
  ord INTEGER NOT NULL, modified TEXT NOT NULL DEFAULT '',
  listed TEXT NOT NULL DEFAULT '', listed_at INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS pages(
  pk INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, section TEXT NOT NULL,
  title TEXT NOT NULL, level INTEGER NOT NULL DEFAULT 0, ord INTEGER NOT NULL DEFAULT 0,
  modified TEXT NOT NULL DEFAULT '', fetched TEXT NOT NULL DEFAULT '',
  -- base: server HTML, or a JSON doc after a rebase. sent_over: server HTML
  -- just before our last update.
  base TEXT, local TEXT, pushed TEXT, sent_over TEXT, pushed_at INTEGER NOT NULL DEFAULT 0,
  acked INTEGER NOT NULL DEFAULT 0, deleted INTEGER NOT NULL DEFAULT 0,
  retry_at INTEGER NOT NULL DEFAULT 0, error TEXT NOT NULL DEFAULT '');
CREATE INDEX IF NOT EXISTS pages_section ON pages(section, ord);
CREATE INDEX IF NOT EXISTS pages_pending ON pages(retry_at)
  WHERE local IS NOT NULL OR pushed IS NOT NULL OR deleted = 1;
CREATE INDEX IF NOT EXISTS pages_stale ON pages(modified) WHERE fetched <> modified;
CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5(
  title, body, tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3');
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Notebook,
    Group,
    Section,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub parent: String,
    pub name: String,
    pub modified: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageMeta {
    pub id: String,
    pub title: String,
    pub level: u8,
    pub modified: String,
    pub created: String,
    /// Addresses for the browser and for the OneNote apps.
    pub web: String,
    pub client: String,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub id: String,
    pub section: String,
    pub title: String,
    pub snippet: String,
}

/// A page with unfinished work.
pub struct Pending {
    pub id: String,
    pub section: String,
    pub base: Option<String>,
    /// What Microsoft had when it was last read. Unlike `base` never merged.
    pub seen: Option<String>,
    pub local: Option<Doc>,
    pub pushed: Option<Doc>,
    pub pushed_at: i64,
    pub acked: bool,
    pub deleted: bool,
    pub sent_over: Option<String>,
    pub owned: String,
    pub supersedes: String,
    /// The server's timestamp of that older version, as it was replaced.
    pub replaced_at: String,
    pub edited_at: i64,
}

/// Start of the ids of pages, sections and notebooks that exist only here.
pub const LOCAL: &str = "local:";

/// A finished page for `Store::add_tree`.
pub struct NewPage {
    pub section: String,
    pub doc: Doc,
    /// As the service writes times.
    pub created: String,
    pub level: u8,
}

pub(crate) fn local_id() -> Result<String> {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).map_err(|e| crate::Error::Other(e.to_string()))?;
    Ok(format!("{LOCAL}{}", b.iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

mod kept;
pub use kept::{KEPT_DAYS, REPLACED};
#[cfg(feature = "desktop")]
pub(crate) use kept::{Kept, NAMED, TO_NAME};
mod own;
pub use own::{OWN, Touched, files_in, is_own};
mod past;
pub use past::{PAST, Past};

/// The last id of the form 8-4-4-4-12 in an address.
fn last_guid(url: &str) -> Option<String> {
    let url = url.replace("%2D", "-").replace("%2d", "-");
    let b = url.as_bytes();
    (0..b.len().saturating_sub(35)).rev().map(|i| &b[i..i + 36]).find_map(|w| {
        let good = |(i, c): (usize, &u8)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_hexdigit(),
        };
        w.iter().enumerate().all(good).then(|| String::from_utf8_lossy(w).into())
    })
}

pub struct Store {
    db: Connection,
    path: PathBuf,
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub fn parse_base(s: &str) -> Result<Doc> {
    Ok(if s.starts_with('{') { serde_json::from_str(s)? } else { html::parse(s) })
}

fn json(d: &Doc) -> Result<String> {
    Ok(serde_json::to_string(d)?)
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        Self::with(path)
    }
    /// Another connection to the same store, for use on another thread.
    pub fn sibling(&self) -> Result<Store> {
        Self::with(&self.path)
    }
    fn with(path: &Path) -> Result<Store> {
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA mmap_size=268435456;
             PRAGMA temp_store=MEMORY;",
        )?;
        db.execute_batch(SCHEMA)?;
        db.execute_batch(past::SCHEMA)?;
        db.execute_batch(own::SCHEMA)?;
        db.execute_batch(kept::SCHEMA)?;
        // owned: the server's timestamp when OpenNote last wrote the whole page.
        // supersedes: older version to delete once this one is verified, if it
        // still has the timestamp replaced_at.
        for col in [
            "owned TEXT NOT NULL DEFAULT ''",
            "supersedes TEXT NOT NULL DEFAULT ''",
            "replaced_at TEXT NOT NULL DEFAULT ''",
            // seen: what Microsoft had last, if that is not exactly `base`.
            "seen TEXT",
            "edited_at INTEGER NOT NULL DEFAULT 0",
            // Addresses for the browser and for the OneNote apps.
            "web TEXT NOT NULL DEFAULT ''",
            "client TEXT NOT NULL DEFAULT ''",
            "created TEXT NOT NULL DEFAULT ''",
            "opened INTEGER NOT NULL DEFAULT 0",
        ] {
            if db.execute(&format!("ALTER TABLE pages ADD COLUMN {col}"), []).is_ok() && col.starts_with("owned") {
                db.execute("UPDATE pages SET fetched=''", [])?; // download again, with ink
            }
        }
        // For sections and notebooks that wait to be made on the server.
        for col in ["retry_at INTEGER NOT NULL DEFAULT 0", "error TEXT NOT NULL DEFAULT ''"] {
            let _ = db.execute(&format!("ALTER TABLE nodes ADD COLUMN {col}"), []);
        }
        // Where our own come among their like; empty for all others.
        for table in ["nodes", "pages"] {
            let _ = db.execute(&format!("ALTER TABLE {table} ADD COLUMN place TEXT NOT NULL DEFAULT ''"), []);
        }
        // Where those went, for whoever still knows the old id.
        db.execute_batch("CREATE TABLE IF NOT EXISTS moved(old TEXT PRIMARY KEY, new TEXT NOT NULL) WITHOUT ROWID;")?;
        db.set_prepared_statement_cache_capacity(64);
        Ok(Store { db, path: path.into() })
    }
    fn tx(&mut self) -> Result<Transaction<'_>> {
        Ok(self.db.transaction_with_behavior(TransactionBehavior::Immediate)?)
    }

    // ---- backups ----

    #[cfg(feature = "desktop")]
    /// Write a copy of the notes, also while they are in use.
    pub(crate) fn copy_to(&self, path: &Path) -> Result<()> {
        self.db.execute("VACUUM INTO ?1", [path.to_string_lossy()])?;
        Ok(())
    }
    #[cfg(feature = "desktop")]
    /// A time as it is used in names of files.
    pub(crate) fn utc(&self, at: i64) -> Result<String> {
        Ok(self.db.query_row("SELECT strftime('%Y-%m-%dT%H%M%SZ',?1,'unixepoch')", [at], |r| r.get(0))?)
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn check(&self) -> Result<()> {
        match self.db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))?.as_str() {
            "ok" => Ok(()),
            e => Err(crate::Error::Other(format!("the notes are damaged: {e}"))),
        }
    }

    #[cfg(feature = "desktop")]
    /// For notes from a backup. What was waiting to be sent may have been sent
    /// since, and what was to be deleted may be in use again. So nothing
    /// waits any more, and pages with such edits are kept among the deleted.
    pub(crate) fn settle_restored(&mut self, find: impl Fn(&str) -> Option<PathBuf>) -> Result<usize> {
        let edited = self.unsent()?;
        let kept = self.keep_unsent(find)?;
        let tx = self.tx()?;
        tx.execute_batch(
            "DELETE FROM search WHERE rowid IN (SELECT pk FROM pages WHERE id LIKE 'local:%');
             DELETE FROM pages WHERE id LIKE 'local:%'; DELETE FROM kept WHERE id LIKE 'local:%';
             DELETE FROM nodes WHERE id LIKE 'local:%';
             UPDATE pages SET local=NULL,pushed=NULL,sent_over=NULL,acked=0,deleted=0,retry_at=0,error='',
               supersedes='',replaced_at='',fetched=''
             WHERE id NOT LIKE 'own:%' AND (local IS NOT NULL OR pushed IS NOT NULL OR deleted=1 OR supersedes<>'');",
        )?;
        for id in edited.iter().filter(|id| !id.starts_with(LOCAL)) {
            let base: Option<String> = tx.query_row("SELECT base FROM pages WHERE id=?1", [id], |r| r.get(0))?;
            let d = base.map(|b| parse_base(&b)).transpose()?;
            if let Some(d) = d {
                Self::index(&tx, id, &d)?;
            }
        }
        tx.commit()?;
        Ok(kept)
    }

    // ---- notebooks and sections ----

    pub fn nodes(&self) -> Result<Vec<Node>> {
        let mut st = self.db.prepare_cached("SELECT id,kind,parent,name,modified FROM nodes ORDER BY ord,place,id")?;
        let rows = st.query_map([], |r| {
            Ok(Node {
                id: r.get(0)?,
                kind: [NodeKind::Notebook, NodeKind::Group, NodeKind::Section][r.get::<_, u8>(1)?.min(2) as usize],
                parent: r.get(2)?,
                name: r.get(3)?,
                modified: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Replace the hierarchy, except what was not sent yet; returns whether
    /// anything visible changed.
    pub fn set_nodes(&mut self, nodes: &[Node]) -> Result<bool> {
        let shape = |v: &[Node]| v.iter().map(|n| (n.id.clone(), n.parent.clone(), n.name.clone())).collect::<Vec<_>>();
        let before = shape(&self.nodes()?);
        let tx = self.tx()?;
        tx.execute("UPDATE nodes SET ord=-1 WHERE id NOT LIKE 'local:%' AND id NOT LIKE 'own:%'", [])?;
        for (i, n) in nodes.iter().enumerate() {
            tx.prepare_cached(
                "INSERT INTO nodes(id,kind,parent,name,ord,modified) VALUES(?1,?2,?3,?4,?5,?6)
                 ON CONFLICT(id) DO UPDATE SET kind=?2,parent=?3,name=?4,ord=?5,modified=?6",
            )?
            .execute(params![n.id, n.kind as i64, n.parent, n.name, i as i64, n.modified])?;
        }
        tx.execute("DELETE FROM nodes WHERE ord=-1", [])?;
        // Pages with unsent edits outlive their section so nothing is lost.
        let gone = "id NOT LIKE 'own:%' AND section NOT IN (SELECT id FROM nodes) AND local IS NULL AND pushed IS NULL";
        tx.execute(&format!("DELETE FROM search WHERE rowid IN (SELECT pk FROM pages WHERE {gone})"), [])?;
        tx.execute(&format!("DELETE FROM pages WHERE {gone}"), [])?;
        tx.commit()?;
        Ok(before != shape(&self.nodes()?))
    }

    /// Sections whose page list is out of date, or has not been checked lately.
    pub fn stale_sections(&self, max_age: i64) -> Result<Vec<(String, String)>> {
        let mut st = self.db.prepare_cached(
            "SELECT id,modified FROM nodes WHERE kind=2 AND id NOT LIKE 'local:%' AND id NOT LIKE 'own:%' AND (listed<>modified OR listed_at<?1)
             ORDER BY modified DESC",
        )?;
        let r = st.query_map([now() - max_age], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(r.collect::<rusqlite::Result<_>>()?)
    }

    // ---- pages ----

    pub fn pages(&self, section: &str) -> Result<Vec<PageMeta>> {
        let mut st = self.db.prepare_cached(
            // Not those that were moved away and wait to be removed, or that
            // stay for a while after they were replaced.
            "SELECT id,title,level,modified,created,web,client FROM pages WHERE section=?1 AND deleted=0
             AND id NOT IN (SELECT supersedes FROM pages WHERE supersedes<>'') AND id NOT IN (SELECT id FROM kept)
             ORDER BY ord,place,pk",
        )?;
        let r = st.query_map([section], |r| {
            Ok(PageMeta {
                id: r.get(0)?,
                title: r.get(1)?,
                level: r.get(2)?,
                modified: r.get(3)?,
                created: r.get(4)?,
                web: r.get(5)?,
                client: r.get(6)?,
            })
        })?;
        Ok(r.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_pages(&mut self, section: &str, seen: &str, pages: &[PageMeta]) -> Result<bool> {
        let before = self.pages(section)?;
        let tx = self.tx()?;
        tx.execute(
            "UPDATE pages SET ord=-1 WHERE section=?1 AND id NOT LIKE 'local:%' AND id NOT LIKE 'own:%'",
            [section],
        )?;
        for (i, p) in pages.iter().enumerate() {
            // An old version that is about to be deleted.
            if tx.prepare_cached("SELECT 1 FROM pages WHERE supersedes=?1")?.exists([&p.id])? {
                continue;
            }
            // Keep a locally edited title until it has been sent.
            tx.prepare_cached(
                "INSERT INTO pages(id,section,title,level,ord,modified,created,web,client)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
                 ON CONFLICT(id) DO UPDATE SET section=?2,level=?4,ord=?5,modified=?6,created=?7,web=?8,client=?9,
                 title=CASE WHEN local IS NULL AND pushed IS NULL THEN ?3 ELSE title END",
            )?
            .execute(params![p.id, section, p.title, p.level, i as i64, p.modified, p.created, p.web, p.client])?;
        }
        let gone = "section=?1 AND ord=-1 AND local IS NULL AND pushed IS NULL";
        tx.execute(&format!("DELETE FROM search WHERE rowid IN (SELECT pk FROM pages WHERE {gone})"), [section])?;
        tx.execute(&format!("DELETE FROM pages WHERE {gone}"), [section])?;
        tx.execute(
            "UPDATE nodes SET listed=CASE ?2 WHEN '' THEN listed ELSE ?2 END,listed_at=?3 WHERE id=?1",
            params![section, seen, now()],
        )?;
        tx.commit()?;
        Ok(before != self.pages(section)?)
    }

    /// The page as the user should see it, or `None` if not downloaded yet.
    pub fn page(&self, id: &str) -> Result<Option<Doc>> {
        if id.starts_with(PAST) {
            return self.past_doc(id);
        }
        if is_own(id) {
            return self.own_page(id);
        }
        let row: Option<(Option<String>, Option<String>, Option<String>)> = self
            .db
            .prepare_cached("SELECT local,pushed,base FROM pages WHERE id=?1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        Ok(match row {
            Some((Some(l), _, _)) | Some((None, Some(l), _)) => Some(serde_json::from_str(&l)?),
            Some((None, None, Some(b))) => Some(parse_base(&b)?),
            _ => None,
        })
    }

    pub fn is_current(&self, id: &str) -> Result<bool> {
        Ok(self
            .db
            .prepare_cached("SELECT fetched=modified AND base IS NOT NULL FROM pages WHERE id=?1")?
            .query_row([id], |r| r.get(0))
            .optional()?
            .unwrap_or(false))
    }

    pub fn title(&self, id: &str) -> Result<Option<String>> {
        Ok(self.db.prepare_cached("SELECT title FROM pages WHERE id=?1")?.query_row([id], |r| r.get(0)).optional()?)
    }

    pub fn section_of(&self, id: &str) -> Result<Option<String>> {
        Ok(self.db.prepare_cached("SELECT section FROM pages WHERE id=?1")?.query_row([id], |r| r.get(0)).optional()?)
    }

    fn index(tx: &Transaction, id: &str, d: &Doc) -> Result<()> {
        let pk: i64 = tx.prepare_cached("SELECT pk FROM pages WHERE id=?1")?.query_row([id], |r| r.get(0))?;
        tx.prepare_cached("DELETE FROM search WHERE rowid=?1")?.execute([pk])?;
        tx.prepare_cached("INSERT INTO search(rowid,title,body) VALUES(?1,?2,?3)")?.execute(params![
            pk,
            d.title,
            d.plain()
        ])?;
        tx.prepare_cached("UPDATE pages SET title=?2 WHERE pk=?1")?.execute(params![pk, d.title])?;
        Ok(())
    }

    /// Save an edit that started from `prev`. Returns false if the page is not
    /// (or no longer) known under this id.
    pub fn save_local(&mut self, id: &str, prev: &Doc, doc: &Doc) -> Result<bool> {
        if is_own(id) {
            return self.save_own(id, prev, doc);
        }
        // This was the id of an edited page. The edit waits for its new one.
        if self.is_kept(id)? {
            return Ok(false);
        }
        let tx = self.tx()?;
        let row: Option<(Option<String>, Option<String>, Option<String>)> = tx
            .prepare_cached("SELECT local,pushed,base FROM pages WHERE id=?1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((local, pushed, base)) = row else { return Ok(false) };
        let idle = local.is_none() && pushed.is_none();
        let cur = match (local.or(pushed), base) {
            // Writing `prev` out is much quicker than reading a page full of
            // handwriting, and it is nearly always what is stored.
            (Some(l), _) if l == json(prev)? => None,
            (Some(l), _) => Some(serde_json::from_str(&l)?),
            (None, Some(b)) => Some(parse_base(&b)?),
            (None, None) => None,
        };
        // The stored copy moved on (new ids, or server edits) while the editor
        // was open: carry the edit over instead of reverting those changes.
        let mut moved = None;
        if let Some(cur) = cur.filter(|c| c != prev) {
            let (b, l) = merge::rebase(prev, doc, &cur);
            if idle {
                tx.execute("UPDATE pages SET base=?2 WHERE id=?1", params![id, json(&b)?])?;
            }
            moved = Some(l);
        }
        let doc = moved.as_ref().unwrap_or(doc);
        tx.prepare_cached("UPDATE pages SET local=?2,edited_at=?3,retry_at=0,error='' WHERE id=?1")?
            .execute(params![id, json(doc)?, now()])?;
        Self::index(&tx, id, doc)?;
        tx.commit()?;
        Ok(true)
    }

    pub fn create_page(&mut self, section: &str, title: &str) -> Result<String> {
        let d = Doc::blank(title);
        if is_own(section) {
            return self.create_own(section, &d);
        }
        let id = local_id()?;
        let tx = self.tx()?;
        tx.execute(
            "INSERT INTO pages(id,section,title,ord,local,created)
             SELECT ?1,?2,?3,COALESCE(MAX(ord),0)+1,?4,strftime('%Y-%m-%dT%H:%M:%SZ','now') FROM pages WHERE section=?2",
            params![id, section, title, json(&d)?],
        )?;
        Self::index(&tx, &id, &d)?;
        tx.commit()?;
        Ok(id)
    }

    /// Add finished pages at the end of a section.
    pub fn add_pages(&mut self, section: &str, docs: &[Doc]) -> Result<Vec<String>> {
        docs.iter()
            .map(|d| {
                let id = self.create_page(section, &d.title)?;
                let prev = self.page(&id)?.unwrap_or_default();
                self.save_local(&id, &prev, d)?;
                Ok(id)
            })
            .collect()
    }

    /// Add notebooks and sections with their pages, all of it or nothing.
    /// They get their place on the server later (`waiting_node`).
    pub fn add_tree(&mut self, nodes: &[Node], pages: &[NewPage]) -> Result<()> {
        let tx = self.tx()?;
        for n in nodes {
            Self::insert_node(&tx, n)?;
        }
        for (i, p) in pages.iter().enumerate() {
            let id = local_id()?;
            tx.prepare_cached(
                "INSERT INTO pages(id,section,title,level,ord,local,created,edited_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            )?
            .execute(params![
                id,
                p.section,
                p.doc.title,
                p.level,
                i as i64 + 1,
                json(&p.doc)?,
                p.created,
                now()
            ])?;
            Self::index(&tx, &id, &p.doc)?;
        }
        Ok(tx.commit()?)
    }

    // ---- sections and notebooks that are not on the server yet ----

    /// The next one to make there, parents first.
    pub fn waiting_node(&self) -> Result<Option<Node>> {
        let id: Option<String> = self
            .db
            .prepare_cached(
                "SELECT id FROM nodes WHERE id LIKE 'local:%' AND parent NOT LIKE 'local:%' AND retry_at<=?1
                 ORDER BY ord LIMIT 1",
            )?
            .query_row([now()], |r| r.get(0))
            .optional()?;
        Ok(self.nodes()?.into_iter().find(|n| Some(&n.id) == id.as_ref()))
    }
    pub fn defer_node(&mut self, id: &str, secs: i64, error: &str) -> Result<()> {
        self.db.execute("UPDATE nodes SET retry_at=?2,error=?3 WHERE id=?1", params![id, now() + secs, error])?;
        Ok(())
    }
    /// It exists on the server now: give it the id and name it has there.
    pub fn settle_node(&mut self, old: &str, new: &Node) -> Result<()> {
        let tx = self.tx()?;
        // The listing may have picked it up already.
        tx.execute("DELETE FROM nodes WHERE id=?1", [&new.id])?;
        tx.execute(
            "UPDATE nodes SET id=?2,name=?3,modified=?4,retry_at=0,error='' WHERE id=?1",
            params![old, new.id, new.name, new.modified],
        )?;
        tx.execute("UPDATE nodes SET parent=?2 WHERE parent=?1", [old, &new.id])?;
        tx.execute("UPDATE pages SET section=?2 WHERE section=?1", [old, &new.id])?;
        tx.execute("INSERT OR REPLACE INTO moved VALUES(?1,?2)", [old, &new.id])?;
        Ok(tx.commit()?)
    }
    /// Pages can be made just while their section gets its id on the server,
    /// by an import for example. Give them their place; returns the sections.
    pub fn rehome(&mut self) -> Result<Vec<String>> {
        let lost = "section IN (SELECT old FROM moved)";
        let of = "(SELECT new FROM moved WHERE old=section)";
        let homes = {
            let mut st = self.db.prepare_cached(&format!("SELECT DISTINCT {of} FROM pages WHERE {lost}"))?;
            st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?
        };
        if !homes.is_empty() {
            self.db.execute(&format!("UPDATE pages SET section={of} WHERE {lost}"), [])?;
        }
        Ok(homes)
    }

    // ---- files that exist only here until they are sent ----

    /// Next to the notes, not in the cache: these may be the only copy.
    pub(crate) fn files_dir(&self) -> PathBuf {
        self.path.with_file_name("files")
    }

    /// A new empty folder for temporary work.
    pub fn new_work_dir(&self) -> Result<PathBuf> {
        let mut b = [0u8; 8];
        getrandom::fill(&mut b).map_err(|e| crate::Error::Other(e.to_string()))?;
        let d = self.files_dir().join(format!("work-{:016x}", u64::from_ne_bytes(b)));
        std::fs::create_dir_all(&d)?;
        Ok(d)
    }

    /// Keep data under an address that a page can refer to.
    pub fn keep_file(&self, data: &[u8]) -> Result<String> {
        let name: String = Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect();
        let dir = self.files_dir();
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!("{name}.tmp"));
        std::fs::write(&tmp, data)?;
        std::fs::rename(tmp, dir.join(&name))?;
        Ok(format!("{LOCAL_FILE}{name}"))
    }

    /// Where a kept file is, if `address` names one.
    pub fn local_file(&self, address: &str) -> Option<PathBuf> {
        let name = address.strip_prefix(LOCAL_FILE)?;
        (name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())).then(|| self.files_dir().join(name))
    }

    /// Remove kept files that no unsent page needs any more. Recent ones stay:
    /// an import may be about to use them.
    pub fn sweep_files(&self, min_age: std::time::Duration) -> Result<()> {
        let Ok(dir) = std::fs::read_dir(self.files_dir()) else { return Ok(()) };
        let own = self.own_files()?;
        for e in dir.flatten() {
            let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a >= min_age));
            let name = e.file_name().to_string_lossy().into_owned();
            let used = own.contains(&name)
                || self
                    .db
                    .prepare_cached(
                        "SELECT 1 FROM pages WHERE instr(local,?1) OR instr(pushed,?1) OR instr(base,?1)
                     UNION ALL SELECT 1 FROM past WHERE instr(files,?1)",
                    )?
                    .exists([&name])?;
            if old && !used {
                let _ =
                    if e.path().is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) };
            }
        }
        Ok(())
    }

    pub fn delete_page(&mut self, id: &str) -> Result<()> {
        if is_own(id) {
            return self.delete_own(id);
        }
        self.keep_deleted(id)?;
        let tx = self.tx()?;
        // A page that was moved and not sent yet: the original goes too.
        tx.execute(
            "UPDATE pages SET deleted=1,retry_at=0 WHERE id=(SELECT supersedes FROM pages WHERE id=?1 AND id LIKE 'local:%')",
            [id],
        )?;
        tx.execute("DELETE FROM search WHERE rowid=(SELECT pk FROM pages WHERE id=?1)", [id])?;
        // A page being created right now must still be deleted remotely.
        tx.execute("DELETE FROM pages WHERE id=?1 AND id LIKE 'local:%' AND pushed IS NULL", [id])?;
        tx.execute("UPDATE pages SET deleted=1,retry_at=0 WHERE id=?1", [id])?;
        Ok(tx.commit()?)
    }

    // ---- sync bookkeeping ----

    pub fn pending(&self) -> Result<Vec<Pending>> {
        let mut st = self.db.prepare_cached(
            "SELECT id,section,base,local,pushed,pushed_at,acked,deleted,sent_over,owned,supersedes,edited_at,replaced_at,COALESCE(seen,base) FROM pages
             WHERE (local IS NOT NULL OR pushed IS NOT NULL OR deleted=1) AND retry_at<=?1
             AND section NOT LIKE 'local:%' AND id NOT LIKE 'own:%'
             AND id NOT IN (SELECT supersedes FROM pages WHERE supersedes<>'') ORDER BY pk",
        )?;
        let r = st.query_map([now()], |r| {
            Ok((
                Pending {
                    id: r.get(0)?,
                    section: r.get(1)?,
                    base: r.get(2)?,
                    local: None,
                    pushed: None,
                    pushed_at: r.get(5)?,
                    acked: r.get(6)?,
                    deleted: r.get(7)?,
                    sent_over: r.get(8)?,
                    owned: r.get(9)?,
                    supersedes: r.get(10)?,
                    edited_at: r.get(11)?,
                    replaced_at: r.get(12)?,
                    seen: r.get(13)?,
                },
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })?;
        r.map(|r| {
            let (mut p, l, s) = r?;
            p.local = l.map(|l| serde_json::from_str(&l)).transpose()?;
            p.pushed = s.map(|l| serde_json::from_str(&l)).transpose()?;
            Ok(p)
        })
        .collect()
    }

    pub fn pending_count(&self) -> Result<u32> {
        Ok(self
            .db
            .prepare_cached("SELECT COUNT(*) FROM pages WHERE (local IS NOT NULL OR pushed IS NOT NULL OR deleted=1) AND id NOT LIKE 'own:%'")?
            .query_row([], |r| r.get(0))?)
    }

    /// Pages whose content should be downloaded, newest first.
    pub fn stale_pages(&self, limit: u32) -> Result<Vec<String>> {
        let mut st = self.db.prepare_cached(
            "SELECT id FROM pages WHERE fetched<>modified AND id NOT LIKE 'own:%' AND local IS NULL AND pushed IS NULL AND deleted=0
             AND id NOT IN (SELECT id FROM kept) AND retry_at<=?2 ORDER BY modified DESC LIMIT ?1",
        )?;
        let r = st.query_map(params![limit, now()], |r| r.get(0))?;
        Ok(r.collect::<rusqlite::Result<_>>()?)
    }

    /// Store a downloaded page unless local work is in progress on it.
    /// Returns whether the visible content changed.
    pub fn set_base(&mut self, id: &str, html: &str, modified: &str) -> Result<bool> {
        let old = self.page(id)?;
        let new = html::parse(html);
        let tx = self.tx()?;
        let n = tx
            .prepare_cached(
                "UPDATE pages SET base=?2,seen=NULL,fetched=?3,error='' WHERE id=?1 AND local IS NULL AND pushed IS NULL",
            )?
            .execute(params![id, html, modified])?;
        if n == 0 {
            return Ok(false);
        }
        Self::index(&tx, id, &new)?;
        tx.commit()?;
        Ok(!old.is_some_and(|o| o.same(&new)))
    }

    pub fn modified(&self, id: &str) -> Result<String> {
        Ok(self
            .db
            .prepare_cached("SELECT modified FROM pages WHERE id=?1")?
            .query_row([id], |r| r.get(0))
            .optional()?
            .unwrap_or_default())
    }

    /// Record what is about to be sent, so a crash cannot send it twice.
    pub fn mark_pushed(&mut self, id: &str, over: Option<&str>, sent: &Doc) -> Result<()> {
        self.db
            .prepare_cached("UPDATE pages SET pushed=?3,pushed_at=?4,acked=0,sent_over=?2 WHERE id=?1")?
            .execute(params![id, over, json(sent)?, now()])?;
        Ok(())
    }
    pub fn mark_acked(&mut self, id: &str) -> Result<()> {
        self.db.execute("UPDATE pages SET acked=1,pushed_at=?2 WHERE id=?1", params![id, now()])?;
        Ok(())
    }
    /// The send did not happen; the edits stay queued.
    pub fn unmark_pushed(&mut self, id: &str) -> Result<()> {
        self.db
            .execute("UPDATE pages SET local=COALESCE(local,pushed),pushed=NULL,sent_over=NULL WHERE id=?1", [id])?;
        Ok(())
    }
    pub fn defer(&mut self, id: &str, secs: i64, error: &str) -> Result<()> {
        self.db.execute("UPDATE pages SET retry_at=?2,error=?3 WHERE id=?1", params![id, now() + secs, error])?;
        Ok(())
    }

    /// The server now reflects what we sent. Adopt its copy, and carry over
    /// anything typed since.
    pub fn settle(&mut self, id: &str, html: &str) -> Result<()> {
        let fresh = html::parse(html);
        let tx = self.tx()?;
        let (local, pushed): (Option<String>, Option<String>) =
            tx.query_row("SELECT local,pushed FROM pages WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let Some(pushed) = pushed else { return Ok(()) };
        let sent: Doc = serde_json::from_str(&pushed)?;
        let local: Option<Doc> = local.map(|l| serde_json::from_str(&l)).transpose()?;
        let (base, seen, local) = match local.filter(|l| *l != sent) {
            None => (html.to_string(), None, None),
            Some(l) => {
                let (b, l) = merge::rebase(&sent, &l, &fresh);
                (json(&b)?, Some(html), Some(l))
            }
        };
        tx.execute(
            "UPDATE pages SET base=?2,seen=?4,local=?3,pushed=NULL,sent_over=NULL,acked=0,fetched=modified,retry_at=0,error=''
             WHERE id=?1",
            params![id, base, local.as_ref().map(json).transpose()?, seen],
        )?;
        Self::index(&tx, id, local.as_ref().unwrap_or(&fresh))?;
        Ok(tx.commit()?)
    }

    /// A locally created page got its server id.
    pub fn rename_page(&mut self, old: &str, new: &str, modified: &str) -> Result<()> {
        let tx = self.tx()?;
        // The page list may have picked the new page up already.
        tx.execute("DELETE FROM search WHERE rowid=(SELECT pk FROM pages WHERE id=?1)", [new])?;
        tx.execute("DELETE FROM pages WHERE id=?1", [new])?;
        tx.execute("UPDATE pages SET id=?2,modified=?3 WHERE id=?1", params![old, new, modified])?;
        tx.execute("UPDATE OR REPLACE kept SET id=?2 WHERE id=?1", [old, new])?;
        Ok(tx.commit()?)
    }

    /// Whether handwriting on this page can be changed: only pages that OpenNote
    /// wrote itself can be written again without losing anything.
    pub fn can_ink(&self, id: &str) -> Result<bool> {
        if self.is_kept(id)? {
            return Ok(false);
        }
        Ok(id.starts_with(LOCAL)
            || is_own(id)
            || self
                .db
                .prepare_cached(
                    "SELECT owned<>'' OR (pushed IS NOT NULL AND sent_over IS NULL) FROM pages WHERE id=?1",
                )?
                .query_row([id], |r| r.get(0))
                .optional()?
                .unwrap_or(false))
    }
    pub fn set_owned(&mut self, id: &str, stamp: &str) -> Result<()> {
        self.db.execute("UPDATE pages SET owned=?2 WHERE id=?1", [id, stamp])?;
        Ok(())
    }
    /// `stamp` is the timestamp of the older version that `id` was made from.
    pub fn set_supersedes(&mut self, id: &str, old: &str, stamp: &str) -> Result<()> {
        self.db.execute("UPDATE pages SET supersedes=?2,replaced_at=?3 WHERE id=?1", [id, old, stamp])?;
        Ok(())
    }
    /// A new page with the content of another. Blocks that cannot be copied
    /// become text. `find` tells where a downloaded file is.
    pub fn copy_page(
        &mut self,
        id: &str,
        section: Option<&str>,
        find: impl Fn(&str) -> Option<PathBuf>,
    ) -> Result<Option<String>> {
        let (Some(mut d), Some(sec)) = (self.page(id)?, self.section_of(id)?) else { return Ok(None) };
        let other = section.filter(|s| *s != sec);
        if other.is_none() {
            d.title = format!("{} (OpenNote)", d.title).trim().into();
        }
        let to = other.unwrap_or(&sec);
        if is_own(to) != is_own(id) {
            // Neither side can get files from the other later.
            self.keep_attachments(&mut d, find);
            let here = |a: &&str| self.local_file(a).is_some_and(|p| p.exists());
            if !d.attachments().iter().all(here) {
                return Err(crate::Error::Other(
                    "Not all pictures of this page are here yet. Open it, and try again when they show".into(),
                ));
            }
        }
        Ok(Some(self.add_copy(to, d)?))
    }

    fn add_copy(&mut self, section: &str, mut d: Doc) -> Result<String> {
        d.has_hidden = false;
        for u in d.items.iter_mut().flat_map(|i| &mut i.units) {
            if let Body::Opaque(View::Text(t)) = &u.body {
                let mut l = Line::default();
                l.push(&t.replace('\n', "\u{2028}"), Style::default());
                u.body = Body::Text(l);
            }
        }
        if d.items.is_empty() {
            d.items = Doc::blank("").items;
        }
        let new = self.create_page(section, &d.title)?;
        let prev = self.page(&new)?.unwrap_or_default();
        self.save_local(&new, &prev, &d)?;
        Ok(new)
    }

    /// Move a page to another section, which the service can only do by
    /// writing it again. The original is removed once the new page is
    /// complete there. Returns the new id, or nothing for a page that cannot
    /// be written again without losing something.
    pub fn move_page(&mut self, id: &str, section: &str) -> Result<Option<String>> {
        let Some(d) = self.page(id)? else { return Ok(None) };
        let waiting = "SELECT 1 FROM pages WHERE id=?1 AND (pushed IS NOT NULL OR supersedes<>'')";
        if self.section_of(id)?.as_deref() == Some(section) {
            return Ok(Some(id.into()));
        }
        if is_own(id) && is_own(section) {
            self.move_own(id, section)?;
            return Ok(Some(id.into()));
        }
        // Between OneNote and our own notebooks, pages are copied.
        if is_own(id) || is_own(section) {
            return Ok(None);
        }
        if !self.can_ink(id)? || !d.portable() || self.db.prepare_cached(waiting)?.exists([id])? {
            return Ok(None);
        }
        if id.starts_with("local:") {
            self.db.execute(
                "UPDATE pages SET section=?2,ord=(SELECT COALESCE(MAX(ord),0)+1 FROM pages WHERE section=?2) WHERE id=?1",
                [id, section],
            )?;
            return Ok(Some(id.into()));
        }
        let new = self.add_copy(section, d)?;
        let stamp = self.owned(id)?;
        self.set_supersedes(&new, id, &stamp)?;
        self.db.execute("DELETE FROM search WHERE rowid=(SELECT pk FROM pages WHERE id=?1)", [id])?;
        Ok(Some(new))
    }

    /// What Microsoft had when a page was last read.
    #[cfg(feature = "desktop")]
    pub(crate) fn seen(&self, id: &str) -> Result<Option<String>> {
        let r =
            self.db.prepare_cached("SELECT COALESCE(seen,base) FROM pages WHERE id=?1")?.query_row([id], |r| r.get(0));
        Ok(r.optional()?.flatten())
    }

    /// The timestamp of a page that OpenNote wrote, to see if it changed since.
    pub fn owned(&self, id: &str) -> Result<String> {
        let r = self.db.prepare_cached("SELECT owned FROM pages WHERE id=?1")?.query_row([id], |r| r.get(0));
        Ok(r.optional()?.unwrap_or_default())
    }

    /// When a page was made, as the service writes times. Can be empty.
    pub fn created(&self, id: &str) -> Result<String> {
        let r = self.db.prepare_cached("SELECT created FROM pages WHERE id=?1")?.query_row([id], |r| r.get(0));
        Ok(r.optional()?.unwrap_or_default())
    }

    /// Addresses of a page for the browser and for the OneNote apps.
    pub fn links(&self, id: &str) -> Result<(String, String)> {
        let r = self
            .db
            .prepare_cached("SELECT web,client FROM pages WHERE id=?1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)));
        Ok(r.optional()?.unwrap_or_default())
    }

    /// The page that a OneNote address leads to, if it is here.
    pub fn page_by_link(&self, url: &str) -> Result<Option<String>> {
        let exact = self
            .db
            .prepare_cached("SELECT id FROM pages WHERE deleted=0 AND ?1<>'' AND (web=?1 OR client=?1)")?
            .query_row([url], |r| r.get(0))
            .optional()?;
        // The page's own id comes last, after that of its section.
        let Some(id) = last_guid(url).filter(|_| exact.is_none()) else { return Ok(exact) };
        Ok(self
            .db
            .prepare_cached("SELECT id FROM pages WHERE deleted=0 AND client LIKE '%page-id={'||?1||'}%'")?
            .query_row([id], |r| r.get(0))
            .optional()?)
    }

    pub fn page_by_title(&self, title: &str) -> Result<Option<String>> {
        Ok(self
            .db
            .prepare_cached("SELECT id FROM pages WHERE deleted=0 AND id NOT IN (SELECT id FROM kept) AND title=?1 COLLATE NOCASE ORDER BY opened DESC,pk")?
            .query_row([title], |r| r.get(0))
            .optional()?)
    }

    /// Remember that a page was opened, for the list of recent pages.
    pub fn mark_opened(&self, id: &str) -> Result<()> {
        // Finer than seconds: pages can follow each other quickly.
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        self.db.prepare_cached("UPDATE pages SET opened=?2 WHERE id=?1")?.execute(params![id, t])?;
        Ok(())
    }

    fn recent(&self, limit: u32) -> Result<Vec<Hit>> {
        let mut st = self.db.prepare_cached(
            "SELECT p.id,p.section,p.title,COALESCE(n.name,'') FROM pages p LEFT JOIN nodes n ON n.id=p.section
             WHERE p.deleted=0 AND p.id NOT IN (SELECT id FROM kept) AND p.opened>0 ORDER BY p.opened DESC LIMIT ?1",
        )?;
        let r = st.query_map([limit], |r| {
            Ok(Hit { id: r.get(0)?, section: r.get(1)?, title: r.get(2)?, snippet: r.get(3)? })
        })?;
        Ok(r.collect::<rusqlite::Result<_>>()?)
    }

    /// Show a section or notebook that was just made, before the next listing.
    pub fn add_node(&mut self, n: &Node) -> Result<()> {
        Self::insert_node(&self.db, n)
    }
    fn insert_node(db: &Connection, n: &Node) -> Result<()> {
        db.execute(
            "INSERT OR REPLACE INTO nodes(id,kind,parent,name,ord,modified)
             VALUES(?1,?2,?3,?4,(SELECT COALESCE(MAX(ord),0)+1 FROM nodes),?5)",
            params![n.id, n.kind as i64, n.parent, n.name, n.modified],
        )?;
        Ok(())
    }

    pub fn forget_page(&mut self, id: &str) -> Result<()> {
        let tx = self.tx()?;
        tx.execute("DELETE FROM search WHERE rowid=(SELECT pk FROM pages WHERE id=?1)", [id])?;
        tx.execute("DELETE FROM pages WHERE id=?1", [id])?;
        tx.execute("DELETE FROM kept WHERE id=?1", [id])?;
        Ok(tx.commit()?)
    }

    pub fn errors(&self) -> Result<Option<String>> {
        Ok(self
            .db
            .prepare_cached(
                "SELECT title||': '||error FROM pages WHERE error<>''
                 UNION ALL SELECT name||': '||error FROM nodes WHERE error<>'' LIMIT 1",
            )?
            .query_row([], |r| r.get(0))
            .optional()?)
    }

    /// Forget everything that belongs to the Microsoft account. Our own
    /// notebooks stay, and what `keep_unsent` kept.
    pub fn wipe(&mut self) -> Result<()> {
        self.db.execute_batch(
            "BEGIN; DELETE FROM past WHERE section NOT LIKE 'own:%' AND deleted<>3; DELETE FROM nodes WHERE id NOT LIKE 'own:%';
             DELETE FROM search WHERE rowid IN (SELECT pk FROM pages WHERE id NOT LIKE 'own:%');
             DELETE FROM pages WHERE id NOT LIKE 'own:%'; DELETE FROM kept;
             DELETE FROM own_state WHERE key LIKE 'replaced:%'; COMMIT;",
        )?;
        self.sweep_files(std::time::Duration::ZERO)
    }

    // ---- search ----

    /// Lines with a tag, or with any known tag, newest pages first.
    fn tagged(&self, tag: Option<&str>, within: &str, limit: usize) -> Result<Vec<Hit>> {
        let mut st = self.db.prepare_cached(
            "WITH RECURSIVE w(id) AS (SELECT ?1 UNION SELECT n.id FROM nodes n JOIN w ON n.parent=w.id)
             SELECT id,section FROM pages WHERE deleted=0 AND id NOT IN (SELECT id FROM kept) AND (?1='' OR section IN w) AND (base LIKE '%data-tag%' OR
               COALESCE(local,pushed,base) LIKE '%\"tag\":\"_%' OR EXISTS(SELECT 1 FROM records r
                 WHERE r.page=pages.id AND r.kind=3 AND r.gone=0 AND r.value LIKE '%\"tag\":\"_%')) ORDER BY MAX(modified,edited_at) DESC",
        )?;
        let rows = st.query_map([within], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut hits = vec![];
        for row in rows {
            let (id, section) = row?;
            let Some(d) = self.page(&id)? else { continue };
            for l in d.units().flat_map(|u| u.lines()) {
                for (t, done) in l.tags().into_iter().filter(|t| tag.is_none_or(|n| n == t.0.id)) {
                    let sign = if !t.sign.is_empty() {
                        t.sign
                    } else if done {
                        "☑"
                    } else {
                        "☐"
                    };
                    hits.push(Hit {
                        id: id.clone(),
                        section: section.clone(),
                        title: d.title.clone(),
                        snippet: format!("{sign} {}", l.text().trim()),
                    });
                    if hits.len() == limit {
                        return Ok(hits);
                    }
                }
            }
        }
        Ok(hits)
    }

    /// `recent:` lists pages opened lately, `deleted:` deleted ones, and
    /// `versions:ID` earlier states of a page.
    /// `tag:` lists tagged lines, `tag:question` those with one tag.
    /// Words in "quotes" have to be together. `within` is a notebook, group or
    /// section, or empty for all notes.
    pub fn search(&self, query: &str, within: &str, limit: u32) -> Result<Vec<Hit>> {
        if let Some(t) = query.trim().strip_prefix("tag:") {
            return self.tagged(Some(t.trim()).filter(|t| !t.is_empty()), within, limit as usize);
        }
        match query.trim() {
            "recent:" => return self.recent(limit),
            "deleted:" => return self.past_list(None, limit),
            q => {
                if let Some(id) = q.strip_prefix("versions:") {
                    return self.past_list(Some(id), limit);
                }
            }
        }
        // Quote each word so user input is never parsed as query syntax.
        let words = |s: &str| {
            s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>()
        };
        let mut q = vec![];
        for (n, part) in query.split('"').enumerate() {
            let w = words(part);
            match n % 2 {
                _ if w.is_empty() => {}
                1 => q.push(format!("\"{}\"", w.join(" "))),
                _ => q.extend(w.iter().map(|w| format!("\"{w}\"*"))),
            }
        }
        if q.is_empty() {
            return Ok(vec![]);
        }
        let mut st = self.db.prepare_cached(
            "WITH RECURSIVE w(id) AS (SELECT ?3 UNION SELECT n.id FROM nodes n JOIN w ON n.parent=w.id)
             SELECT p.id,p.section,p.title,snippet(search,1,'','','…',12)
             FROM search JOIN pages p ON p.pk=search.rowid
             WHERE search MATCH ?1 AND p.deleted=0 AND p.id NOT IN (SELECT id FROM kept) AND (?3='' OR p.section IN w) ORDER BY bm25(search,8.0,1.0) LIMIT ?2",
        )?;
        let r = st.query_map(params![q.join(" "), limit, within], |r| {
            Ok(Hit {
                id: r.get(0)?,
                section: r.get(1)?,
                title: r.get(2)?,
                snippet: r.get::<_, String>(3)?.split_whitespace().collect::<Vec<_>>().join(" "),
            })
        })?;
        Ok(r.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{demo, doc::*};

    /// A store with the sample notebook, in a folder removed afterwards.
    struct Temp(Store, PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.1);
        }
    }
    fn temp(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("opennote-store-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Store::open(&dir.join("db")).unwrap();
        demo::seed(&mut s).unwrap();
        Temp(s, dir)
    }
    #[test]
    fn versions_and_deleted_pages_come_back() {
        let mut t = temp("past");
        let s = &mut t.0;
        let none = |_: &str| None;
        let d = s.page("p2").unwrap().unwrap();
        s.keep_version("p2", &d, none, false).unwrap();
        s.keep_version("p2", &d, none, true).unwrap();
        assert_eq!(s.search("versions:p2", "", 9).unwrap().len(), 1, "the same state is kept once");
        let mut e = d.clone();
        e.title = "Changed".into();
        s.keep_version("p2", &e, none, false).unwrap();
        assert_eq!(s.search("versions:p2", "", 9).unwrap().len(), 1, "not every few seconds");
        s.keep_version("p2", &e, none, true).unwrap();
        let v = s.search("versions:p2", "", 9).unwrap();
        assert_eq!((v.len(), v[0].title.as_str()), (2, "Changed"));
        assert_eq!(s.page(&v[1].id).unwrap().unwrap(), d);
        (0..40).for_each(|i| {
            e.title = format!("{i}");
            s.keep_version("p2", &e, none, true).unwrap();
        });
        assert_eq!(s.search("versions:p2", "", 99).unwrap().len(), 30, "old ones make place");
        // A page from OneNote stays as it is, one of our own goes back.
        let back = s.restore(&v[0].id, "").unwrap();
        assert!(back.is_none(), "that version made place too");
        let v = s.search("versions:p2", "", 1).unwrap().remove(0);
        let copy = s.restore(&v.id, "").unwrap().unwrap();
        assert_eq!((copy.starts_with("local:"), s.page(&copy).unwrap().unwrap().title), (true, "39 (restored)".into()));
        s.keep_version(&copy, &d, none, true).unwrap();
        let v = s.search(&format!("versions:{copy}"), "", 1).unwrap().remove(0);
        assert_eq!(s.restore(&v.id, "").unwrap(), Some(copy.clone()));
        assert_eq!(s.page(&copy).unwrap().unwrap(), d);
        assert_eq!(s.search(&format!("versions:{copy}"), "", 9).unwrap()[0].title, "39 (restored)");

        s.delete_page("p2").unwrap();
        let gone = s.search("deleted:", "", 9).unwrap();
        assert_eq!((gone.len(), gone[0].title.clone()), (1, d.title.clone()));
        assert!(s.past(&gone[0].id).unwrap().unwrap().deleted);
        let id = s.revive(&gone[0].id, "").unwrap().unwrap();
        assert!(s.page(&id).unwrap().unwrap().same(&d) && s.search("deleted:", "", 9).unwrap().is_empty());
        assert_eq!(s.section_of(&id).unwrap(), s.section_of("p1").unwrap());
        s.keep_template(&d, none).unwrap();
        s.keep_template(&d, none).unwrap();
        let t = s.templates().unwrap();
        assert_eq!((t.len(), t[0].1.as_str()), (1, d.title.as_str()));
        assert_eq!(s.page(&t[0].0).unwrap().unwrap(), d);
        assert!(s.search("deleted:", "", 9).unwrap().is_empty());
        s.forget_template(&t[0].0).unwrap();
        assert!(s.templates().unwrap().is_empty());
        let blank = s.create_page("x", "").unwrap();
        s.delete_page(&blank).unwrap();
        assert!(s.search("deleted:", "", 9).unwrap().is_empty(), "an empty page is not worth keeping");
    }

    #[test]
    fn recent_pages_and_page_links() {
        let mut t = temp("links");
        let s = &mut t.0;
        ["p1", "p3", "p1"].iter().for_each(|p| {
            s.mark_opened(p).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        });
        assert_eq!(ids(s, "recent:"), ["p1", "p3"]);
        let sec = s.section_of("p1").unwrap().unwrap();
        let (a, b) = ("aaaaaaaa-1111-2222-3333-444444444444", "BBBBBBBB-1111-2222-3333-444444444444");
        let mut v = s.pages(&sec).unwrap();
        v[0].client = format!("onenote:https://x/S.one#T&section-id={{{a}}}&page-id={{{b}}}&end");
        v[0].web = "https://x/redir?a=1".into();
        let id = v[0].id.clone();
        s.set_pages(&sec, "", &v).unwrap();
        assert_eq!(s.links(&id).unwrap(), (v[0].web.clone(), v[0].client.clone()));
        let to = |u: &str| s.page_by_link(u).unwrap();
        assert_eq!(to("https://x/redir?a=1"), Some(id.clone()));
        assert_eq!(to(&format!("https://y/?wd=target(S.one|{a}/T|{}/)", b.to_lowercase())), Some(id.clone()));
        assert_eq!((to(&format!("https://y/{a}")), to("https://y"), to("")), (None, None, None));
        assert_eq!(s.page_by_title(&v[0].title.to_uppercase()).unwrap(), Some(id));
    }

    fn ids(s: &Store, q: &str) -> Vec<String> {
        s.search(q, "", 50).unwrap().into_iter().map(|h| h.id).collect()
    }

    #[test]
    fn search_keeps_to_a_place_and_to_phrases() {
        let t = temp("scope");
        let s = &t.0;
        let nodes = s.nodes().unwrap();
        let hits = |q: &str, w: &str| s.search(q, w, 50).unwrap().len();
        let page = &s.pages(&nodes.iter().find(|n| n.kind == NodeKind::Section).unwrap().id).unwrap()[0];
        let word = page.title.split(' ').next().unwrap();
        let home = s.section_of(&page.id).unwrap().unwrap();
        let book = nodes.iter().find(|n| n.kind == NodeKind::Notebook).unwrap();
        assert!(hits(word, "") > 0 && hits(word, &home) > 0 && hits(word, &book.id) > 0);
        assert_eq!(hits(word, "elsewhere"), 0);
        let turned: Vec<_> = page.title.split(' ').rev().collect();
        assert!(hits(&format!("\"{}\"", page.title), "") > 0);
        assert!(hits(&turned.join(" "), "") > 0, "words in any order");
        assert_eq!(hits(&format!("\"{}\"", turned.join(" ")), ""), 0, "a phrase in its order");
        assert!(hits(&format!("\"{}", page.title), "") > 0, "an open quote does no harm");
    }

    #[test]
    fn tagged_lines_are_found() {
        let mut t = temp("tags");
        let s = &mut t.0;
        let all = s.search("tag:", "", 50).unwrap();
        assert!(all.len() >= 3 && all.iter().any(|h| h.snippet.starts_with('☑')), "{all:?}");
        assert!(s.search("tag:question", "", 50).unwrap().is_empty());
        let id = all[0].id.clone();
        let prev = s.page(&id).unwrap().unwrap();
        let mut d = prev.clone();
        let Body::Text(l) = &mut d.items[0].units[0].body else { panic!() };
        l.set_tag("question", Some(false));
        s.save_local(&id, &prev, &d).unwrap();
        let q = s.search("tag: question", "", 50).unwrap();
        assert_eq!(q.len(), 1);
        assert!(q[0].snippet.starts_with("? "), "{q:?}");
    }

    #[test]
    fn search_matches_prefixes_accents_and_hostile_input() {
        let mut t = temp("search");
        assert_eq!(ids(&t.0, "ANEMO"), ["p4", "p1"], "title matches come first");
        assert_eq!(ids(&t.0, "spare key"), ["p2"]);
        let p = t.0.page("p6").unwrap().unwrap();
        let d = Doc { title: "Café list".into(), ..p.clone() };
        t.0.save_local("p6", &p, &d).unwrap();
        assert_eq!(ids(&t.0, "cafe"), ["p6"]);
        for q in ["", "  ", "\"", "a\" OR \"b", "*", "NEAR(", "title:x", "-"] {
            t.0.search(q, "", 5).unwrap();
        }
    }

    #[test]
    fn unsent_edits_outlive_their_section_and_list() {
        let mut t = temp("orphan");
        let p = t.0.page("p2").unwrap().unwrap();
        t.0.save_local("p2", &p, &Doc { title: "Edited".into(), ..p.clone() }).unwrap();
        t.0.set_pages("s1", "2", &[]).unwrap();
        assert!(t.0.page("p1").unwrap().is_none());
        t.0.set_nodes(&[]).unwrap();
        assert_eq!(t.0.page("p2").unwrap().unwrap().title, "Edited");
        assert_eq!(t.0.pending().unwrap().len(), 1);
    }

    #[test]
    fn deleting() {
        let mut t = temp("delete");
        let new = t.0.create_page("s1", "Draft").unwrap();
        t.0.delete_page(&new).unwrap();
        assert_eq!(t.0.pending_count().unwrap(), 0, "a page the server never saw needs no request");
        t.0.delete_page("p1").unwrap();
        assert!(t.0.pages("s1").unwrap().iter().all(|p| p.id != "p1"));
        assert!(ids(&t.0, "handover").is_empty());
        assert!(t.0.pending().unwrap()[0].deleted);
    }

    #[test]
    fn older_stores_are_upgraded() {
        let mut t = temp("upgrade");
        for c in ["owned", "supersedes", "edited_at"] {
            t.0.db.execute(&format!("ALTER TABLE pages DROP COLUMN {c}"), []).unwrap();
        }
        let s = t.0.sibling().unwrap();
        assert!(!s.can_ink("p1").unwrap());
        assert_eq!(s.stale_pages(50).unwrap().len(), 6, "pages are downloaded again, with handwriting");
        assert_eq!(s.page("p1").unwrap().unwrap().title, "Field station handover");
        t.0.wipe().unwrap();
        assert!(s.nodes().unwrap().is_empty() && s.page("p1").unwrap().is_none());
    }

    #[test]
    fn kept_files_stay_while_a_page_needs_them() {
        let mut t = temp("files");
        let (a, b) = (t.0.keep_file(b"slide").unwrap(), t.0.keep_file(b"unused").unwrap());
        let mut d = Doc::blank("x");
        let body = Body::Opaque(View::Image { src: a.clone(), w: 1.0, h: 1.0, alt: String::new() });
        d.items[0].units.push(Unit { id: "new:i".into(), body });
        let id = t.0.add_pages("s1", &[d]).unwrap().remove(0);
        t.0.sweep_files(std::time::Duration::from_secs(3600)).unwrap();
        assert!(t.0.local_file(&b).unwrap().exists(), "too recent to remove");
        t.0.sweep_files(std::time::Duration::ZERO).unwrap();
        assert_eq!(std::fs::read(t.0.local_file(&a).unwrap()).unwrap(), b"slide");
        assert!(!t.0.local_file(&b).unwrap().exists());
        t.0.delete_page(&id).unwrap();
        t.0.sweep_files(std::time::Duration::ZERO).unwrap();
        assert!(t.0.local_file(&a).unwrap().exists(), "the bin needs it");
        t.0.db.execute("DELETE FROM past", []).unwrap();
        t.0.sweep_files(std::time::Duration::ZERO).unwrap();
        assert!(!t.0.local_file(&a).unwrap().exists());
        assert_eq!(t.0.local_file("opennote:../../etc/passwd"), None);
    }

    #[test]
    fn errors_and_deferral() {
        let mut t = temp("defer");
        let p = t.0.page("p2").unwrap().unwrap();
        t.0.save_local("p2", &p, &p).unwrap();
        t.0.defer("p2", 100, "too big").unwrap();
        assert!(t.0.pending().unwrap().is_empty());
        assert_eq!(t.0.errors().unwrap().unwrap(), "Keys and codes: too big");
        t.0.save_local("p2", &p, &p).unwrap();
        assert_eq!((t.0.pending().unwrap().len(), t.0.errors().unwrap()), (1, None), "a new edit tries again");
    }
}
