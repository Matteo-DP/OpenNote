//! Sync engine. Two worker threads share one client and one request budget:
//! one serves the user (open, send, images), one keeps the store up to date.
pub use crate::event::{Event, Notify};
use crate::{
    Error, Result,
    auth::Tokens,
    doc::{Body, Doc, LOCAL_FILE, View},
    fetch::{self, Queue},
    graph::{Client, Priority},
    html, ink, merge,
    observe::Level,
    onenote::good_name,
    split,
    store::{Kept, LOCAL, NAMED, Node, NodeKind, Pending, REPLACED, Store, TO_NAME, local_id, now, parse_base},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

pub enum Cmd {
    Open(String),
    Section(String),
    Resource(String),
    /// Pictures the page in view needs, most urgent first. Replaces those that
    /// were asked for before.
    Pictures(Vec<String>),
    /// Make a notebook, section group or section with this name.
    Make(Option<Node>, NodeKind, String),
    /// Local edits are waiting.
    Push,
    /// Copies are waiting, see `adopt`.
    Copy,
    SignIn,
    Refresh,
}

/// Largest request to make, in bytes. The service refuses about 4 MB.
const UPLOAD: usize = 3_600_000;
/// Parts of a request that makes a page, besides the page itself (documented).
const PARTS: usize = 5;
/// Pictures to add in one request. Fewer when the service does not take them.
const PICTURES: usize = 25;
const REFRESH: Duration = Duration::from_secs(60);
/// Each send costs about four requests out of 380 an hour.
const PUSH_EVERY: Duration = Duration::from_secs(20);
/// Wait for a pause in writing before replacing a page.
pub const INK_QUIET: i64 = 45;
/// The longest such pause, for pages that take many requests.
const LONG_QUIET: i64 = 600;
/// How long an update may take to show up before it is sent again.
const SHOWS_UP: i64 = 60;
const RELIST: i64 = 30 * 60;
/// A page that is opened is read again after this time, whatever its date.
const LOOK_AGAIN: Duration = Duration::from_secs(120);
/// How long a replaced page may take to get its title. After that it is shown
/// as any other page, and never deleted by itself.
const NAMING: i64 = 24 * 3600;

pub struct Engine {
    front: Sender<Cmd>,
    back: Sender<()>,
    copy: Sender<()>,
    live: Arc<AtomicBool>,
    queue: Arc<Queue>,
    apart: Arc<AtomicBool>,
}

impl Drop for Engine {
    /// Stops downloads from reaching the store, e.g. after signing out.
    fn drop(&mut self) {
        self.live.store(false, Ordering::Relaxed);
        self.queue.close();
    }
}

impl Engine {
    /// Copy replaced pages to a section of their own, rather than keep them
    /// where they are.
    pub fn keep_apart(&self, on: bool) {
        self.apart.store(on, Ordering::Relaxed);
    }

    pub fn start(client: Client, store: &Store, cache: PathBuf, notify: Notify) -> Result<Engine> {
        std::fs::create_dir_all(&cache)?;
        let client = Arc::new(client);
        let (front, rx) = channel();
        let (back, brx) = channel();
        let ready = Arc::new(AtomicBool::new(true));
        let apart = Arc::new(AtomicBool::new(false));
        let mk = |store: Store| {
            let mut w = Worker::new(client.clone(), store, cache.clone(), notify.clone());
            w.signed_in = ready.clone();
            w.sending.apart = apart.clone();
            w
        };
        let (mut a, mut b) = (mk(store.sibling()?), mk(store.sibling()?));
        let wake = back.clone();
        std::thread::Builder::new().name("sync-user".into()).spawn(move || a.serve(rx, wake))?;
        std::thread::Builder::new().name("sync-back".into()).spawn(move || b.background(brx))?;
        let mut c = mk(store.sibling()?);
        let (copy, crx) = channel();
        std::thread::Builder::new().name("copy".into()).spawn(move || c.copying(crx))?;
        let _ = copy.send(());
        let queue = Arc::new(Queue::default());
        for n in 0..fetch::THREADS {
            let (q, w) = (queue.clone(), mk(store.sibling()?));
            let work = move || {
                q.serve(Duration::from_secs(5), |url| {
                    let r = w.resource(url);
                    let again = matches!(r, Err(Error::Offline(_) | Error::Budget | Error::SignedOut));
                    let told = if again { Err(Error::Budget) } else { Ok(()) };
                    w.report(r);
                    told
                })
            };
            std::thread::Builder::new().name(format!("fetch-{n}")).spawn(work)?;
        }
        Ok(Engine { front, back, copy, live: ready, queue, apart })
    }
    pub fn send(&self, c: Cmd) {
        // Not behind a page that is being sent.
        let c = match c {
            Cmd::Resource(url) => return self.queue.file(url),
            Cmd::Pictures(urls) => return self.queue.pictures(urls),
            Cmd::Copy => {
                let _ = self.copy.send(());
                return;
            }
            c => c,
        };
        if matches!(c, Cmd::Refresh) {
            let _ = self.back.send(());
        }
        let _ = self.front.send(c);
    }
}

pub struct Worker {
    pub client: Arc<Client>,
    pub store: Store,
    pub cache: PathBuf,
    pub notify: Notify,
    pub signed_in: Arc<AtomicBool>,
    /// Seconds without edits before handwriting is sent.
    pub ink_quiet: i64,
    pub sending: Sending,
}

/// How pages that take several requests are getting along.
pub struct Sending {
    /// Seconds before pictures that did not show up are sent again.
    pub shows_up: i64,
    /// Pictures the service seems to take in one request.
    pub at_once: usize,
    /// Replaced pages go to a section of their own.
    pub apart: Arc<AtomicBool>,
    filling: HashMap<String, Filling>,
    /// When open pages were last read.
    looked: HashMap<String, Instant>,
}

impl Default for Sending {
    fn default() -> Sending {
        Sending {
            shows_up: SHOWS_UP,
            at_once: PICTURES,
            apart: Arc::default(),
            filling: HashMap::new(),
            looked: HashMap::new(),
        }
    }
}

/// Adding pictures to a page that was made without them.
#[derive(Default)]
struct Filling {
    /// Sent last, and when.
    asked: Vec<usize>,
    at: i64,
    /// How many were missing, and how often that did not get better.
    left: usize,
    stuck: u32,
}

pub fn cache_path(dir: &Path, url: &str) -> PathBuf {
    dir.join(Sha256::digest(url).iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// How a page that came back differs from what was sent, without its text.
pub fn compare(sent: &Doc, got: &Doc) -> String {
    let (a, b) = (sent.words(), got.words());
    let lost = sent.ink.iter().filter(|s| !ink::covers(&got.ink, std::slice::from_ref(s))).count();
    let mut v = vec![];
    if lost > 0 || sent.ink.len() > got.ink.len() {
        v.push(format!("{} strokes came back of {}, and {lost} are not recognised", got.ink.len(), sent.ink.len()));
    }
    if a != b {
        let at = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
        v.push(format!("{} words came back of {}, and number {} differs", b.len(), a.len(), at + 1));
    }
    let (a, b) = (sent.attachments().len(), got.attachments().len());
    if a != b {
        v.push(format!("{b} files and pictures came back of {a}"));
    }
    if v.is_empty() { "nothing differs".into() } else { v.join("; ") }
}

/// What became of a page that we knew.
enum Look {
    Gone,
    Changed,
    /// Nobody changed it. This is its content.
    Same(String),
}

/// Nobody changed the page `was` into `is`, as far as the service shows.
fn untouched(was: &Doc, is: &Doc) -> bool {
    was.same(is) && was.has_hidden == is.has_hidden && was.attachments().len() == is.attachments().len()
}

impl Worker {
    pub fn new(client: Arc<Client>, store: Store, cache: PathBuf, notify: Notify) -> Worker {
        Worker {
            client,
            store,
            cache,
            notify,
            signed_in: Arc::new(AtomicBool::new(true)),
            ink_quiet: INK_QUIET,
            sending: Sending::default(),
        }
    }

    /// Read a page once more before it is replaced or deleted. Its date alone
    /// says nothing: at times the service leaves it as it was when a page
    /// changes. So its content decides, and a new date is one more reason to
    /// leave it alone, since some handwriting is not shown to us.
    fn look(&self, id: &str, date: &str, known: Option<&Doc>) -> Result<Look> {
        // The content last, right before whatever is done to the page.
        let read = self.client.stamp(id).and_then(|s| Ok((s, self.client.content(Priority::Interactive, id)?)));
        let (stamp, html) = match read {
            Err(Error::Http(404, _)) => return Ok(Look::Gone),
            r => r?,
        };
        let is = html::parse(&html);
        let why = match known {
            None => "it is not known how it was".into(),
            Some(was) if !untouched(was, &is) => format!("it changed: {}", compare(was, &is)),
            Some(_) if date.is_empty() || stamp != date => format!("its date is {stamp} instead of {date}"),
            Some(_) => return Ok(Look::Same(html)),
        };
        self.client.observers.note(Level::Info, || format!("page {id} is left alone, {why}"));
        Ok(Look::Changed)
    }

    /// The same for the page that `p` replaces.
    fn look_at_old(&self, p: &Pending) -> Result<Look> {
        // A page that moved still has a row of its own.
        let was = self.store.seen(&p.supersedes)?.or_else(|| p.seen.clone());
        let was = was.as_deref().map(parse_base).transpose()?;
        self.look(&p.supersedes, &p.replaced_at, was.as_ref())
    }

    fn check_live(&self) -> Result<()> {
        if self.signed_in.load(Ordering::Relaxed) { Ok(()) } else { Err(Error::SignedOut) }
    }

    fn status(&self, s: impl Into<String>) {
        (self.notify)(Event::Status(s.into()));
    }

    fn report(&self, r: Result<()>) {
        match r {
            Ok(()) => {}
            Err(Error::SignedOut) => {
                if self.signed_in.swap(false, Ordering::Relaxed) {
                    (self.notify)(Event::SignedOut);
                }
            }
            Err(Error::Offline(_)) => self.status("Offline. Changes are saved here and sent later"),
            Err(Error::Budget) => self.status("Paused by the hourly request limit"),
            Err(e) => self.status(e.to_string()),
        }
    }

    fn serve(&mut self, rx: Receiver<Cmd>, wake: Sender<()>) {
        let mut last_push = Instant::now() - Duration::from_secs(60);
        loop {
            // Batch keystrokes: wait for a pause before sending.
            let cmd = match rx.recv_timeout(Duration::from_secs(3)) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let r = match cmd {
                Some(Cmd::SignIn) => {
                    let n = self.notify.clone();
                    let r = self.client.sign_in(|u| n(Event::Browse(u.into())));
                    if r.is_ok() {
                        self.signed_in.store(true, Ordering::Relaxed);
                        self.status("Signed in");
                        let _ = wake.send(());
                    }
                    r
                }
                _ if !self.signed_in.load(Ordering::Relaxed) => continue,
                Some(Cmd::Open(id)) => self.open(&id),
                Some(Cmd::Section(id)) if id.starts_with(LOCAL) => continue,
                Some(Cmd::Section(id)) => self.list(Priority::Interactive, &id, ""),
                Some(Cmd::Make(parent, kind, name)) => self.make(parent.as_ref(), kind, &name),
                Some(Cmd::Push | Cmd::Refresh | Cmd::Resource(_) | Cmd::Pictures(_) | Cmd::Copy) => continue,
                None if last_push.elapsed() >= PUSH_EVERY => {
                    let r = self.push_all();
                    last_push = Instant::now();
                    r
                }
                None => continue,
            };
            self.report(r);
        }
    }

    /// Makes copies when asked, and goes on with those that had to wait.
    fn copying(&mut self, rx: Receiver<()>) {
        let mut pause = REFRESH;
        while !matches!(rx.recv_timeout(pause), Err(RecvTimeoutError::Disconnected)) {
            pause = REFRESH;
            if self.signed_in.load(Ordering::Relaxed)
                && let Err(e) = self.copy_waiting()
            {
                // Not at once again when a page has trouble of its own.
                pause = if matches!(e, Error::Budget | Error::Offline(_)) { REFRESH } else { REFRESH * 5 };
                self.report(Err(e));
            }
        }
    }

    fn background(&mut self, rx: Receiver<()>) {
        loop {
            if self.signed_in.load(Ordering::Relaxed) {
                let r = self.refresh();
                if r.is_ok() {
                    self.summary();
                }
                self.report(r);
            }
            if let Err(RecvTimeoutError::Disconnected) = rx.recv_timeout(REFRESH) {
                return;
            }
        }
    }

    fn summary(&self) {
        let s = match (self.store.pending_count(), self.store.errors()) {
            (_, Ok(Some(e))) => format!("Not sent: {e}"),
            (Ok(0), _) => "Up to date".into(),
            (Ok(n), _) => format!("{n} page{} waiting to be sent", if n == 1 { "" } else { "s" }),
            _ => return,
        };
        self.status(s);
    }

    /// One background pass: hierarchy, changed page lists, changed pages.
    pub fn refresh(&mut self) -> Result<()> {
        let nodes = self.client.nodes(Priority::Background)?;
        self.check_live()?;
        if self.store.set_nodes(&nodes)? {
            (self.notify)(Event::Tree);
        }
        self.expire()?;
        for (id, modified) in self.store.stale_sections(RELIST)? {
            self.list(Priority::Background, &id, &modified)?;
        }
        loop {
            let stale = self.store.stale_pages(20)?;
            if stale.is_empty() {
                return Ok(());
            }
            for id in stale {
                match self.fetch(Priority::Background, &id) {
                    Err(Error::Http(s, m)) => self.store.defer(&id, 900, if s == 404 { "" } else { &m })?,
                    r => r?,
                }
            }
        }
    }

    pub(crate) fn list(&mut self, p: Priority, section: &str, seen: &str) -> Result<()> {
        let pages = self.client.pages(p, section)?;
        self.check_live()?;
        if self.store.set_pages(section, seen, &pages)? {
            (self.notify)(Event::Pages(section.into()));
        }
        Ok(())
    }

    pub(crate) fn fetch(&mut self, p: Priority, id: &str) -> Result<()> {
        // Read the stamp first: a change during the download triggers another.
        let modified = self.store.modified(id)?;
        let html = self.client.content(p, id)?;
        self.check_live()?;
        if let Some(old) = self.store.page(id)?.filter(|o| !o.same(&html::parse(&html))) {
            self.store.keep_version(id, &old, |a| Some(cache_path(&self.cache, a)).filter(|p| p.exists()), false)?;
        }
        if self.store.set_base(id, &html, &modified)? {
            (self.notify)(Event::Page(id.into()));
        }
        Ok(())
    }

    fn open(&mut self, id: &str) -> Result<()> {
        // The date in the list can stay the same when a page changes, so it only
        // says that a page is old, never that it is current.
        let lately = self.sending.looked.get(id).is_some_and(|t| t.elapsed() < LOOK_AGAIN);
        if id.starts_with("local:") || (lately && self.store.is_current(id)?) {
            return Ok(());
        }
        self.fetch(Priority::Interactive, id)?;
        self.sending.looked.insert(id.into(), Instant::now());
        Ok(())
    }

    /// Cut a page that holds more than the service can store. The first part
    /// keeps the page, the others follow as pages of their own.
    fn shorten(&mut self, p: &Pending, local: Doc) -> Result<Doc> {
        let mut sizes = HashMap::new();
        for u in local.units() {
            if let Body::Opaque(View::File { url, .. }) = &u.body {
                sizes.insert(url.clone(), std::fs::metadata(self.download(url)?)?.len() as usize);
            }
        }
        let mut parts = split::split(&local, UPLOAD, |a| sizes.get(a).copied().unwrap_or(0));
        if parts.len() < 2 {
            return Ok(local);
        }
        let first = parts.remove(0);
        let ids = self.store.add_pages(&p.section, &parts)?;
        // Not before all parts are safe: this removes them from the page.
        self.store.save_local(&p.id, &local, &first)?;
        (self.notify)(Event::Pages(p.section.clone()));
        (self.notify)(Event::Page(p.id.clone()));
        self.status(format!("This page holds more than OneNote can store and became {} pages", ids.len() + 1));
        Ok(self.store.page(&p.id)?.unwrap_or(first))
    }

    /// Create a page with its handwriting, and as many pictures and files as
    /// one request takes. `fill` adds the other pictures.
    fn create(&self, section: &str, d: &Doc, created: &str) -> Result<(String, String)> {
        let ink: Vec<_> = d.ink.iter().map(ink::light).collect();
        let html = html::render_page_from(d, created, &|_| true).len();
        let mut room = UPLOAD.saturating_sub(html + if ink.is_empty() { 0 } else { ink::render(&ink).len() });
        let mut parts = PARTS - !ink.is_empty() as usize;
        // Files cannot follow later, so they go first.
        let files: Vec<_> = d.attachments().into_iter().map(|a| (a, !d.is_picture(a))).collect();
        let (mut now, mut full) = (vec![false; files.len()], false);
        for must in [true, false] {
            for (k, (a, _)) in files.iter().enumerate().filter(|f| f.1.1 == must) {
                let size = std::fs::metadata(self.download(a)?)?.len() as usize;
                full |= !must && (size > room || parts == 0);
                if !full {
                    now[k] = true;
                    (room, parts) = (room.saturating_sub(size), parts.saturating_sub(1));
                }
            }
        }
        let html = html::render_page_from(d, created, &|k| !now[k]);
        self.client.observers.note(Level::Info, || {
            let (words, n) = (d.words().len(), now.iter().filter(|n| **n).count());
            format!("new page: {} strokes, {words} words, {n} of {} files and pictures", ink.len(), now.len())
        });
        let send = files.iter().zip(&now).filter(|f| *f.1);
        let send = send.map(|f| Ok(std::fs::read(self.download(f.0.0)?)?)).collect::<Result<Vec<_>>>()?;
        self.client.create(section, &html, &ink, &send)
    }

    /// Add pictures that the page `got` on the server still waits for.
    /// `sent` is the whole page. One request; `confirm` comes back for more.
    fn fill(&mut self, p: &Pending, sent: &Doc, got: &Doc, missing: Vec<(String, usize)>) -> Result<()> {
        let all: Vec<&View> = sent
            .units()
            .filter_map(|u| match &u.body {
                Body::Opaque(v @ (View::Image { .. } | View::File { .. })) => Some(v),
                _ => None,
            })
            .collect();
        let mut f = self.sending.filling.remove(&p.id).unwrap_or_default();
        let late = now() - f.at >= self.sending.shows_up;
        let landed = f.asked.iter().filter(|n| !missing.iter().any(|m| m.1 == **n)).count();
        if !f.asked.is_empty() && landed < f.asked.len() && !late {
            // What was sent last does not show yet.
            self.sending.filling.insert(p.id.clone(), f);
            return self.store.defer(&p.id, 5, "");
        }
        if f.left > 0 && missing.len() >= f.left {
            f.stuck += 1;
        } else {
            f.stuck = 0;
        }
        if landed < f.asked.len() {
            // It took only a part of them.
            self.sending.at_once = self.sending.at_once.min(PARTS);
        }
        f.left = missing.len();
        if f.stuck > 3 {
            // Start again from what is there, but not soon.
            return self.store.defer(&p.id, 3600, "OneNote did not take all pictures yet; nothing was deleted");
        }
        let (mut ops, mut files, mut size) = (vec![], vec![], 0);
        f.asked.clear();
        for (target, n) in missing {
            let Some(View::Image { src, .. }) = all.get(n) else { continue };
            let data = std::fs::read(self.download(src)?)?;
            if !files.is_empty() && (files.len() >= self.sending.at_once || size + data.len() > UPLOAD) {
                break;
            }
            size += data.len();
            let name = format!("picture{n}");
            let content = html::render_picture(all[n], &name);
            ops.push(merge::Op { target, action: "replace", position: None, content });
            files.push((name, data));
            f.asked.push(n);
        }
        if ops.is_empty() {
            return self.store.defer(&p.id, 3600, "the server copy is incomplete; nothing was deleted");
        }
        let there = got.attachments().len();
        self.status(format!("Sending “{}”: {there} of {} pictures", sent.title, all.len()));
        f.at = now();
        let r = self.client.patch(&p.id, &ops, &files);
        let refused = matches!(r, Err(Error::Http(..)));
        if refused {
            f.asked.clear();
            self.sending.at_once = self.sending.at_once.min(PARTS);
        }
        self.sending.filling.insert(p.id.clone(), f);
        match r {
            // The page itself has arrived, so it must not be made again.
            Err(Error::Http(_, m)) => self.store.defer(&p.id, 30, &m),
            Err(e) => Err(e),
            Ok(()) => self.store.mark_acked(&p.id),
        }
    }

    /// The local copy of a resource, downloaded if needed.
    pub(crate) fn download(&self, url: &str) -> Result<PathBuf> {
        if let Some(p) = self.store.local_file(url) {
            return Ok(p);
        }
        let path = cache_path(&self.cache, url);
        if !path.exists() {
            let data = self.client.resource(url)?;
            // Several threads may want the same one.
            let tmp = path.with_extension(format!("{:?}", std::thread::current().id()));
            std::fs::write(&tmp, data)?;
            std::fs::rename(&tmp, &path)?;
        }
        Ok(path)
    }

    /// Make imported notebooks and sections on the server, so that their
    /// pages can follow.
    fn make_waiting(&mut self) -> Result<()> {
        while let Some(n) = self.store.waiting_node()? {
            let known = self.store.nodes()?;
            let parent = known.iter().find(|p| p.id == n.parent);
            if parent.is_none() && !n.parent.is_empty() {
                self.store.defer_node(&n.id, 3600, "the notebook it belongs to is gone")?;
                continue;
            }
            let mut tried = vec![];
            let made = loop {
                let name = good_name(&n.name, &tried);
                match self.client.create_node(parent, n.kind, &name) {
                    // Taken, perhaps by something that is not listed here yet.
                    Err(Error::Http(409, _)) if tried.len() < 6 => tried.push(name),
                    r => break r,
                }
            };
            match made {
                Ok(new) => {
                    self.store.settle_node(&n.id, &new)?;
                    (self.notify)(Event::Moved(n.id, new.id));
                }
                Err(Error::Http(_, m)) => self.store.defer_node(&n.id, 300, &m)?,
                Err(e) => return Err(e),
            }
        }
        for s in self.store.rehome()? {
            (self.notify)(Event::Pages(s));
        }
        Ok(())
    }

    pub fn make(&mut self, parent: Option<&Node>, kind: NodeKind, name: &str) -> Result<()> {
        if let Some(p) = parent.filter(|p| p.id.starts_with(LOCAL)) {
            // Its notebook waits to be made, so this waits with it.
            let n = Node { id: local_id()?, kind, parent: p.id.clone(), name: name.into(), modified: String::new() };
            self.store.add_node(&n)?;
            (self.notify)(Event::Tree);
            (self.notify)(Event::Made(n));
            return Ok(());
        }
        match self.client.create_node(parent, kind, name) {
            Ok(n) => {
                self.store.add_node(&n)?;
                (self.notify)(Event::Tree);
                (self.notify)(Event::Made(n));
            }
            Err(Error::Http(_, m)) => self.status(format!("{name} was not made: {m}")),
            Err(e) => return Err(e),
        }
        Ok(())
    }

    fn resource(&self, url: &str) -> Result<()> {
        self.check_live()?;
        let path = self.download(url)?;
        (self.notify)(Event::Resource { url: url.into(), path });
        Ok(())
    }

    pub fn push_all(&mut self) -> Result<()> {
        self.make_waiting()?;
        let work = self.store.pending()?;
        if work.is_empty() {
            return self.name_kept();
        }
        for p in work {
            let id = p.id.clone();
            match self.push(p) {
                Err(Error::Http(code, m)) => {
                    self.client.observers.note(Level::Error, || format!("page {id} waits after error {code}: {m}"));
                    self.store.unmark_pushed(&id)?;
                    // A page that is too large will not shrink by itself.
                    self.store.defer(&id, if code == 413 { 3600 } else { 300 }, &m)?;
                }
                r => r?,
            }
        }
        self.summary();
        self.name_kept()
    }

    fn push(&mut self, mut p: Pending) -> Result<()> {
        let id = &p.id;
        let new = id.starts_with("local:");
        if p.deleted && !new {
            // Its pictures disappear with it, so keep them for the bin first.
            for a in self.store.deleted_attachments(id)? {
                match self.download(&a) {
                    Ok(_) | Err(Error::Http(..)) => {}
                    Err(e) => return Err(e),
                }
            }
            let cache = self.cache.clone();
            self.store.keep_deleted_attachments(id, |a| Some(cache_path(&cache, a)).filter(|p| p.exists()))?;
            self.client.delete(Priority::Interactive, id)?;
            // Also the older version, if it was still waiting to be replaced.
            if !p.supersedes.is_empty() {
                self.client.delete(Priority::Interactive, &p.supersedes)?;
            }
            return self.store.forget_page(id);
        }
        if p.pushed.is_some() {
            if new {
                // Creation was interrupted. Repeating it may duplicate the
                // page, which is better than losing it.
                return self.store.unmark_pushed(id);
            }
            return self.confirm(&p);
        }
        let Some(local) = p.local.take() else { return Ok(()) };
        if new {
            if p.deleted {
                return self.store.forget_page(id);
            }
            // A moved page: if the original changed elsewhere since, keep it.
            if !p.supersedes.is_empty() && !matches!(self.look_at_old(&p)?, Look::Same(_)) {
                self.store.set_supersedes(id, "", "")?;
                self.status("The page also changed on another device, so the original was kept");
            }
            let local = self.shorten(&p, local)?;
            self.store.mark_pushed(id, None, &local)?;
            let made = self.create(&p.section, &local, &self.store.created(id)?);
            let (real, modified) = made.inspect_err(|_| {
                let _ = self.store.unmark_pushed(id);
            })?;
            self.store.rename_page(id, &real, &modified)?;
            self.store.mark_acked(&real)?;
            (self.notify)(Event::Renamed(id.clone(), real));
            return Ok(());
        }
        let base = p.base.as_deref().map(parse_base).transpose()?.unwrap_or_default();
        if !ink::same(&base.ink, &local.ink) || merge::structural(&base, &local) {
            return self.push_ink(&p, local);
        }
        // Someone else may have added ink the service does not show us, so
        // this page can no longer be rewritten safely.
        let dated = p.owned.is_empty() || self.client.stamp(id)? == p.owned;
        let fresh_html = self.client.content(Priority::Interactive, id)?;
        let fresh = html::parse(&fresh_html);
        let seen = p.seen.as_deref().map(parse_base).transpose()?;
        if !p.owned.is_empty() && !(dated && seen.is_some_and(|s| untouched(&s, &fresh))) {
            self.store.set_owned(id, "")?;
        }
        let ops = merge::plan(&base, &local, &fresh);
        self.client.observers.note(Level::Info, || {
            let all: Vec<_> = ops.iter().map(|o| format!("{} {}", o.action, o.target)).collect();
            format!("page {id}: {} changes: {}", ops.len(), all.join(", "))
        });
        // Once the server differs from the pre-update copy, we have landed.
        self.store.mark_pushed(id, Some(&fresh_html), &local)?;
        if ops.is_empty() {
            self.store.settle(id, &fresh_html)?;
            (self.notify)(Event::Page(id.clone()));
            return Ok(());
        }
        let added = |a: &&str| a.starts_with(LOCAL_FILE) && ops.iter().any(|o| o.content.contains(&html::part_name(a)));
        let files = local
            .attachments()
            .into_iter()
            .filter(added)
            .map(|a| Ok((html::part_name(a), std::fs::read(self.download(a)?)?)))
            .collect::<Result<Vec<_>>>()?;
        match self.client.patch(id, &ops, &files) {
            Ok(()) => self.store.mark_acked(id),
            // Not the connection but this change, so others can go on. It may
            // have arrived all the same: `confirm` finds out, and else sends it
            // again. Not soon, as that may well fail again.
            Err(Error::Offline(m)) if m.starts_with("500") => {
                self.store.defer(id, 300, "Microsoft did not take this change; it is tried again every few minutes")
            }
            // The request may have arrived; `confirm` finds out.
            Err(e @ Error::Offline(_)) => Err(e),
            Err(e) => {
                self.store.unmark_pushed(id)?;
                Err(e)
            }
        }
    }

    /// How many requests it takes to send this page.
    fn rounds(&self, d: &Doc) -> Result<i64> {
        let mut size = 0;
        for a in d.attachments() {
            size += std::fs::metadata(self.download(a)?)?.len() as usize;
        }
        let pictures = d.attachments().len().saturating_sub(PARTS);
        Ok(1 + (size / UPLOAD).max(pictures.div_ceil(self.sending.at_once)) as i64)
    }

    /// Handwriting and the arrangement of blocks can be sent only with a new
    /// page. So write a new version,
    /// verify it (see `confirm`), and only then delete the old one.
    fn push_ink(&mut self, p: &Pending, mut local: Doc) -> Result<()> {
        if p.owned.is_empty() || !local.portable() {
            self.store.defer(
                &p.id,
                3600,
                "this page was made in OneNote and cannot take this change; make a copy of it",
            )?;
            return Ok(());
        }
        // Every version takes all pictures along, and requests are limited:
        // the more it takes, the longer the pause that is waited for.
        let wait = (self.ink_quiet * self.rounds(&local)?).min(LONG_QUIET.max(self.ink_quiet));
        let quiet = now() - p.edited_at;
        if quiet < wait {
            return self.store.defer(&p.id, wait - quiet, "");
        }
        let seen = p.seen.as_deref().map(parse_base).transpose()?;
        let current = match self.look(&p.id, &p.owned, seen.as_ref())? {
            Look::Gone => return Err(Error::Http(404, "this page was deleted on another device".into())),
            Look::Changed => false,
            // `base` still lacks what was added elsewhere during the last
            // send, and so does `local`.
            Look::Same(h) => {
                let base = p.base.as_deref().map(parse_base).transpose()?.unwrap_or_default();
                base.words() == html::parse(&h).words()
            }
        };
        if !current && !local.title.ends_with("(OpenNote)") {
            // Changed elsewhere: leave that version alone and keep both.
            let was = local.clone();
            local.title = format!("{} (OpenNote)", local.title).trim().into();
            self.store.save_local(&p.id, &was, &local)?;
        }
        let local = self.shorten(p, local)?;
        let (real, modified) = self.create(&p.section, &local, &self.store.created(&p.id)?)?;
        self.store.mark_pushed(&p.id, None, &local)?;
        self.store.rename_page(&p.id, &real, &modified)?;
        self.store.set_owned(&real, "")?;
        let (old, stamp) = if current { (p.id.as_str(), p.owned.as_str()) } else { ("", "") };
        self.store.set_supersedes(&real, old, stamp)?;
        self.store.mark_acked(&real)?;
        (self.notify)(Event::Renamed(p.id.clone(), real));
        if !current {
            self.status("This page also changed on another device. Both versions were kept");
        }
        Ok(())
    }

    /// `p` is complete, so the version it replaces has to go: the first of a day
    /// is kept for a while, others are deleted. If it was edited elsewhere
    /// since `p` was made from it, both stay.
    fn retire(&mut self, p: &Pending) -> Result<()> {
        let old = &p.supersedes;
        if self.store.replaced_by_other(old, &p.id)? {
            return self.store.set_supersedes(&p.id, "", ""); // a copy of it is on its way
        }
        // The copy is what is kept.
        let keep = !self.store.is_kept(&p.id)? && !self.store.kept_today(&p.id)?;
        let look = self.look_at_old(p)?;
        let section = self.store.section_of(old)?.unwrap_or_else(|| p.section.clone());
        let html = match look {
            // Deleted already, perhaps by us before a crash.
            Look::Gone => {
                self.store.set_supersedes(&p.id, "", "")?;
                return self.store.forget_page(old);
            }
            Look::Changed => {
                self.store.set_supersedes(&p.id, "", "")?;
                self.status("This page also changed on another device. Both versions were kept");
                // Lists left it out so far.
                return self.list(Priority::Interactive, &section, "");
            }
            Look::Same(h) => h,
        };
        if !keep {
            self.client.delete(Priority::AtOnce, old)?;
            self.store.set_supersedes(&p.id, "", "")?;
            return self.store.forget_page(old);
        }
        if self.sending.apart.load(Ordering::Relaxed)
            && html::parse(&html).portable()
            && let Some(to) = self.section_apart(&section)?
        {
            self.store.keep_copy(&p.id, old, &p.replaced_at, &to, &html)?;
            (self.notify)(Event::Pages(to));
            return Ok(());
        }
        self.store.keep_in_place(&p.id, old, &p.replaced_at, &html)?;
        (self.notify)(Event::Pages(section));
        Ok(())
    }

    /// The section for replaced pages in the notebook of `section`, made if
    /// needed. `None` if that does not work: then they stay in their place.
    fn section_apart(&mut self, section: &str) -> Result<Option<String>> {
        let Some(book) = self.store.notebook_of(section)? else { return Ok(None) };
        let ours = |n: &Node| n.kind == NodeKind::Section && n.parent == book.id && n.name == REPLACED;
        if let Some(n) = self.store.nodes()?.into_iter().find(ours) {
            // One of the user's own stays an ordinary section for as long as
            // it has other pages.
            self.store.mark_replaced_section(&n.id)?;
            return Ok(Some(n.id));
        }
        match self.client.create_node(Some(&book), NodeKind::Section, REPLACED) {
            Ok(n) => {
                self.store.add_node(&n)?;
                self.store.mark_replaced_section(&n.id)?;
                (self.notify)(Event::Tree);
                Ok(Some(n.id))
            }
            Err(Error::Http(..)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Give replaced pages their title, and note their date once it shows.
    fn name_kept(&mut self) -> Result<()> {
        for k in self.store.kept_to_name()? {
            match self.name_one(&k) {
                Err(Error::Http(404, _)) => self.store.forget_page(&k.id)?,
                Err(Error::Http(..)) => self.store.kept_state(&k.id, k.state, 300)?,
                r => r?,
            }
        }
        Ok(())
    }

    fn name_one(&mut self, k: &Kept) -> Result<()> {
        if now() - k.at > NAMING {
            self.store.release_kept(&k.id)?;
            (self.notify)(Event::Pages(k.section.clone()));
            return Ok(());
        }
        let title = k.name();
        if k.state == TO_NAME {
            self.client.patch(&k.id, &[merge::Op::title(&title)], &[])?;
            // Not at once: the date can follow later than the title.
            return self.store.kept_state(&k.id, NAMED, self.sending.shows_up.min(10));
        }
        let stamp = self.client.stamp(&k.id)?;
        let got = html::parse(&self.client.content(Priority::Interactive, &k.id)?);
        if got.title != title {
            // It may never have arrived, so send it again, but not soon.
            let lost = now() - k.at > 600;
            return self.store.kept_state(&k.id, if lost { TO_NAME } else { NAMED }, if lost { 600 } else { 30 });
        }
        let was = k.doc.clone().map(|d| Doc { title, ..d });
        match was.is_some_and(|d| untouched(&d, &got)) {
            true => self.store.settle_kept(&k.id, &stamp, &got),
            // Someone wrote on it just now, or nobody knows how it was.
            false => {
                self.store.release_kept(&k.id)?;
                (self.notify)(Event::Pages(k.section.clone()));
                Ok(())
            }
        }
    }

    /// Delete replaced pages whose time is over, unless someone changed them.
    fn expire(&mut self) -> Result<()> {
        for k in self.store.kept_over()? {
            let section = self.store.section_of(&k.id)?.unwrap_or_default();
            match self.look(&k.id, &k.stamp, k.doc.as_ref())? {
                Look::Gone => self.store.forget_page(&k.id)?,
                Look::Same(_) => {
                    self.client.delete(Priority::AtOnce, &k.id)?;
                    self.store.forget_page(&k.id)?;
                }
                Look::Changed => {
                    self.store.release_kept(&k.id)?;
                    self.status(format!("“{}” changed since it was replaced, so it stays", k.title));
                }
            }
            (self.notify)(Event::Pages(section));
        }
        Ok(())
    }

    /// The service applies updates with a delay. Wait until they show up
    /// rather than letting the old text flash back.
    fn confirm(&mut self, p: &Pending) -> Result<()> {
        // The time first: an edit from elsewhere after it then shows as one,
        // instead of passing for part of what is verified here.
        let read = match p.sent_over.is_some() && p.owned.is_empty() {
            true => Ok(String::new()), // not ours, so the time does not matter
            false => self.client.stamp(&p.id),
        };
        let read = read.and_then(|t| Ok((t, self.client.content(Priority::Interactive, &p.id)?)));
        let (stamp, html) = match read {
            // A page that was just created may not be readable yet.
            Err(Error::Http(404, _)) if p.acked && now() - p.pushed_at < 120 => {
                self.client.observers.note(Level::Info, || format!("page {} cannot be read yet", p.id));
                return self.store.defer(&p.id, 5, "");
            }
            r => r?,
        };
        let landed = match &p.sent_over {
            Some(b) => !html::parse(b).same(&html::parse(&html)),
            None => true,
        };
        let age = now() - p.pushed_at;
        let created = p.sent_over.is_none();
        if let Some(sent) = p.pushed.as_ref().filter(|_| created) {
            // Until every stroke is on the server, our copy is the only one.
            let got = html::parse(&html);
            let missing = html::waiting_pictures(&got);
            if !missing.is_empty() {
                return self.fill(p, sent, &got, missing);
            }
            self.sending.filling.remove(&p.id);
            if !ink::covers(&got.ink, &sent.ink)
                || got.words() != sent.words()
                || got.attachments().len() != sent.attachments().len()
            {
                self.client
                    .observers
                    .note(Level::Info, || format!("page {} after {age} s: {}", p.id, compare(sent, &got)));
                return if age < 300 {
                    self.store.defer(&p.id, (age / 2).clamp(3, 60), "")
                } else {
                    self.store.defer(&p.id, 3600, "the server copy is incomplete; nothing was deleted")
                };
            }
            // The new version has new addresses for the pictures we already
            // have. Keep our copies: requests are scarce, and the originals
            // do not lose quality by being converted again and again.
            for (ours, theirs) in sent.matching_attachments(&got) {
                let from = self.store.local_file(ours).unwrap_or_else(|| cache_path(&self.cache, ours));
                let to = cache_path(&self.cache, theirs);
                // Copy when notes and cache are on different disks.
                if !to.exists() && std::fs::hard_link(&from, &to).is_err() {
                    let _ = std::fs::copy(&from, &to);
                }
            }
            if !p.supersedes.is_empty() {
                self.retire(p)?;
            }
            match self.store.is_kept(&p.id)? {
                true => self.store.settle_kept(&p.id, &stamp, &got)?,
                false => self.store.set_owned(&p.id, &stamp)?,
            }
        } else if landed && !p.owned.is_empty() {
            self.store.set_owned(&p.id, &stamp)?;
        }
        self.client.observers.note(Level::Info, || {
            let what = if landed { "complete" } else { "the change does not show yet" };
            format!("page {} after {age} s: {what}, date {stamp}", p.id)
        });
        if landed || (p.acked && age > 600) {
            self.store.settle(&p.id, &html)?;
            self.store.sweep_files(Duration::from_secs(3600))?;
            (self.notify)(Event::Page(p.id.clone()));
            Ok(())
        } else if !p.acked && age > 60 {
            self.store.unmark_pushed(&p.id) // it never arrived: send again
        } else {
            self.store.defer(&p.id, (age / 2).clamp(3, 60), "")
        }
    }
}

/// Remove the sign-in and the notes of OneNote stored on this computer. Pages
/// with edits that were not sent are kept among the deleted ones; if that
/// fails, nothing is removed. Returns how many were kept.
pub fn sign_out(tokens: &Tokens, cache: &Path, store: &mut Store, client: Option<&Client>) -> Result<usize> {
    std::fs::create_dir_all(cache)?;
    // Their pictures cannot be downloaded later, so try now, for a while.
    let end = Instant::now() + Duration::from_secs(60);
    'pages: for id in store.unsent()? {
        let d = store.page(&id)?.unwrap_or_default();
        for a in d.attachments().into_iter().filter(|a| store.local_file(a).is_none()) {
            let path = cache_path(cache, a);
            let Some(c) = client.filter(|_| !path.exists() && Instant::now() < end) else { continue };
            match c.resource(a) {
                Ok(data) => {
                    let tmp = path.with_extension("tmp");
                    std::fs::write(&tmp, data)?;
                    std::fs::rename(tmp, path)?;
                }
                Err(Error::Http(..)) => {}
                Err(_) => break 'pages, // no connection: go on with what is here
            }
        }
    }
    let kept = store.keep_unsent(|a| Some(cache_path(cache, a)).filter(|p| p.exists()))?;
    tokens.clear();
    let _ = std::fs::remove_dir_all(cache);
    std::fs::create_dir_all(cache)?;
    store.wipe()?;
    Ok(kept)
}
