//! What pages were: earlier versions, and deleted pages. Kept only on this
//! computer. The service has no such thing for other apps.
use super::*;
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use std::io::{Read, Write};

/// Ids of kept states start with this, so they open like any other page.
pub const PAST: &str = "past:";
/// Seconds between two versions of a page that is being worked on.
const APART: i64 = 10 * 60;
const VERSIONS: i64 = 30;
const DAYS: i64 = 60;
/// In the column `deleted`: 0 is a version, 1 a deleted page, 2 a template, and
/// this a page of OneNote with edits that could not be sent any more.
const UNSENT: i64 = 3;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS past(
  pk INTEGER PRIMARY KEY, page INTEGER NOT NULL, section TEXT NOT NULL, title TEXT NOT NULL,
  at INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0, files TEXT NOT NULL, doc BLOB NOT NULL);
CREATE INDEX IF NOT EXISTS past_page ON past(page, at);
";

/// A kept state of a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Past {
    pub section: String,
    pub at: i64,
    /// Deleted, or not sent when its place went away.
    pub deleted: bool,
    /// It was never sent to OneNote.
    pub unsent: bool,
}

pub(super) fn pack(d: &Doc) -> Result<Vec<u8>> {
    let mut e = DeflateEncoder::new(vec![], Compression::fast());
    e.write_all(json(d)?.as_bytes())?;
    Ok(e.finish()?)
}
pub(super) fn unpack(b: &[u8]) -> Result<Doc> {
    let mut s = String::new();
    DeflateDecoder::new(b).read_to_string(&mut s)?;
    Ok(serde_json::from_str(&s)?)
}

impl Store {
    fn pk(&self, id: &str) -> Result<Option<i64>> {
        Ok(self.db.prepare_cached("SELECT pk FROM pages WHERE id=?1")?.query_row([id], |r| r.get(0)).optional()?)
    }

    /// Keep pictures and files that `find` has on this computer, because the
    /// originals go away with their page.
    pub(crate) fn keep_attachments(&self, d: &mut Doc, find: impl Fn(&str) -> Option<PathBuf>) {
        d.map_attachments(|a| {
            if a.starts_with(LOCAL_FILE) {
                return None;
            }
            self.keep_file(&std::fs::read(find(a)?).ok()?).ok()
        });
    }

    /// Remember a state of a page before it changes. Does nothing if one was
    /// kept in the last minutes, unless `now` is set, or if nothing changed.
    pub fn keep_version(&self, id: &str, d: &Doc, find: impl Fn(&str) -> Option<PathBuf>, always: bool) -> Result<()> {
        let Some(pk) = self.pk(id)? else { return Ok(()) };
        let last: Option<(i64, Vec<u8>)> = self
            .db
            .prepare_cached("SELECT at,doc FROM past WHERE page=?1 ORDER BY at DESC,pk DESC LIMIT 1")?
            .query_row([pk], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let empty = d.plain().trim().is_empty() && d.ink.is_empty() && d.attachments().is_empty();
        if empty || last.as_ref().is_some_and(|l| !always && now() - l.0 < APART) {
            return Ok(());
        }
        if let Some(l) = &last
            && unpack(&l.1).is_ok_and(|l| l.same(d))
        {
            return Ok(());
        }
        let mut d = d.clone();
        self.keep_attachments(&mut d, find);
        self.add_past(pk, &self.section_of(id)?.unwrap_or_default(), &d, false)?;
        self.db.execute(
            "DELETE FROM past WHERE page=?1 AND deleted=0 AND pk NOT IN
             (SELECT pk FROM past WHERE page=?1 ORDER BY at DESC,pk DESC LIMIT ?2)",
            [pk, VERSIONS],
        )?;
        Ok(())
    }

    fn add_past(&self, pk: i64, section: &str, d: &Doc, deleted: bool) -> Result<()> {
        self.db
            .prepare_cached("INSERT INTO past(page,section,title,at,deleted,files,doc) VALUES(?1,?2,?3,?4,?5,?6,?7)")?
            .execute(params![pk, section, d.title, now(), deleted, d.attachments().join(" "), pack(d)?])?;
        self.db.execute("DELETE FROM past WHERE at<?1 AND deleted<>2", [now() - DAYS * 24 * 3600])?;
        Ok(())
    }

    /// Keep a page that is about to be deleted.
    pub(super) fn keep_deleted(&self, id: &str) -> Result<()> {
        let (Some(pk), Some(d)) = (self.pk(id)?, self.page(id)?) else { return Ok(()) };
        if d.plain().trim().is_empty() && d.ink.is_empty() && d.attachments().is_empty() {
            return Ok(());
        }
        self.add_past(pk, &self.section_of(id)?.unwrap_or_default(), &d, true)
    }

    /// Pictures of a deleted page that still have to be fetched, before the
    /// service forgets them.
    pub fn deleted_attachments(&self, id: &str) -> Result<Vec<String>> {
        let Some((_, d)) = self.deleted_copy(id)? else { return Ok(vec![]) };
        Ok(d.attachments().into_iter().filter(|a| !a.starts_with(LOCAL_FILE)).map(String::from).collect())
    }

    fn deleted_copy(&self, id: &str) -> Result<Option<(i64, Doc)>> {
        let Some(pk) = self.pk(id)? else { return Ok(None) };
        let r: Option<(i64, Vec<u8>)> = self
            .db
            .prepare_cached("SELECT pk,doc FROM past WHERE page=?1 AND deleted=1 ORDER BY pk DESC LIMIT 1")?
            .query_row([pk], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        r.map(|(k, b)| Ok((k, unpack(&b)?))).transpose()
    }

    pub fn keep_deleted_attachments(&self, id: &str, find: impl Fn(&str) -> Option<PathBuf>) -> Result<()> {
        let Some((k, mut d)) = self.deleted_copy(id)? else { return Ok(()) };
        self.keep_attachments(&mut d, find);
        self.db
            .execute("UPDATE past SET doc=?2,files=?3 WHERE pk=?1", params![k, pack(&d)?, d.attachments().join(" ")])?;
        Ok(())
    }

    // ---- what was not sent ----

    /// Pages of OneNote with edits that the service does not have yet, or not
    /// for certain.
    pub fn unsent(&self) -> Result<Vec<String>> {
        let mut st = self.db.prepare_cached(
            "SELECT id FROM pages WHERE (local IS NOT NULL OR pushed IS NOT NULL) AND deleted=0 AND id NOT LIKE 'own:%'
             ORDER BY pk",
        )?;
        let r = st.query_map([], |r| r.get(0))?;
        Ok(r.collect::<rusqlite::Result<_>>()?)
    }

    /// Keep those among the deleted pages, all or none. Returns how many.
    pub fn keep_unsent(&mut self, find: impl Fn(&str) -> Option<PathBuf>) -> Result<usize> {
        let mut rows = vec![];
        for id in self.unsent()? {
            let Some(mut d) = self.page(&id)? else { continue };
            if d.plain().trim().is_empty() && d.ink.is_empty() && d.attachments().is_empty() {
                continue;
            }
            self.keep_attachments(&mut d, &find);
            // What is here has to be kept, or its only copy could go.
            if let Some(a) = d.attachments().into_iter().find(|a| find(a).is_some()) {
                return Err(crate::Error::Other(format!("a picture or file of “{}” cannot be kept: {a}", d.title)));
            }
            rows.push((self.section_of(&id)?.unwrap_or_default(), d));
        }
        let tx = self.tx()?;
        for (section, d) in &rows {
            // Page 0: the numbers of these pages are given to others later.
            tx.prepare_cached("INSERT INTO past(page,section,title,at,deleted,files,doc) VALUES(0,?1,?2,?3,?4,?5,?6)")?
                .execute(params![section, d.title, now(), UNSENT, d.attachments().join(" "), pack(d)?])?;
        }
        tx.commit()?;
        Ok(rows.len())
    }

    // ---- the user's own templates ----

    /// Keep a page to start others from, under its title.
    pub fn keep_template(&self, d: &Doc, find: impl Fn(&str) -> Option<PathBuf>) -> Result<()> {
        let mut d = d.clone();
        self.keep_attachments(&mut d, find);
        self.db.execute("DELETE FROM past WHERE deleted=2 AND title=?1", [&d.title])?;
        self.db.execute(
            "INSERT INTO past(page,section,title,at,deleted,files,doc) VALUES(0,'',?1,?2,2,?3,?4)",
            params![d.title, now(), d.attachments().join(" "), pack(&d)?],
        )?;
        Ok(())
    }
    /// Ids and names of kept templates.
    pub fn templates(&self) -> Result<Vec<(String, String)>> {
        let mut st = self.db.prepare_cached("SELECT pk,title FROM past WHERE deleted=2 ORDER BY title")?;
        let r = st.query_map([], |r| Ok((format!("{PAST}{}", r.get::<_, i64>(0)?), r.get(1)?)))?;
        Ok(r.collect::<rusqlite::Result<_>>()?)
    }
    pub fn forget_template(&self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM past WHERE deleted=2 AND pk=?1", [id.trim_start_matches(PAST)])?;
        Ok(())
    }

    pub(super) fn past_doc(&self, id: &str) -> Result<Option<Doc>> {
        let b: Option<Vec<u8>> = self
            .db
            .prepare_cached("SELECT doc FROM past WHERE pk=?1")?
            .query_row([id.trim_start_matches(PAST)], |r| r.get(0))
            .optional()?;
        b.map(|b| unpack(&b)).transpose()
    }

    pub fn past(&self, id: &str) -> Result<Option<Past>> {
        let Some(k) = id.strip_prefix(PAST) else { return Ok(None) };
        Ok(self
            .db
            .prepare_cached("SELECT section,at,deleted FROM past WHERE pk=?1")?
            .query_row([k], |r| {
                Ok(Past {
                    section: r.get(0)?,
                    at: r.get(1)?,
                    deleted: r.get(2)?,
                    unsent: r.get::<_, i64>(2)? == UNSENT,
                })
            })
            .optional()?)
    }

    /// Deleted pages, or the versions of one page, newest first. The snippet
    /// is the time, in seconds since 1970.
    pub(super) fn past_list(&self, page: Option<&str>, limit: u32) -> Result<Vec<Hit>> {
        let pk = page.map(|p| self.pk(p)).transpose()?.flatten();
        let mut st = self.db.prepare_cached(
            "SELECT pk,section,title,at FROM past WHERE (?1 IS NULL AND deleted IN (1,3)) OR (?2=1 AND page=?1 AND deleted=0)
             ORDER BY at DESC,pk DESC LIMIT ?3",
        )?;
        let r = st.query_map(params![pk, page.is_some() as i64, limit], |r| {
            Ok(Hit {
                id: format!("{PAST}{}", r.get::<_, i64>(0)?),
                section: r.get(1)?,
                title: r.get(2)?,
                snippet: r.get::<_, i64>(3)?.to_string(),
            })
        })?;
        Ok(r.collect::<rusqlite::Result<_>>()?)
    }

    /// Bring back a deleted page, or an earlier version of a page: in its
    /// place where that is possible, beside it otherwise.
    pub fn restore(&mut self, id: &str, section: &str) -> Result<Option<String>> {
        if self.is_kept(id)? {
            return self.restore_kept(id, section);
        }
        let (Some(p), Some(mut d)) = (self.past(id)?, self.page(id)?) else { return Ok(None) };
        if !p.deleted {
            let page: Option<String> = self
                .db
                .prepare_cached("SELECT p.id FROM pages p JOIN past t ON t.page=p.pk WHERE t.pk=?1 AND p.deleted=0")?
                .query_row([id.trim_start_matches(PAST)], |r| r.get(0))
                .optional()?;
            if let Some(page) = page.filter(|p| self.can_ink(p).unwrap_or(false))
                && let Some(cur) = self.page(&page)?
            {
                self.keep_version(&page, &cur, |_| None, true)?;
                self.save_local(&page, &cur, &d)?;
                return Ok(Some(page));
            }
            d.title = format!("{} (restored)", d.title).trim().into();
            let there = self.nodes()?.iter().any(|n| n.id == p.section);
            return Ok(Some(self.add_copy(if there { &p.section } else { section }, d)?));
        }
        self.revive(id, section)
    }

    /// Bring a kept state back as a page of its own. Goes to `section` if the
    /// old section is gone.
    pub fn revive(&mut self, id: &str, section: &str) -> Result<Option<String>> {
        let (Some(p), Some(d)) = (self.past(id)?, self.page(id)?) else { return Ok(None) };
        let there = self.nodes()?.iter().any(|n| n.id == p.section);
        let new = self.add_copy(if there { &p.section } else { section }, d)?;
        if p.deleted {
            self.db.execute("DELETE FROM past WHERE pk=?1", [id.trim_start_matches(PAST)])?;
        }
        Ok(Some(new))
    }
}
