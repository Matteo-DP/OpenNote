//! Keeping our own notebooks the same as on our server. One thread sends what
//! changed here at once, one waits for news, and two fetch files.
//!
//! The store works without any of this: it only has more to send later.
use crate::{
    Error, Result,
    event::{Event, Notify},
    fetch,
    observe::Observers,
    records::Record,
    store::{Store, Touched, files_in},
    wire::{Done, Hello, News, Push, Pushed, Put, VERSION},
};
use serde::de::DeserializeOwned;
use std::{
    collections::HashSet,
    io::Write,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

/// How long the server may hold a request until there is news, in seconds.
const WAIT: u64 = 25;
/// In one request.
const RECORDS: usize = 500;
const BYTES: usize = 4 << 20;
const LARGEST_FILE: u64 = 1 << 30;
const FILE_THREADS: usize = 2;
/// Seconds between attempts while the server cannot be reached.
const PAUSES: [u64; 5] = [1, 2, 5, 15, 30];

/// The address of a server as it is used, if it is safe to send notes there.
pub fn good_address(s: &str) -> Result<String> {
    let s = s.trim();
    let full = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let (scheme, rest) = full.split_once("://").unwrap_or_default();
    let host = rest.split('/').next().unwrap_or("");
    let name = if host.starts_with('[') { host.split_inclusive(']').next() } else { host.split(':').next() };
    let here = matches!(name, Some("localhost" | "127.0.0.1" | "[::1]"));
    if host.is_empty() || host.contains('@') || s.contains(|c: char| c.is_whitespace() || "?#".contains(c)) {
        return Err(Error::Other("this is not the address of a server".into()));
    }
    match scheme {
        "https" => Ok(full.trim_end_matches('/').into()),
        "http" if here => Ok(full.trim_end_matches('/').into()),
        _ => Err(Error::Other("the address has to start with https://, or notes could be read on the way".into())),
    }
}

/// One server, and the right to use it.
pub struct Link {
    pub observers: Observers,
    http: ureq::Agent,
    address: String,
    token: String,
}

type Answer = std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>;

impl Link {
    pub fn new(address: &str, token: &str) -> Result<Link> {
        let observers = Observers::log();
        let http = ureq::Agent::config_builder()
            .middleware(observers.clone())
            .http_status_as_error(false)
            // The token goes to this server only.
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(10)))
            .user_agent("opennote")
            .build()
            .into();
        Ok(Link { observers, http, address: good_address(address)?, token: token.trim().into() })
    }

    fn url(&self, path: &str) -> String {
        format!("{}/v1/{path}", self.address)
    }

    fn check(r: Answer) -> Result<ureq::http::Response<ureq::Body>> {
        let mut r = r.map_err(|e| Error::Offline(e.to_string()))?;
        match r.status().as_u16() {
            200..=299 => Ok(r),
            401 => Err(Error::SignedOut),
            // A proxy whose server is down.
            c @ (502..=504) => Err(Error::Offline(format!("the server answered {c}"))),
            c => Err(Error::Http(c, r.body_mut().read_to_string().unwrap_or_default().chars().take(200).collect())),
        }
    }

    fn read<T: DeserializeOwned>(r: Answer) -> Result<T> {
        let mut r = Self::check(r)?;
        let s = r.body_mut().with_config().limit(256 << 20).read_to_string();
        Ok(serde_json::from_str(&s.map_err(|e| Error::Offline(e.to_string()))?)?)
    }

    fn get(&self, path: &str, secs: u64) -> Answer {
        self.http
            .get(self.url(path))
            .header("Authorization", format!("Bearer {}", self.token))
            .config()
            .timeout_global(Some(Duration::from_secs(secs)))
            .build()
            .call()
    }

    pub fn hello(&self) -> Result<Hello> {
        let h: Hello = Self::read(self.get("hello", 20))?;
        match h.version {
            VERSION => Ok(h),
            v if v > VERSION => Err(Error::Other("this version of OpenNote is too old for the server".into())),
            _ => Err(Error::Other("the server is too old for this version of OpenNote".into())),
        }
    }

    pub fn push(&self, changes: Vec<Put>) -> Result<Vec<Done>> {
        let n = changes.len();
        let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
        z.write_all(&serde_json::to_vec(&Push { changes })?)?;
        let r = self
            .http
            .post(self.url("changes"))
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", "application/json")
            .header("Content-Encoding", "gzip")
            .config()
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .send(z.finish()?.as_slice());
        let p: Pushed = Self::read(r)?;
        match p.results.len() == n {
            true => Ok(p.results),
            false => Err(Error::Other("the server answered something else".into())),
        }
    }

    pub fn news(&self, since: u64, wait: u64) -> Result<News> {
        Self::read(self.get(&format!("changes?since={since}&wait={wait}"), wait + 60))
    }

    pub fn file(&self, name: &str) -> Result<Vec<u8>> {
        let mut r = Self::check(self.get(&format!("files/{name}"), 1800))?;
        r.body_mut().with_config().limit(LARGEST_FILE).read_to_vec().map_err(|e| Error::Offline(e.to_string()))
    }

    /// Whether the server has a file already.
    fn has(&self, name: &str) -> Result<bool> {
        let r = self
            .http
            .head(self.url(&format!("files/{name}")))
            .header("Authorization", format!("Bearer {}", self.token))
            .config()
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .call();
        match Self::check(r) {
            Err(Error::Http(404, _)) => Ok(false),
            r => r.map(|_| true),
        }
    }

    pub fn send_file(&self, name: &str, path: &std::path::Path) -> Result<()> {
        if self.has(name)? {
            return Ok(());
        }
        let r = self
            .http
            .put(self.url(&format!("files/{name}")))
            .header("Authorization", format!("Bearer {}", self.token))
            .config()
            .timeout_global(Some(Duration::from_secs(1800)))
            .build()
            .send(std::fs::File::open(path)?);
        Self::check(r).map(drop)
    }
}

/// Whether the server is known to be the one we think it is.
#[derive(Default)]
struct Greeted {
    done: bool,
    /// Counts how often everything had to be compared again.
    turn: u64,
}

/// One connection to the store, and what all threads share.
pub struct Worker {
    pub link: Arc<Link>,
    pub store: Store,
    pub notify: Notify,
    greeted: Arc<Mutex<Greeted>>,
    live: Arc<AtomicBool>,
    /// Files the server has for certain, and since when we asked. It removes
    /// those that go unused, so this is not true for ever.
    there: HashSet<String>,
    checked: Instant,
}

impl Worker {
    pub fn new(link: Arc<Link>, store: Store, notify: Notify) -> Worker {
        let live = Arc::new(AtomicBool::new(true));
        Worker {
            link,
            store,
            notify,
            greeted: Default::default(),
            live,
            there: HashSet::new(),
            checked: Instant::now(),
        }
    }

    fn twin(&self) -> Result<Worker> {
        Ok(Worker {
            link: self.link.clone(),
            store: self.store.sibling()?,
            notify: self.notify.clone(),
            greeted: self.greeted.clone(),
            live: self.live.clone(),
            there: HashSet::new(),
            checked: Instant::now(),
        })
    }

    /// Make sure this is the server that our numbers are from. Returns the
    /// turn, which `take_in` wants to see again.
    fn greet(&mut self) -> Result<u64> {
        let mut g = self.greeted.lock().unwrap_or_else(|e| e.into_inner());
        if !g.done {
            let h = self.link.hello()?;
            let known = self.store.own_state("server")?;
            let cursor: u64 = self.store.own_state("cursor")?.and_then(|c| c.parse().ok()).unwrap_or(0);
            if known.as_ref().is_some_and(|k| *k != h.server) || h.last < cursor {
                self.store.forget_server()?;
                g.turn += 1;
            }
            self.store.set_own_state("server", &h.server)?;
            g.done = true;
        }
        Ok(g.turn)
    }

    /// After trouble it may be another server that answers.
    fn doubt(&self) {
        self.greeted.lock().unwrap_or_else(|e| e.into_inner()).done = false;
    }

    /// Store what the server said, unless its numbers no longer count.
    fn take_in(&mut self, turn: u64, v: &[Record], cursor: Option<u64>) -> Result<()> {
        let greeted = self.greeted.clone();
        let g = greeted.lock().unwrap_or_else(|e| e.into_inner());
        if g.turn != turn || !self.live.load(Ordering::Relaxed) {
            return Ok(());
        }
        let t = self.store.received(v, cursor)?;
        drop(g);
        self.tell(t);
        Ok(())
    }

    fn tell(&self, t: Touched) {
        if t.tree {
            (self.notify)(Event::Tree);
        }
        t.sections.into_iter().for_each(|s| (self.notify)(Event::Pages(s)));
        t.pages.into_iter().for_each(|p| (self.notify)(Event::Page(p)));
        if t.unread {
            self.report(&Ok(()));
        }
    }

    /// Send all that changed here. Returns how much that was.
    pub fn push(&mut self) -> Result<usize> {
        if self.checked.elapsed() > Duration::from_secs(24 * 3600) {
            self.there.clear();
            self.checked = Instant::now();
        }
        let mut n = 0;
        loop {
            let turn = self.greet()?;
            let v = self.store.outgoing(RECORDS, BYTES)?;
            if v.is_empty() || !self.live.load(Ordering::Relaxed) {
                return Ok(n);
            }
            n += v.len();
            // First the files, so no other device looks for one in vain.
            for name in v.iter().filter(|c| !c.0.gone).flat_map(|c| files_in(&c.0.value)) {
                if self.there.contains(name) {
                    continue;
                }
                let path = self.store.local_file(&format!("{}{name}", crate::doc::LOCAL_FILE));
                if let Some(p) = path.filter(|p| p.exists()) {
                    self.link.send_file(name, &p)?;
                    self.there.insert(name.into());
                }
            }
            let changes = v.iter().map(|(record, base)| Put { record: record.clone(), base: *base }).collect();
            let results = self.link.push(changes)?;
            let mut stay = vec![];
            let mut news = vec![];
            for ((r, _), d) in v.into_iter().zip(results) {
                match d.conflict {
                    // A page that changed there after all.
                    Some(_) if r.gone && r.kind == crate::records::Kind::Page => stay.push(r.id),
                    Some(theirs) => news.push(theirs),
                    None => news.push(Record { rev: d.rev, at: d.at, ..r }),
                }
            }
            self.take_in(turn, &news, None)?;
            for id in stay {
                self.store.undelete(&id)?;
                (self.notify)(Event::Tree);
                if let Some(s) = self.store.section_of(&id)? {
                    (self.notify)(Event::Pages(s));
                }
            }
        }
    }

    /// Take in what is new, waiting for it up to `wait` seconds.
    pub fn pull(&mut self, wait: u64) -> Result<()> {
        loop {
            let turn = self.greet()?;
            let since = self.store.own_state("cursor")?.and_then(|c| c.parse().ok()).unwrap_or(0);
            let news = self.link.news(since, wait)?;
            if news.records.is_empty() {
                return Ok(());
            }
            self.take_in(turn, &news.records, Some(news.cursor))?;
            if !news.more {
                return Ok(());
            }
        }
    }

    pub fn fetch(&self, address: &str) -> Result<()> {
        let Some(path) = self.store.local_file(address) else { return Ok(()) };
        if !path.exists() {
            let name = address.trim_start_matches(crate::doc::LOCAL_FILE);
            let data = self.link.file(name)?;
            // The name says what has to be in it.
            if self.store.keep_file(&data)? != address {
                return Err(Error::Offline("a file was damaged on the way".into()));
            }
        }
        (self.notify)(Event::Resource { url: address.into(), path });
        Ok(())
    }

    fn say(&self, s: impl Into<String>) {
        if self.live.load(Ordering::Relaxed) {
            (self.notify)(Event::Server(s.into()));
        }
    }

    fn report(&self, r: &Result<()>) {
        match r {
            Ok(()) => match self.store.has_unread().and_then(|u| Ok((u, self.store.own_waiting()?))) {
                Ok((true, _)) => self.say("Your server has changes that this version of OpenNote cannot read"),
                Ok((_, 0)) => self.say(""),
                Ok((_, n)) => self.say(format!("{n} changes on their way to your server")),
                Err(e) => self.say(e.to_string()),
            },
            Err(Error::Offline(_)) => self.say("Your server cannot be reached. Changes are saved here"),
            Err(Error::SignedOut) => self.say("Your server does not know this device. Connect again from the menu"),
            Err(e) => self.say(format!("Your server: {e}")),
        }
    }

    fn sending(&mut self, rx: Receiver<()>) {
        let mut failed = 0;
        loop {
            let pause = if failed == 0 { 60 } else { PAUSES[(failed - 1).min(PAUSES.len() - 1)] };
            match rx.recv_timeout(Duration::from_secs(pause)) {
                Err(RecvTimeoutError::Disconnected) => return,
                // All that was asked for meanwhile goes together.
                _ => while rx.try_recv().is_ok() {},
            }
            if !self.live.load(Ordering::Relaxed) {
                return;
            }
            let r = self.push().map(drop);
            failed = if r.is_ok() { 0 } else { failed + 1 };
            if r.is_err() {
                self.doubt();
            }
            self.report(&r);
        }
    }

    /// Try what another build of OpenNote set aside.
    fn read_again(&mut self) -> Result<()> {
        let greeted = self.greeted.clone();
        let g = greeted.lock().unwrap_or_else(|e| e.into_inner());
        if !self.live.load(Ordering::Relaxed) {
            return Ok(());
        }
        let t = self.store.read_again(crate::BUILD)?;
        drop(g);
        self.tell(t);
        Ok(())
    }

    fn listening(&mut self, send: Sender<()>) {
        // Here, because it can take a while and nobody should wait for it.
        let r = self.read_again();
        if r.is_err() {
            self.report(&r);
        }
        let mut failed = 0;
        while self.live.load(Ordering::Relaxed) {
            // The first answer comes at once, to know whether it works.
            let r = self.pull(if failed == 0 { WAIT } else { 0 });
            if r.is_ok() {
                if failed > 0 {
                    // Back again: send what had to wait.
                    let _ = send.send(());
                    self.report(&r);
                }
                failed = 0;
                continue;
            }
            self.doubt();
            self.report(&r);
            let secs = PAUSES[failed.min(PAUSES.len() - 1)];
            failed += 1;
            // In small steps, so that this ends soon when it has to.
            for _ in 0..secs * 5 {
                if !self.live.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

/// The threads. They end when this is dropped.
pub struct OwnEngine {
    send: Sender<()>,
    live: Arc<AtomicBool>,
    queue: Arc<fetch::Queue>,
}

impl Drop for OwnEngine {
    fn drop(&mut self) {
        self.live.store(false, Ordering::Relaxed);
        self.queue.close();
    }
}

impl OwnEngine {
    pub fn start(link: Link, store: &Store, notify: Notify) -> Result<OwnEngine> {
        let first = Worker::new(Arc::new(link), store.sibling()?, notify);
        let live = first.live.clone();
        let (send, rx) = channel();
        let queue = Arc::new(fetch::Queue::default());
        for n in 0..FILE_THREADS {
            let (q, w) = (queue.clone(), first.twin()?);
            std::thread::Builder::new().name(format!("own-file-{n}")).spawn(move || {
                q.serve(Duration::from_secs(5), |a| {
                    let r = w.fetch(a);
                    if let Err(e) = &r {
                        w.say(format!("A file did not arrive: {e}"));
                    }
                    r
                })
            })?;
        }
        let (mut a, mut b) = (first.twin()?, first);
        let again = send.clone();
        std::thread::Builder::new().name("own-send".into()).spawn(move || a.sending(rx))?;
        std::thread::Builder::new().name("own-news".into()).spawn(move || b.listening(again))?;
        let _ = send.send(());
        Ok(OwnEngine { send, live, queue })
    }
    /// There is something to send.
    pub fn push(&self) {
        let _ = self.send.send(());
    }
    pub fn file(&self, address: String) {
        self.queue.file(address);
    }
    /// Pictures the page in view needs, instead of those asked for before.
    pub fn pictures(&self, addresses: Vec<String>) {
        self.queue.pictures(addresses);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_go_only_where_nobody_can_read_along() {
        assert_eq!(good_address(" notes.example.org/ ").unwrap(), "https://notes.example.org");
        for ok in ["https://a.b/opennote", "http://localhost:7270", "http://127.0.0.1:1", "http://[::1]:7270"] {
            assert_eq!(good_address(ok).unwrap(), ok);
        }
        for bad in [
            "",
            "http://notes.example.org",
            "http://localhost.evil.org",
            "http://localhost@evil.org",
            "http://127.0.0.1:80@evil.org",
            "ftp://a.b",
            "https://",
            "https://a b",
            "https://a.b/?x",
        ] {
            assert!(good_address(bad).is_err(), "{bad}");
        }
    }
}
