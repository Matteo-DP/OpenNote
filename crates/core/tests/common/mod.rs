//! An in-process imitation of the OneNote endpoints, for the tests that need one.
#![allow(dead_code)] // each test program uses another part
pub mod contract;

use opennote_core::{
    auth::Tokens,
    doc::*,
    graph::Client,
    html,
    ink::{self, Stroke},
    store::Store,
    sync::*,
};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

#[derive(Default)]
pub struct Server {
    pub pages: HashMap<String, (String, u32)>, // html, version
    pub next_id: u32,
    pub patches: Vec<serde_json::Value>,
    pub fail: Option<u16>,
    pub fail_once: Option<u16>,
    pub revoked: bool,
    pub tokens: usize,
    pub paged: bool,
    pub requests: usize,
    pub ink: HashMap<String, String>,
    pub files: HashMap<String, String>,
    pub file_reads: usize,
    pub drop_ink: bool,
    /// Data parts it takes in one update, if limited; ignores the others.
    pub most_parts: Option<usize>,
    pub largest: usize,
    pub made: usize,
    /// Sections of pages outside "s".
    pub homes: HashMap<String, String>,
    pub nodes: Vec<(String, String)>,
    pub no_links: bool,
    /// A page whose content it does not hand out.
    pub locked: Option<String>,
    /// A page that someone else edits right after it was read.
    pub edited_after_read: Option<String>,
    /// Earlier states of each page. As in OneNote they belong to the page, and
    /// go with it. The interface does not show them.
    pub history: HashMap<String, Vec<String>>,
    /// Dates of pages stay as they are when a page changes, as seen on the
    /// service on 2027-01-02.
    pub stuck_dates: bool,
    /// Refuse updates of pages, or accept them and do nothing.
    pub refuse_patch: bool,
    pub ignore_patch: bool,
    /// Refuse new pages, and new notebooks and sections.
    pub fail_new: bool,
    pub refuse_nodes: bool,
}

impl Server {
    /// Give elements without an id a fresh one, as the service does.
    fn date(&self, n: u32) -> String {
        if self.stuck_dates { "1".into() } else { n.to_string() }
    }
    pub fn with_ids(&mut self, s: &str) -> String {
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
    pub fn patch(&mut self, id: &str, ops: serde_json::Value) {
        let mut h = self.pages[id].0.clone();
        for o in ops.as_array().unwrap() {
            let (t, action) = (o["target"].as_str().unwrap(), o["action"].as_str().unwrap());
            let content = self.with_ids(o["content"].as_str().unwrap());
            if t == "title" {
                let (a, b) = (h.find("<title>").unwrap() + 7, h.find("</title>").unwrap());
                h.replace_range(a..b, &content);
                continue;
            }
            if t == "body" {
                let end = h.find("</body>").unwrap();
                h.insert_str(end, &content);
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
        self.history.entry(id.into()).or_default().push(p.0.clone());
        *p = (h, p.1 + 1);
    }
    pub fn handle(&mut self, method: &str, path: &str, body: &str) -> (u16, String) {
        self.requests += 1;
        self.largest = self.largest.max(body.len());
        if body.len() > 4_000_000 {
            return (413, r#"{"error":{"message":"too large"}}"#.into());
        }
        if path.ends_with("/token") {
            self.tokens += 1;
            return match self.revoked {
                true => (400, r#"{"error":"invalid_grant"}"#.into()),
                false => (200, r#"{"access_token":"SECRET-access","expires_in":3600}"#.into()),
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
            ("POST", ["notebooks" | "sectionGroups", ..]) if self.refuse_nodes => {
                (403, r#"{"error":{"message":"no sections"}}"#.into())
            }
            ("POST", ["sections", ..]) if self.fail_new => (403, r#"{"error":{"message":"no pages"}}"#.into()),
            ("PATCH", _) if self.refuse_patch => (403, r#"{"error":{"message":"no updates"}}"#.into()),
            ("PATCH", _) if self.ignore_patch => (204, String::new()),
            ("PATCH", ["pages", id, ..]) if !self.pages.contains_key(*id) => (404, "{}".into()),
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
                        serde_json::json!({"links": {"oneNoteWebUrl": {"href": format!("https://web/{id}")}}, "id": id, "createdDateTime": "2026-01-02T03:04:05Z", "title": html::parse(&p.0).title, "level": 0, "order": 0,
                                           "lastModifiedDateTime": self.date(p.1)})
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
                Some(p) => (200, serde_json::json!({"id": id, "lastModifiedDateTime": self.date(p.1)}).to_string()),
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
                self.history.remove(*id);
                (204, String::new())
            }
            x => panic!("unexpected {x:?}"),
        }
    }
}

pub struct Rig {
    pub srv: Arc<Mutex<Server>>,
    pub w: Worker,
    pub dir: PathBuf,
    pub url: String,
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub fn rig(name: &str, body: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("opennote-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("token"), "SECRET-refresh").unwrap();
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
    let client = Client::with_urls("SECRET-client", Tokens::file_only(dir.clone()), &format!("{url}/v1.0"), &url);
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
    /// Another worker with the same store.
    pub fn worker(&self) -> Worker {
        let client =
            Client::with_urls("id", Tokens::file_only(self.dir.clone()), &format!("{}/v1.0", self.url), &self.url);
        let mut w = Worker {
            client: Arc::new(client),
            store: self.w.store.sibling().unwrap(),
            cache: self.dir.clone(),
            notify: Arc::new(|_| {}),
            signed_in: Arc::new(AtomicBool::new(true)),
            ink_quiet: 0,
            sending: Default::default(),
        };
        w.sending.shows_up = 0;
        w
    }
    pub fn doc(&self, id: &str) -> Doc {
        self.w.store.page(id).unwrap().unwrap()
    }
    pub fn texts(&self, id: &str) -> Vec<String> {
        self.doc(id).units().flat_map(|u| u.lines()).map(Line::text).collect()
    }
    pub fn server_texts(&self, id: &str) -> Vec<String> {
        let h = self.srv.lock().unwrap().pages[id].0.clone();
        html::parse(&h).units().flat_map(|u| u.lines()).map(Line::text).collect()
    }
    pub fn server_edit(&self, from: &str, to: &str) {
        let mut s = self.srv.lock().unwrap();
        let p = s.pages.get_mut("p").unwrap();
        assert!(p.0.contains(from));
        *p = (p.0.replace(from, to), p.1 + 1);
    }
    /// The mock never says that a section changed, so list it here.
    pub fn fetch_again(&mut self) {
        let list = self.w.client.pages(opennote_core::graph::Priority::Interactive, "s").unwrap();
        self.w.store.set_pages("s", "", &list).unwrap();
        self.w.refresh().unwrap();
    }
    pub fn sync(&mut self) {
        for _ in 0..3 {
            self.w.push_all().unwrap();
        }
        self.w.refresh().unwrap();
    }
}

pub fn line(t: &str) -> Body {
    let mut l = Line::default();
    l.push(t, Style::default());
    Body::Text(l)
}

pub const BODY: &str = "<p id=\"a\">one</p><p id=\"b\">two</p><table id=\"t\"><tr><td>x</td></tr></table>";

pub fn stroke(x: i32) -> Stroke {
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
    pub fn draw(&mut self, id: &str, f: impl Fn(&mut Vec<Stroke>)) {
        let prev = self.doc(id);
        let mut d = prev.clone();
        f(&mut d.ink);
        assert!(self.w.store.save_local(id, &prev, &d).unwrap());
    }
    pub fn server_ink(&self, id: &str) -> usize {
        ink::parse(&self.srv.lock().unwrap().ink[id]).0.len()
    }
    /// Pages at Microsoft, without those that stay after they were replaced.
    pub fn server_ids(&self) -> Vec<String> {
        let title = |id: &String| self.srv.lock().unwrap().pages[id].0.clone();
        self.all_ids().into_iter().filter(|id| !title(id).contains("(replaced 20")).collect()
    }
    /// Someone else changes the title.
    pub fn edit_elsewhere(&self, id: &str) {
        let mut s = self.srv.lock().unwrap();
        let p = s.pages.get_mut(id).unwrap();
        *p = (p.0.replace("</title>", " edited</title>"), p.1 + 1);
    }
    /// Someone else adds a line, and leaves the title.
    pub fn server_write(&self, id: &str, text: &str) {
        let op =
            serde_json::json!([{"target": "body", "action": "append", "content": format!("<div><p>{text}</p></div>")}]);
        self.srv.lock().unwrap().patch(id, op);
    }
    pub fn all_ids(&self) -> Vec<String> {
        let mut v: Vec<_> = self.srv.lock().unwrap().pages.keys().cloned().collect();
        v.sort();
        v
    }
}
