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

#[derive(Clone, Debug, PartialEq)]
pub struct PageMeta {
    pub id: String,
    pub title: String,
    pub level: u8,
    pub modified: String,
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
    pub local: Option<Doc>,
    pub pushed: Option<Doc>,
    pub pushed_at: i64,
    pub acked: bool,
    pub deleted: bool,
    pub sent_over: Option<String>,
    pub owned: String,
    pub supersedes: String,
    pub edited_at: i64,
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
        // owned: the server's timestamp when Quire last wrote the whole page.
        // supersedes: older version to delete once this one is verified.
        for col in [
            "owned TEXT NOT NULL DEFAULT ''",
            "supersedes TEXT NOT NULL DEFAULT ''",
            "edited_at INTEGER NOT NULL DEFAULT 0",
        ] {
            if db.execute(&format!("ALTER TABLE pages ADD COLUMN {col}"), []).is_ok() && col.starts_with("owned") {
                db.execute("UPDATE pages SET fetched=''", [])?; // download again, with ink
            }
        }
        db.set_prepared_statement_cache_capacity(64);
        Ok(Store { db, path: path.into() })
    }
    fn tx(&mut self) -> Result<Transaction<'_>> {
        Ok(self.db.transaction_with_behavior(TransactionBehavior::Immediate)?)
    }

    // ---- notebooks and sections ----

    pub fn nodes(&self) -> Result<Vec<Node>> {
        let mut st = self.db.prepare_cached("SELECT id,kind,parent,name,modified FROM nodes ORDER BY ord")?;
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

    /// Replace the hierarchy; returns whether anything visible changed.
    pub fn set_nodes(&mut self, nodes: &[Node]) -> Result<bool> {
        let shape = |v: &[Node]| v.iter().map(|n| (n.id.clone(), n.parent.clone(), n.name.clone())).collect::<Vec<_>>();
        let changed = shape(&self.nodes()?) != shape(nodes);
        let tx = self.tx()?;
        tx.execute("UPDATE nodes SET ord=-1", [])?;
        for (i, n) in nodes.iter().enumerate() {
            tx.prepare_cached(
                "INSERT INTO nodes(id,kind,parent,name,ord,modified) VALUES(?1,?2,?3,?4,?5,?6)
                 ON CONFLICT(id) DO UPDATE SET kind=?2,parent=?3,name=?4,ord=?5,modified=?6",
            )?
            .execute(params![n.id, n.kind as i64, n.parent, n.name, i as i64, n.modified])?;
        }
        tx.execute("DELETE FROM nodes WHERE ord=-1", [])?;
        // Pages with unsent edits outlive their section so nothing is lost.
        let gone = "section NOT IN (SELECT id FROM nodes) AND local IS NULL AND pushed IS NULL";
        tx.execute(&format!("DELETE FROM search WHERE rowid IN (SELECT pk FROM pages WHERE {gone})"), [])?;
        tx.execute(&format!("DELETE FROM pages WHERE {gone}"), [])?;
        tx.commit()?;
        Ok(changed)
    }

    /// Sections whose page list is out of date, or has not been checked lately.
    pub fn stale_sections(&self, max_age: i64) -> Result<Vec<(String, String)>> {
        let mut st = self.db.prepare_cached(
            "SELECT id,modified FROM nodes WHERE kind=2 AND (listed<>modified OR listed_at<?1) ORDER BY modified DESC",
        )?;
        let r = st.query_map([now() - max_age], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(r.collect::<rusqlite::Result<_>>()?)
    }

    // ---- pages ----

    pub fn pages(&self, section: &str) -> Result<Vec<PageMeta>> {
        let mut st = self.db.prepare_cached(
            "SELECT id,title,level,modified FROM pages WHERE section=?1 AND deleted=0 ORDER BY ord,pk",
        )?;
        let r = st.query_map([section], |r| {
            Ok(PageMeta { id: r.get(0)?, title: r.get(1)?, level: r.get(2)?, modified: r.get(3)? })
        })?;
        Ok(r.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_pages(&mut self, section: &str, seen: &str, pages: &[PageMeta]) -> Result<bool> {
        let before = self.pages(section)?;
        let tx = self.tx()?;
        tx.execute("UPDATE pages SET ord=-1 WHERE section=?1 AND id NOT LIKE 'local:%'", [section])?;
        for (i, p) in pages.iter().enumerate() {
            // An old version that is about to be deleted.
            if tx.prepare_cached("SELECT 1 FROM pages WHERE supersedes=?1")?.exists([&p.id])? {
                continue;
            }
            // Keep a locally edited title until it has been sent.
            tx.prepare_cached(
                "INSERT INTO pages(id,section,title,level,ord,modified) VALUES(?1,?2,?3,?4,?5,?6)
                 ON CONFLICT(id) DO UPDATE SET section=?2,level=?4,ord=?5,modified=?6,
                 title=CASE WHEN local IS NULL AND pushed IS NULL THEN ?3 ELSE title END",
            )?
            .execute(params![p.id, section, p.title, p.level, i as i64, p.modified])?;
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
        let tx = self.tx()?;
        let row: Option<(Option<String>, Option<String>, Option<String>)> = tx
            .prepare_cached("SELECT local,pushed,base FROM pages WHERE id=?1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((local, pushed, base)) = row else { return Ok(false) };
        let idle = local.is_none() && pushed.is_none();
        let cur = match (local.or(pushed), base) {
            (Some(l), _) => serde_json::from_str(&l)?,
            (None, Some(b)) => parse_base(&b)?,
            (None, None) => prev.clone(),
        };
        // The stored copy moved on (new ids, or server edits) while the editor
        // was open: carry the edit over instead of reverting those changes.
        let mut moved = None;
        if cur != *prev {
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
        let mut b = [0u8; 12];
        getrandom::fill(&mut b).map_err(|e| crate::Error::Other(e.to_string()))?;
        let id = format!("local:{}", b.iter().map(|b| format!("{b:02x}")).collect::<String>());
        let d = Doc::blank(title);
        let tx = self.tx()?;
        tx.execute(
            "INSERT INTO pages(id,section,title,ord,local)
             SELECT ?1,?2,?3,COALESCE(MAX(ord),0)+1,?4 FROM pages WHERE section=?2",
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

    // ---- files that exist only here until they are sent ----

    /// Next to the notes, not in the cache: these may be the only copy.
    fn files_dir(&self) -> PathBuf {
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
        for e in dir.flatten() {
            let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a >= min_age));
            let name = e.file_name().to_string_lossy().into_owned();
            let used = self
                .db
                .prepare_cached("SELECT 1 FROM pages WHERE instr(local,?1) OR instr(pushed,?1) OR instr(base,?1)")?
                .exists([&name])?;
            if old && !used {
                let _ =
                    if e.path().is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) };
            }
        }
        Ok(())
    }

    pub fn delete_page(&mut self, id: &str) -> Result<()> {
        let tx = self.tx()?;
        tx.execute("DELETE FROM search WHERE rowid=(SELECT pk FROM pages WHERE id=?1)", [id])?;
        // A page being created right now must still be deleted remotely.
        tx.execute("DELETE FROM pages WHERE id=?1 AND id LIKE 'local:%' AND pushed IS NULL", [id])?;
        tx.execute("UPDATE pages SET deleted=1,retry_at=0 WHERE id=?1", [id])?;
        Ok(tx.commit()?)
    }

    // ---- sync bookkeeping ----

    pub fn pending(&self) -> Result<Vec<Pending>> {
        let mut st = self.db.prepare_cached(
            "SELECT id,section,base,local,pushed,pushed_at,acked,deleted,sent_over,owned,supersedes,edited_at FROM pages
             WHERE (local IS NOT NULL OR pushed IS NOT NULL OR deleted=1) AND retry_at<=?1 ORDER BY pk",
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
            .prepare_cached("SELECT COUNT(*) FROM pages WHERE local IS NOT NULL OR pushed IS NOT NULL OR deleted=1")?
            .query_row([], |r| r.get(0))?)
    }

    /// Pages whose content should be downloaded, newest first.
    pub fn stale_pages(&self, limit: u32) -> Result<Vec<String>> {
        let mut st = self.db.prepare_cached(
            "SELECT id FROM pages WHERE fetched<>modified AND local IS NULL AND pushed IS NULL AND deleted=0
             AND retry_at<=?2 ORDER BY modified DESC LIMIT ?1",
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
                "UPDATE pages SET base=?2,fetched=?3,error='' WHERE id=?1 AND local IS NULL AND pushed IS NULL",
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
        let (base, local) = match local.filter(|l| *l != sent) {
            None => (html.to_string(), None),
            Some(l) => {
                let (b, l) = merge::rebase(&sent, &l, &fresh);
                (json(&b)?, Some(l))
            }
        };
        tx.execute(
            "UPDATE pages SET base=?2,local=?3,pushed=NULL,sent_over=NULL,acked=0,fetched=modified,retry_at=0,error=''
             WHERE id=?1",
            params![id, base, local.as_ref().map(json).transpose()?],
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
        Ok(tx.commit()?)
    }

    /// Whether handwriting on this page can be changed: only pages that Quire
    /// wrote itself can be written again without losing anything.
    pub fn can_ink(&self, id: &str) -> Result<bool> {
        Ok(id.starts_with("local:")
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
    pub fn set_supersedes(&mut self, id: &str, old: &str) -> Result<()> {
        self.db.execute("UPDATE pages SET supersedes=?2 WHERE id=?1", [id, old])?;
        Ok(())
    }
    /// A new page with the content of another. Blocks that cannot be copied
    /// become text.
    pub fn copy_page(&mut self, id: &str) -> Result<Option<String>> {
        let (Some(mut d), Some(sec)) = (self.page(id)?, self.section_of(id)?) else { return Ok(None) };
        d.title = format!("{} (Quire)", d.title).trim().into();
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
        let new = self.create_page(&sec, &d.title)?;
        let prev = self.page(&new)?.unwrap_or_default();
        self.save_local(&new, &prev, &d)?;
        Ok(Some(new))
    }

    pub fn forget_page(&mut self, id: &str) -> Result<()> {
        let tx = self.tx()?;
        tx.execute("DELETE FROM search WHERE rowid=(SELECT pk FROM pages WHERE id=?1)", [id])?;
        tx.execute("DELETE FROM pages WHERE id=?1", [id])?;
        Ok(tx.commit()?)
    }

    pub fn errors(&self) -> Result<Option<String>> {
        Ok(self
            .db
            .prepare_cached("SELECT title||': '||error FROM pages WHERE error<>'' LIMIT 1")?
            .query_row([], |r| r.get(0))
            .optional()?)
    }

    pub fn wipe(&mut self) -> Result<()> {
        let _ = std::fs::remove_dir_all(self.files_dir());
        self.db.execute_batch("BEGIN; DELETE FROM nodes; DELETE FROM pages; DELETE FROM search; COMMIT;")?;
        Ok(())
    }

    // ---- search ----

    /// Lines with a tag, or with any known tag, newest pages first.
    fn tagged(&self, tag: Option<&str>, within: &str, limit: usize) -> Result<Vec<Hit>> {
        let mut st = self.db.prepare_cached(
            "WITH RECURSIVE w(id) AS (SELECT ?1 UNION SELECT n.id FROM nodes n JOIN w ON n.parent=w.id)
             SELECT id,section FROM pages WHERE deleted=0 AND (?1='' OR section IN w) AND (base LIKE '%data-tag%' OR
               COALESCE(local,pushed,base) LIKE '%\"tag\":\"_%') ORDER BY MAX(modified,edited_at) DESC",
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

    /// `tag:` lists tagged lines, `tag:question` those with one tag.
    /// Words in "quotes" have to be together. `within` is a notebook, group or
    /// section, or empty for all notes.
    pub fn search(&self, query: &str, within: &str, limit: u32) -> Result<Vec<Hit>> {
        if let Some(t) = query.trim().strip_prefix("tag:") {
            return self.tagged(Some(t.trim()).filter(|t| !t.is_empty()), within, limit as usize);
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
             WHERE search MATCH ?1 AND p.deleted=0 AND (?3='' OR p.section IN w) ORDER BY bm25(search,8.0,1.0) LIMIT ?2",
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
        let dir = std::env::temp_dir().join(format!("quire-store-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Store::open(&dir.join("db")).unwrap();
        demo::seed(&mut s).unwrap();
        Temp(s, dir)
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
        assert!(!t.0.local_file(&a).unwrap().exists());
        assert_eq!(t.0.local_file("quire:../../etc/passwd"), None);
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
