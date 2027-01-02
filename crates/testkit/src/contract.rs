//! What OpenNote relies on, as checks that run on the imitation (`core/tests/contract.rs`)
//! and on Microsoft's service (`core/tests/live.rs`). One that passes on the first and
//! fails on the second shows what the imitation has wrong.
//!
//! They write only in the two sections they are given.
use crate::{
    fixture::{line, stroke},
    onenote::Rig,
    trace::{Recorder, Recording},
};
use opennote_core::{
    Error,
    doc::*,
    graph::{Client, Priority::Interactive},
    html,
    ink::{self, Stroke},
    merge::Op,
    sync::Worker,
};
use std::time::{Duration, Instant};

pub struct Place {
    pub rec: Recorder,
    pub w: Worker,
    /// Address of the interface, up to the version.
    pub graph: String,
    pub notebook: String,
    pub section: String,
    pub other: String,
    /// The file of the store, to let time pass.
    pub db: std::path::PathBuf,
    /// Between two looks at the service.
    pub pause: Duration,
    /// How long a change may take to show.
    pub patience: Duration,
}

type Check = Result<(), String>;

macro_rules! ensure {
    ($ok:expr, $($why:tt)+) => {
        if !$ok {
            return Err(format!($($why)+));
        }
    };
}

/// What it checks, and how.
type Named = (&'static str, fn(&mut Place) -> Check);

pub const CHECKS: &[Named] = &[
    ("notebooks and sections are listed", listed),
    ("$expand works two levels deep, not three", expand),
    ("text and titles change in place", text),
    ("one change: a paragraph is added after another", one_insert),
    ("one change: a title with a special character", one_title),
    ("one change: a paragraph is replaced by two", replace_more),
    ("two changes: a paragraph is added after one that is replaced, which fails", insert_replace),
    ("two changes: a paragraph is added, and the title changes", insert_title),
    ("two changes: a paragraph is replaced, and the title changes", replace_title),
    ("handwriting comes back as it was sent", handwriting),
    ("handwriting added to an existing page is ignored", added_ink),
    ("writing on a page makes a complete new one", replaced),
    ("a replaced page stays the same page, only its title changes", history),
    ("a replaced page goes after its time, unless someone changed it", expired),
    ("a replaced page is copied whole to a section of its own", apart),
    ("a page moves to another section", moved),
    ("a page changed elsewhere is kept", kept),
    ("pictures are added 25 at a time, and stay in a new version", pictures),
    ("a deleted page is gone", deleted),
];

impl Place {
    /// Run one of `CHECKS`. If it fails, there is a diagram of it.
    pub fn run(&mut self, name: &str, check: fn(&mut Place) -> Check) -> Check {
        Recording::of(name, self.rec.clone(), || check(self))
    }

    /// The imitation, which answers at once.
    pub fn imitated(r: &Rig) -> Place {
        r.srv.lock().unwrap().stuck_dates = true;
        Place {
            rec: r.rec.recorder.clone(),
            w: r.worker(),
            db: r.dir.join("db"),
            graph: format!("{}/v1.0", r.url),
            notebook: "n".into(),
            section: "s".into(),
            other: "s2".into(),
            pause: Duration::from_millis(50),
            patience: Duration::from_secs(4),
        }
    }

    fn client(&self) -> &Client {
        &self.w.client
    }

    /// Wait for the request limit rather than fail on it.
    pub fn ask<T>(&self, f: impl Fn(&Client) -> opennote_core::Result<T>) -> Result<T, String> {
        let start = Instant::now();
        loop {
            match f(self.client()) {
                Err(Error::Budget | Error::Offline(_)) if start.elapsed() < self.patience => {
                    std::thread::sleep(self.pause.max(Duration::from_millis(10)));
                }
                r => return r.map_err(|e| e.to_string()),
            }
        }
    }

    /// Look until it is so, or say what was waited for.
    fn until(&self, what: &str, f: impl Fn(&Self) -> Result<bool, String>) -> Check {
        let start = Instant::now();
        while !f(self)? {
            ensure!(start.elapsed() < self.patience, "waited in vain until {what}");
            std::thread::sleep(self.pause);
        }
        Ok(())
    }

    fn there(&self, id: &str) -> Result<bool, String> {
        self.ask(|c| match c.stamp(id) {
            Err(Error::Http(404, _)) => Ok(false),
            r => r.map(|_| true),
        })
    }

    fn read(&self, id: &str) -> Result<Doc, String> {
        Ok(html::parse(&self.ask(|c| c.content(Interactive, id))?))
    }

    fn page(&self, id: &str) -> Result<Doc, String> {
        self.w.store.page(id).map_err(|e| e.to_string())?.ok_or(format!("no page {id} here"))
    }

    /// The only page here with this title, which has no other id than its real one.
    fn find(&self, section: &str, title: &str) -> Result<String, String> {
        let v = self.w.store.pages(section).map_err(|e| e.to_string())?;
        let v: Vec<_> = v.into_iter().filter(|p| p.title == title).collect();
        ensure!(v.len() == 1, "{} pages “{title}” here instead of one", v.len());
        Ok(v[0].id.clone())
    }

    /// Send until nothing waits.
    fn send(&mut self) -> Check {
        let start = Instant::now();
        let mut trouble = String::new();
        loop {
            match self.w.push_all() {
                Ok(()) => {}
                Err(e @ (Error::Budget | Error::Offline(_))) => trouble = format!("; last trouble: {e}"),
                Err(e) => return Err(e.to_string()),
            }
            let left = self.w.store.pending_count().map_err(|e| e.to_string())?;
            if left == 0 {
                return Ok(());
            }
            if start.elapsed() >= self.patience {
                let why = self.w.store.errors().ok().flatten().map_or(String::new(), |e| format!("; {e}"));
                return Err(format!("{left} pages were not sent{why}{trouble}{}", self.stuck()));
            }
            std::thread::sleep(self.pause);
        }
    }

    /// All pages with something to send, also those that are put off.
    fn waiting(&self) -> rusqlite::Result<Vec<String>> {
        let c = rusqlite::Connection::open(&self.db)?;
        let mut st = c.prepare("SELECT id FROM pages WHERE local IS NOT NULL OR pushed IS NOT NULL OR deleted=1")?;
        st.query_map([], |r| r.get(0))?.collect()
    }

    /// What is known about pages that were not sent. Only for tests, whose
    /// text is no secret.
    fn stuck(&self) -> String {
        let mut out = String::new();
        for id in self.waiting().unwrap_or_default() {
            out += &format!("\n       page {}: ", opennote_core::observe::safe(&id));
            if id.starts_with("local:") {
                out += "was never made on the service";
                continue;
            }
            match (self.page(&id), self.w.client.content(Interactive, &id)) {
                (Ok(ours), Ok(h)) => {
                    let got = html::parse(&h);
                    out += &opennote_core::sync::compare(&ours, &got);
                    if ours.words() != got.words() {
                        out += &format!("\n       sent {:?}\n       got  {:?}", ours.words(), got.words());
                    }
                    for s in ours.ink.iter().filter(|s| !ink::covers(&got.ink, std::slice::from_ref(s))) {
                        out += &format!("\n       sent {s:?}\n       got  {:?}", got.ink);
                    }
                }
                (Err(e), _) => out += &e,
                (_, Err(e)) => out += &e.to_string(),
            }
        }
        out
    }

    fn edit(&mut self, id: &str, f: impl Fn(&mut Doc)) -> Check {
        let was = self.page(id)?;
        let mut d = was.clone();
        f(&mut d);
        let known = self.w.store.save_local(id, &was, &d).map_err(|e| e.to_string())?;
        ensure!(known, "the page {id} is not here any more");
        Ok(())
    }

    /// A page on the service with a line of text and this ink.
    fn make(&mut self, title: &str, ink: &[Stroke]) -> Result<String, String> {
        let mut d = Doc::blank(title);
        d.items[0].units[0].body = line("first line");
        d.ink = ink.to_vec();
        self.w.store.add_pages(&self.section, &[d]).map_err(|e| e.to_string())?;
        self.send()?;
        self.find(&self.section, title)
    }

    /// Forget all pages here, so that one that is stuck fails only its own check.
    pub fn start_over(&self) {
        self.sql("DELETE FROM pages; DELETE FROM kept; DELETE FROM search").unwrap();
    }

    fn sql(&self, what: &str) -> Check {
        rusqlite::Connection::open(&self.db).and_then(|c| c.execute_batch(what)).map_err(|e| e.to_string())
    }

    /// Send until a replaced page has its title and its date.
    fn named(&mut self, id: &str) -> Check {
        let start = Instant::now();
        loop {
            self.send()?;
            let c = rusqlite::Connection::open(&self.db).map_err(|e| e.to_string())?;
            let state: rusqlite::Result<i64> = c.query_row("SELECT state FROM kept WHERE id=?1", [id], |r| r.get(0));
            match state {
                Ok(2) => return Ok(()),
                Err(e) => return Err(format!("the replaced page is not kept as it was: {e}")),
                Ok(n) => ensure!(start.elapsed() < self.patience, "it has no title or date yet (state {n})"),
            }
            std::thread::sleep(self.pause);
        }
    }

    /// Change the title as another program would.
    fn elsewhere(&self, id: &str, title: &str) -> Check {
        let op = Op { target: "title".into(), action: "replace", position: None, content: title.into() };
        self.rec.note("OpenNote", "the next request stands for another app");
        self.ask(|c| c.patch(id, std::slice::from_ref(&op), &[]))?;
        // Not its date: that can stay as it was.
        self.until("the new title shows", |p| Ok(p.read(id)?.title == title))
    }
}

fn has(d: &Doc, text: &str) -> bool {
    d.units().flat_map(|u| u.lines()).any(|l| l.text() == text)
}

fn listed(p: &mut Place) -> Check {
    p.until("both sections are listed in their notebook", |p| {
        let nodes = p.ask(|c| c.nodes(Interactive))?;
        // Perhaps in a group of sections.
        let top = |id: &str| {
            let mut at = nodes.iter().find(|n| n.id == id)?;
            while let Some(up) = nodes.iter().find(|n| n.id == at.parent) {
                at = up;
            }
            Some(at.id.clone())
        };
        Ok([&p.section, &p.other].iter().all(|s| top(s).as_ref() == Some(&p.notebook)))
    })?;
    p.ask(|c| c.pages(Interactive, &p.section)).map(|_| ())
}

fn expand(p: &mut Place) -> Check {
    let deep = "notebooks?$expand=sections,sectionGroups($expand=sections,sectionGroups($expand=sections))";
    let r = p.ask(|c| match c.get(&format!("{}/me/onenote/{deep}", p.graph)) {
        Err(Error::Http(s, _)) => Ok(Some(s)),
        r => r.map(|_| None),
    })?;
    ensure!(r == Some(400), "three levels gave {r:?} instead of error 400");
    Ok(())
}

fn text(p: &mut Place) -> Check {
    let id = p.make("Text", &[])?;
    p.edit(&id, |d| {
        d.title = "Text & more".into();
        d.items[0].units[0].body = line("changed line");
        d.items[0].units.push(Unit { id: "new:1".into(), body: line("second line") });
    })?;
    p.send()?;
    p.until("the text shows", |p| {
        let d = p.read(&id)?;
        Ok(d.title == "Text & more" && has(&d, "changed line") && has(&d, "second line") && !has(&d, "first line"))
    })?;
    p.until("the list has the new title", |p| {
        let v = p.ask(|c| c.pages(Interactive, &p.section))?;
        Ok(v.iter().any(|q| q.id == id && q.title == "Text & more"))
    })
}

/// Send changes as they are, to see which the service takes together. What is
/// wanted afterwards is the title and the lines.
fn change(p: &mut Place, name: &str, what: [Option<&str>; 3], title: &str, lines: &[&str]) -> Check {
    let id = p.make(name, &[])?;
    let first = p.read(&id)?.items.first().and_then(|i| i.units.first()).map(|u| u.id.clone());
    let first = first.filter(|i| !i.is_empty()).ok_or("the paragraph has no id")?;
    let [insert, replace, rename] = what;
    let op =
        |target: &str, action, position, s: &str| Op { target: target.into(), action, position, content: s.into() };
    let ops: Vec<_> = [
        insert.map(|s| op(&first, "insert", Some("after"), s)),
        rename.map(|s| op("title", "replace", None, s)),
        replace.map(|s| op(&first, "replace", None, s)),
    ]
    .into_iter()
    .flatten()
    .collect();
    // Once: an error here is the answer.
    p.w.client.patch(&id, &ops, &[]).map_err(|e| e.to_string())?;
    let look = |p: &Place| -> Result<(String, Vec<String>), String> {
        let d = p.read(&id)?;
        let got = d.units().flat_map(|u| u.lines()).map(|l| l.text()).collect();
        Ok((d.title, got))
    };
    let shows = p.until("the change shows", |p| look(p).map(|g| g.0 == title && g.1 == lines));
    shows.map_err(|e| format!("{e}; instead there is {:?}", look(p)))
}

fn one_insert(p: &mut Place) -> Check {
    change(p, "Insert", [Some("<p>more</p>"), None, None], "Insert", &["first line", "more"])
}
fn one_title(p: &mut Place) -> Check {
    change(p, "Title", [None, None, Some("A & B < C")], "A & B < C", &["first line"])
}
fn replace_more(p: &mut Place) -> Check {
    change(p, "More", [None, Some("<p>new</p><p>more</p>"), None], "More", &["new", "more"])
}
/// Why `merge::plan` puts both in one replacement.
fn insert_replace(p: &mut Place) -> Check {
    match change(p, "Both", [Some("<p>more</p>"), Some("<p>new</p>"), None], "Both", &["new", "more"]) {
        Err(e) if e.contains("500") => Ok(()),
        Err(e) => Err(e),
        Ok(()) => Err("this is taken now: the plan could be simpler".into()),
    }
}
fn insert_title(p: &mut Place) -> Check {
    change(p, "Insert, title", [Some("<p>more</p>"), None, Some("Titled")], "Titled", &["first line", "more"])
}
fn replace_title(p: &mut Place) -> Check {
    change(p, "Replace, title", [None, Some("<p>new</p>"), Some("Titled")], "Titled", &["new"])
}

fn handwriting(p: &mut Place) -> Check {
    // Also far down the page, beyond what 16 bits hold.
    let mut far = stroke(2000);
    far.pts.iter_mut().for_each(|q| q.1 += 40000);
    let sent = [stroke(100), stroke(3000), far];
    let id = p.make("Ink", &sent)?;
    let got = p.read(&id)?;
    ensure!(got.ink.len() == 3, "{} strokes of 3 came back", got.ink.len());
    ensure!(ink::covers(&got.ink, &sent), "the strokes changed on the way");
    ensure!(has(&got, "first line"), "the text is missing");
    Ok(())
}

fn added_ink(p: &mut Place) -> Check {
    let id = p.make("Added ink", &[stroke(100)])?;
    p.ask(|c| c.try_patch_ink(&id, &[stroke(5000)]))?;
    // Wherever the service puts it.
    p.until("the text sent along shows", |p| Ok(p.ask(|c| c.content(Interactive, &id))?.contains("patched")))?;
    let n = p.read(&id)?.ink.len();
    ensure!(n == 1, "there are {n} strokes now: pages may no longer have to be replaced");
    Ok(())
}

fn replaced(p: &mut Place) -> Check {
    let old = p.make("Replaced", &[stroke(100)])?;
    p.edit(&old, |d| d.ink.push(stroke(3000)))?;
    p.send()?;
    let new = p.find(&p.section, "Replaced")?;
    ensure!(new != old, "the page was not written again");
    let got = p.read(&new)?;
    ensure!(
        ink::covers(&got.ink, &[stroke(100), stroke(3000)]) && has(&got, "first line"),
        "the new page lacks something"
    );
    ensure!(p.there(&old)?, "the first version of the day was deleted");
    p.edit(&new, |d| d.ink.push(stroke(6000)))?;
    p.send()?;
    p.until("the second version of the day is gone", |p| Ok(!p.there(&new)?))?;
    ensure!(p.there(&old)?, "the first version of the day was deleted later");
    Ok(())
}

/// What OneNote remembers of a page is not shown to other apps. It belongs to
/// the page, so check all that says that this is still the same page.
fn history(p: &mut Place) -> Check {
    let old = p.make("History", &[stroke(100), stroke(900)])?;
    p.edit(&old, |d| d.items[0].units[0].body = line("changed line"))?;
    p.send()?;
    p.until("the text shows", |p| Ok(has(&p.read(&old)?, "changed line")))?;
    let meta = |p: &Place| -> Result<_, String> {
        let v = p.ask(|c| c.pages(Interactive, &p.section))?;
        Ok(v.into_iter().find(|q| q.id == old))
    };
    p.until("the page is listed", |p| Ok(meta(p)?.is_some()))?;
    let (was, before) = (meta(p)?.unwrap(), p.read(&old)?);

    p.edit(&old, |d| d.ink.push(stroke(3000)))?;
    p.send()?;
    p.named(&old)?;
    p.until("the list has the new title", |p| {
        Ok(meta(p)?.is_some_and(|m| m.title.starts_with("History (replaced 20")))
    })?;
    let (now, after) = (meta(p)?.unwrap(), p.read(&old)?);
    ensure!(now.id == was.id && !was.created.is_empty(), "it is another page");
    ensure!(now.created == was.created, "it was made at {} instead of {}", now.created, was.created);
    ensure!(after.words() == before.words(), "its text changed");
    ensure!(ink::covers(&after.ink, &before.ink) && ink::covers(&before.ink, &after.ink), "its handwriting changed");
    Ok(())
}

fn expired(p: &mut Place) -> Check {
    let mut old = vec![];
    for title in ["Over", "Over, but used"] {
        let id = p.make(title, &[stroke(100)])?;
        p.edit(&id, |d| d.ink.push(stroke(3000)))?;
        p.send()?;
        p.named(&id)?;
        old.push(id);
    }
    p.elsewhere(&old[1], "Used elsewhere")?;
    p.w.refresh().map_err(|e| e.to_string())?;
    ensure!(p.there(&old[0])? && p.there(&old[1])?, "deleted before its time");
    p.sql("UPDATE kept SET at=at-31*86400")?;
    let start = Instant::now();
    while p.w.store.is_kept(&old[0]).map_err(|e| e.to_string())? {
        match p.w.refresh() {
            Ok(()) | Err(Error::Budget | Error::Offline(_)) => {}
            Err(e) => return Err(e.to_string()),
        }
        ensure!(start.elapsed() < p.patience, "it was not deleted");
        std::thread::sleep(p.pause);
    }
    ensure!(!p.w.store.is_kept(&old[1]).map_err(|e| e.to_string())?, "the change elsewhere was not noticed");
    p.until("the page is gone", |p| Ok(!p.there(&old[0])?))?;
    ensure!(p.there(&old[1])?, "a page that someone changed was deleted");
    Ok(())
}

fn apart(p: &mut Place) -> Check {
    let old = p.make("Apart", &[stroke(100), stroke(900)])?;
    p.w.sending.apart.store(true, std::sync::atomic::Ordering::Relaxed);
    p.edit(&old, |d| d.ink.push(stroke(3000)))?;
    let r = p.send();
    p.w.sending.apart.store(false, std::sync::atomic::Ordering::Relaxed);
    r?;
    let to = p.w.store.replaced_sections().map_err(|e| e.to_string())?;
    let kept = to.iter().flat_map(|s| p.w.store.pages_and_kept(s).unwrap_or_default());
    let copy = kept.map(|k| k.0).find(|k| k.title.starts_with("Apart (replaced 20"));
    let Some(copy) = copy else { return Err("there is no copy".into()) };
    let got = p.read(&copy.id)?;
    ensure!(ink::covers(&got.ink, &[stroke(100), stroke(900)]) && got.ink.len() == 2, "its handwriting changed");
    ensure!(has(&got, "first line"), "its text is missing");
    p.until("the original is gone", |p| Ok(!p.there(&old)?))
}

fn moved(p: &mut Place) -> Check {
    let old = p.make("Moved", &[stroke(100)])?;
    let to = p.other.clone();
    let r = p.w.store.move_page(&old, &to).map_err(|e| e.to_string())?;
    ensure!(r.is_some(), "the page cannot be moved");
    p.send()?;
    let new = p.find(&to, "Moved")?;
    p.until("the page is listed in the other section", |p| {
        Ok(p.ask(|c| c.pages(Interactive, &p.other))?.iter().any(|q| q.id == new))
    })?;
    ensure!(p.read(&new)?.ink.len() == 1, "the ink did not come along");
    ensure!(p.w.store.is_kept(&old).map_err(|e| e.to_string())?, "the original was not kept");
    Ok(())
}

fn kept(p: &mut Place) -> Check {
    let old = p.make("Both", &[stroke(100)])?;
    p.elsewhere(&old, "Both, changed elsewhere")?;
    p.edit(&old, |d| d.ink.push(stroke(3000)))?;
    p.send()?;
    let new = p.find(&p.section, "Both (OpenNote)")?;
    ensure!(p.read(&new)?.ink.len() == 2, "our version is not complete");
    ensure!(p.there(&old)?, "the version from elsewhere was deleted");
    ensure!(p.read(&old)?.title == "Both, changed elsewhere", "the version from elsewhere was changed");
    Ok(())
}

fn pictures(p: &mut Place) -> Check {
    const COUNT: usize = 32;
    let mut d = Doc::blank("Pictures");
    for k in 0..COUNT {
        let c = image::Rgb([k as u8 * 7, 90, 200]);
        let mut png = std::io::Cursor::new(vec![]);
        let picture = image::RgbImage::from_pixel(64, 48, c);
        picture.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
        let src = p.w.store.keep_file(png.get_ref()).map_err(|e| e.to_string())?;
        let body = Body::Opaque(View::Image { src, w: 64.0, h: 48.0, alt: format!("picture {k}") });
        let units = vec![Unit { id: format!("new:{k}"), body }];
        let y = 160.0 + k as f32 * 60.0;
        d.items.push(Item { id: format!("new:i{k}"), x: 48.0, y, w: 64.0, outline: false, units });
    }
    d.ink.push(stroke(9000));
    p.w.store.add_pages(&p.section, &[d]).map_err(|e| e.to_string())?;
    let whole = |p: &Place, id: &str| -> Check {
        let got = p.read(id)?;
        let n = got.attachments().len();
        ensure!(n == COUNT && html::waiting_pictures(&got).is_empty(), "{n} of {COUNT} pictures arrived");
        Ok(())
    };
    p.send()?;
    let old = p.find(&p.section, "Pictures")?;
    whole(p, &old)?;
    ensure!(p.w.sending.at_once >= 25, "only {} pictures were taken at once", p.w.sending.at_once);
    p.edit(&old, |d| d.ink.push(stroke(12000)))?;
    p.send()?;
    let new = p.find(&p.section, "Pictures")?;
    ensure!(new != old, "the page was not written again");
    whole(p, &new)
}

fn deleted(p: &mut Place) -> Check {
    let id = p.make("Deleted", &[])?;
    p.w.store.delete_page(&id).map_err(|e| e.to_string())?;
    p.send()?;
    p.until("the page is gone", |p| Ok(!p.there(&id)?))
}
