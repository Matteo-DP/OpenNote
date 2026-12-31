//! Our own notebooks: pages kept as records (`records.rs`), so an edit writes
//! only what it changed. They have rows in `nodes`, `pages` and `search` like
//! any other, which follow from the records and can be made again from them.
//! Nothing here goes to OneNote.
use super::*;
use crate::{
    doc::fresh_id,
    order,
    records::{self, Kind, NodeValue, PageValue, Record},
};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Start of the ids of our own notebooks, sections and pages.
pub const OWN: &str = "own:";

pub fn is_own(id: &str) -> bool {
    id.starts_with(OWN)
}

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS records(
  pk INTEGER PRIMARY KEY, page TEXT NOT NULL, kind INTEGER NOT NULL, id TEXT NOT NULL,
  ord TEXT NOT NULL, value TEXT NOT NULL, gone INTEGER NOT NULL DEFAULT 0,
  rev INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL DEFAULT 0,
  -- dirty: counts the edits since the server and we agreed. base: the record
  -- they agreed on. sent: what is on its way, or may have arrived.
  dirty INTEGER NOT NULL DEFAULT 0, base TEXT, sent TEXT,
  UNIQUE(page, kind, id));
CREATE INDEX IF NOT EXISTS records_dirty ON records(pk) WHERE dirty > 0;
CREATE TABLE IF NOT EXISTS own_state(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
";

/// A record and how far it is with the server.
#[derive(Clone)]
struct Row {
    now: Record,
    dirty: i64,
    base: Option<Record>,
    sent: Option<Record>,
}

/// What a batch from the server changed here.
#[derive(Debug, Default, PartialEq)]
pub struct Touched {
    pub tree: bool,
    pub sections: BTreeSet<String>,
    pub pages: BTreeSet<String>,
    /// Something could not be read, and was set aside.
    pub unread: bool,
}

/// Start of the keys in `own_state` of records that this version cannot read.
/// They are kept as they came, for a version that can.
const UNREAD: &str = "unread:";
/// Key of the build that last tried to read those.
const READ_BY: &str = "read-by";

fn unread_key(r: &Record) -> String {
    format!("{UNREAD}{}:{}:{}", r.kind as u8, r.page, r.id)
}

fn row(db: &Connection, page: &str, kind: Kind, id: &str) -> Result<Option<Row>> {
    let r = db
        .prepare_cached(
            "SELECT ord,value,gone,rev,at,dirty,base,sent FROM records WHERE page=?1 AND kind=?2 AND id=?3",
        )?
        .query_row(params![page, kind as u8, id], |r| {
            let now = Record {
                page: page.into(),
                kind,
                id: id.into(),
                ord: r.get(0)?,
                value: r.get(1)?,
                gone: r.get(2)?,
                rev: r.get::<_, i64>(3)? as u64,
                at: r.get(4)?,
            };
            Ok((now, r.get(5)?, r.get::<_, Option<String>>(6)?, r.get::<_, Option<String>>(7)?))
        })
        .optional()?;
    let read = |s: Option<String>| s.map(|s| serde_json::from_str(&s)).transpose();
    r.map(|(now, dirty, base, sent)| Ok(Row { now, dirty, base: read(base)?, sent: read(sent)? })).transpose()
}

fn write(db: &Connection, r: &Row) -> Result<()> {
    let text = |r: &Option<Record>| r.as_ref().map(records::json).transpose();
    let n = &r.now;
    db.prepare_cached(
        "INSERT INTO records(page,kind,id,ord,value,gone,rev,at,dirty,base,sent)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) ON CONFLICT(page,kind,id) DO UPDATE SET
         ord=?4,value=?5,gone=?6,rev=?7,at=?8,dirty=?9,base=?10,sent=?11",
    )?
    .execute(params![
        n.page,
        n.kind as u8,
        n.id,
        n.ord,
        n.value,
        n.gone,
        n.rev as i64,
        n.at,
        r.dirty,
        text(&r.base)?,
        text(&r.sent)?
    ])?;
    Ok(())
}

/// Replace what a record holds, as an edit made here.
fn edit(db: &Connection, old: Option<Row>, mut now: Record) -> Result<()> {
    let Some(old) = old else {
        now.rev = 0;
        return write(db, &Row { now, dirty: 1, base: None, sent: None });
    };
    if old.now.same(&now) {
        return Ok(());
    }
    (now.rev, now.at) = (old.now.rev, old.now.at);
    // Never sent: there is nothing the server agreed on.
    let base = if old.dirty == 0 { Some(old.now) } else { old.base };
    write(db, &Row { now, dirty: old.dirty + 1, base, sent: old.sent })
}

/// Removed boxes keep their place, for what may still arrive in them. Pages
/// and sections can come back. Text and strokes are really gone.
fn removed(r: &Record) -> Record {
    let value = if matches!(r.kind, Kind::Unit | Kind::Stroke) { "null".into() } else { r.value.clone() };
    Record { gone: true, value, ..r.clone() }
}

/// Apply one change of an edit that may have started from an older state.
fn apply(db: &Connection, page: &str, c: records::Change) -> Result<()> {
    let old = row(db, page, c.kind, &c.id)?;
    let Some(cur) = old else {
        let Some(value) = c.value else { return Ok(()) };
        let ord = c.ord.unwrap_or_else(|| order::between(None, None));
        return edit(
            db,
            None,
            Record { page: page.into(), kind: c.kind, id: c.id, ord, value, gone: false, rev: 0, at: 0 },
        );
    };
    let ours = |from: &Record| match &c.value {
        None => removed(from),
        Some(v) => {
            Record { value: v.clone(), ord: c.ord.clone().unwrap_or(from.ord.clone()), gone: false, ..from.clone() }
        }
    };
    let agreed = match &c.was {
        _ if cur.now.gone => false,
        Some(w) => *w == cur.now.value || *w == records::tidy(c.kind, &cur.now.value)?,
        None => false,
    };
    if agreed || (cur.now.gone && c.was.is_none()) {
        let now = ours(&cur.now);
        return edit(db, Some(cur), now);
    }
    // It changed since the editor read it.
    let base = c.was.as_ref().map(|w| Record { value: w.clone(), gone: false, ..cur.now.clone() });
    let (keep, beside) = records::resolve(base.as_ref(), &ours(&cur.now), &cur.now)?;
    edit(db, Some(cur), keep)?;
    beside.map_or(Ok(()), |b| edit(db, None, b))
}

fn places(db: &Connection, page: &str, kind: Kind, one: Option<&str>) -> Result<HashMap<String, String>> {
    let only = if one.is_some() { " AND id=?3" } else { " AND ?3 IS NULL" };
    let mut st =
        db.prepare_cached(&format!("SELECT id,ord FROM records WHERE page=?1 AND kind=?2 AND gone=0{only}"))?;
    let r = st.query_map(params![page, kind as u8, one], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(r.collect::<rusqlite::Result<_>>()?)
}

/// A page from its records, up to a kind: without strokes it is quicker.
fn compose(db: &Connection, id: &str, upto: Kind) -> Result<Doc> {
    let title = row(db, id, Kind::Page, id)?.map(|r| r.now.read::<PageValue>()).transpose()?.unwrap_or_default().title;
    let mut st = db.prepare_cached(
        "SELECT kind,id,ord,value,gone FROM records WHERE page=?1 AND kind BETWEEN 2 AND ?2 AND (gone=0 OR kind=2)",
    )?;
    let r = st.query_map(params![id, upto as u8], |r| {
        Ok(Record {
            page: String::new(),
            kind: Kind::of(r.get(0)?),
            id: r.get(1)?,
            ord: r.get(2)?,
            value: r.get(3)?,
            gone: r.get(4)?,
            rev: 0,
            at: 0,
        })
    })?;
    records::compose(&title, r.collect::<rusqlite::Result<_>>()?)
}

/// The place after everything else that `parent` holds, by the rows in
/// `nodes` or `pages`.
fn last_place(db: &Connection, sql: &str, parent: &str) -> Result<String> {
    let last: Option<String> = db.prepare_cached(sql)?.query_row([parent], |r| r.get(0))?;
    Ok(order::between(last.as_deref(), None))
}
const LAST_PAGE: &str = "SELECT MAX(place) FROM pages WHERE section=?1 AND deleted=0";
const LAST_NODE: &str = "SELECT MAX(place) FROM nodes WHERE parent=?1 AND id LIKE 'own:%'";

/// Make the row in `pages` follow the record.
fn show_page(db: &Connection, id: &str) -> Result<()> {
    let Some(r) = row(db, id, Kind::Page, id)? else { return Ok(()) };
    let v: PageValue = r.now.read()?;
    db.prepare_cached(
        "INSERT INTO pages(id,section,title,level,place,created,deleted) VALUES(?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(id) DO UPDATE SET section=?2,title=?3,level=?4,place=?5,created=?6,deleted=?7",
    )?
    .execute(params![id, v.section, v.title, v.level, r.now.ord, v.created, r.now.gone])?;
    if r.now.gone {
        db.execute("DELETE FROM search WHERE rowid=(SELECT pk FROM pages WHERE id=?1)", [id])?;
    }
    Ok(())
}

fn stamp(db: &Connection, id: &str, at: i64) -> Result<()> {
    db.prepare_cached(
        "UPDATE pages SET edited_at=MAX(edited_at,?2),
         modified=strftime('%Y-%m-%dT%H:%M:%SZ',MAX(edited_at,?2),'unixepoch'),
         fetched=strftime('%Y-%m-%dT%H:%M:%SZ',MAX(edited_at,?2),'unixepoch') WHERE id=?1",
    )?
    .execute(params![id, at])?;
    Ok(())
}

/// Make the rows in `nodes` follow the records. A removed section is shown as
/// long as something in it is not removed: another device added that.
fn show_nodes(db: &Connection) -> Result<()> {
    let all: Vec<(String, String, String, bool)> = {
        let mut st = db.prepare_cached("SELECT id,ord,value,gone FROM records WHERE page='' AND kind=0")?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let mut nodes = HashMap::new();
    for (id, ord, v, gone) in all {
        nodes.insert(id, (serde_json::from_str::<NodeValue>(&v)?, ord, gone));
    }
    let mut show: HashSet<String> = HashSet::new();
    let used: Vec<String> = {
        let mut st = db.prepare_cached("SELECT DISTINCT section FROM pages WHERE id LIKE 'own:%' AND deleted=0")?;
        st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in nodes.iter().filter(|n| !n.1.2).map(|n| n.0).chain(&used) {
        let mut at = id.clone();
        while let Some(n) = nodes.get(&at) {
            if !show.insert(at) {
                break;
            }
            at = n.0.parent.clone();
        }
    }
    db.execute("DELETE FROM nodes WHERE id LIKE 'own:%'", [])?;
    for id in show {
        let (v, ord, _) = &nodes[&id];
        db.prepare_cached("INSERT INTO nodes(id,kind,parent,name,ord,place) VALUES(?1,?2,?3,?4,0,?5)")?
            .execute(params![id, v.kind() as i64, v.parent, v.name, ord])?;
    }
    Ok(())
}

fn page_record(id: &str, ord: String, v: &PageValue) -> Result<Record> {
    let value = records::json(v)?;
    Ok(Record { page: id.into(), kind: Kind::Page, id: id.into(), ord, value, gone: false, rev: 0, at: 0 })
}

impl Store {
    pub(super) fn own_page(&self, id: &str) -> Result<Option<Doc>> {
        let known = row(&self.db, id, Kind::Page, id)?.is_some_and(|r| !r.now.gone);
        known.then(|| compose(&self.db, id, Kind::Stroke)).transpose()
    }

    fn own_index(tx: &Transaction, id: &str) -> Result<()> {
        Self::index(tx, id, &compose(tx, id, Kind::Unit)?)
    }

    pub(super) fn save_own(&mut self, id: &str, prev: &Doc, doc: &Doc) -> Result<bool> {
        let tx = self.tx()?;
        let Some(mut page) = row(&tx, id, Kind::Page, id)? else { return Ok(false) };
        let changes = records::diff(prev, doc, |k, one| places(&tx, id, k, one))?;
        let retitled = prev.title != doc.title;
        if changes.is_empty() && !retitled {
            return Ok(true);
        }
        let back = page.now.gone;
        if retitled || back {
            // Deleted on another device while it was being written on: it stays.
            let mut now = page.now.clone();
            now.gone = false;
            if retitled {
                now.value = records::json(&PageValue { title: doc.title.clone(), ..now.read()? })?;
            }
            edit(&tx, Some(page.clone()), now.clone())?;
            page.now = now;
            show_page(&tx, id)?;
            if back {
                show_nodes(&tx)?;
            }
        }
        let text = retitled || back || changes.iter().any(|c| c.kind != Kind::Stroke);
        for c in changes {
            apply(&tx, id, c)?;
        }
        if text {
            Self::own_index(&tx, id)?;
        }
        stamp(&tx, id, now())?;
        tx.commit()?;
        Ok(true)
    }

    fn put_own(tx: &Transaction, id: &str, ord: String, v: &PageValue, d: &Doc) -> Result<()> {
        edit(tx, None, page_record(id, ord, v)?)?;
        show_page(tx, id)?;
        for c in records::diff(&Doc::default(), d, |_, _| Ok(HashMap::new()))? {
            apply(tx, id, c)?;
        }
        Self::own_index(tx, id)?;
        stamp(tx, id, now())
    }

    /// A new page at the end of one of our own sections.
    pub(super) fn create_own(&mut self, section: &str, d: &Doc) -> Result<String> {
        let id = fresh_id(OWN);
        let tx = self.tx()?;
        let created = tx.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ','now')", [], |r| r.get(0))?;
        let v = PageValue { title: d.title.clone(), section: section.into(), level: 0, created };
        Self::put_own(&tx, &id, last_place(&tx, LAST_PAGE, section)?, &v, d)?;
        show_nodes(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    /// A page from elsewhere, noting under `key` what it became, so that it is
    /// not taken over twice.
    #[cfg(feature = "desktop")]
    pub(crate) fn add_own_page(
        &mut self,
        section: &str,
        d: &Doc,
        level: u8,
        created: &str,
        key: &str,
    ) -> Result<String> {
        let id = fresh_id(OWN);
        let tx = self.tx()?;
        let v = PageValue { title: d.title.clone(), section: section.into(), level, created: created.into() };
        Self::put_own(&tx, &id, last_place(&tx, LAST_PAGE, section)?, &v, d)?;
        tx.execute("INSERT OR REPLACE INTO own_state VALUES(?1,?2)", [key, &id])?;
        show_nodes(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    /// Like `add_tree`, for our own notebooks: `local:` ids get their final
    /// form at once. Returns the new id of each node.
    pub fn add_own_tree(&mut self, nodes: &[Node], pages: &[NewPage]) -> Result<HashMap<String, String>> {
        let ids: HashMap<String, String> = nodes.iter().map(|n| (n.id.clone(), fresh_id(OWN))).collect();
        let of = |id: &str| ids.get(id).cloned().unwrap_or_else(|| id.to_string());
        let tx = self.tx()?;
        for n in nodes {
            Self::put_node(&tx, &of(&n.id), n.kind, &of(&n.parent), &n.name)?;
        }
        for p in pages {
            let section = of(&p.section);
            let ord = last_place(&tx, LAST_PAGE, &section)?;
            let v = PageValue { title: p.doc.title.clone(), section, level: p.level, created: p.created.clone() };
            Self::put_own(&tx, &fresh_id(OWN), ord, &v, &p.doc)?;
        }
        tx.commit()?;
        Ok(ids)
    }

    // ---- notebooks and sections ----

    fn put_node(tx: &Transaction, id: &str, kind: NodeKind, parent: &str, name: &str) -> Result<()> {
        let v = NodeValue { name: name.into(), what: kind as u8, parent: parent.into() };
        let ord = last_place(tx, LAST_NODE, parent)?;
        let value = records::json(&v)?;
        let r = Record { page: String::new(), kind: Kind::Node, id: id.into(), ord, value, gone: false, rev: 0, at: 0 };
        edit(tx, None, r)?;
        show_nodes(tx)
    }

    /// Make one of our own notebooks, or something in it.
    pub fn add_own_node(&mut self, kind: NodeKind, parent: &str, name: &str) -> Result<Node> {
        let id = fresh_id(OWN);
        let tx = self.tx()?;
        Self::put_node(&tx, &id, kind, parent, name)?;
        tx.commit()?;
        Ok(Node { id, kind, parent: parent.into(), name: name.into(), modified: String::new() })
    }

    fn change_node(&mut self, id: &str, f: impl FnOnce(&mut Record) -> Result<()>) -> Result<()> {
        let tx = self.tx()?;
        let Some(r) = row(&tx, "", Kind::Node, id)? else { return Ok(()) };
        let mut now = r.now.clone();
        f(&mut now)?;
        edit(&tx, Some(r), now)?;
        show_nodes(&tx)?;
        Ok(tx.commit()?)
    }

    pub fn rename_node(&mut self, id: &str, name: &str) -> Result<()> {
        self.change_node(id, |r| {
            r.value = records::json(&NodeValue { name: name.into(), ..r.read()? })?;
            Ok(())
        })
    }

    /// Swap with the one before or after it. Returns whether there is one.
    pub fn shift_node(&mut self, id: &str, up: bool) -> Result<bool> {
        let nodes = self.nodes()?;
        let Some(n) = nodes.iter().find(|n| n.id == id) else { return Ok(false) };
        let v: Vec<&str> =
            nodes.iter().filter(|o| o.parent == n.parent && is_own(&o.id)).map(|o| o.id.as_str()).collect();
        let Some(ord) = self.shifted("SELECT place FROM nodes WHERE id=?1", &v, id, up)? else { return Ok(false) };
        self.change_node(id, |r| {
            r.ord = ord;
            Ok(())
        })?;
        Ok(true)
    }

    /// The place one further up or down the list `v`.
    fn shifted(&self, sql: &str, v: &[&str], id: &str, up: bool) -> Result<Option<String>> {
        let Some(i) = v.iter().position(|o| *o == id) else { return Ok(None) };
        // Between these two, as positions in the list.
        let (a, b) = if up { (i.checked_sub(2), i.checked_sub(1)) } else { (Some(i + 1), Some(i + 2)) };
        if (up && i == 0) || (!up && i + 1 >= v.len()) {
            return Ok(None);
        }
        let place = |n: Option<usize>| -> Result<Option<String>> {
            let Some(id) = n.and_then(|n| v.get(n)) else { return Ok(None) };
            Ok(Some(self.db.prepare_cached(sql)?.query_row([id], |r| r.get(0))?))
        };
        Ok(Some(order::between(place(a)?.as_deref(), place(b)?.as_deref())))
    }

    /// Remove a notebook, group or section with everything in it. The pages
    /// stay under Deleted pages for a while.
    pub fn delete_node(&mut self, id: &str) -> Result<()> {
        let nodes = self.nodes()?;
        let mut all = vec![id.to_string()];
        let mut n = 0;
        while n < all.len() {
            let of = all[n].clone();
            all.extend(nodes.iter().filter(|c| c.parent == of).map(|c| c.id.clone()));
            n += 1;
        }
        let mut pages = vec![];
        for s in &all {
            pages.extend(self.pages(s)?.into_iter().map(|p| p.id));
        }
        for p in &pages {
            self.keep_deleted(p)?;
        }
        let tx = self.tx()?;
        for p in &pages {
            Self::remove_own(&tx, p)?;
        }
        for id in &all {
            if let Some(r) = row(&tx, "", Kind::Node, id)? {
                let now = removed(&r.now);
                edit(&tx, Some(r), now)?;
            }
        }
        show_nodes(&tx)?;
        Ok(tx.commit()?)
    }

    // ---- pages ----

    fn remove_own(tx: &Transaction, id: &str) -> Result<()> {
        let Some(r) = row(tx, id, Kind::Page, id)? else { return Ok(()) };
        let now = removed(&r.now);
        edit(tx, Some(r), now)?;
        show_page(tx, id)
    }

    pub(super) fn delete_own(&mut self, id: &str) -> Result<()> {
        self.keep_deleted(id)?;
        let tx = self.tx()?;
        Self::remove_own(&tx, id)?;
        show_nodes(&tx)?;
        Ok(tx.commit()?)
    }

    fn change_page(&mut self, id: &str, f: impl FnOnce(&Transaction, &mut Record) -> Result<()>) -> Result<()> {
        let tx = self.tx()?;
        let Some(r) = row(&tx, id, Kind::Page, id)? else { return Ok(()) };
        let mut now = r.now.clone();
        f(&tx, &mut now)?;
        edit(&tx, Some(r), now)?;
        show_page(&tx, id)?;
        show_nodes(&tx)?;
        Ok(tx.commit()?)
    }

    pub(super) fn move_own(&mut self, id: &str, section: &str) -> Result<()> {
        self.change_page(id, |tx, r| {
            r.ord = last_place(tx, LAST_PAGE, section)?;
            r.value = records::json(&PageValue { section: section.into(), level: 0, ..r.read()? })?;
            Ok(())
        })
    }

    /// Swap a page with its neighbour in the list. Returns whether it moved.
    pub fn shift_page(&mut self, id: &str, up: bool) -> Result<bool> {
        let Some(section) = self.section_of(id)?.filter(|_| is_own(id)) else { return Ok(false) };
        let pages = self.pages(&section)?;
        let v: Vec<&str> = pages.iter().map(|p| p.id.as_str()).collect();
        let Some(ord) = self.shifted("SELECT place FROM pages WHERE id=?1", &v, id, up)? else { return Ok(false) };
        self.change_page(id, |_, r| {
            r.ord = ord;
            Ok(())
        })?;
        Ok(true)
    }

    /// Make a page a subpage, or not.
    pub fn set_level(&mut self, id: &str, level: u8) -> Result<()> {
        self.change_page(id, |_, r| {
            r.value = records::json(&PageValue { level, ..r.read()? })?;
            Ok(())
        })
    }

    // ---- with the server ----

    pub fn own_state(&self, key: &str) -> Result<Option<String>> {
        let r = self.db.prepare_cached("SELECT value FROM own_state WHERE key=?1")?.query_row([key], |r| r.get(0));
        Ok(r.optional()?)
    }
    pub fn set_own_state(&self, key: &str, value: &str) -> Result<()> {
        self.db.prepare_cached("INSERT OR REPLACE INTO own_state VALUES(?1,?2)")?.execute([key, value])?;
        Ok(())
    }

    /// Forget everything whose key starts like this.
    #[cfg(feature = "desktop")]
    pub(crate) fn clear_own_state(&self, start: &str) -> Result<()> {
        self.db.execute("DELETE FROM own_state WHERE substr(key,1,length(?1))=?1", [start])?;
        Ok(())
    }

    /// How many changes the server does not have yet.
    pub fn own_waiting(&self) -> Result<u32> {
        Ok(self.db.prepare_cached("SELECT COUNT(*) FROM records WHERE dirty>0")?.query_row([], |r| r.get(0))?)
    }

    fn any_unread(db: &Connection) -> Result<bool> {
        // `;` comes right after `:`.
        Ok(db.prepare_cached("SELECT 1 FROM own_state WHERE key>='unread:' AND key<'unread;' LIMIT 1")?.exists([])?)
    }

    /// Whether the server has something that this version cannot read. Asked
    /// often, so it takes the same time however much that is.
    pub fn has_unread(&self) -> Result<bool> {
        Self::any_unread(&self.db)
    }

    /// `r` can be read, so an older state of it that could not is of no use.
    fn replace_unread(tx: &Transaction, r: &Record) -> Result<()> {
        let key = unread_key(r);
        let old: Option<String> = tx
            .prepare_cached("SELECT value FROM own_state WHERE key=?1")?
            .query_row([&key], |r| r.get(0))
            .optional()?;
        if let Some(old) = old
            && serde_json::from_str::<Record>(&old)?.rev <= r.rev
        {
            tx.execute("DELETE FROM own_state WHERE key=?1", [&key])?;
        }
        Ok(())
    }

    /// Take in what another build could not read, and this one can. Does
    /// nothing if `build` tried before: it would fail on the same again.
    pub fn read_again(&mut self, build: &str) -> Result<Touched> {
        if self.own_state(READ_BY)?.as_deref() == Some(build) {
            return Ok(Touched::default());
        }
        let all: Vec<String> = {
            let mut st = self.db.prepare("SELECT value FROM own_state WHERE key>='unread:' AND key<'unread;'")?;
            st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let mut all = all.iter().map(|v| Ok(serde_json::from_str(v)?)).collect::<Result<Vec<Record>>>()?;
        all.retain(Record::is_readable);
        let t = if all.is_empty() { Touched::default() } else { self.received(&all, None)? };
        // Last, so that it is tried again if this was interrupted.
        self.set_own_state(READ_BY, build)?;
        Ok(t)
    }

    /// Another server, or one that forgot things: it gets everything again.
    pub fn forget_server(&mut self) -> Result<()> {
        let tx = self.tx()?;
        tx.execute("UPDATE records SET rev=0,dirty=dirty+1,base=NULL,sent=NULL", [])?;
        tx.execute("DELETE FROM own_state WHERE key='cursor' OR (key>='unread:' AND key<'unread;')", [])?;
        Ok(tx.commit()?)
    }

    /// The next changes to send, each with the number it is based on. Asking
    /// again gives the same ones until `received` has heard of them, because
    /// they may have arrived although the answer got lost.
    pub fn outgoing(&mut self, most: usize, bytes: usize) -> Result<Vec<(Record, u64)>> {
        let tx = self.tx()?;
        let keys: Vec<(String, u8, String)> = {
            let mut st = tx.prepare_cached(
                // A page is removed after everything on it has arrived. What the
                // server has in a form we cannot read is not written over.
                "SELECT page,kind,id FROM records r WHERE dirty>0
                 AND NOT EXISTS(SELECT 1 FROM own_state WHERE key='unread:'||r.kind||':'||r.page||':'||r.id) AND NOT (kind=1 AND gone=1 AND EXISTS(
                   SELECT 1 FROM records o WHERE o.page=r.page AND o.kind>1 AND o.dirty>0)) ORDER BY pk LIMIT ?1",
            )?;
            st.query_map([most as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let (mut out, mut size) = (vec![], 0);
        for (page, kind, id) in keys {
            let Some(mut r) = row(&tx, &page, Kind::of(kind), &id)? else { continue };
            let send = r.sent.clone().unwrap_or_else(|| r.now.clone());
            size += send.value.len();
            if size > bytes && !out.is_empty() {
                break;
            }
            // Removing a page is about all that is on it.
            let base = match send.kind == Kind::Page && send.gone {
                true => tx
                    .prepare_cached("SELECT MAX(rev) FROM records WHERE page=?1")?
                    .query_row([&page], |r| r.get::<_, i64>(0))? as u64,
                false => r.now.rev,
            };
            if r.sent.is_none() {
                r.sent = Some(send.clone());
                write(&tx, &r)?;
            }
            out.push((send, base));
        }
        tx.commit()?;
        Ok(out)
    }

    /// Take in records as the server has them: changes from elsewhere, and
    /// our own that arrived. `cursor` is how far the server's list was read.
    pub fn received(&mut self, news: &[Record], cursor: Option<u64>) -> Result<Touched> {
        // Pages of OneNote are in the same tables. No server may touch those:
        // one marked as deleted would be deleted at Microsoft.
        let ours = news.iter().filter(|r| r.is_ours());
        // One that cannot be read must not hold up all that comes after it.
        let (news, unread): (Vec<&Record>, Vec<&Record>) = ours.partition(|r| r.is_readable());
        // Before two versions are merged, keep how it was here.
        let mut kept = HashSet::new();
        for r in news.iter().filter(|r| r.kind != Kind::Node) {
            let clash = row(&self.db, &r.page, r.kind, &r.id)?.is_some_and(|o| {
                o.dirty > 0 && r.rev > o.now.rev && !r.same(&o.now) && !o.sent.is_some_and(|s| r.same(&s))
            });
            if clash
                && kept.insert(r.page.clone())
                && let Some(d) = self.own_page(&r.page)?
            {
                self.keep_version(&r.page, &d, |_| None, true)?;
            }
        }
        let mut t = Touched { unread: !unread.is_empty(), ..Default::default() };
        // Pages whose text changed, and when.
        let (mut text, mut at): (HashSet<&str>, HashMap<&str, i64>) = Default::default();
        let tx = self.tx()?;
        for r in unread {
            tx.execute("INSERT OR REPLACE INTO own_state VALUES(?1,?2)", [unread_key(r), records::json(r)?])?;
        }
        let set_aside = Self::any_unread(&tx)?;
        for r in news {
            if set_aside {
                Self::replace_unread(&tx, r)?;
            }
            let old = row(&tx, &r.page, r.kind, &r.id)?;
            // An edit that was taken back gets the number the server had.
            let back = |o: &Row| r.rev == o.now.rev && o.sent.as_ref().is_some_and(|s| s.same(r));
            if old.as_ref().is_some_and(|o| r.rev <= o.now.rev && !back(o)) {
                continue;
            }
            let seen = old.as_ref().map(|o| o.now.clone());
            let mut beside = None;
            let new = match old {
                Some(o) if o.dirty > 0 => {
                    if o.sent.as_ref().is_some_and(|s| s.same(r)) {
                        // Ours, arrived. There may be newer edits already.
                        let done = o.now.same(r);
                        Row {
                            now: Record { rev: r.rev, at: r.at, ..o.now },
                            dirty: if done { 0 } else { o.dirty },
                            base: (!done).then(|| r.clone()),
                            sent: None,
                        }
                    } else {
                        let (now, extra) = records::resolve(o.base.as_ref(), &o.now, r)?;
                        beside = extra;
                        let now = Record { rev: r.rev, at: r.at, ..now };
                        let done = now.same(r);
                        Row {
                            now,
                            dirty: if done { 0 } else { o.dirty + 1 },
                            base: (!done).then(|| r.clone()),
                            sent: None,
                        }
                    }
                }
                _ => Row { now: r.clone(), dirty: 0, base: None, sent: None },
            };
            write(&tx, &new)?;
            if let Some(b) = &beside {
                edit(&tx, None, b.clone())?;
            }
            let changed = beside.is_some() || seen.as_ref().is_none_or(|s| !s.same(&new.now));
            if r.kind == Kind::Node {
                t.tree |= changed;
                continue;
            }
            let when = at.entry(&r.page).or_default();
            *when = r.at.max(*when);
            if !changed {
                continue;
            }
            if r.kind != Kind::Stroke {
                text.insert(&r.page);
            }
            t.pages.insert(r.page.clone());
            // A page removed on one side and changed on the other stays.
            if let Some(p) = row(&tx, &r.page, Kind::Page, &r.page)?.filter(|p| p.now.gone) {
                let changed_here = r.kind == Kind::Page
                    && tx
                        .prepare_cached("SELECT 1 FROM records WHERE page=?1 AND kind>1 AND dirty>0")?
                        .exists([&r.page])?;
                let changed_there = r.kind != Kind::Page && p.dirty > 0;
                if changed_here || changed_there {
                    let now = Record { gone: false, ..p.now.clone() };
                    edit(&tx, Some(p), now)?;
                    text.insert(&r.page);
                }
            }
        }
        for id in &t.pages {
            let was: Option<String> = tx
                .prepare_cached("SELECT section FROM pages WHERE id=?1 AND deleted=0")?
                .query_row([id], |r| r.get(0))
                .optional()?;
            show_page(&tx, id)?;
            let live: Option<String> = tx
                .prepare_cached("SELECT section FROM pages WHERE id=?1 AND deleted=0")?
                .query_row([id], |r| r.get(0))
                .optional()?;
            if live.is_some() && text.contains(id.as_str()) {
                Self::own_index(&tx, id)?;
            }
            if live != was {
                t.tree = true;
            }
            if text.contains(id.as_str()) {
                t.sections.extend(was.into_iter().chain(live));
            }
        }
        for (id, at) in at {
            stamp(&tx, id, at)?;
        }
        if t.tree {
            show_nodes(&tx)?;
        }
        if let Some(c) = cursor {
            tx.prepare_cached("INSERT OR REPLACE INTO own_state VALUES('cursor',?1)")?.execute([c.to_string()])?;
        }
        tx.commit()?;
        Ok(t)
    }

    /// The server refused to remove a page, because it changed there.
    pub fn undelete(&mut self, id: &str) -> Result<()> {
        self.change_page(id, |_, r| {
            r.gone = false;
            Ok(())
        })?;
        let tx = self.tx()?;
        tx.execute("UPDATE records SET sent=NULL WHERE page=?1 AND kind=1", [id])?;
        Self::own_index(&tx, id)?;
        Ok(tx.commit()?)
    }

    /// Names of the files that our own pages need.
    pub(super) fn own_files(&self) -> Result<HashSet<String>> {
        let mut st =
            self.db.prepare_cached("SELECT value FROM records WHERE kind=3 AND gone=0 AND instr(value,'opennote:')")?;
        let mut out = HashSet::new();
        for v in st.query_map([], |r| r.get::<_, String>(0))? {
            out.extend(files_in(&v?).map(String::from));
        }
        Ok(out)
    }
}

/// Names of the kept files that a record refers to.
pub fn files_in(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(LOCAL_FILE)
        .skip(1)
        .filter_map(|s| s.get(..64).filter(|n| n.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{demo, doc::Unit, ink::Stroke};

    struct Temp(Store, PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.1);
        }
    }
    fn temp(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("opennote-own-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Temp(Store::open(&dir.join("db")).unwrap(), dir)
    }
    fn line(id: &str, t: &str) -> Unit {
        let mut l = Line::default();
        l.push(t, Style::default());
        Unit { id: id.into(), body: Body::Text(l) }
    }
    fn stroke() -> Stroke {
        Stroke { id: fresh_id(""), ..demo::scribble(1, 1).remove(0) }
    }
    /// A notebook with one section and one page.
    fn start(s: &mut Store) -> (String, String, String) {
        let b = s.add_own_node(NodeKind::Notebook, "", "Book").unwrap();
        let sec = s.add_own_node(NodeKind::Section, &b.id, "Section").unwrap();
        let p = s.create_page(&sec.id, "First").unwrap();
        (b.id, sec.id, p)
    }
    /// As if a server took everything. Returns how much that was.
    fn send_all(s: &mut Store, rev: &mut u64) -> usize {
        let mut n = 0;
        loop {
            let v = s.outgoing(100, 1 << 20).unwrap();
            if v.is_empty() {
                return n;
            }
            n += v.len();
            let back: Vec<Record> = v
                .into_iter()
                .map(|(r, _)| {
                    *rev += 1;
                    Record { rev: *rev, at: 5, ..r }
                })
                .collect();
            s.received(&back, None).unwrap();
        }
    }

    #[test]
    fn a_page_is_saved_in_pieces() {
        let mut t = temp("pieces");
        let s = &mut t.0;
        let (_, sec, id) = start(s);
        assert!(is_own(&id) && s.can_ink(&id).unwrap() && s.pending().unwrap().is_empty());
        let mut rev = 0;
        assert_eq!(send_all(s, &mut rev), 5, "notebook, section, page, box, paragraph");
        let a = s.page(&id).unwrap().unwrap();
        assert_eq!(a.title, "First");
        let mut b = a.clone();
        b.ink.push(stroke());
        assert!(s.save_local(&id, &a, &b).unwrap());
        assert_eq!((s.own_waiting().unwrap(), s.page(&id).unwrap().unwrap()), (1, b.clone()));
        let mut c = b.clone();
        c.title = "Renamed".into();
        c.items[0].units.push(line("x", "searchable words"));
        s.save_local(&id, &b, &c).unwrap();
        assert_eq!(s.own_waiting().unwrap(), 3);
        assert_eq!(s.page(&id).unwrap().unwrap(), c);
        assert_eq!(s.search("searchable", "", 5).unwrap()[0].id, id);
        assert_eq!(s.pages(&sec).unwrap()[0].title, "Renamed");
        assert_eq!(send_all(s, &mut rev), 3);
        // An editor that has not seen the last change does not undo it.
        let mut stale = b.clone();
        stale.items[0].units[0] = line(&b.items[0].units[0].id, "typed");
        s.save_local(&id, &b, &stale).unwrap();
        let got = s.page(&id).unwrap().unwrap();
        assert_eq!((got.title.as_str(), got.plain().trim()), ("Renamed", "typed\n\nsearchable words"));
    }

    #[test]
    fn sections_and_pages_can_be_arranged() {
        let mut t = temp("arrange");
        let s = &mut t.0;
        let (book, sec, a) = start(s);
        let b = s.create_page(&sec, "Second").unwrap();
        let c = s.create_page(&sec, "Third").unwrap();
        let ids = |s: &Store, sec: &str| s.pages(sec).unwrap().into_iter().map(|p| p.id).collect::<Vec<_>>();
        assert!(s.shift_page(&c, true).unwrap());
        assert_eq!(ids(s, &sec), [a.clone(), c.clone(), b.clone()]);
        assert!(s.shift_page(&a, false).unwrap() && !s.shift_page(&c, true).unwrap());
        assert_eq!(ids(s, &sec), [c.clone(), a.clone(), b.clone()]);
        let other = s.add_own_node(NodeKind::Section, &book, "Other").unwrap().id;
        assert!(s.shift_node(&other, true).unwrap() && !s.shift_node(&other, true).unwrap());
        s.rename_node(&other, "Name").unwrap();
        let names: Vec<_> = s.nodes().unwrap().into_iter().map(|n| n.name).collect();
        assert_eq!(names.len(), 3);
        assert!(names.iter().position(|n| n == "Name") < names.iter().position(|n| n == "Section"));
        assert_eq!(s.move_page(&a, &other).unwrap(), Some(a.clone()));
        assert_eq!((ids(s, &sec), ids(s, &other)), (vec![c, b], vec![a.clone()]));
        assert_eq!(s.move_page(&a, "from-onenote").unwrap(), None);
        let mut d = s.page(&a).unwrap().unwrap();
        let was = d.clone();
        d.items[0].units[0] = line(&d.items[0].units[0].id.clone(), "worth keeping");
        s.save_local(&a, &was, &d).unwrap();
        s.delete_node(&book).unwrap();
        assert!(s.nodes().unwrap().is_empty() && s.page(&a).unwrap().is_none());
        assert_eq!(s.search("deleted:", "", 9).unwrap().len(), 1);
        assert!(s.search("worth", "", 9).unwrap().is_empty());
    }

    #[test]
    fn onenote_and_own_notebooks_leave_each_other_alone() {
        let mut t = temp("apart");
        let s = &mut t.0;
        demo::seed(s).unwrap();
        let (_, sec, id) = start(s);
        let file = s.keep_file(b"picture").unwrap();
        let d = s.page(&id).unwrap().unwrap();
        let mut e = d.clone();
        let v = View::Image { src: file.clone(), w: 1.0, h: 1.0, alt: String::new() };
        e.items[0].units.push(Unit { id: "pic".into(), body: Body::Opaque(v) });
        s.save_local(&id, &d, &e).unwrap();
        let gone = s.create_page(&sec, "gone").unwrap();
        s.delete_page(&gone).unwrap();
        let theirs = s.keep_file(b"of a onenote page").unwrap();
        assert!(s.pending().unwrap().iter().all(|p| !is_own(&p.id)));
        assert_eq!(s.pending_count().unwrap(), 0);
        assert!(s.stale_sections(-9).unwrap().iter().all(|n| !is_own(&n.0)));
        assert!(s.stale_pages(99).unwrap().iter().all(|n| !is_own(n)));
        assert_eq!(s.waiting_node().unwrap(), None);
        // The account has nothing left, and then it is signed out.
        s.set_nodes(&[]).unwrap();
        s.set_pages(&sec, "", &[]).unwrap();
        assert_eq!((s.nodes().unwrap().len(), s.page(&id).unwrap().unwrap()), (2, e.clone()));
        assert_eq!(s.pages(&sec).unwrap().len(), 1);
        s.wipe().unwrap();
        assert_eq!((s.nodes().unwrap().len(), s.page(&id).unwrap().unwrap()), (2, e));
        assert!(s.local_file(&file).unwrap().exists() && !s.local_file(&theirs).unwrap().exists());
        assert_eq!(s.search("First", "", 9).unwrap().len(), 1);
    }

    #[test]
    fn an_answer_may_get_lost() {
        let mut t = temp("lost");
        let s = &mut t.0;
        let (_, _, id) = start(s);
        let mut rev = 0;
        send_all(s, &mut rev);
        let a = s.page(&id).unwrap().unwrap();
        let mut b = a.clone();
        b.items[0].units[0] = line(&a.items[0].units[0].id, "one");
        s.save_local(&id, &a, &b).unwrap();
        let sent = s.outgoing(9, 9999).unwrap().remove(0);
        // Typing goes on, and the change comes back from the server's list.
        let mut c = b.clone();
        c.items[0].units[0] = line(&a.items[0].units[0].id, "one two");
        s.save_local(&id, &b, &c).unwrap();
        assert_eq!(s.outgoing(9, 9999).unwrap(), vec![sent.clone()], "the same again, until it is known to be there");
        s.received(&[Record { rev: 99, ..sent.0 }], Some(99)).unwrap();
        assert_eq!(s.page(&id).unwrap().unwrap(), c, "no second copy of our own text");
        let next = s.outgoing(9, 9999).unwrap().remove(0);
        assert!(next.0.value.contains("one two") && next.1 == 99);
        s.received(&[Record { rev: 100, ..next.0 }], None).unwrap();
        assert_eq!((s.own_waiting().unwrap(), s.own_state("cursor").unwrap().as_deref()), (0, Some("99")));
    }

    #[test]
    fn an_edit_that_was_taken_back_is_done() {
        let mut t = temp("back");
        let s = &mut t.0;
        let (_, _, id) = start(s);
        send_all(s, &mut 0);
        let a = s.page(&id).unwrap().unwrap();
        let mut b = a.clone();
        b.title = "Other".into();
        s.save_local(&id, &a, &b).unwrap();
        s.save_local(&id, &b, &a).unwrap();
        // The server has this already, and answers with the old number.
        let (r, base) = s.outgoing(9, 9999).unwrap().remove(0);
        s.received(&[Record { rev: base, ..r }], None).unwrap();
        assert_eq!(s.own_waiting().unwrap(), 0);
    }

    #[test]
    fn changed_there_and_removed_here() {
        let mut t = temp("revive");
        let s = &mut t.0;
        let (_, sec, id) = start(s);
        let mut rev = 0;
        send_all(s, &mut rev);
        let page = row(&s.db, &id, Kind::Page, &id).unwrap().unwrap().now;
        // Removed there, while something here was not sent yet.
        let a = s.page(&id).unwrap().unwrap();
        let mut b = a.clone();
        b.ink.push(stroke());
        s.save_local(&id, &a, &b).unwrap();
        s.received(&[Record { rev: 50, gone: true, ..page.clone() }], None).unwrap();
        assert_eq!((s.page(&id).unwrap().unwrap(), s.pages(&sec).unwrap().len()), (b.clone(), 1));
        send_all(s, &mut rev);
        // Removed there, and nothing new here.
        let t = s.received(&[Record { rev: 60, gone: true, ..page }], None).unwrap();
        assert!(t.sections.contains(&sec) && t.pages.contains(&id) && s.page(&id).unwrap().is_none());
        // Unless it was open, and is written on just then.
        let mut c = b.clone();
        c.ink.push(stroke());
        assert!(s.save_local(&id, &b, &c).unwrap());
        assert_eq!(s.page(&id).unwrap().unwrap(), c);
    }

    #[test]
    fn a_server_cannot_touch_pages_of_onenote() {
        let mut t = temp("foreign");
        let s = &mut t.0;
        demo::seed(s).unwrap();
        let (_, sec, id) = start(s);
        send_all(s, &mut 0);
        let own = row(&s.db, &id, Kind::Page, &id).unwrap().unwrap().now;
        let node = row(&s.db, "", Kind::Node, &sec).unwrap().unwrap().now;
        let nodes = s.nodes().unwrap();
        let theirs = nodes.iter().find(|n| n.kind == NodeKind::Section && !is_own(&n.id)).unwrap().id.clone();
        let pages = s.pages(&theirs).unwrap();
        let page = pages[0].id.clone();
        let unit = Record { page: page.clone(), kind: Kind::Unit, id: "u".into(), ..own.clone() };
        let news = [
            Record { page: page.clone(), id: page, gone: true, rev: 50, ..own.clone() },
            Record { page: "unknown".into(), id: "unknown".into(), gone: true, rev: 51, ..own.clone() },
            Record { id: "own:other".into(), rev: 52, ..own.clone() },
            Record { rev: 53, ..unit },
            Record { id: theirs.clone(), rev: 54, ..node.clone() },
            Record { id: "own:new".into(), rev: 55, ..node },
        ];
        s.received(&news, Some(55)).unwrap();
        assert_eq!(s.pages(&theirs).unwrap(), pages);
        assert_eq!(s.pending_count().unwrap(), 0, "nothing to delete at Microsoft");
        assert_eq!(s.nodes().unwrap().len(), nodes.len() + 1, "what comes after them arrives");
        assert_eq!(s.own_state("cursor").unwrap().as_deref(), Some("55"));
        s.add_own_node(NodeKind::Notebook, "", "Another").unwrap();
    }

    #[test]
    fn what_cannot_be_read_is_kept_for_later() {
        let mut t = temp("unread");
        let s = &mut t.0;
        let (_, sec, id) = start(s);
        send_all(s, &mut 0);
        let page = row(&s.db, &id, Kind::Page, &id).unwrap().unwrap().now;
        let odd = |id: &str, rev: u64, value: &str| {
            let (page, id) = (id.to_string(), id.to_string());
            Record { page, id, rev, value: value.into(), ..page_like(&sec) }
        };
        let good = page.value.replace("First", "Good");
        let news = [odd("own:x", 20, "null"), odd("own:y", 21, r#"{"title":7}"#), odd("own:z", 22, &good)];
        let t = s.received(&news, Some(22)).unwrap();
        assert!(t.unread && unread(s) == 2);
        assert_eq!(s.pages(&sec).unwrap().len(), 2, "the good one is there");
        assert_eq!(s.own_state("cursor").unwrap().as_deref(), Some("22"));
        // A newer state that can be read takes its place.
        s.received(&[odd("own:x", 23, &good)], Some(23)).unwrap();
        assert_eq!((unread(s), s.pages(&sec).unwrap().len()), (1, 3));
        // Nothing changes until there is a version that understands it.
        assert_eq!(s.read_again("one").unwrap(), Touched::default());
        let understood = records::json(&odd("own:y", 21, &good)).unwrap();
        s.set_own_state("unread:1:own:y:own:y", &understood).unwrap();
        assert_eq!(s.read_again("one").unwrap(), Touched::default(), "the same build does not try twice");
        assert_eq!(unread(s), 1);
        assert!(s.read_again("two").unwrap().pages.contains("own:y"));
        assert_eq!((unread(s), s.pages(&sec).unwrap().len()), (0, 4));
        // Too large for our numbers, and a removed one with content.
        let item = Record { kind: Kind::Item, id: "i".into(), page: id.clone(), rev: 30, ..page };
        let far = Record { value: r#"{"x":1e39,"y":0,"w":0,"outline":true}"#.into(), ..item.clone() };
        let full = Record { kind: Kind::Unit, gone: true, value: "{}".into(), rev: 31, ..item };
        s.received(&[far, full], Some(31)).unwrap();
        assert_eq!(unread(s), 2);
        s.received(&[Record { ord: "400000000".into(), ..odd("own:w", 32, &good) }], Some(32)).unwrap();
        assert_eq!((unread(s), s.pages(&sec).unwrap().len()), (3, 4), "a place without room before it");
        assert!(s.page(&id).unwrap().is_some());
        s.forget_server().unwrap();
        assert_eq!(unread(s), 0, "everything is read again");
    }
    fn unread(s: &Store) -> i64 {
        let n = s.db.query_row("SELECT COUNT(*) FROM own_state WHERE key LIKE 'unread:%'", [], |r| r.get(0)).unwrap();
        assert_eq!(s.has_unread().unwrap(), n > 0);
        n
    }
    fn page_like(section: &str) -> Record {
        let v = PageValue { section: section.into(), ..Default::default() };
        page_record("own:", order::between(None, None), &v).unwrap()
    }
}
