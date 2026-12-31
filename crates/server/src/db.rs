//! What the server keeps: the latest state of every record, numbered in the
//! order of arrival, and the devices that may connect.
use opennote_core::{
    Error, Result,
    doc::LOCAL_FILE,
    order,
    records::{Kind, Record},
    store::files_in,
    wire::{Done, Hello, News, Put, VERSION},
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS records(
  rev INTEGER PRIMARY KEY, page TEXT NOT NULL, kind INTEGER NOT NULL, id TEXT NOT NULL,
  ord TEXT NOT NULL, value TEXT NOT NULL, gone INTEGER NOT NULL, at INTEGER NOT NULL,
  UNIQUE(page, kind, id));
CREATE TABLE IF NOT EXISTS devices(
  name TEXT PRIMARY KEY, token TEXT NOT NULL UNIQUE, added INTEGER NOT NULL,
  seen INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS unused(name TEXT PRIMARY KEY, since INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS about(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
";
const COLUMNS: &str = "page,kind,id,ord,value,gone,rev,at";
/// Of one answer.
const MOST_RECORDS: usize = 2000;
const MOST_BYTES: usize = 8 << 20;
/// Seconds that a file stays after no page uses it any more. Longer than the
/// 60 days that devices keep versions and deleted pages, which may need it.
pub const KEEP_UNUSED: i64 = 90 * 24 * 3600;

pub struct Db {
    db: Connection,
    dir: PathBuf,
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}
fn random() -> Result<String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| Error::Other(e.to_string()))?;
    Ok(hex(&b))
}
fn now() -> i64 {
    opennote_core::store::now()
}

fn record(r: &Row) -> rusqlite::Result<Record> {
    Ok(Record {
        page: r.get(0)?,
        kind: Kind::of(r.get(1)?),
        id: r.get(2)?,
        ord: r.get(3)?,
        value: r.get(4)?,
        gone: r.get(5)?,
        rev: r.get::<_, i64>(6)? as u64,
        at: r.get(7)?,
    })
}

/// Where a file with this name is, if it is a name at all.
pub fn file_path(dir: &Path, name: &str) -> Option<PathBuf> {
    let good = name.len() == 64 && name.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    good.then(|| dir.join("files").join(&name[..2]).join(name))
}

/// Whether a record names itself in a way that fits its kind, and holds an
/// object. What is in that is for the devices, which can be newer than this.
fn sound(r: &Record) -> bool {
    let short = |s: &str| s.len() <= 200;
    let emptied = r.gone && r.value == "null" && matches!(r.kind, Kind::Unit | Kind::Stroke);
    r.is_ours()
        && (emptied || r.value.starts_with('{'))
        && short(&r.id)
        && short(&r.page)
        && r.ord.len() <= 4000
        && order::is_place(&r.ord)
}

impl Db {
    pub fn open(dir: &Path) -> Result<Db> {
        std::fs::create_dir_all(dir)?;
        #[cfg(unix)]
        std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        let db = Connection::open(dir.join("opennote.db"))?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        // FULL: what a client was told to be safe has to survive a power cut.
        // SQLite does not wait for others when it changes the mode of a new
        // file, whatever the timeout.
        let mut tries = 0;
        while let Err(e) = db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;") {
            tries += 1;
            if tries > 500 || e.sqlite_error_code() != Some(rusqlite::ErrorCode::DatabaseBusy) {
                return Err(e.into());
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        db.execute_batch(SCHEMA)?;
        db.execute("INSERT OR IGNORE INTO about VALUES('server',?1)", [random()?])?;
        Ok(Db { db, dir: dir.into() })
    }

    pub fn last(&self) -> Result<u64> {
        let n: i64 = self.db.prepare_cached("SELECT COALESCE(MAX(rev),0) FROM records")?.query_row([], |r| r.get(0))?;
        Ok(n as u64)
    }

    pub fn hello(&self) -> Result<Hello> {
        let server = self.db.query_row("SELECT value FROM about WHERE key='server'", [], |r| r.get(0))?;
        Ok(Hello { version: VERSION, server, last: self.last()? })
    }

    // ---- records ----

    /// Take in changes, all or none. A change to something that is not as the
    /// client thought is refused, and answered with what is there.
    pub fn put(&mut self, changes: &[Put]) -> Result<Vec<Done>> {
        if changes.iter().any(|c| !sound(&c.record)) {
            return Err(Error::Http(400, "a record without a proper name, place or value".into()));
        }
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let at = now();
        let done = changes.iter().map(|c| Self::put_one(&tx, c, at)).collect::<Result<_>>()?;
        tx.commit()?;
        Ok(done)
    }

    fn find(tx: &Transaction, page: &str, kind: Kind, id: &str) -> Result<Option<Record>> {
        Ok(tx
            .prepare_cached(&format!("SELECT {COLUMNS} FROM records WHERE page=?1 AND kind=?2 AND id=?3"))?
            .query_row(params![page, kind as u8, id], record)
            .optional()?)
    }

    fn write(tx: &Transaction, r: &Record, at: i64) -> Result<Done> {
        tx.prepare_cached(
            "INSERT INTO records(rev,page,kind,id,ord,value,gone,at)
             VALUES((SELECT COALESCE(MAX(rev),0)+1 FROM records),?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(page,kind,id) DO UPDATE SET rev=excluded.rev,ord=?4,value=?5,gone=?6,at=?7",
        )?
        .execute(params![r.page, r.kind as u8, r.id, r.ord, r.value, r.gone, at])?;
        let rev: i64 = tx.prepare_cached("SELECT MAX(rev) FROM records")?.query_row([], |r| r.get(0))?;
        Ok(Done { rev: rev as u64, at, conflict: None })
    }

    fn put_one(tx: &Transaction, c: &Put, at: i64) -> Result<Done> {
        let new = &c.record;
        if let Some(cur) = Self::find(tx, &new.page, new.kind, &new.id)? {
            if cur.same(new) {
                return Ok(Done { rev: cur.rev, at: cur.at, conflict: None });
            }
            // Removing a page removes all that is on it, so none of that may
            // be news to the client.
            let known = match new.kind == Kind::Page && new.gone {
                true => tx
                    .prepare_cached("SELECT MAX(rev) FROM records WHERE page=?1")?
                    .query_row([&new.page], |r| r.get::<_, i64>(0))? as u64,
                false => cur.rev,
            };
            if known > c.base || (known != c.base && !new.gone) {
                return Ok(Done { rev: cur.rev, at: cur.at, conflict: Some(cur) });
            }
        }
        let done = Self::write(tx, new, at)?;
        // Written on while another device removed the page: it comes back.
        if !new.gone
            && !matches!(new.kind, Kind::Node | Kind::Page)
            && let Some(page) = Self::find(tx, &new.page, Kind::Page, &new.page)?.filter(|p| p.gone)
        {
            Self::write(tx, &Record { gone: false, ..page }, at)?;
        }
        Ok(done)
    }

    /// What changed after number `since`, oldest first.
    pub fn since(&self, since: u64) -> Result<News> {
        let mut st =
            self.db.prepare_cached(&format!("SELECT {COLUMNS} FROM records WHERE rev>?1 ORDER BY rev LIMIT ?2"))?;
        let (mut news, mut size) = (News { cursor: since, ..News::default() }, 0);
        for r in st.query_map(params![since as i64, MOST_RECORDS as i64 + 1], record)? {
            let r = r?;
            size += r.value.len();
            if news.records.len() == MOST_RECORDS || (size > MOST_BYTES && !news.records.is_empty()) {
                news.more = true;
                break;
            }
            news.cursor = r.rev;
            news.records.push(r);
        }
        Ok(news)
    }

    // ---- files ----

    /// A device asked for this file, or is about to use it: it stays.
    pub fn wanted(&self, name: &str) -> Result<()> {
        self.db.prepare_cached("DELETE FROM unused WHERE name=?1")?.execute([name])?;
        Ok(())
    }

    /// Remove the files that no page has used for `keep` seconds. Returns how
    /// many those were.
    pub fn sweep(&mut self, keep: i64) -> Result<usize> {
        let now = now();
        if now < 1_700_000_000 {
            return Ok(0); // a clock that is not set yet, on a small computer
        }
        // Nobody can ask for a file, or start to use one, until this is done.
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut used = HashSet::new();
        {
            // Strokes have no files, and are most of the records.
            let mut st = tx.prepare("SELECT value FROM records WHERE kind<>?1 AND gone=0 AND instr(value,?2)")?;
            for v in st.query_map(params![Kind::Stroke as u8, LOCAL_FILE], |r| r.get::<_, String>(0))? {
                used.extend(files_in(&v?).map(String::from));
            }
        }
        let mut there = HashSet::new();
        for d in std::fs::read_dir(self.dir.join("files")).into_iter().flatten().flatten() {
            for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                if file_path(&self.dir, &name).is_some_and(|p| p == f.path()) {
                    there.insert(name);
                }
            }
        }
        for name in there.difference(&used) {
            tx.prepare_cached("INSERT OR IGNORE INTO unused VALUES(?1,?2)")?.execute(params![name, now])?;
        }
        let rows: Vec<(String, i64)> = {
            let mut st = tx.prepare("SELECT name,since FROM unused")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let mut n = 0;
        for (name, since) in rows {
            if there.contains(&name) && !used.contains(&name) {
                if now - since < keep {
                    continue;
                }
                let Some(path) = file_path(&self.dir, &name) else { continue };
                if let Err(e) = std::fs::remove_file(path) {
                    eprintln!("opennote-server: the unused file {name} could not be removed: {e}");
                    continue;
                }
                n += 1;
            }
            tx.prepare_cached("DELETE FROM unused WHERE name=?1")?.execute([&name])?;
        }
        tx.commit()?;
        Ok(n)
    }

    // ---- devices ----

    /// Let a device in. Returns its token, which is not kept here.
    pub fn add_device(&self, name: &str) -> Result<String> {
        let token = random()?;
        let hash = hex(&Sha256::digest(&token));
        let n = self
            .db
            .execute("INSERT OR IGNORE INTO devices(name,token,added) VALUES(?1,?2,?3)", params![name, hash, now()])?;
        if n == 0 {
            return Err(Error::Other(format!("there is a device called {name} already")));
        }
        Ok(token)
    }

    /// Whether a device with this token may connect.
    pub fn knows(&self, token: &str) -> Result<bool> {
        let hash = hex(&Sha256::digest(token));
        let seen: Option<i64> = self
            .db
            .prepare_cached("SELECT seen FROM devices WHERE token=?1")?
            .query_row([&hash], |r| r.get(0))
            .optional()?;
        if seen.is_some_and(|s| now() - s > 3600) {
            self.db.execute("UPDATE devices SET seen=?2 WHERE token=?1", params![hash, now()])?;
        }
        Ok(seen.is_some())
    }

    /// Names, and when they were seen last (to the hour, 0 for never).
    pub fn devices(&self) -> Result<Vec<(String, i64)>> {
        let mut st = self.db.prepare("SELECT name,seen FROM devices ORDER BY name")?;
        Ok(st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn remove_device(&self, name: &str) -> Result<bool> {
        Ok(self.db.execute("DELETE FROM devices WHERE name=?1", [name])? > 0)
    }

    // ---- backup ----

    /// Copy everything to a folder, while the server runs. Files that are
    /// there already are left alone: their names say what is in them.
    pub fn backup(&self, to: &Path) -> Result<usize> {
        std::fs::create_dir_all(to)?;
        #[cfg(unix)]
        std::fs::set_permissions(to, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        let (new, done) = (to.join("opennote.db.new"), to.join("opennote.db"));
        let _ = std::fs::remove_file(&new);
        self.db.execute("VACUUM INTO ?1", [new.to_string_lossy()])?;
        // Another name, so that clients compare everything if this is ever
        // put back: they may know changes that it does not have.
        let copy = Connection::open(&new)?;
        copy.execute("UPDATE about SET value=?1 WHERE key='server'", [random()?])?;
        copy.close().map_err(|e| e.1)?;
        std::fs::rename(new, done)?;
        let mut n = 0;
        let files = self.dir.join("files");
        for d in std::fs::read_dir(&files).into_iter().flatten().flatten() {
            for f in std::fs::read_dir(d.path())?.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                let Some(target) = file_path(to, &name).filter(|t| !t.exists()) else { continue };
                std::fs::create_dir_all(target.parent().unwrap())?;
                let part = target.with_extension("part");
                match std::fs::copy(f.path(), &part) {
                    // Swept since the list was read: nothing uses it.
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    r => r?,
                };
                std::fs::rename(part, target)?;
                n += 1;
            }
        }
        Ok(n)
    }
}
