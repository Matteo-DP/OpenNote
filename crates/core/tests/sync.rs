//! End-to-end sync against an in-process imitation of the OneNote endpoints.
use opennote_core::{
    auth::Tokens,
    doc::*,
    graph::Client,
    html,
    ink::{self, Stroke},
    store::{NodeKind, OWN, Store, is_own},
    sync::*,
};
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

#[derive(Default)]
struct Server {
    pages: HashMap<String, (String, u32)>, // html, version
    next_id: u32,
    patches: Vec<serde_json::Value>,
    fail: Option<u16>,
    fail_once: Option<u16>,
    revoked: bool,
    tokens: usize,
    paged: bool,
    requests: usize,
    ink: HashMap<String, String>,
    files: HashMap<String, String>,
    file_reads: usize,
    drop_ink: bool,
    /// Data parts it takes in one update, if limited; ignores the others.
    most_parts: Option<usize>,
    largest: usize,
    made: usize,
    /// Sections of pages outside "s".
    homes: HashMap<String, String>,
    nodes: Vec<(String, String)>,
    no_links: bool,
    /// A page whose content it does not hand out.
    locked: Option<String>,
    /// A page that someone else edits right after it was read.
    edited_after_read: Option<String>,
}

impl Server {
    /// Give elements without an id a fresh one, as the service does.
    fn with_ids(&mut self, s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(p) = rest.find('<') {
            out.push_str(&rest[..p]);
            rest = &rest[p..];
            let end = rest.find('>').unwrap();
            let tag = &rest[..end];
            let name: String = tag[1..].chars().take_while(|c| c.is_alphanumeric()).collect();
            if ["p", "h1", "h2", "ul", "ol", "li", "div", "img", "object", "table"].contains(&&*name)
                && !tag.contains(" id=")
            {
                self.next_id += 1;
                out.push_str(&format!("<{name} id=\"{name}:n{}\"{}", self.next_id, &tag[1 + name.len()..]));
            } else {
                out.push_str(tag);
            }
            rest = &rest[end..];
        }
        out + rest
    }
    fn patch(&mut self, id: &str, ops: serde_json::Value) {
        let mut h = self.pages[id].0.clone();
        for o in ops.as_array().unwrap() {
            let (t, action) = (o["target"].as_str().unwrap(), o["action"].as_str().unwrap());
            let content = self.with_ids(o["content"].as_str().unwrap());
            if t == "title" {
                let (a, b) = (h.find("<title>").unwrap() + 7, h.find("</title>").unwrap());
                h.replace_range(a..b, &content);
                continue;
            }
            let at = h.find(&format!("id=\"{t}\"")).unwrap_or_else(|| panic!("no target {t}"));
            let start = h[..at].rfind('<').unwrap();
            let name: String = h[start + 1..].chars().take_while(|c| c.is_alphanumeric()).collect();
            let close = format!("</{name}>");
            let end = start + h[start..].find(&close).unwrap() + close.len();
            match (action, o["position"].as_str()) {
                ("replace", _) => h.replace_range(start..end, &content),
                ("insert", Some("before")) => h.insert_str(start, &content),
                ("insert", _) => h.insert_str(end, &content),
                ("append", _) => h.insert_str(end - close.len(), &content),
                a => panic!("{a:?}"),
            }
        }
        self.patches.push(ops);
        let p = self.pages.get_mut(id).unwrap();
        *p = (h, p.1 + 1);
    }
    fn handle(&mut self, method: &str, path: &str, body: &str) -> (u16, String) {
        self.requests += 1;
        self.largest = self.largest.max(body.len());
        if body.len() > 4_000_000 {
            return (413, r#"{"error":{"message":"too large"}}"#.into());
        }
        if path.ends_with("/token") {
            self.tokens += 1;
            return match self.revoked {
                true => (400, r#"{"error":"invalid_grant"}"#.into()),
                false => (200, r#"{"access_token":"t","expires_in":3600}"#.into()),
            };
        }
        if let Some(f) = self.fail_once.take().or(self.fail) {
            return (f, r#"{"error":{"message":"nope"}}"#.into());
        }
        let host = path.split_once("|").map_or("", |p| p.0).to_string();
        let path = path.split_once("/me/onenote/").unwrap().1;
        let parts: Vec<&str> = path.split(['/', '?']).collect();
        match (method, &parts[..]) {
            _ if path.matches("$expand").count() > 2 => {
                (400, r#"{"error":{"message":"The result of parsing $expand was too deep"}}"#.into())
            }
            ("GET", ["sectionGroups", "g", "sectionGroups", ..]) => (
                200,
                r#"{"value":[{"id":"g2","displayName":"G2","sections":[{"id":"s2","displayName":"S2"}]}]}"#.into(),
            ),
            ("GET", ["sectionGroups", ..]) => (200, r#"{"value":[]}"#.into()),
            ("POST", ["notebooks" | "sectionGroups", ..]) => {
                let name = serde_json::from_str::<serde_json::Value>(body).unwrap()["displayName"]
                    .as_str()
                    .unwrap()
                    .to_string();
                if self.nodes.iter().any(|n| *n == (path.to_string(), name.clone())) {
                    return (409, r#"{"error":{"message":"name taken"}}"#.into());
                }
                if name.contains('?') {
                    return (400, r#"{"error":{"message":"bad name"}}"#.into());
                }
                self.nodes.push((path.to_string(), name.clone()));
                (201, serde_json::json!({"id": format!("node{}", self.nodes.len()), "displayName": name}).to_string())
            }
            ("GET", ["sections", ..]) if self.no_links && path.contains("links") => (400, "{}".into()),
            ("GET", ["notebooks", ..]) => {
                let made = |at: &str| {
                    let v = self.nodes.iter().enumerate().filter(|n| n.1.0 == at);
                    v.map(|(i, n)| (format!("node{}", i + 1), n.1.clone())).collect::<Vec<_>>()
                };
                let sections = |book: &str| {
                    let v = made(&format!("notebooks/{book}/sections")).into_iter();
                    v.map(|(id, n)| serde_json::json!({"id": id, "displayName": n})).collect::<Vec<_>>()
                };
                let mut books = vec![serde_json::json!({
                    "id": "n", "displayName": "N", "sections": sections("n"),
                    "sectionGroups": [{"id": "g", "displayName": "G",
                        "sections": [{"id": "s", "displayName": "S", "lastModifiedDateTime": "1"}]}]
                })];
                for (id, n) in made("notebooks") {
                    books.push(serde_json::json!({"id": id, "displayName": n, "sections": sections(&id),
                                                  "sectionGroups": []}));
                }
                (200, serde_json::json!({ "value": books }).to_string())
            }
            ("GET", ["sections", sec, "pages", ..]) => {
                let v: Vec<_> = self
                    .pages
                    .iter()
                    .filter(|(id, _)| self.homes.get(*id).map_or("s", |h| h) == *sec)
                    .map(|(id, p)| {
                        serde_json::json!({"links": {"oneNoteWebUrl": {"href": format!("https://web/{id}")}}, "id": id, "title": html::parse(&p.0).title, "level": 0, "order": 0,
                                           "lastModifiedDateTime": p.1.to_string()})
                    })
                    .collect();
                let v: Vec<serde_json::Value> = v;
                if self.paged && !path.contains("skip") {
                    // First part, and a link to the rest.
                    let next = format!("http://{host}/v1.0/me/onenote/{path}&skip=1");
                    return (200, serde_json::json!({"value": &v[..1], "@odata.nextLink": next}).to_string());
                }
                let v = if self.paged { &v[1..] } else { &v[..] };
                (200, serde_json::json!({ "value": v }).to_string())
            }
            ("GET", ["resources", id, ..]) => {
                self.file_reads += 1;
                match self.files.get(*id) {
                    Some(f) => (200, f.clone()),
                    None => (404, "{}".into()),
                }
            }
            ("GET", ["pages", id, "content", ..]) if self.locked.as_deref() == Some(id) => {
                (403, r#"{"error":{"message":"locked"}}"#.into())
            }
            ("GET", ["pages", id, "content", ..]) => match self.pages.get(*id) {
                Some(p) if self.ink.contains_key(*id) => (
                    200,
                    format!(
                        "--B\r\nContent-Type: text/html\r\n\r\n{}\r\n--B\r\nContent-Type: application/inkml+xml\r\n\r\n{}\r\n--B--",
                        p.0, self.ink[*id]
                    ),
                ),
                Some(p) => (200, p.0.clone()),
                None => (404, "{}".into()),
            },
            ("GET", ["pages", id, ..]) => match self.pages.get(*id) {
                Some(p) => (200, serde_json::json!({"id": id, "lastModifiedDateTime": p.1.to_string()}).to_string()),
                None => (404, "{}".into()),
            },
            ("PATCH", ["pages", id, "content"]) => {
                let mut body = body.to_string();
                if body.starts_with("--") {
                    let mut parts = body.split("\r\n--").map(|p| p.split_once("\r\n\r\n").unwrap_or((p, "")));
                    let mut json = parts.next().unwrap().1.to_string();
                    let most = self.most_parts.unwrap_or(usize::MAX);
                    for (head, data) in parts.filter(|p| p.0.contains("name=")).take(most) {
                        let name = head.split_once("name=\"").unwrap().1.split('"').next().unwrap();
                        self.made += 1;
                        let key = format!("{id}-x{}", self.made);
                        self.files.insert(key.clone(), data.into());
                        let url = format!("http://{host}/v1.0/me/onenote/resources/{key}/$value");
                        json = json.replace(&format!("name:{name}"), &url);
                    }
                    if self.most_parts.is_some() {
                        // What it did not take changes nothing.
                        let mut ops: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
                        ops.retain(|o| !o["content"].as_str().unwrap().contains("name:"));
                        json = serde_json::to_string(&ops).unwrap();
                    }
                    body = json;
                }
                self.patch(id, serde_json::from_str(&body).unwrap());
                (204, String::new())
            }
            ("POST", ["sections", sec, "pages"]) => {
                self.made += 1;
                let id = format!("made{}", self.made);
                self.homes.insert(id.clone(), sec.to_string());
                let mut body = body.to_string();
                // Store each data part as a resource, and point the page to it.
                for n in 0.. {
                    let Some((_, p)) = body.split_once(&format!("name=\"part{n}\"")) else { break };
                    let data = p.split_once("\r\n\r\n").unwrap().1.split("\r\n--").next().unwrap().to_string();
                    let url = format!("http://{host}/v1.0/me/onenote/resources/{id}-{n}/$value");
                    self.files.insert(format!("{id}-{n}"), data);
                    body = body.replace(&format!("name:part{n}\""), &format!("{url}\""));
                }
                if !body.contains("inkml") && body.starts_with("--") {
                    body = body.split_once("\r\n\r\n").unwrap().1.split("\r\n--").next().unwrap().into();
                }
                if let Some((a, b)) = body.clone().split_once("name=\"presentation-onenote-inkml\"") {
                    let xml = b.split_once("\r\n\r\n").unwrap().1.split("\r\n--").next().unwrap();
                    if !self.drop_ink {
                        self.ink.insert(id.clone(), xml.into());
                    }
                    body = a.split_once("\r\n\r\n").unwrap().1.split("\r\n--").next().unwrap().into();
                }
                let h = self.with_ids(&body);
                self.pages.insert(id.clone(), (h, 1));
                (201, serde_json::json!({"id": id, "lastModifiedDateTime": "1"}).to_string())
            }
            ("DELETE", ["pages", id]) => {
                // Resources disappear together with their page.
                self.files.retain(|k, _| !k.starts_with(&format!("{id}-")));
                self.pages.remove(*id);
                (204, String::new())
            }
            x => panic!("unexpected {x:?}"),
        }
    }
}

struct Rig {
    srv: Arc<Mutex<Server>>,
    w: Worker,
    dir: PathBuf,
    url: String,
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn rig(name: &str, body: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("opennote-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("token"), "refresh").unwrap();
    let srv = Arc::new(Mutex::new(Server::default()));
    srv.lock().unwrap().pages.insert(
        "p".into(),
        (format!("<html><head><title>T</title></head><body><div id=\"d\">{body}</div></body></html>"), 1),
    );
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let s2 = srv.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let mut c = c.unwrap();
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut first = String::new();
            r.read_line(&mut first).unwrap();
            let (mut len, mut host) = (0, String::new());
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_lowercase().strip_prefix("host:") {
                    host = v.trim().into();
                }
                if let Some(v) = h.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut b = vec![0; len];
            r.read_exact(&mut b).unwrap();
            let mut f = first.split(' ');
            let (m, p) = (f.next().unwrap(), f.next().unwrap());
            let (code, out) = s2.lock().unwrap().handle(m, &format!("{host}|{p}"), &String::from_utf8_lossy(&b));
            {
                let mut s = s2.lock().unwrap();
                if m == "GET" && s.edited_after_read.as_ref().is_some_and(|id| p.contains(&format!("/{id}/content"))) {
                    let id = s.edited_after_read.take().unwrap();
                    let page = s.pages.get_mut(&id).unwrap();
                    *page = (page.0.replace("</title>", " edited</title>"), page.1 + 1);
                }
            }
            let n = if code == 204 { String::new() } else { format!("Content-Length: {}\r\n", out.len()) };
            let t = if out.starts_with("--B") { "Content-Type: multipart/mixed; boundary=B\r\n" } else { "" };
            write!(c, "HTTP/1.1 {code} X\r\n{t}{n}Connection: close\r\n\r\n{out}").unwrap();
        }
    });
    let store = Store::open(&dir.join("db")).unwrap();
    let client = Client::with_urls("id", Tokens::file_only(dir.clone()), &format!("{url}/v1.0"), &url);
    let w = Worker {
        client: Arc::new(client),
        store,
        cache: dir.clone(),
        notify: Arc::new(|_| {}),
        signed_in: Arc::new(AtomicBool::new(true)),
        ink_quiet: 0,
        sending: Default::default(),
    };
    let mut r = Rig { srv, w, dir, url };
    r.w.sending.shows_up = 0;
    r.w.refresh().unwrap();
    r
}

impl Rig {
    fn doc(&self, id: &str) -> Doc {
        self.w.store.page(id).unwrap().unwrap()
    }
    fn texts(&self, id: &str) -> Vec<String> {
        self.doc(id).units().flat_map(|u| u.lines()).map(Line::text).collect()
    }
    fn server_texts(&self, id: &str) -> Vec<String> {
        let h = self.srv.lock().unwrap().pages[id].0.clone();
        html::parse(&h).units().flat_map(|u| u.lines()).map(Line::text).collect()
    }
    fn server_edit(&self, from: &str, to: &str) {
        let mut s = self.srv.lock().unwrap();
        let p = s.pages.get_mut("p").unwrap();
        assert!(p.0.contains(from));
        *p = (p.0.replace(from, to), p.1 + 1);
    }
    /// The mock never says that a section changed, so list it here.
    fn fetch_again(&mut self) {
        let list = self.w.client.pages(opennote_core::graph::Priority::Interactive, "s").unwrap();
        self.w.store.set_pages("s", "", &list).unwrap();
        self.w.refresh().unwrap();
    }
    fn sync(&mut self) {
        for _ in 0..3 {
            self.w.push_all().unwrap();
        }
        self.w.refresh().unwrap();
    }
}

fn line(t: &str) -> Body {
    let mut l = Line::default();
    l.push(t, Style::default());
    Body::Text(l)
}

const BODY: &str = "<p id=\"a\">one</p><p id=\"b\">two</p><table id=\"t\"><tr><td>x</td></tr></table>";

#[test]
fn edits_reach_the_server_as_small_patches() {
    let mut r = rig("edit", BODY);
    let prev = r.doc("p");
    let mut d = prev.clone();
    d.title = "New & title".into();
    d.items[0].units[1].body = line("TWO");
    d.items[0].units.insert(2, Unit { id: "new:1".into(), body: line("three") });
    assert!(r.w.store.save_local("p", &prev, &d).unwrap());
    r.sync();
    assert_eq!(r.server_texts("p"), ["one", "TWO", "three"]);
    assert_eq!(r.texts("p"), ["one", "TWO", "three"]);
    assert_eq!(r.doc("p").title, "New & title");
    assert_eq!(r.w.store.pending_count().unwrap(), 0);
    let s = r.srv.lock().unwrap();
    assert_eq!(s.patches.len(), 1);
    assert_eq!(s.patches[0].as_array().unwrap().len(), 3);
    assert!(s.pages["p"].0.contains("<table id=\"t\"><tr><td>x</td></tr></table>"));
}

#[test]
fn concurrent_edits_are_merged_or_kept() {
    let mut r = rig("merge", BODY);
    let prev = r.doc("p");
    let mut d = prev.clone();
    d.items[0].units[1].body = line("mine");
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.server_edit(">one<", ">ONE<");
    r.sync();
    assert_eq!(r.texts("p"), ["ONE", "mine"]);

    let prev = r.doc("p");
    let mut d = prev.clone();
    d.items[0].units[0].body = line("local one");
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.server_edit(">ONE<", ">remote one<");
    r.sync();
    assert_eq!(r.texts("p"), ["remote one", "local one", "mine"]);
}

#[test]
fn server_change_under_an_open_editor_is_not_reverted() {
    let mut r = rig("open", BODY);
    let prev = r.doc("p"); // the editor loaded this
    r.server_edit(">one<", ">ONE<");
    r.w.refresh().unwrap(); // downloaded while the editor holds old text
    // Second download only happens when the list is re-read; force it.
    let h = r.srv.lock().unwrap().pages["p"].0.clone();
    r.w.store.set_base("p", &h, "2").unwrap();
    let mut d = prev.clone();
    d.items[0].units[1].body = line("typed");
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.sync();
    assert_eq!(r.server_texts("p"), ["ONE", "typed"]);
}

#[test]
fn typing_while_a_send_is_in_flight() {
    let mut r = rig("flight", BODY);
    let prev = r.doc("p");
    let mut d = prev.clone();
    d.items[0].units.push(Unit { id: "new:1".into(), body: line("hel") });
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.w.push_all().unwrap(); // sent, not confirmed
    let mut e = d.clone();
    e.items[0].units[3].body = line("hello");
    r.w.store.save_local("p", &d, &e).unwrap();
    r.server_edit(">one<", ">ONE<");
    r.w.push_all().unwrap(); // confirmed, ids rewritten
    // The editor still uses its original ids.
    let mut f = e.clone();
    f.items[0].units[3].body = line("hello!");
    r.w.store.save_local("p", &e, &f).unwrap();
    r.sync();
    assert_eq!(r.server_texts("p"), ["ONE", "two", "hello!"]);
    assert_eq!(r.texts("p"), ["ONE", "two", "hello!"]);
}

#[test]
fn create_edit_delete_page() {
    let mut r = rig("create", BODY);
    let id = r.w.store.create_page("s", "Fresh").unwrap();
    let prev = r.doc(&id);
    let mut d = prev.clone();
    d.items[0].units[0].body = line("first");
    r.w.store.save_local(&id, &prev, &d).unwrap();
    r.sync();
    assert!(r.w.store.page(&id).unwrap().is_none());
    assert!(!r.w.store.save_local(&id, &prev, &d).unwrap());
    assert_eq!(r.server_texts("made1"), ["first"]);
    assert_eq!(r.w.store.search("fres", "", 9).unwrap()[0].id, "made1");
    // The editor carries on with the ids it had.
    let mut e = d.clone();
    e.items[0].units[0].body = line("first!");
    assert!(r.w.store.save_local("made1", &d, &e).unwrap());
    r.sync();
    assert_eq!(r.server_texts("made1"), ["first!"]);
    r.w.store.delete_page("made1").unwrap();
    r.sync();
    assert_eq!(r.srv.lock().unwrap().pages.len(), 1);
}

#[test]
fn failures_keep_the_edit_and_do_not_hammer() {
    let mut r = rig("fail", BODY);
    let prev = r.doc("p");
    let mut d = prev.clone();
    d.items[0].units[0].body = line("kept");
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.srv.lock().unwrap().fail = Some(400);
    r.w.push_all().unwrap();
    let n = r.srv.lock().unwrap().requests;
    r.w.push_all().unwrap();
    assert_eq!(r.srv.lock().unwrap().requests, n, "deferred after a rejection");
    assert_eq!(r.texts("p"), ["kept", "two"]);
    // Rate limited: requests stop until the pause is over.
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.srv.lock().unwrap().fail = Some(429);
    assert!(r.w.push_all().is_err());
    let n = r.srv.lock().unwrap().requests;
    assert!(r.w.push_all().is_err());
    assert_eq!(r.srv.lock().unwrap().requests, n);
    assert_eq!(r.w.store.pending_count().unwrap(), 1);
}

fn stroke(x: i32) -> Stroke {
    Stroke {
        id: String::new(),
        pts: vec![(x, 5000, 9000), (x + 300, 5200, 20000)],
        width: 70,
        height: 70,
        color: "#1D3F8C".into(),
        transparency: 0,
        highlighter: false,
        rect: false,
    }
}

impl Rig {
    fn draw(&mut self, id: &str, f: impl Fn(&mut Vec<Stroke>)) {
        let prev = self.doc(id);
        let mut d = prev.clone();
        f(&mut d.ink);
        assert!(self.w.store.save_local(id, &prev, &d).unwrap());
    }
    fn server_ink(&self, id: &str) -> usize {
        ink::parse(&self.srv.lock().unwrap().ink[id]).0.len()
    }
    fn server_ids(&self) -> Vec<String> {
        let mut v: Vec<_> = self.srv.lock().unwrap().pages.keys().cloned().collect();
        v.sort();
        v
    }
}

#[test]
fn existing_handwriting_is_read() {
    let mut r = rig("inkread", BODY);
    r.srv.lock().unwrap().ink.insert("p".into(), ink::render(&[stroke(1), stroke(900)]));
    r.server_edit(">one<", ">ONE<");
    let h = r.w.client.content(opennote_core::graph::Priority::Interactive, "p").unwrap();
    r.w.store.set_base("p", &h, "2").unwrap();
    assert_eq!(r.doc("p").ink, [stroke(1), stroke(900)]);
    assert_eq!(r.texts("p"), ["ONE", "two"]);
    // A page made elsewhere is never rewritten.
    assert!(!r.w.store.can_ink("p").unwrap());
    r.draw("p", |i| i.clear());
    r.sync();
    assert_eq!((r.server_ink("p"), r.server_ids()), (2, vec!["p".to_string()]));
    // Copying keeps the ink and leaves the original.
    let c = r.w.store.copy_page("p", None, |_| None).unwrap().unwrap();
    assert!(r.w.store.can_ink(&c).unwrap());
}

#[test]
fn handwriting_is_written_edited_and_erased() {
    let mut r = rig("inkwrite", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    assert_eq!(r.server_ink("made1"), 1);
    r.draw("made1", |i| i.push(stroke(2000)));
    r.sync();
    assert_eq!(r.server_ids(), ["made2", "p"], "old version removed after verification");
    assert_eq!(r.server_ink("made2"), 2);
    r.draw("made2", |i| drop(i.remove(0)));
    r.sync();
    assert_eq!(r.doc("made3").ink, [stroke(2000)]);
    assert_eq!(r.server_ids(), ["made3", "p"]);
    assert_eq!(r.w.store.pending_count().unwrap(), 0);
}

#[test]
fn lost_ink_never_deletes_the_old_page_or_the_local_copy() {
    let mut r = rig("inklost", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r.srv.lock().unwrap().drop_ink = true;
    r.draw("made1", |i| i.push(stroke(2000)));
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "p"]);
    assert_eq!(r.server_ink("made1"), 1);
    assert_eq!(r.doc("made2").ink.len(), 2);
}

#[test]
fn a_page_changed_elsewhere_is_kept() {
    let mut r = rig("inkboth", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r.srv.lock().unwrap().pages.get_mut("made1").unwrap().1 += 1;
    r.draw("made1", |i| i.push(stroke(2000)));
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "p"]);
    assert_eq!(r.doc("made2").title, "Lecture (OpenNote)");
}

/// The old version may change after the new one was made from it.
#[test]
fn an_edit_during_a_replacement_is_kept() {
    let edit = |r: &Rig, id: &str| {
        let mut s = r.srv.lock().unwrap();
        let p = s.pages.get_mut(id).unwrap();
        *p = (p.0.replace("</title>", " edited</title>"), p.1 + 1);
    };
    let mut r = rig("inklate", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r.draw("made1", |i| i.push(stroke(2000)));
    r.w.push_all().unwrap();
    assert_eq!(r.server_ids(), ["made1", "made2", "p"], "made, not verified yet");
    // The listing hides the old version, so it has to be listed again.
    r.fetch_again();
    edit(&r, "made1");
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "p"]);
    assert_eq!((r.doc("made1").title.as_str(), r.doc("made1").ink.len()), ("Lecture edited", 1));
    assert_eq!(r.doc("made2").ink.len(), 2);
    assert_eq!(r.w.store.pages("s").unwrap().len(), 3, "both are shown");
    assert_eq!(r.w.store.pending_count().unwrap(), 0);

    // A page that moves is replaced in the same way.
    let moved = r.w.store.move_page("made2", "s2").unwrap().unwrap();
    r.w.push_all().unwrap();
    assert!(r.w.store.page(&moved).unwrap().is_none(), "it has its real id");
    edit(&r, "made2");
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "made3", "p"]);
    assert!(r.w.store.pages("s").unwrap().iter().any(|p| p.id == "made2"), "shown again");

    // Deleted already, such as just before a crash: nothing to keep.
    r.draw("made3", |i| i.push(stroke(4000)));
    r.w.push_all().unwrap();
    r.srv.lock().unwrap().pages.remove("made3");
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "made4", "p"]);
    assert_eq!(r.w.store.pending_count().unwrap(), 0);
}

/// Such an edit is not part of what was verified, so it is not ours.
#[test]
fn an_edit_during_verification_is_kept() {
    let mut r = rig("inkverify", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.w.push_all().unwrap();
    r.srv.lock().unwrap().edited_after_read = Some("made1".into());
    r.sync();
    assert!(r.srv.lock().unwrap().edited_after_read.is_none());
    r.draw("made1", |i| i.push(stroke(2000)));
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "p"]);
    assert!(r.srv.lock().unwrap().pages["made1"].0.contains("Lecture edited"));
    assert_eq!(r.doc("made2").title, "Lecture (OpenNote)");
}

#[test]
fn nested_section_groups_are_found() {
    let r = rig("groups", BODY);
    let v = r.w.store.nodes().unwrap();
    let ids: Vec<_> = v.iter().map(|n| (n.id.as_str(), n.parent.as_str())).collect();
    assert_eq!(ids, [("n", ""), ("g", "n"), ("s", "g"), ("g2", "g"), ("s2", "g2")]);
}

#[test]
fn long_page_lists_arrive_in_parts() {
    let r = rig("paging", BODY);
    let p = r.srv.lock().unwrap().pages["p"].clone();
    r.srv.lock().unwrap().pages.extend([("q".to_string(), p.clone()), ("r".to_string(), p)]);
    r.srv.lock().unwrap().paged = true;
    assert_eq!(r.w.client.pages(opennote_core::graph::Priority::Interactive, "s").unwrap().len(), 3);
}

#[test]
fn an_expired_token_is_renewed_and_a_revoked_one_signs_out() {
    let mut r = rig("token", BODY);
    let before = r.srv.lock().unwrap().tokens;
    r.srv.lock().unwrap().fail_once = Some(401);
    r.w.refresh().unwrap();
    assert_eq!(r.srv.lock().unwrap().tokens, before + 1);
    r.srv.lock().unwrap().revoked = true;
    r.w.client.forget_access();
    assert!(matches!(r.w.refresh(), Err(opennote_core::Error::SignedOut)));
    assert!(!r.dir.join("token").exists());
}

#[test]
fn signing_out_removes_the_sign_in_and_all_notes() {
    let mut r = rig("signout", BODY);
    let cache = r.dir.join("cache");
    std::fs::create_dir(&cache).unwrap();
    std::fs::write(cache.join("x"), "picture").unwrap();
    sign_out(&Tokens::file_only(r.dir.clone()), &cache, &mut r.w.store).unwrap();
    assert!(!r.dir.join("token").exists() && !cache.join("x").exists());
    assert!(r.w.store.page("p").unwrap().is_none() && r.w.store.nodes().unwrap().is_empty());
}

#[test]
fn deleting_during_a_replacement_removes_both_versions() {
    let mut r = rig("inkdelete", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r.draw("made1", |i| i.push(stroke(2000)));
    r.w.push_all().unwrap(); // the new version exists, the old one still does
    assert_eq!(r.server_ids(), ["made1", "made2", "p"]);
    r.w.store.delete_page("made2").unwrap();
    r.sync();
    assert_eq!(r.server_ids(), ["p"]);
}

#[test]
fn a_page_moves_to_another_section() {
    let mut r = rig("move", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    assert!(r.w.store.move_page("p", "s2").unwrap().is_none(), "made in OneNote: only a copy");
    let new = r.w.store.move_page("made1", "s2").unwrap().unwrap();
    let titles = |r: &Rig, s: &str| r.w.store.pages(s).unwrap().into_iter().map(|p| p.title).collect::<Vec<_>>();
    assert_eq!((titles(&r, "s"), titles(&r, "s2")), (vec!["T".to_string()], vec!["Lecture".to_string()]));
    assert_eq!(r.server_ids(), ["made1", "p"], "nothing is deleted before the new page is complete");
    assert!(new.starts_with("local:"));
    r.sync();
    assert_eq!((r.server_ids(), r.server_ink("made2")), (vec!["made2".to_string(), "p".to_string()], 1));
    assert_eq!((titles(&r, "s"), titles(&r, "s2")), (vec!["T".to_string()], vec!["Lecture".to_string()]));

    // Changed elsewhere in the meantime: both stay.
    r.w.store.move_page("made2", "s").unwrap().unwrap();
    r.srv.lock().unwrap().pages.get_mut("made2").unwrap().1 += 1;
    r.sync();
    assert_eq!(r.server_ids(), ["made2", "made3", "p"]);

    // Not sent yet: it just moves.
    let id = r.w.store.create_page("s", "New").unwrap();
    assert_eq!(r.w.store.move_page(&id, "s2").unwrap(), Some(id));
    assert_eq!(titles(&r, "s2").len(), 2);
}

#[test]
fn a_deleted_page_keeps_its_pictures() {
    let mut r = rig("bin", BODY);
    r.srv.lock().unwrap().files.insert("p-x".into(), "PICTURE".into());
    let img = format!("<p id=\"b\">two</p><img id=\"i\" src=\"{}/v1.0/me/onenote/resources/p-x/$value\" />", r.url);
    r.server_edit("<p id=\"b\">two</p>", &img);
    r.fetch_again();
    r.w.store.delete_page("p").unwrap();
    r.sync();
    assert!(r.server_ids().is_empty());
    let gone = r.w.store.search("deleted:", "", 9).unwrap();
    let d = r.doc(&gone[0].id);
    let file = r.w.store.local_file(d.attachments()[0]).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"PICTURE");
    r.w.store.sweep_files(std::time::Duration::ZERO).unwrap();
    assert!(file.exists(), "the bin still needs it");
    let id = r.w.store.revive(&gone[0].id, "s").unwrap().unwrap();
    assert!(id.starts_with("local:"));
    r.sync();
    assert_eq!(r.server_ids(), ["made1"]);
    assert_eq!(r.srv.lock().unwrap().files["made1-0"], "PICTURE");
}

#[test]
fn a_version_is_kept_when_another_device_changes_a_page() {
    let mut r = rig("versions", BODY);
    r.server_edit("one", "changed");
    r.fetch_again();
    let v = r.w.store.search("versions:p", "", 9).unwrap();
    assert_eq!(v.len(), 1);
    assert!(r.doc(&v[0].id).plain().contains("one") && r.texts("p").contains(&"changed".to_string()));
}

#[test]
fn sections_and_notebooks_can_be_made() {
    let mut r = rig("make", BODY);
    let nodes = r.w.store.nodes().unwrap();
    let find = |id: &str| nodes.iter().find(|n| n.id == id);
    r.w.make(None, NodeKind::Notebook, "Physics").unwrap();
    r.w.make(find("n"), NodeKind::Section, "Optics").unwrap();
    r.w.make(find("g"), NodeKind::Group, "Old").unwrap();
    r.w.make(find("n"), NodeKind::Section, "What?").unwrap();
    let made = |p: &str, n: &str| (p.to_string(), n.to_string());
    let want = [
        made("notebooks", "Physics"),
        made("notebooks/n/sections", "Optics"),
        made("sectionGroups/g/sectionGroups", "Old"),
    ];
    assert_eq!(r.srv.lock().unwrap().nodes, want);
    let names: Vec<_> = r.w.store.nodes().unwrap().into_iter().map(|n| (n.name, n.parent)).collect();
    assert!(names.contains(&made("Optics", "n")) && !names.contains(&made("What?", "n")));
}

fn sample() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/sample.one")
}

#[test]
fn an_imported_notebook_is_made_on_the_server_with_its_pages() {
    let mut r = rig("import", BODY);
    // Somebody has a notebook of this name that was not listed yet.
    r.srv.lock().unwrap().nodes.push(("notebooks".into(), "sample".into()));
    let i = opennote_core::onenote::import(&mut r.w.store, "", &sample()).unwrap();
    let section = r.w.store.nodes().unwrap().into_iter().find(|n| n.parent == i.node.id).unwrap();
    assert!(r.w.store.pending().unwrap().is_empty(), "pages wait for their section");
    // A refresh of the lists knows nothing of these, and leaves them alone.
    r.w.refresh().unwrap();
    assert_eq!(r.w.store.pages(&section.id).unwrap().len(), 2);
    // Something new in a notebook that waits, waits too.
    r.w.make(Some(&i.node), NodeKind::Section, "More").unwrap();
    r.sync();
    let made = r.srv.lock().unwrap().nodes[1..].to_vec();
    let at = |p: &str, n: &str| (p.to_string(), n.to_string());
    let want = [
        at("notebooks", "sample (2)"),
        at("notebooks/node2/sections", "sample"),
        at("notebooks/node2/sections", "More"),
    ];
    assert_eq!(made, want);
    assert!(r.w.store.nodes().unwrap().iter().all(|n| !n.id.starts_with("local:")));
    assert_eq!(r.w.store.pages("node3").unwrap().len(), 2);
    let ids: Vec<_> = r.server_ids().into_iter().filter(|i| i != "p").collect();
    assert_eq!(ids.len(), 2, "both pages arrived");
    let ink = |i: &&String| r.srv.lock().unwrap().ink.contains_key(*i);
    assert_eq!(ids.iter().filter(ink).map(|i| r.server_ink(i)).collect::<Vec<_>>(), [62]);
    let srv = r.srv.lock().unwrap();
    assert!(ids.iter().any(|i| srv.pages[i].0.contains("content=\"2020-10-27T10:47:23Z\"")), "with their date");
    drop(srv);
    // A page that was still being written for the old id finds its section.
    let late = r.w.store.create_page(&section.id, "Late").unwrap();
    r.sync();
    assert!(r.w.store.pages("node3").unwrap().iter().any(|p| p.title == "Late" && p.id != late));
}

#[test]
fn a_notebook_the_server_refuses_stays_here_and_says_why() {
    let mut r = rig("import-refused", BODY);
    let i = opennote_core::onenote::import(&mut r.w.store, "", &sample()).unwrap();
    r.srv.lock().unwrap().fail = Some(403);
    let _ = r.w.push_all();
    assert!(r.w.store.errors().unwrap().unwrap().contains("nope"));
    assert!(r.w.store.nodes().unwrap().iter().any(|n| n.id == i.node.id));
    r.srv.lock().unwrap().fail = None;
    let before = r.srv.lock().unwrap().requests;
    let _ = r.w.push_all();
    assert_eq!(r.srv.lock().unwrap().requests, before, "not again at once");
}

/// A page of slides with writing on each. The data is text, because the
/// imitation server reads requests as text.
fn slides(r: &mut Rig, count: usize, bytes: usize) -> (String, Vec<String>) {
    let mut d = Doc::blank("Slides");
    let mut data = vec![];
    for k in 0..count {
        data.push(format!("{k:04}").repeat(bytes / 4));
        let src = r.w.store.keep_file(data[k].as_bytes()).unwrap();
        let body = Body::Opaque(View::Image { src, w: 800.0, h: 500.0, alt: format!("text {k}") });
        let units = vec![Unit { id: format!("new:{k}"), body }];
        let y = 120.0 + k as f32 * 524.0;
        d.items.push(Item { id: format!("new:i{k}"), x: 48.0, y, w: 800.0, outline: false, units });
        d.ink.push(stroke(5000 + k as i32 * 100));
    }
    (r.w.store.add_pages("s", &[d]).unwrap().remove(0), data)
}

impl Rig {
    /// Data of the pictures on a page of the server, from top to bottom.
    fn server_pictures(&self, id: &str) -> Vec<String> {
        let s = self.srv.lock().unwrap();
        let slides = opennote_core::deck::slides(&html::parse(&s.pages[id].0));
        let key = |src: &str| src.split("/resources/").nth(1).unwrap().split('/').next().unwrap().to_string();
        slides.iter().map(|p| s.files[&key(&p.src)].clone()).collect()
    }
}

#[test]
fn a_long_pdf_is_one_page_that_is_sent_in_steps() {
    let mut r = rig("steps", BODY);
    let (id, data) = slides(&mut r, 14, 1_000_000);
    r.w.push_all().unwrap();
    assert!(r.w.store.page(&id).unwrap().is_none(), "it has its real id at once");
    assert!(r.server_pictures("made1").len() < 14);
    for _ in 0..8 {
        r.w.push_all().unwrap();
    }
    assert_eq!(r.server_pictures("made1"), data, "every picture is in its place");
    assert!(!r.srv.lock().unwrap().pages["made1"].0.contains("on its way"));
    assert_eq!((r.w.store.pending_count().unwrap(), r.server_ids().len()), (0, 2), "one page");
    let d = r.doc("made1");
    let all = opennote_core::deck::slides(&d);
    assert_eq!(
        (all.len(), all[13].area.1, all[13].text.as_str(), d.ink.len()),
        (14, 120.0 + 13.0 * 524.0, "text 13", 14)
    );

    // Writing on it makes a new version. The old one stays until all is there.
    r.draw("made1", |i| i.push(stroke(9000)));
    r.w.push_all().unwrap();
    for _ in 0..8 {
        let ids = r.server_ids();
        let new = ids.iter().find(|i| *i != "p" && *i != "made1").unwrap().clone();
        assert!(ids.contains(&"made1".to_string()) || r.server_pictures(&new) == data);
        r.w.push_all().unwrap();
    }
    let ids = r.server_ids();
    assert_eq!(ids.len(), 2, "{ids:?}");
    let new = ids.iter().find(|i| *i != "p").unwrap();
    assert_eq!((r.server_pictures(new), r.server_ink(new)), (data, 15));
    let s = r.srv.lock().unwrap();
    assert!(s.largest < 4_000_000 && s.file_reads == 0, "nothing is downloaded again");
}

#[test]
fn a_service_that_takes_fewer_pictures_gets_them_in_more_steps() {
    let mut r = rig("fewer", BODY);
    r.srv.lock().unwrap().most_parts = Some(6);
    let (_, data) = slides(&mut r, 40, 400);
    for _ in 0..12 {
        r.w.push_all().unwrap();
    }
    assert_eq!(r.server_pictures("made1"), data);
    assert_eq!((r.w.sending.at_once, r.w.store.pending_count().unwrap()), (5, 0));
}

#[test]
fn pictures_that_never_arrive_delete_nothing() {
    let mut r = rig("never", BODY);
    let (_, data) = slides(&mut r, 8, 400);
    for _ in 0..4 {
        r.w.push_all().unwrap();
    }
    assert_eq!(r.server_pictures("made1"), data);
    r.srv.lock().unwrap().most_parts = Some(0);
    r.draw("made1", |i| i.push(stroke(9000)));
    for _ in 0..10 {
        r.w.push_all().unwrap();
    }
    assert_eq!(r.server_pictures("made1"), data, "the old version is still there");
    assert!(r.w.store.errors().unwrap().unwrap().contains("nothing was deleted"));
    assert_eq!(r.server_ids().len(), 3);
    let open = r.w.store.pages("s").unwrap().into_iter().find(|p| p.title == "Slides").unwrap();
    assert_eq!(r.doc(&open.id).ink.len(), 9, "and so is the new one, here");
}

#[test]
fn only_what_the_service_cannot_hold_becomes_two_pages() {
    let mut r = rig("hold", BODY);
    slides(&mut r, 160, 40);
    for _ in 0..14 {
        r.w.push_all().unwrap();
    }
    let mut titles: Vec<_> = r.w.store.pages("s").unwrap().into_iter().map(|p| p.title).collect();
    titles.sort();
    assert_eq!(titles, ["Slides (1 of 2)", "Slides (2 of 2)", "T"]);
    assert_eq!(r.w.store.pending_count().unwrap(), 0);
}

#[test]
fn page_addresses_are_read_and_not_required() {
    let r = rig("links", BODY);
    assert_eq!(r.w.store.links("p").unwrap().0, "https://web/p");
    r.srv.lock().unwrap().no_links = true;
    r.server_edit("one", "1");
    r.w.client.pages(opennote_core::graph::Priority::Interactive, "s").unwrap();
}

#[test]
fn handwriting_waits_for_a_pause() {
    let mut r = rig("inkpause", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r.w.ink_quiet = INK_QUIET;
    r.draw("made1", |i| i.push(stroke(2000)));
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "p"], "still writing: no new version yet");
    assert_eq!(r.w.store.pending_count().unwrap(), 1);

    // A large document waits longer, because it takes many requests.
    let mut r = rig("inkpause2", BODY);
    slides(&mut r, 40, 400);
    (0..5).for_each(|_| r.w.push_all().unwrap());
    (r.w.ink_quiet, r.w.sending.at_once) = (1, 5);
    r.draw("made1", |i| i.push(stroke(2000)));
    std::thread::sleep(std::time::Duration::from_millis(2100));
    r.w.push_all().unwrap();
    assert_eq!(r.server_ids(), ["made1", "p"]);
}

/// The real engine with its threads, as the application runs it.
#[test]
fn engine_downloads_attachments_and_stops_when_dropped() {
    use std::{sync::mpsc, time::Duration};
    let r = rig("engine", BODY);
    r.srv.lock().unwrap().files.insert("1".into(), "PICTURE".into());
    let (tx, rx) = mpsc::channel();
    let client = Client::with_urls("id", Tokens::file_only(r.dir.clone()), &format!("{}/v1.0", r.url), &r.url);
    let cache = r.dir.join("cache");
    let tx = Mutex::new(tx);
    let notify: Notify = Arc::new(move |e| drop(tx.lock().unwrap().send(e)));
    let engine = Engine::start(client, &r.w.store, cache.clone(), notify).unwrap();
    let url = format!("{}/v1.0/me/onenote/resources/1/$value", r.url);
    engine.send(Cmd::Resource(url.clone()));
    let path = loop {
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Resource { url: u, path } if u == url => break path,
            _ => {}
        }
    };
    assert_eq!((std::fs::read(&path).unwrap(), &path), (b"PICTURE".to_vec(), &cache_path(&cache, &url)));
    // Pictures as well, side by side
    let many: Vec<_> = (10..18).map(|n| format!("{}/v1.0/me/onenote/resources/{n}/$value", r.url)).collect();
    (10..18).for_each(|n| drop(r.srv.lock().unwrap().files.insert(n.to_string(), format!("P{n}"))));
    engine.send(Cmd::Pictures(many.clone()));
    let mut left: std::collections::HashSet<_> = many.iter().cloned().collect();
    while !left.is_empty() {
        if let Event::Resource { url, path } = rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            assert!(left.remove(&url) && std::fs::read(path).unwrap().starts_with(b"P"));
        }
    }
    drop(engine);
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while rx.recv_timeout(Duration::from_millis(200)) != Err(mpsc::RecvTimeoutError::Disconnected) {
        assert!(std::time::Instant::now() < end, "the threads end with the engine");
    }
}

#[test]
fn pictures_and_files_survive_copying_and_every_new_version() {
    let mut r = rig("pictures", BODY);
    r.srv.lock().unwrap().files.extend([("a".into(), "PHOTO".into()), ("b".into(), "NOTES".into())]);
    let res = |id: &str| format!("{}/v1.0/me/onenote/resources/{id}/$value", r.url);
    let html = format!(
        "<html><head><title>Slides</title></head><body><div id=\"d\"><p id=\"x\">text</p><img id=\"i\" src=\"{}\" width=\"40\" \
         alt=\"slide\" /></div><object id=\"o\" data=\"{}\" data-attachment=\"n.pdf\" type=\"application/pdf\" \
         style=\"position:absolute;left:9px;top:9px\"></object></body></html>",
        res("a"),
        res("b")
    );
    r.w.store.set_base("p", &html, "1").unwrap();
    let id = r.w.store.copy_page("p", None, |_| None).unwrap().unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    assert_eq!(r.texts("made1"), ["text"]);
    let prev = r.doc("made1");
    r.draw("made1", |i| i.push(stroke(3000)));
    r.w.push_all().unwrap();
    let mut d = r.doc("made2");
    let before = d.clone();
    d.ink.push(stroke(6000)); // drawn while that version is on its way
    r.w.store.save_local("made2", &before, &d).unwrap();
    r.sync();
    r.sync();
    let last = r.doc("made3");
    assert_eq!((last.ink.len(), last.attachments().len()), (3, 2));
    assert_ne!(last.attachments(), prev.attachments());
    let s = r.srv.lock().unwrap();
    let mut files: Vec<_> = s.files.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    files.sort();
    assert_eq!(files, [("a", "PHOTO"), ("b", "NOTES"), ("made3-0", "PHOTO"), ("made3-1", "NOTES")]);
    assert_eq!(s.file_reads, 2, "each picture is downloaded once, not for every version");
    assert_eq!((s.pages.len(), last.items[1].x), (2, 9.0));
}

#[test]
fn a_page_that_is_too_large_stays_here_and_says_why() {
    let mut r = rig("large", BODY);
    let id = r.w.store.create_page("s", "Big").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.srv.lock().unwrap().fail = Some(413);
    r.w.push_all().unwrap();
    assert!(r.w.store.errors().unwrap().unwrap().contains("upload limit"));
    assert_eq!(r.doc(&id).ink.len(), 1);
    assert!(r.w.store.pending().unwrap().is_empty(), "not retried right away");
}

#[test]
fn a_picture_can_be_added_to_a_page_made_in_onenote() {
    let mut r = rig("addpic", BODY);
    let mut d = r.doc("p");
    let prev = d.clone();
    let src = r.w.store.keep_file(b"CAT").unwrap();
    let pic = Body::Opaque(View::Image { src, w: 20.0, h: 10.0, alt: "cat".into() });
    d.items[0].units.insert(1, Unit { id: "new:pic".into(), body: pic });
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.sync();
    let after = r.doc("p");
    let urls: Vec<_> = after.attachments().into_iter().filter(|u| u.contains("p-x")).collect();
    assert_eq!(urls.len(), 1, "{after:?}");
    assert!(r.w.store.pending().unwrap().is_empty());
    assert_eq!(r.srv.lock().unwrap().files.iter().filter(|f| f.1 == "CAT").count(), 1);
}

#[test]
fn moving_a_block_writes_a_new_version_or_explains() {
    let mut r = rig("moving", BODY);
    // A page from OneNote stays as it is.
    let mut d = r.doc("p");
    let prev = d.clone();
    d.items[0].x += 100.0;
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.w.push_all().unwrap();
    assert!(r.w.store.errors().unwrap().unwrap().contains("make a copy"));
    assert_eq!(r.srv.lock().unwrap().pages.len(), 1);
    r.w.store.save_local("p", &d, &prev).unwrap();
    r.sync();

    let id = r.w.store.create_page("s", "Mine").unwrap();
    let prev = r.doc(&id);
    let mut d = prev.clone();
    d.items[0].units[0] = Unit { id: "new:first".into(), body: line("hello") };
    r.w.store.save_local(&id, &prev, &d).unwrap();
    r.sync();
    let prev = r.doc("made1");
    let mut d = prev.clone();
    d.items[0].x = 300.0;
    let more = Item {
        id: "new:b".into(),
        x: 20.0,
        y: 500.0,
        w: 200.0,
        outline: true,
        units: vec![Unit { id: "new:c".into(), body: line("more") }],
    };
    d.items.push(more);
    r.w.store.save_local("made1", &prev, &d).unwrap();
    r.sync();
    let now = r.doc("made2");
    assert_eq!((now.items.len(), now.items[0].x, now.items[1].y), (2, 300.0, 500.0));
    assert_eq!(now.words(), ["hello", "more"]);
    let s = r.srv.lock().unwrap();
    assert!(!s.pages.contains_key("made1") && s.pages.contains_key("p"));
}

#[test]
fn a_onenote_notebook_is_copied_to_our_own() {
    let mut r = rig("adopt", BODY);
    let pic = format!("{}/v1.0/me/onenote/resources/pic/$value", r.url);
    let lost = format!("{}/v1.0/me/onenote/resources/lost/$value", r.url);
    {
        let mut s = r.srv.lock().unwrap();
        s.files.insert("pic".into(), "PICTURE".into());
        let body = format!(
            "<html><head><title>Second</title></head><body><div id=\"d\"><p id=\"a\">text</p>\
             <img id=\"i\" width=\"10\" height=\"10\" src=\"{pic}\" />\
             <img id=\"j\" width=\"10\" height=\"10\" src=\"{lost}\" /></div></body></html>"
        );
        s.pages.insert("q".into(), (body, 1));
        s.ink.insert("p".into(), ink::render(&[stroke(100), stroke(900)]));
        s.pages.get_mut("p").unwrap().1 += 1;
    }
    let done = Arc::new(Mutex::new(vec![]));
    let d = done.clone();
    r.w.notify = Arc::new(move |e| {
        if let Event::Copied(i) = e {
            d.lock().unwrap().push(i);
        }
    });
    r.w.store.want_copy("n").unwrap();
    // The service has trouble halfway; what was done stays done.
    r.srv.lock().unwrap().fail_once = Some(500);
    assert!(r.w.copy_waiting().is_err());
    r.w.copy_waiting().unwrap();
    let made = done.lock().unwrap().remove(0);
    assert_eq!((made.pages, made.sections, made.node.name.as_str()), (2, 2, "N"));
    assert_eq!((made.strokes, made.files), (2, 1));
    assert_eq!(made.notes, ["Second: a picture is not on the server any more"]);

    let nodes = r.w.store.nodes().unwrap();
    let own: Vec<_> = nodes.iter().filter(|n| is_own(&n.id)).collect();
    assert_eq!(own.iter().map(|n| &*n.name).collect::<HashSet<_>>(), HashSet::from(["N", "G", "S", "G2", "S2"]));
    let sec = own.iter().find(|n| n.name == "S").unwrap().id.clone();
    let pages = r.w.store.pages(&sec).unwrap();
    assert_eq!(pages.len(), 2);
    let find = |t: &str| r.doc(&pages.iter().find(|p| p.title == t).unwrap().id);
    assert_eq!(find("T").ink.len(), 2);
    let second = find("Second");
    let files = second.attachments();
    assert_eq!(files.len(), 1);
    assert_eq!(std::fs::read(r.w.store.local_file(files[0]).unwrap()).unwrap(), b"PICTURE");
    assert_eq!(r.srv.lock().unwrap().pages.len(), 2, "OneNote has what it had");

    // From here on the two have nothing to do with each other.
    let id = pages[0].id.clone();
    let before = r.doc(&id);
    let mut after = before.clone();
    after.ink.push(Stroke { id: "mine".into(), ..stroke(5000) });
    r.w.store.save_local(&id, &before, &after).unwrap();
    let requests = {
        let s = r.srv.lock().unwrap();
        (s.patches.len(), s.pages.len(), s.nodes.len())
    };
    r.sync();
    r.fetch_again();
    let s = r.srv.lock().unwrap();
    assert_eq!((s.patches.len(), s.pages.len(), s.nodes.len()), requests, "nothing of ours was sent");
    drop(s);
    assert_eq!(r.doc(&id), after);
    let tokens = Tokens::file_only(r.dir.clone());
    let cache = r.dir.join("cache");
    sign_out(&tokens, &cache, &mut r.w.store).unwrap();
    assert_eq!((r.doc(&id), r.w.store.nodes().unwrap().len()), (after, 5));
    // Asking again makes another copy; asking for something gone does nothing.
    r.w.store.want_copy("n").unwrap();
    r.w.copy_waiting().unwrap();
    assert!(done.lock().unwrap().is_empty());
}

#[test]
fn a_copy_says_which_pages_are_missing() {
    let mut r = rig("adopt-locked", BODY);
    {
        let mut s = r.srv.lock().unwrap();
        let page = s.pages["p"].clone();
        s.pages.insert("q".into(), page);
        s.locked = Some("q".into());
    }
    let done = Arc::new(Mutex::new(vec![]));
    let d = done.clone();
    r.w.notify = Arc::new(move |e| {
        if let Event::Copied(i) = e {
            d.lock().unwrap().push(i);
        }
    });
    r.w.store.want_copy("s").unwrap();
    r.w.copy_waiting().unwrap();
    let made = done.lock().unwrap().remove(0);
    assert_eq!((made.pages, made.notes.len()), (1, 1), "only what is really there counts: {:?}", made.notes);
}

#[test]
fn files_can_be_imported_into_our_own() {
    let mut r = rig("import-own", BODY);
    let i = opennote_core::onenote::import(&mut r.w.store, OWN, &sample()).unwrap();
    assert!(is_own(&i.node.id) && i.node.kind == NodeKind::Notebook && i.pages > 0);
    let sec = r.w.store.nodes().unwrap().into_iter().find(|n| n.parent == i.node.id).unwrap();
    let pages = r.w.store.pages(&sec.id).unwrap();
    assert!(pages.iter().any(|p| !r.doc(&p.id).ink.is_empty()));
    r.sync();
    assert!(r.srv.lock().unwrap().nodes.is_empty());
    // Another section goes into the notebook that is open.
    let again = opennote_core::onenote::import(&mut r.w.store, &i.node.id, &sample()).unwrap();
    assert_eq!((again.node.kind, again.node.parent.as_str()), (NodeKind::Section, i.node.id.as_str()));
    // One page to the other side and back.
    let copy = r.w.store.copy_page("p", Some(&sec.id), |_| None).unwrap().unwrap();
    assert!(is_own(&copy) && r.doc(&copy).same_text(&r.doc("p")));
    let back = r.w.store.copy_page(&copy, Some("s"), |_| None).unwrap().unwrap();
    assert!(!is_own(&back));
}

#[test]
fn our_own_server_cannot_delete_at_microsoft() {
    use opennote_core::records::{Kind, Record};
    let mut r = rig("foreign", "<p id=\"p1\">a</p>");
    let value = r#"{"title":"T","section":"s","level":0,"created":""}"#.to_string();
    let (page, id, ord) = ("p".to_string(), "p".to_string(), "40000000".to_string());
    let gone = Record { page, kind: Kind::Page, id, ord, value, gone: true, rev: 1, at: 1 };
    r.w.store.received(&[gone], Some(1)).unwrap();
    r.sync();
    assert!(r.srv.lock().unwrap().pages.contains_key("p"));
}
