//! Several devices and a real server, over the network of this computer.
use opennote_core::{
    Error,
    doc::{Body, Doc, Unit, View, fresh_id},
    event::Event,
    ink::Stroke,
    own_sync::{Link, OwnEngine, Worker},
    records::{Kind, Record},
    store::{NodeKind, Store, is_own},
    wire::Put,
};
use opennote_server::db::Db;
use opennote_testkit::{
    diagram::{compare, expect_file},
    fixture::{self, Folder},
    trace::{Recorder, Recording},
};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

struct Server {
    rec: Recording,
    run: Option<tokio::runtime::Runtime>,
    dir: PathBuf,
    port: u16,
}
impl Server {
    fn start(dir: PathBuf) -> Server {
        let mut s = Server { rec: Recording::new("server", Recorder::default()), run: None, dir, port: 0 };
        s.up();
        s
    }
    /// On the port it had before, if any.
    fn up(&mut self) {
        let run = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let mut tries = 0;
        let l = loop {
            match run.block_on(tokio::net::TcpListener::bind(("127.0.0.1", self.port))) {
                Ok(l) => break l,
                Err(e) if tries > 50 => panic!("{e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
            tries += 1;
        };
        self.port = l.local_addr().unwrap().port();
        let dir = self.dir.clone();
        run.spawn(async move { opennote_server::serve(l, &dir).await });
        self.run = Some(run);
    }
    fn down(&mut self) {
        self.run.take().unwrap().shutdown_timeout(Duration::from_secs(2));
    }
    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
    fn device(&self, name: &str) -> String {
        Db::open(&self.dir).unwrap().add_device(name).unwrap()
    }
}

struct Device {
    rec: Recorder,
    name: String,
    w: Worker,
    link: Arc<Link>,
    events: Arc<Mutex<Vec<Event>>>,
    _dir: Folder,
}
impl Device {
    fn new(s: &Server, name: &str, test: &str) -> Device {
        let dir = Folder::new(&format!("{test}-{name}"));
        let link = Arc::new(Link::new(&s.url(), &s.device(name)).unwrap());
        link.observers.add(s.rec.recorder.between(name, "Our server"));
        let events = Arc::new(Mutex::new(vec![]));
        let e = events.clone();
        let store = Store::open(&dir.join("notes.db")).unwrap();
        let w = Worker::new(link.clone(), store, Arc::new(move |x| e.lock().unwrap().push(x)));
        let (rec, name) = (s.rec.recorder.clone(), name.to_string());
        Device { rec, name, w, link, events, _dir: dir }
    }
    fn sync(&mut self) {
        self.w.push().unwrap();
        self.w.pull(0).unwrap();
    }
    fn page(&self, id: &str) -> Doc {
        self.w.store.page(id).unwrap().unwrap()
    }
    fn edit(&mut self, id: &str, f: impl FnOnce(&mut Doc)) {
        self.rec.note(&self.name, &format!("the user edits page {id}"));
        fixture::edit(&mut self.w.store, id, f);
    }
}

fn text(t: &str) -> Unit {
    Unit { id: fresh_id("new:"), body: fixture::line(t) }
}
fn stroke(n: i32) -> Stroke {
    let pts = (0..20).map(|i| (n * 40 + i * 10, 3000 + i, 9000)).collect();
    let color = "#1d3f8c".into();
    Stroke { id: fresh_id(""), pts, width: 60, height: 60, color, transparency: 0, highlighter: false, rect: false }
}

/// Two devices that have the same notebook with one page.
fn pair(s: &Server, test: &str) -> (Device, Device, String, String) {
    let (mut a, mut b) = (Device::new(s, "Laptop", test), Device::new(s, "Tablet", test));
    let book = a.w.store.add_own_node(NodeKind::Notebook, "", "Book").unwrap().id;
    let sec = a.w.store.add_own_node(NodeKind::Section, &book, "Section").unwrap().id;
    let id = a.w.store.create_page(&sec, "Page").unwrap();
    a.sync();
    b.sync();
    (a, b, sec, id)
}
fn agree(a: &mut Device, b: &mut Device) {
    (0..3).for_each(|_| {
        a.sync();
        b.sync();
    });
    let nodes = |d: &Device| d.w.store.nodes().unwrap();
    assert_eq!(nodes(a), nodes(b));
    for n in nodes(a) {
        let pages = |d: &Device| {
            d.w.store.pages(&n.id).unwrap().into_iter().map(|p| (p.id, p.title, p.level)).collect::<Vec<_>>()
        };
        assert_eq!(pages(a), pages(b), "in {}", n.name);
        for p in pages(a) {
            assert_eq!(a.page(&p.0), b.page(&p.0), "page {}", p.1);
        }
    }
    assert_eq!((a.w.store.own_waiting().unwrap(), b.w.store.own_waiting().unwrap()), (0, 0));
}

#[test]
fn what_one_writes_the_other_reads() {
    let dir = Folder::new("basic");
    let s = Server::start(dir.to_path_buf());
    let (mut a, mut b, sec, id) = pair(&s, "basic");
    assert_eq!(b.w.store.pages(&sec).unwrap()[0].title, "Page");
    // On both at once, without a connection.
    a.edit(&id, |d| {
        d.ink.push(stroke(1));
        d.title = "Renamed".into();
    });
    b.edit(&id, |d| {
        d.ink.push(stroke(2));
        d.items[0].units.push(text("from b"));
    });
    b.events.lock().unwrap().clear();
    agree(&mut a, &mut b);
    let d = a.page(&id);
    assert_eq!((d.ink.len(), d.title.as_str(), d.plain().trim()), (2, "Renamed", "from b"));
    let events = b.events.lock().unwrap().clone();
    assert!(events.contains(&Event::Page(id.clone())) && events.contains(&Event::Pages(sec.clone())), "{events:?}");
    // The same paragraph on both.
    let unit = d.items[0].units[1].id.clone();
    let change = |t: &'static str| {
        let unit = unit.clone();
        move |d: &mut Doc| {
            let u = d.items[0].units.iter_mut().find(|u| u.id == unit).unwrap();
            u.body = text(t).body;
        }
    };
    a.edit(&id, change("a says"));
    b.edit(&id, change("b says"));
    agree(&mut a, &mut b);
    assert_eq!(a.page(&id).plain().split_whitespace().collect::<Vec<_>>().join(" "), "a says b says");
    assert!(!b.w.store.search(&format!("versions:{id}"), "", 9).unwrap().is_empty(), "how it was before is kept");
    // Pages and sections removed on one, used on the other.
    let other = b.w.store.create_page(&sec, "Added meanwhile").unwrap();
    a.w.store.delete_node(&sec).unwrap();
    agree(&mut a, &mut b);
    let left = a.w.store.pages(&sec).unwrap();
    assert_eq!(left.iter().map(|p| &p.id).collect::<Vec<_>>(), [&other], "the section stays for the new page");
    a.w.store.delete_page(&other).unwrap();
    b.edit(&other, |d| d.ink.push(stroke(3)));
    b.sync();
    a.w.push().unwrap();
    agree(&mut a, &mut b);
    assert_eq!(a.page(&other).ink.len(), 1, "written on before the removal arrived");
}

#[test]
fn files_come_before_what_needs_them() {
    let dir = Folder::new("files");
    let s = Server::start(dir.to_path_buf());
    let (mut a, mut b, _, id) = pair(&s, "files");
    let src = a.w.store.keep_file(b"a picture").unwrap();
    let v = View::Image { src: src.clone(), w: 10.0, h: 10.0, alt: String::new() };
    a.edit(&id, |d| d.items[0].units.push(Unit { id: fresh_id("new:"), body: Body::Opaque(v) }));
    agree(&mut a, &mut b);
    let path = b.w.store.local_file(&src).unwrap();
    assert!(!path.exists());
    b.w.fetch(&src).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"a picture");
    assert!(b.events.lock().unwrap().contains(&Event::Resource { url: src.clone(), path }));
    // Damaged on the way, or not a file at all.
    let wrong = dir.join("wrong");
    std::fs::write(&wrong, b"something else").unwrap();
    let name = "ab".repeat(32);
    assert!(matches!(a.link.send_file(&name, &wrong), Err(Error::Http(400, _))));
    assert!(matches!(a.link.file(&name), Err(Error::Http(404, _))));
    assert!(matches!(a.link.file("..%2f..%2fopennote.db"), Err(Error::Http(404, _))));
    let left = std::fs::read_dir(dir.join("files/ab")).unwrap().count();
    assert_eq!(left, 0, "no pieces stay behind");
}

#[test]
fn files_that_no_page_uses_are_removed_in_the_end() {
    let dir = Folder::new("sweep");
    let s = Server::start(dir.to_path_buf());
    let (mut a, mut b, _, id) = pair(&s, "sweep");
    let src = a.w.store.keep_file(b"a picture").unwrap();
    let name = src.trim_start_matches("opennote:").to_string();
    let v = View::Image { src: src.clone(), w: 10.0, h: 10.0, alt: String::new() };
    let unit = Unit { id: fresh_id("new:"), body: Body::Opaque(v) };
    let (first, again) = (unit.clone(), Unit { id: fresh_id("new:"), ..unit });
    a.edit(&id, |d| d.items[0].units.push(first));
    agree(&mut a, &mut b);
    let there = dir.join("files").join(&name[..2]).join(&name);
    let mut db = Db::open(&dir).unwrap();
    assert_eq!((db.sweep(0).unwrap(), there.exists()), (0, true), "a page uses it");
    a.edit(&id, |d| drop(d.items[0].units.pop()));
    agree(&mut a, &mut b);
    assert_eq!((db.sweep(1).unwrap(), there.exists()), (0, true), "unused from now on");
    std::thread::sleep(Duration::from_millis(2100));
    // Asking for it starts the time again.
    b.w.fetch(&src).unwrap();
    assert_eq!((db.sweep(1).unwrap(), there.exists()), (0, true), "wanted a moment ago");
    std::thread::sleep(Duration::from_millis(2100));
    assert_eq!((db.sweep(1).unwrap(), there.exists()), (1, false));
    // Needed after all, by a device that still has it.
    b.edit(&id, |d| d.items[0].units.push(again));
    agree(&mut a, &mut b);
    assert_eq!(std::fs::read(&there).unwrap(), b"a picture");
    assert_eq!((db.sweep(0).unwrap(), there.exists()), (0, true));
}

#[test]
fn only_known_devices_get_in() {
    let dir = Folder::new("tokens");
    let s = Server::start(dir.to_path_buf());
    let (mut a, ..) = pair(&s, "tokens");
    for bad in ["", "x", &"0".repeat(64)] {
        let l = Link::new(&s.url(), bad).unwrap();
        assert!(matches!(l.hello(), Err(Error::SignedOut)));
        assert!(matches!(l.news(0, 0), Err(Error::SignedOut)));
        assert!(matches!(l.push(vec![]), Err(Error::SignedOut)));
        assert!(matches!(l.file(&"ab".repeat(32)), Err(Error::SignedOut)));
    }
    let db = Db::open(&s.dir).unwrap();
    assert!(
        db.add_device("Laptop").is_err() && db.remove_device("Laptop").unwrap() && !db.remove_device("Laptop").unwrap()
    );
    assert!(matches!(a.w.pull(0), Err(Error::SignedOut)));
    let raw = std::fs::read(s.dir.join("opennote.db")).unwrap();
    let token = s.device("c");
    assert!(!raw.windows(64).any(|w| w == token.as_bytes()), "tokens are not kept");
}

#[test]
fn a_backup_can_be_put_back() {
    let (dir, copy) = (Folder::new("backup"), Folder::new("backup-copy"));
    let mut s = Server::start(dir.to_path_buf());
    let (mut a, mut b, _, id) = pair(&s, "backup");
    let src = a.w.store.keep_file(b"kept").unwrap();
    let v = View::Image { src, w: 1.0, h: 1.0, alt: String::new() };
    a.edit(&id, |d| d.items[0].units.push(Unit { id: fresh_id("new:"), body: Body::Opaque(v) }));
    a.sync();
    let db = Db::open(&dir).unwrap();
    assert_eq!((db.backup(&copy).unwrap(), db.backup(&copy).unwrap()), (1, 0));
    // Written after the backup, and known to both devices.
    a.edit(&id, |d| d.ink.push(stroke(1)));
    agree(&mut a, &mut b);
    s.down();
    s.dir = copy.to_path_buf();
    s.up();
    // The connections they had are gone.
    let _ = (a.w.pull(0), b.w.pull(0));
    let again = |d: &mut Device| {
        let link = d.link.clone();
        let store = d.w.store.sibling().unwrap();
        d.w = Worker::new(link, store, Arc::new(|_| {}));
    };
    again(&mut a);
    again(&mut b);
    agree(&mut a, &mut b);
    assert_eq!(a.page(&id).ink.len(), 1);
    assert!(Db::open(&copy).unwrap().since(0).unwrap().records.len() >= 6, "the server has everything again");
}

/// A page as a device would send it.
fn page_put(id: &str, value: &str) -> Put {
    let (page, id, ord, value) = (id.into(), id.into(), "40000000".into(), value.into());
    Put { record: Record { page, kind: Kind::Page, id, ord, value, gone: false, rev: 0, at: 0 }, base: 0 }
}
const PAGE: &str = r#"{"title":"T","section":"own:s","level":0,"created":""}"#;

#[test]
fn the_server_takes_only_sound_records() {
    let dir = Folder::new("sound");
    let s = Server::start(dir.to_path_buf());
    let link = Link::new(&s.url(), &s.device("a")).unwrap();
    let refused = |p: Put| matches!(link.push(vec![p]), Err(Error::Http(400, _)));
    assert!(refused(page_put("1-of-onenote", PAGE)) && refused(page_put("", PAGE)));
    let node = |id: &str| {
        let mut p = page_put(id, r#"{"name":"N","what":0,"parent":""}"#);
        (p.record.page, p.record.kind) = (String::new(), Kind::Node);
        p
    };
    assert!(refused(node("1-of-onenote")) && !refused(node("own:n")));
    assert!(refused(page_put("own:p", "null")) && refused(page_put("own:p", "[1]")));
    for ord in ["", "400000000", "40000000A"] {
        let mut p = page_put("own:p", PAGE);
        p.record.ord = ord.into();
        assert!(refused(p), "{ord}");
    }
    assert!(!refused(page_put("own:p", PAGE)));
}

#[test]
fn one_unreadable_record_does_not_stop_the_rest() {
    let dir = Folder::new("unread");
    let s = Server::start(dir.to_path_buf());
    let (mut a, mut b, sec, id) = pair(&s, "unread");
    // Perhaps from a newer version: a paragraph of a kind unknown here.
    let was = b.page(&id).items[0].units[0].id.clone();
    let all = Db::open(&s.dir).unwrap().since(0).unwrap().records;
    let r = all.into_iter().find(|r| r.kind == Kind::Unit && r.id == was).unwrap();
    let base = r.rev;
    let new = Record { value: r#"{"item":"i","body":{"Song":[]}}"#.into(), ..r };
    a.link.push(vec![Put { record: new.clone(), base }]).unwrap();
    // Changed here at the same time: sending ends, and does not write over it.
    b.edit(&id, |d| d.items[0].units[0].body = text("mine").body);
    b.w.push().unwrap();
    assert_eq!((b.w.store.has_unread().unwrap(), b.w.store.own_waiting().unwrap()), (true, 1));
    let there = Db::open(&s.dir).unwrap().since(0).unwrap().records;
    assert!(there.iter().any(|r| r.id == new.id && r.value == new.value));
    // Everything else goes on, also for a new device.
    a.w.store.create_page(&sec, "After").unwrap();
    a.w.push().unwrap();
    b.w.pull(0).unwrap();
    let mut c = Device::new(&s, "c", "unread");
    c.w.pull(0).unwrap();
    for d in [&b, &c] {
        assert_eq!(d.w.store.pages(&sec).unwrap().len(), 2);
    }
    assert_eq!(b.page(&id).plain().trim(), "mine");
    // As if another build set this aside, which the one that runs can read.
    let value = PAGE.replace("own:s", &sec);
    let page = Record { rev: 1, ..page_put("own:later", &value).record };
    c.w.store.set_own_state("unread:1:own:later:own:later", &serde_json::to_string(&page).unwrap()).unwrap();
    let link = Link::new(&s.url(), &s.device("again")).unwrap();
    let _engine = OwnEngine::start(link, &c.w.store, Arc::new(|_| {})).unwrap();
    let t = Instant::now();
    while c.w.store.pages(&sec).unwrap().len() < 3 {
        assert!(t.elapsed() < Duration::from_secs(5), "it is read by the thread");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Random edits on two devices, with answers that get lost and a server that
/// restarts. In the end both have the same, and no writing is lost.
fn storm(seed: u64) {
    let dir = Folder::new(&format!("storm{seed}"));
    let mut s = Server::start(dir.to_path_buf());
    let (a, b, _, id) = pair(&s, &format!("storm{seed}"));
    let mut both = [a, b];
    let mut state = seed;
    let mut roll = move |n: usize| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) as usize % n.max(1)
    };
    let (mut drawn, mut erased): (HashSet<String>, HashSet<String>) = Default::default();
    for step in 0..250 {
        let d = &mut both[roll(2)];
        match roll(12) {
            0..5 => d.edit(&id, |d| {
                let k = stroke(step);
                drawn.insert(k.id.clone());
                d.ink.push(k);
            }),
            5 => {
                let n = roll(100);
                d.edit(&id, |d| {
                    if !d.ink.is_empty() {
                        erased.insert(d.ink.remove(n % d.ink.len()).id);
                    }
                })
            }
            6 => {
                let n = roll(100);
                d.edit(&id, |d| {
                    if !d.ink.is_empty() {
                        let n = n % d.ink.len();
                        d.ink[n].pts.iter_mut().for_each(|p| p.0 += step);
                    }
                })
            }
            7 => {
                let n = roll(100);
                d.edit(&id, |d| {
                    let v = &mut d.items[0].units;
                    let n = n % v.len();
                    v.insert(n, text(&format!("line {step}")));
                })
            }
            8 => {
                let n = roll(100);
                d.edit(&id, |d| {
                    let v = &mut d.items[0].units;
                    let n = n % v.len();
                    v[n].body = text(&format!("edited {step}")).body;
                })
            }
            // Sent, but the answer does not arrive.
            9 => {
                let v = d.w.store.outgoing(7, 1 << 20).unwrap();
                let _ = d
                    .link
                    .push(v.into_iter().map(|(record, base)| opennote_core::wire::Put { record, base }).collect());
            }
            10 => d.sync(),
            _ => d.w.pull(0).unwrap(),
        }
        if step == 120 {
            s.down();
            s.up();
            // Connections that were kept are of no use now.
            both.iter_mut().for_each(|d| drop(d.w.pull(0)));
        }
    }
    let [a, b] = &mut both;
    agree(a, b);
    let left: HashSet<String> = a.page(&id).ink.into_iter().map(|s| s.id).collect();
    let lost: Vec<_> = drawn.difference(&left).filter(|k| !erased.contains(*k)).collect();
    assert!(lost.is_empty(), "seed {seed}: {lost:?}");
    let doc = a.page(&id);
    let ids: HashSet<_> = doc.units().map(|u| &u.id).collect();
    assert_eq!(ids.len(), doc.units().count());
}

#[test]
fn nothing_is_lost_in_a_storm() {
    // Each has its own server and folders, so they can run side by side.
    let all: Vec<_> = (1..=8).map(|n| std::thread::spawn(move || storm(n * 7919))).collect();
    all.into_iter().for_each(|t| t.join().unwrap());
}

#[test]
fn live() {
    let dir = Folder::new("live");
    let mut s = Server::start(dir.to_path_buf());
    let (mut a, b, _, id) = pair(&s, "live");
    let (tell, news) = mpsc::channel();
    let tell = Mutex::new(tell);
    let on = |l: &Arc<Link>, d: &Device, tell: Option<Mutex<mpsc::Sender<Event>>>| {
        let _ = l;
        let link = Link::new(&s.url(), &s.device(&fresh_id("x"))).unwrap();
        let notify = Arc::new(move |e| {
            if let Some(t) = &tell {
                let _ = t.lock().unwrap().send(e);
            }
        });
        OwnEngine::start(link, &d.w.store, notify).unwrap()
    };
    let (ea, _eb) = (on(&a.link, &a, None), on(&b.link, &b, Some(tell)));
    std::thread::sleep(Duration::from_millis(300));
    let mut times = vec![];
    for n in 0..20 {
        while news.try_recv().is_ok() {}
        let t = Instant::now();
        a.edit(&id, |d| d.ink.push(stroke(n)));
        ea.push();
        while news.recv_timeout(Duration::from_secs(5)).expect("news in time") != Event::Page(id.clone()) {}
        times.push(t.elapsed());
        assert_eq!(b.page(&id).ink.len(), n as usize + 1);
    }
    times.sort();
    println!("one stroke, saved here and stored there: median {:.1?}, worst {:.1?}", times[10], times[19]);
    assert!(times[10] < Duration::from_millis(500), "{times:?}");
    // The server goes away for a moment.
    s.down();
    a.edit(&id, |d| d.ink.push(stroke(50)));
    ea.push();
    std::thread::sleep(Duration::from_millis(300));
    s.up();
    let t = Instant::now();
    while b.page(&id).ink.len() < 21 {
        assert!(t.elapsed() < Duration::from_secs(20), "it arrives after all");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(is_own(&id));
}

/// Such as adding a device while the server starts for the first time.
#[test]
fn a_new_folder_can_be_opened_twice_at_once() {
    for n in 0..20 {
        let dir = Folder::new(&format!("twice-{n}"));
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    start.wait();
                    Db::open(&dir).unwrap();
                });
            }
        });
    }
}

/// The diagram in `docs/flows`. After a change that is meant:
/// `UPDATE_EXPECT=1 cargo test -p opennote-server --test devices two_devices`.
#[test]
fn two_devices_write_on_one_page() {
    let dir = Folder::new("flow");
    let s = Server::start(dir.to_path_buf());
    let (mut a, mut b, _, id) = pair(&s, "flow");
    s.rec.recorder.take();
    a.edit(&id, |d| d.ink.push(stroke(1)));
    b.edit(&id, |d| d.ink.push(stroke(2)));
    a.sync();
    b.sync();
    a.sync();
    assert_eq!((a.page(&id).ink.len(), b.page(&id).ink.len()), (2, 2));
    for who in ["Laptop", "Tablet"] {
        s.rec.recorder.note(who, "has both strokes");
    }
    compare(
        &s.rec.recorder,
        expect_file!["../../../docs/flows/two-devices.md"],
        "Two devices write on the same page",
        "With our own server. Each device sends only its own changes and then asks for what is new since the last time. \
         In the application the second request waits at the server until there is news.",
    );
}
