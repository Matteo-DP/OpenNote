//! Pages of OneNote that were replaced by a new version, and stay there for a
//! while: their history in OneNote belongs to the page itself, so it is lost
//! when the page is.
//!
//! Such a page is an ordinary row of `pages`, and has one here too. It is left
//! out of lists, search and downloads, and cannot be edited.
#![cfg_attr(not(feature = "desktop"), allow(dead_code))]
use super::{
    past::{pack, unpack},
    *,
};

/// How long they stay at Microsoft.
pub const KEPT_DAYS: i64 = 30;
/// Name of the section for copies, if they do not stay where they were.
pub const REPLACED: &str = "Replaced";
/// Start of the keys in `own_state` of sections we made for copies.
const SECTION: &str = "replaced:";

/// It still has its own title.
pub(crate) const TO_NAME: i64 = 0;
/// Its new title was sent. Its date is not known before that shows.
pub(crate) const NAMED: i64 = 1;
/// We know how it is. If that changes, someone else uses the page.
const SETTLED: i64 = 2;
/// A copy that is on its way.
const COPY: i64 = 3;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS kept(
  id TEXT PRIMARY KEY, lineage INTEGER NOT NULL, section TEXT NOT NULL, title TEXT NOT NULL,
  day TEXT NOT NULL, at INTEGER NOT NULL, state INTEGER NOT NULL, stamp TEXT NOT NULL DEFAULT '',
  -- doc: how it is there, compressed. Without it the page is never deleted.
  doc BLOB, retry_at INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
";

pub(crate) struct Kept {
    pub id: String,
    /// The section it was in, to which it can be restored.
    pub section: String,
    pub title: String,
    pub day: String,
    pub at: i64,
    pub state: i64,
    pub stamp: String,
    pub doc: Option<Doc>,
}

impl Kept {
    /// The title it has at Microsoft from now on.
    pub fn name(&self) -> String {
        format!("{} (replaced {})", self.title, self.day).trim().into()
    }
}

impl Store {
    pub fn is_kept(&self, id: &str) -> Result<bool> {
        Ok(self.db.prepare_cached("SELECT 1 FROM kept WHERE id=?1")?.exists([id])?)
    }

    /// When a replaced page is deleted at Microsoft, in seconds since 1970.
    pub fn kept_until(&self, id: &str) -> Result<Option<i64>> {
        let at: Option<i64> =
            self.db.prepare_cached("SELECT at FROM kept WHERE id=?1")?.query_row([id], |r| r.get(0)).optional()?;
        Ok(at.map(|t| t + KEPT_DAYS * 24 * 3600))
    }

    /// Whether a version of this page was kept today already.
    pub(crate) fn kept_today(&self, page: &str) -> Result<bool> {
        let sql = "SELECT 1 FROM kept WHERE lineage=(SELECT pk FROM pages WHERE id=?1) AND day=date('now','localtime')";
        Ok(self.db.prepare_cached(sql)?.exists([page])?)
    }

    /// How many older versions of this page are still in OneNote.
    pub fn kept_of(&self, page: &str) -> Result<u32> {
        let sql = "SELECT COUNT(*) FROM kept WHERE lineage=(SELECT pk FROM pages WHERE id=?1)";
        Ok(self.db.prepare_cached(sql)?.query_row([page], |r| r.get(0))?)
    }

    /// Whether another page than `page` waits to replace `old`.
    pub(crate) fn replaced_by_other(&self, old: &str, page: &str) -> Result<bool> {
        Ok(self.db.prepare_cached("SELECT 1 FROM pages WHERE supersedes=?1 AND id<>?2")?.exists([old, page])?)
    }

    fn row(
        tx: &Transaction,
        id: &str,
        page: &str,
        section: &str,
        title: &str,
        state: i64,
        doc: Option<&Doc>,
    ) -> Result<Kept> {
        tx.execute(
            "INSERT OR REPLACE INTO kept(id,lineage,section,title,day,at,state,doc)
             SELECT ?1,pk,?3,?4,date('now','localtime'),?5,?6,?7 FROM pages WHERE id=?2",
            params![id, page, section, title, now(), state, doc.map(pack).transpose()?],
        )?;
        let day = tx.query_row("SELECT day FROM kept WHERE id=?1", [id], |r| r.get(0))?;
        let (id, section, title) = (id.into(), section.into(), title.into());
        Ok(Kept { id, section, title, day, at: now(), state, stamp: String::new(), doc: doc.cloned() })
    }

    /// Keep `old`, which `page` replaces, where it is. From here on nothing
    /// waits to delete it. `html` is its content.
    pub(crate) fn keep_in_place(&mut self, page: &str, old: &str, stamp: &str, html: &str) -> Result<()> {
        let doc = html::parse(html);
        let section = self.section_of(old)?.or(self.section_of(page)?).unwrap_or_default();
        let tx = self.tx()?;
        let k = Self::row(&tx, old, page, &section, &doc.title, TO_NAME, Some(&doc))?;
        tx.execute(
            "INSERT INTO pages(id,section,title,ord,modified,fetched,base,created)
             SELECT ?1,?2,?3,ord,?4,?4,?5,created FROM pages WHERE id=?6
             ON CONFLICT(id) DO UPDATE SET title=?3,owned=''",
            params![old, section, k.name(), stamp, html, page],
        )?;
        tx.execute("UPDATE pages SET supersedes='',replaced_at='' WHERE id=?1", [page])?;
        Ok(tx.commit()?)
    }

    /// Keep a copy of `old`, whose content is `html`, in another section. Once it
    /// is complete there it replaces `old`, instead of `page`.
    pub(crate) fn keep_copy(&mut self, page: &str, old: &str, stamp: &str, to: &str, html: &str) -> Result<()> {
        let d = html::parse(html);
        let section = self.section_of(old)?.or(self.section_of(page)?).unwrap_or_default();
        let id = local_id()?;
        let tx = self.tx()?;
        let k = Self::row(&tx, &id, page, &section, &d.title, COPY, None)?;
        let d = Doc { title: k.name(), has_hidden: false, ..d };
        tx.execute(
            "INSERT INTO pages(id,section,title,ord,local,created,supersedes,replaced_at,seen)
             SELECT ?1,?2,?3,(SELECT COALESCE(MAX(ord),0)+1 FROM pages WHERE section=?2),?4,created,?5,?6,?8
             FROM pages WHERE id=?7",
            params![id, to, d.title, json(&d)?, old, stamp, page, html],
        )?;
        tx.execute("UPDATE pages SET supersedes='',replaced_at='' WHERE id=?1", [page])?;
        Ok(tx.commit()?)
    }

    /// Those with a title to send or to wait for.
    pub(crate) fn kept_to_name(&self) -> Result<Vec<Kept>> {
        self.kept("state IN (0,1) AND retry_at<=?1", now())
    }
    pub(crate) fn kept_over(&self) -> Result<Vec<Kept>> {
        self.kept("state=2 AND at<?1", now() - KEPT_DAYS * 24 * 3600)
    }
    fn kept(&self, which: &str, time: i64) -> Result<Vec<Kept>> {
        let mut st = self.db.prepare_cached(&format!(
            "SELECT id,section,title,day,at,state,stamp,doc FROM kept WHERE {which} ORDER BY at,id LIMIT 20"
        ))?;
        let rows = st.query_map([time], |r| {
            let k = Kept {
                id: r.get(0)?,
                section: r.get(1)?,
                title: r.get(2)?,
                day: r.get(3)?,
                at: r.get(4)?,
                state: r.get(5)?,
                stamp: r.get(6)?,
                doc: None,
            };
            // Text is from before this was compressed: as good as nothing.
            Ok((k, r.get_ref(7)?.as_blob().ok().map(<[u8]>::to_vec)))
        })?;
        rows.map(|r| {
            let (k, d) = r?;
            Ok(Kept { doc: d.map(|d| unpack(&d)).transpose()?, ..k })
        })
        .collect()
    }

    pub(crate) fn kept_state(&self, id: &str, state: i64, wait: i64) -> Result<()> {
        self.db.execute("UPDATE kept SET state=?2,retry_at=?3 WHERE id=?1", params![id, state, now() + wait])?;
        Ok(())
    }

    /// It is as it should be at Microsoft: `d`, with this date.
    pub(crate) fn settle_kept(&self, id: &str, stamp: &str, d: &Doc) -> Result<()> {
        let sql = "UPDATE kept SET state=?2,stamp=?3,doc=?4 WHERE id=?1";
        self.db.execute(sql, params![id, SETTLED, stamp, pack(d)?])?;
        Ok(())
    }

    /// Someone else uses it: it is a page like any other from now on.
    pub(crate) fn release_kept(&self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM kept WHERE id=?1", [id])?;
        // Searchable again.
        if let Some(d) = self.page(id)? {
            let tx = self.db.unchecked_transaction()?;
            Self::index(&tx, id, &d)?;
            tx.commit()?;
        }
        Ok(())
    }

    // ---- the section for copies ----

    /// The notebook that a section is in.
    pub(crate) fn notebook_of(&self, section: &str) -> Result<Option<Node>> {
        let nodes = self.nodes()?;
        let mut at = nodes.iter().find(|n| n.id == section);
        // As many steps as there are nodes: a circle must not hang this.
        for _ in 0..nodes.len() {
            match at {
                Some(n) if !n.parent.is_empty() => at = nodes.iter().find(|m| m.id == n.parent),
                _ => break,
            }
        }
        Ok(at.filter(|n| n.kind == NodeKind::Notebook).cloned())
    }

    pub(crate) fn mark_replaced_section(&self, id: &str) -> Result<()> {
        self.set_own_state(&format!("{SECTION}{id}"), "1")
    }

    /// Sections with nothing but replaced pages.
    pub fn replaced_sections(&self) -> Result<Vec<String>> {
        let mut st = self.db.prepare_cached(
            "SELECT substr(key,?2) FROM own_state WHERE key LIKE ?1||'%' AND NOT EXISTS(
               SELECT 1 FROM pages WHERE section=substr(key,?2) AND id NOT IN (SELECT id FROM kept))",
        )?;
        let r = st.query_map(params![SECTION, SECTION.len() as i64 + 1], |r| r.get(0))?;
        Ok(r.collect::<rusqlite::Result<_>>()?)
    }

    // ---- for the interface ----

    /// The pages of a section including the replaced ones, and whether they
    /// are that.
    pub fn pages_and_kept(&self, section: &str) -> Result<Vec<(PageMeta, bool)>> {
        let mut all: Vec<_> = self.pages(section)?.into_iter().map(|p| (p, false)).collect();
        let mut st = self.db.prepare_cached(
            "SELECT p.id,p.title,p.modified,p.created FROM pages p JOIN kept k ON k.id=p.id
             WHERE p.section=?1 AND p.deleted=0 ORDER BY k.at DESC,k.id",
        )?;
        let kept = st.query_map([section], |r| {
            let (id, title, modified, created) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            Ok((PageMeta { id, title, modified, created, ..PageMeta::default() }, true))
        })?;
        for k in kept {
            all.push(k?);
        }
        Ok(all)
    }

    /// A new page with the content of a replaced one, in the section it came
    /// from, or in `section` if that is gone.
    pub(super) fn restore_kept(&mut self, id: &str, section: &str) -> Result<Option<String>> {
        let r: Option<(String, String)> = self
            .db
            .prepare_cached("SELECT section,title FROM kept WHERE id=?1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let (Some((from, title)), Some(mut d)) = (r, self.page(id)?) else { return Ok(None) };
        d.title = format!("{title} (restored)").trim().into();
        let there = self.nodes()?.iter().any(|n| n.id == from);
        Ok(Some(self.add_copy(if there { &from } else { section }, d)?))
    }
}
