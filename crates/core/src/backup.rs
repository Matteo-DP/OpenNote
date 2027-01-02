//! Copies of everything OpenNote keeps on this computer, made while it runs,
//! and putting one back. Never contains a sign-in.
//!
//! A backup is `<time>.db.gz` with the notes, and `<time>.json`, which names the
//! files they need and holds the settings. The files are in `files/`, once for
//! all backups together: their names say what is in them. The first of the two
//! is written last, so a backup without it is not finished.
use crate::{Error, Result, store::Store, sync::cache_path};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{self, File},
    io::ErrorKind,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

const DAY: i64 = 24 * 3600;
/// The last of each of so many days, and then of so many weeks, are kept.
const DAYS: usize = 7;
const WEEKS: usize = 4;
/// Files in the folder for settings that belong in a backup.
const SETTINGS: [&str; 2] = ["pens", "preferences"];
/// Settings that begin with this say where backups are, so they stay.
const OURS: &str = "backup";

#[derive(Serialize, Deserialize)]
struct About {
    at: i64,
    files: BTreeSet<String>,
    settings: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Backup {
    pub name: String,
    /// Seconds since 1970.
    pub at: i64,
}

/// What a backup lacks, after it was prepared to be put back.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ready {
    /// Pages with edits that were not sent at the time, now among the deleted.
    pub unsent: usize,
    /// Pictures and files that are missing or damaged.
    pub missing: usize,
}

fn private(dir: &Path) -> Result<()> {
    // Not the folders above it: a disk that is not there must be an error.
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(()),
        r => r.map_err(|e| Error::Other(format!("{}: {e}", dir.display()))),
    }
}

/// One at a time, also between programs. Free again when it is dropped.
fn alone(to: &Path) -> Result<File> {
    let f = File::create(to.join("lock"))?;
    // A program that is just being started holds a copy of all open files for a
    // moment, and so the lock of the backup before. Give that time to pass.
    for _ in 0..20 {
        if f.try_lock().is_ok() {
            return Ok(f);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Err(Error::Other("another backup is being made".into()))
}

fn is_hash(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

fn names(dir: &Path) -> Vec<String> {
    let all = fs::read_dir(dir).into_iter().flatten().flatten();
    all.map(|e| e.file_name().to_string_lossy().into_owned()).collect()
}

/// Have the same file in another place, without a second copy if possible.
fn share(from: &Path, to: &Path) -> std::io::Result<()> {
    let part = to.with_extension("part");
    let _ = fs::remove_file(&part);
    if fs::hard_link(from, &part).is_err() {
        fs::copy(from, &part)?;
        File::open(&part)?.sync_all()?;
    }
    fs::rename(part, to)
}

/// Bring over what is not there yet. Returns the names of all there are.
fn take_files(from: &Path, to: &Path) -> Result<BTreeSet<String>> {
    let size = |p: &Path| fs::metadata(p).map(|m| m.len()).ok();
    let mut all = BTreeSet::new();
    for name in names(from).into_iter().filter(|n| is_hash(n)) {
        let (a, b) = (from.join(&name), to.join(&name));
        if size(&a) != size(&b) {
            match share(&a, &b) {
                // Swept since the list was read: nothing uses it.
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                r => r?,
            }
        }
        all.insert(name);
    }
    Ok(all)
}

fn write_whole(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("new");
    fs::write(&tmp, data)?;
    File::open(&tmp)?.sync_all()?;
    Ok(fs::rename(tmp, path)?)
}

/// What an attempt that was cut off left behind.
fn tidy(to: &Path) {
    let all = names(to);
    for n in &all {
        let lone = n.strip_suffix(".json").is_some_and(|t| is_name(t) && !all.contains(&format!("{t}.db.gz")));
        let ours = is_name(n.split('.').next().unwrap_or_default());
        if lone || (ours && (n.ends_with(".new") || n.ends_with(".new-journal"))) {
            let _ = fs::remove_file(to.join(n));
        }
    }
    for n in names(&to.join("files")).iter().filter(|n| n.strip_suffix(".part").is_some_and(is_hash)) {
        let _ = fs::remove_file(to.join("files").join(n));
    }
}

/// As `2026-12-31T141500Z`. Other files in the folder are not ours.
fn is_name(n: &str) -> bool {
    n.len() == 18
        && n.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            10 => b == b'T',
            17 => b == b'Z',
            _ => b.is_ascii_digit(),
        })
}

/// Copy the notes, their files, and the settings in `config` to a folder.
pub fn make(store: &Store, config: &Path, to: &Path, at: i64) -> Result<Backup> {
    private(to)?;
    private(&to.join("files"))?;
    let _alone = alone(to)?;
    tidy(to);
    let r = write(store, config, to, at);
    match r {
        // Only when there is a newer one.
        Ok(_) => drop(thin(to, at)),
        Err(_) => tidy(to),
    }
    r
}

fn write(store: &Store, config: &Path, to: &Path, at: i64) -> Result<Backup> {
    let name = store.utc(at)?;
    let path = |end: &str| to.join(format!("{name}.{end}"));
    if path("db.gz").exists() {
        return Err(Error::Other("a backup was made just now".into()));
    }
    // Before and after the notes: files can go and come in the meantime.
    let from = store.files_dir();
    let mut files = take_files(&from, &to.join("files"))?;
    let (plain, packed) = (path("db.new"), path("gz.new"));
    store.copy_to(&plain)?;
    files.extend(take_files(&from, &to.join("files"))?);
    let mut z = GzEncoder::new(File::create(&packed)?, Compression::fast());
    std::io::copy(&mut File::open(&plain)?, &mut z)?;
    z.finish()?.sync_all()?;
    fs::remove_file(plain)?;
    let read = |n: &str| Some((n.to_string(), fs::read_to_string(config.join(n)).ok()?));
    let settings = SETTINGS.into_iter().filter_map(read).collect();
    write_whole(&path("json"), &serde_json::to_vec(&About { at, files, settings })?)?;
    fs::rename(packed, path("db.gz"))?;
    let _ = File::open(to).and_then(|d| d.sync_all());
    Ok(Backup { name, at })
}

fn about(to: &Path, name: &str) -> Result<About> {
    Ok(serde_json::from_slice(&fs::read(to.join(format!("{name}.json")))?)?)
}

/// All finished backups in a folder, newest first.
pub fn list(to: &Path) -> Vec<Backup> {
    let found = names(to).into_iter().filter_map(|n| n.strip_suffix(".db.gz").filter(|n| is_name(n)).map(String::from));
    let mut v: Vec<_> = found.filter_map(|name| Some(Backup { at: about(to, &name).ok()?.at, name })).collect();
    v.sort_by_key(|b| -b.at);
    v
}

/// Whether the last one is a day old. One from the future does not count.
pub fn due(to: &Path, now: i64) -> bool {
    !list(to).iter().any(|b| (now - DAY + 1..=now + DAY).contains(&b.at))
}

/// Remove old backups, and files that none of the others needs.
fn thin(to: &Path, now: i64) -> Result<()> {
    let all = list(to);
    let (mut days, mut weeks) = (HashSet::new(), HashSet::new());
    for b in &all {
        let (day, week) = (b.at.div_euclid(DAY), (b.at.div_euclid(DAY) + 3).div_euclid(7));
        let mut keep = b.at > now - 2 * DAY; // several of one day, made by hand
        keep |= days.len() < DAYS && days.insert(day);
        keep |= weeks.len() < WEEKS && weeks.insert(week);
        if !keep {
            fs::remove_file(to.join(format!("{}.db.gz", b.name)))?;
            fs::remove_file(to.join(format!("{}.json", b.name)))?;
        }
    }
    // With one that cannot be read, nobody knows which files it needs.
    let mut used = BTreeSet::new();
    for n in names(to).iter().filter_map(|n| n.strip_suffix(".db.gz")).filter(|n| is_name(n)) {
        used.extend(about(to, n)?.files);
    }
    for n in names(&to.join("files")).into_iter().filter(|n| is_hash(n) && !used.contains(n)) {
        fs::remove_file(to.join("files").join(n))?;
    }
    Ok(())
}

// ---- putting one back ----

fn waiting(data: &Path) -> PathBuf {
    data.join("restore")
}

fn sound(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut h = Sha256::new();
    let read = File::open(path).and_then(|mut f| std::io::copy(&mut f, &mut h));
    read.is_ok() && h.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>() == name
}

/// Get a backup ready next to the notes in `data`. `finish` puts it in their
/// place, the next time OpenNote starts.
pub fn prepare(from: &Path, name: &str, data: &Path, cache: &Path) -> Result<Ready> {
    let about = about(from, name)?;
    let new = data.join("restore.new");
    let _ = fs::remove_dir_all(&new);
    private(&new)?;
    private(&new.join("files"))?;
    let db = new.join("notes.db");
    let mut out = File::create(&db)?;
    std::io::copy(&mut GzDecoder::new(File::open(from.join(format!("{name}.db.gz")))?), &mut out)?;
    out.sync_all()?;
    let mut ready = Ready::default();
    for f in about.files.iter().filter(|f| is_hash(f)) {
        let places = [from.join("files").join(f), data.join("files").join(f)];
        match places.iter().find(|p| sound(p)) {
            Some(p) => share(p, &new.join("files").join(f))?,
            None => ready.missing += 1,
        }
    }
    {
        let mut s = Store::open(&db)?;
        s.check()?;
        ready.unsent = s.settle_restored(|a| Some(cache_path(cache, a)).filter(|p| p.exists()))?;
    }
    if fs::metadata(new.join("notes.db-wal")).is_ok_and(|m| m.len() > 0) {
        return Err(Error::Other("the backup could not be made ready".into()));
    }
    for (n, text) in about.settings.iter().filter(|s| SETTINGS.contains(&s.0.as_str())) {
        fs::write(new.join(n), text)?;
    }
    forget(data);
    fs::rename(new, waiting(data))?;
    Ok(ready)
}

/// Do not put it back after all.
pub fn forget(data: &Path) {
    let _ = fs::remove_dir_all(waiting(data));
}

/// Put a backup that was made ready in the place of the notes. Nothing may
/// have them open. Goes on where it was if it is cut off. The notes from
/// before stay as `notes.db.before`, until the next time.
pub fn finish(data: &Path, config: &Path) -> Result<bool> {
    let new = waiting(data);
    if !new.is_dir() {
        return Ok(false);
    }
    private(&data.join("files"))?;
    for f in names(&new.join("files")) {
        fs::rename(new.join("files").join(&f), data.join("files").join(&f))?;
    }
    if new.join("notes.db").exists() {
        let (now, before) = (data.join("notes.db"), data.join("notes.db.before"));
        let wal = |p: &Path| PathBuf::from(format!("{}-wal", p.display()));
        if now.exists() {
            // Of an earlier time; it would spoil the ones set aside now.
            let _ = fs::remove_file(wal(&before));
            fs::rename(&now, &before)?;
        }
        // What was not written into the notes yet goes with them.
        if wal(&now).exists() {
            fs::rename(wal(&now), wal(&before))?;
        }
        let _ = fs::remove_file(data.join("notes.db-shm"));
        fs::rename(new.join("notes.db"), data.join("notes.db"))?;
    }
    for n in SETTINGS {
        let Ok(text) = fs::read_to_string(new.join(n)) else { continue };
        let now = fs::read_to_string(config.join(n)).unwrap_or_default();
        let stays = now.lines().filter(|l| l.starts_with(OURS));
        let lines = text.lines().filter(|l| !l.starts_with(OURS)).chain(stays);
        write_whole(&config.join(n), lines.map(|l| format!("{l}\n")).collect::<String>().as_bytes())?;
    }
    fs::remove_dir_all(new)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{demo, doc::Doc, store::NodeKind};

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    /// Folders for notes, settings and backups, and a store with samples.
    fn temp(name: &str) -> (Temp, Store, PathBuf, PathBuf, PathBuf) {
        let top = std::env::temp_dir().join(format!("opennote-backup-{}-{name}", std::process::id()));
        let (data, config, to) = (top.join("data"), top.join("config"), top.join("backups"));
        [&data, &config].iter().for_each(|d| fs::create_dir_all(d).unwrap());
        let mut s = Store::open(&data.join("notes.db")).unwrap();
        demo::seed(&mut s).unwrap();
        (Temp(top), s, data, config, to)
    }
    fn all_pages(s: &Store) -> Vec<(String, Doc)> {
        let nodes = s.nodes().unwrap();
        let sections = nodes.iter().filter(|n| n.kind == NodeKind::Section);
        let ids = sections.flat_map(|n| s.pages(&n.id).unwrap()).map(|p| p.id);
        ids.map(|id| (id.clone(), s.page(&id).unwrap().unwrap())).collect()
    }
    const T: i64 = 1_798_000_000;

    #[test]
    fn a_backup_brings_everything_back() {
        let (top, mut s, data, config, to) = temp("back");
        let cache = top.0.join("cache");
        fs::write(config.join("pens"), "pen #000000 50\n").unwrap();
        fs::write(config.join("preferences"), "a=1\nbackup-folder=old\n").unwrap();
        fs::write(data.join("token"), "SECRET").unwrap();
        let file = s.keep_file(b"PICTURE").unwrap();
        let was = all_pages(&s);
        let b = make(&s, &config, &to, T).unwrap();
        assert_eq!(list(&to), std::slice::from_ref(&b));
        assert!(!due(&to, T + DAY - 1) && due(&to, T + DAY));
        assert!(names(&to).iter().all(|n| !n.contains("token") && !n.ends_with(".new")));
        let mut plain = vec![];
        std::io::Read::read_to_end(
            &mut GzDecoder::new(File::open(to.join(format!("{}.db.gz", b.name))).unwrap()),
            &mut plain,
        )
        .unwrap();
        assert!(!plain.windows(6).any(|w| w == b"SECRET"));

        // Everything goes wrong afterwards.
        s.wipe().unwrap();
        s.create_page("s1", "Later").unwrap();
        fs::remove_dir_all(data.join("files")).unwrap();
        fs::write(config.join("preferences"), "a=2\nbackup-folder=new\n").unwrap();
        assert_eq!(prepare(&to, &b.name, &data, &cache).unwrap(), Ready::default());
        assert!(s.page("p1").unwrap().is_none(), "not before the next start");
        drop(s);
        assert!(finish(&data, &config).unwrap() && !finish(&data, &config).unwrap());
        let s = Store::open(&data.join("notes.db")).unwrap();
        assert_eq!(all_pages(&s), was);
        assert_eq!(fs::read(s.local_file(&file).unwrap()).unwrap(), b"PICTURE");
        assert_eq!(fs::read_to_string(config.join("preferences")).unwrap(), "a=1\nbackup-folder=new\n");
        assert_eq!(fs::read_to_string(data.join("token")).unwrap(), "SECRET", "the sign-in stays");
        let before = Store::open(&data.join("notes.db.before")).unwrap();
        assert!(before.search("later", "", 9).unwrap().len() == 1, "what was replaced is still there");
    }

    #[test]
    fn putting_back_goes_on_after_it_was_cut_off() {
        let (top, s, data, config, to) = temp("cut");
        let b = make(&s, &config, &to, T).unwrap();
        let was = all_pages(&s);
        drop(s);
        fs::write(data.join("notes.db.before-wal"), "of long ago").unwrap();
        prepare(&to, &b.name, &data, &top.0).unwrap();
        // As if it stopped after the notes were set aside.
        fs::remove_file(data.join("notes.db.before-wal")).unwrap();
        fs::rename(data.join("notes.db"), data.join("notes.db.before")).unwrap();
        fs::write(data.join("notes.db-wal"), "with those").unwrap();
        assert!(finish(&data, &config).unwrap());
        assert_eq!(fs::read_to_string(data.join("notes.db.before-wal")).unwrap(), "with those");
        assert_eq!(all_pages(&Store::open(&data.join("notes.db")).unwrap()), was);
        // And after the new ones were in place.
        fs::create_dir(waiting(&data)).unwrap();
        assert!(finish(&data, &config).unwrap());
        assert_eq!(all_pages(&Store::open(&data.join("notes.db")).unwrap()), was);
    }

    #[test]
    fn edits_that_may_have_been_sent_since_are_not_sent_again() {
        let (top, mut s, data, config, to) = temp("unsent");
        let d = s.page("p1").unwrap().unwrap();
        let mut e = d.clone();
        e.title = "Edited".into();
        s.save_local("p1", &d, &e).unwrap();
        let section = s.section_of("p1").unwrap().unwrap();
        let new = s.add_pages(&section, &[e.clone()]).unwrap().remove(0);
        s.set_supersedes("p3", "p4", "1").unwrap();
        s.delete_page("p2").unwrap();
        let b = make(&s, &config, &to, T).unwrap();
        drop(s);
        assert_eq!(prepare(&to, &b.name, &data, &top.0).unwrap(), Ready { unsent: 2, missing: 0 });
        finish(&data, &config).unwrap();
        let s = Store::open(&data.join("notes.db")).unwrap();
        assert_eq!((s.pending_count().unwrap(), s.unsent().unwrap().len()), (0, 0));
        assert!(s.page(&new).unwrap().is_none());
        assert!(all_pages(&s).iter().any(|p| p.0 == "p4"), "nothing waits to replace it");
        let kept = s.search("deleted:", "", 9).unwrap();
        assert_eq!(kept.iter().filter(|h| h.title == "Edited").count(), 2);
        assert!(s.page("p1").unwrap().is_none_or(|p| p.title == d.title));
    }

    #[test]
    fn old_backups_go_and_files_stay_while_one_needs_them() {
        let (_top, s, _, config, to) = temp("thin");
        // The last day of a week, which starts on Monday.
        let first = T + 4 * DAY;
        let old = s.keep_file(b"OLD").unwrap();
        make(&s, &config, &to, first).unwrap();
        fs::remove_file(s.local_file(&old).unwrap()).unwrap();
        s.keep_file(b"NEW").unwrap();
        let files = || names(&to.join("files")).len();
        for d in 1..20 {
            make(&s, &config, &to, first + d * DAY).unwrap();
            make(&s, &config, &to, first + d * DAY + 3600).unwrap();
        }
        assert_eq!(files(), 2, "the first is the last one of its week");
        for d in 20..60 {
            make(&s, &config, &to, first + d * DAY).unwrap();
        }
        let at: Vec<_> = list(&to).iter().map(|b| (b.at - first) / DAY).collect();
        assert_eq!(at[..7], [59, 58, 57, 56, 55, 54, 53]);
        assert!((9..=11).contains(&at.len()) && at.last().unwrap() > &30, "{at:?}");
        assert_eq!(files(), 1);
        // Somebody else's files in the folder are left alone.
        fs::write(to.join("letter.new"), "").unwrap();
        fs::write(to.join("letter.json"), "").unwrap();
        make(&s, &config, &to, first + 60 * DAY).unwrap();
        assert!(to.join("letter.new").exists() && to.join("letter.json").exists());
    }

    #[test]
    fn a_failure_costs_no_older_backup() {
        let (top, s, data, config, to) = temp("fail");
        let file = s.keep_file(b"PICTURE").unwrap();
        let b = make(&s, &config, &to, T).unwrap();
        assert!(make(&s, &config, &top.0.join("no disk/backups"), T).is_err());
        assert!(!top.0.join("no disk").exists());
        // Something is in the way of the next one.
        let name = s.utc(T + DAY).unwrap();
        fs::create_dir(to.join(format!("{name}.json"))).unwrap();
        fs::write(to.join(format!("{name}.json/x")), "").unwrap();
        assert!(make(&s, &config, &to, T + DAY).is_err());
        assert_eq!(list(&to), std::slice::from_ref(&b));
        assert!(!names(&to).iter().any(|n| n.ends_with(".new")), "{:?}", names(&to));
        {
            let _other = alone(&to).unwrap();
            assert!(make(&s, &config, &to, T + 2 * DAY).is_err(), "one at a time");
        }
        // A damaged picture is noticed, and does not stop the rest.
        let hash = file.rsplit(':').next().unwrap();
        fs::remove_file(to.join("files").join(hash)).unwrap();
        fs::write(to.join("files").join(hash), "DAMAGED").unwrap();
        fs::remove_file(s.local_file(&file).unwrap()).unwrap();
        assert_eq!(prepare(&to, &b.name, &data, &top.0).unwrap().missing, 1);
        // Damaged notes do.
        forget(&data);
        fs::write(to.join(format!("{}.db.gz", b.name)), "DAMAGED").unwrap();
        assert!(prepare(&to, &b.name, &data, &top.0).is_err());
        assert!(!finish(&data, &config).unwrap() && s.page("p1").unwrap().is_some());
    }

    #[test]
    fn notes_can_change_during_a_backup() {
        let (top, s, data, config, to) = temp("busy");
        let stop = std::sync::atomic::AtomicBool::new(false);
        let mut other = s.sibling().unwrap();
        std::thread::scope(|t| {
            t.spawn(|| {
                let mut n = 0;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    other.create_page("s1", &format!("Page {n}")).unwrap();
                    other.keep_file(format!("{n}").as_bytes()).unwrap();
                    n += 1;
                }
            });
            let made: Vec<_> = (0..5).map(|k| make(&s, &config, &to, T + k)).collect();
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            made.into_iter().for_each(|b| drop(b.unwrap()));
        });
        for b in list(&to) {
            assert_eq!(prepare(&to, &b.name, &data, &top.0).unwrap().missing, 0);
        }
    }
}
