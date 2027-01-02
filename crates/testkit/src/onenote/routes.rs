//! What the imitation answers to each request.
use super::{Fault, On, Server, multipart::parts};
use opennote_core::html;
use serde_json::{Value, json};

/// Status and content.
type Answer = (u16, String);

const MOST_BYTES: usize = 4_000_000;

fn ok(v: Value) -> Answer {
    (200, v.to_string())
}
fn error(status: u16, why: &str) -> Answer {
    (status, json!({"error": {"message": why}}).to_string())
}
fn gone() -> Answer {
    (404, "{}".into())
}

/// What a fault can be asked for.
fn kind(method: &str, at: &[&str], query: &str) -> On {
    match (method, at) {
        ("POST", ["sections", _, "pages"]) => On::NewPage,
        ("POST", _) => On::NewNode,
        ("PATCH", _) => On::Update,
        ("DELETE", _) => On::Delete,
        (_, ["pages", id, "content"]) => On::Read(id.to_string()),
        (_, ["pages", ..]) => On::Date,
        (_, ["resources", ..]) => On::File,
        _ if query.contains("links") => On::ListWithLinks,
        _ => On::List,
    }
}

impl Server {
    /// `host` is where the request came in, for addresses in answers.
    pub fn handle(&mut self, method: &str, host: &str, path: &str, body: &str) -> Answer {
        self.requests += 1;
        self.largest = self.largest.max(body.len());
        if body.len() > MOST_BYTES {
            return error(413, "too large");
        }
        if path.ends_with("/token") {
            self.tokens += 1;
            return match self.faults.hit(&On::SignIn) {
                Some(Fault::Status(s)) => (s, json!({"error": "invalid_grant"}).to_string()),
                _ => ok(json!({"access_token": "SECRET-access", "expires_in": 3600})),
            };
        }
        let path = path.split_once("/me/onenote/").unwrap().1;
        let (at, query) = path.split_once('?').unwrap_or((path, ""));
        let parts: Vec<_> = at.split('/').collect();
        let fault = self.faults.hit(&kind(method, &parts, query));
        if let Some(Fault::Status(s)) = fault {
            return error(s, "nope");
        }
        if path.matches("$expand").count() > 2 {
            return error(400, "The result of parsing $expand was too deep");
        }
        match (method, &parts[..]) {
            ("GET", ["notebooks"]) => self.notebooks(),
            ("GET", ["sectionGroups", group, "sectionGroups"]) => Self::groups_in(group),
            ("POST", ["notebooks" | "sectionGroups", ..]) => self.make_node(at, body),
            ("GET", ["sections", section, "pages"]) => self.list(host, path, section, query),
            ("POST", ["sections", section, "pages"]) => self.make_page(host, section, body, fault),
            ("GET", ["pages", id]) => self.page(id),
            ("GET", ["pages", id, "content"]) => self.content(id, fault),
            ("PATCH", ["pages", id, "content"]) => self.update(host, id, body, fault),
            ("DELETE", ["pages", id]) => self.delete(id),
            ("GET", ["resources", id, ..]) => self.resource(id),
            _ => panic!("the imitation does not know {method} {path}"),
        }
    }

    // ---- notebooks and sections ----

    /// Notebook "n" has group "g" with section "s", and group "g2" in that
    /// with section "s2". Others were made by a test.
    fn notebooks(&self) -> Answer {
        let made = |at: &str| {
            let v = self.nodes.iter().enumerate().filter(|n| n.1.0 == at);
            v.map(|(i, n)| (format!("node{}", i + 1), n.1.clone())).collect::<Vec<_>>()
        };
        let sections = |book: &str| {
            let v = made(&format!("notebooks/{book}/sections")).into_iter();
            v.map(|(id, n)| json!({"id": id, "displayName": n})).collect::<Vec<_>>()
        };
        let mut books = vec![json!({
            "id": "n", "displayName": "N", "sections": sections("n"),
            "sectionGroups": [{"id": "g", "displayName": "G",
                "sections": [{"id": "s", "displayName": "S", "lastModifiedDateTime": "1"}]}]
        })];
        for (id, n) in made("notebooks") {
            books.push(json!({"id": id, "displayName": n, "sections": sections(&id), "sectionGroups": []}));
        }
        ok(json!({ "value": books }))
    }

    fn groups_in(group: &str) -> Answer {
        let v = match group {
            "g" => json!([{"id": "g2", "displayName": "G2", "sections": [{"id": "s2", "displayName": "S2"}]}]),
            _ => json!([]),
        };
        ok(json!({ "value": v }))
    }

    fn make_node(&mut self, at: &str, body: &str) -> Answer {
        let name = serde_json::from_str::<Value>(body).unwrap()["displayName"].as_str().unwrap().to_string();
        let new = (at.to_string(), name.clone());
        if self.nodes.contains(&new) {
            return error(409, "name taken");
        }
        if name.contains('?') {
            return error(400, "bad name");
        }
        self.nodes.push(new);
        (201, json!({"id": format!("node{}", self.nodes.len()), "displayName": name}).to_string())
    }

    // ---- pages ----

    fn list(&self, host: &str, path: &str, section: &str, query: &str) -> Answer {
        let here = self.pages.iter().filter(|(id, _)| self.homes.get(*id).map_or("s", |h| h) == section);
        let all: Vec<_> = here
            .map(|(id, p)| {
                json!({
                    "id": id, "title": html::parse(&p.0).title, "level": 0, "order": 0,
                    "createdDateTime": "2026-01-02T03:04:05Z", "lastModifiedDateTime": self.date(p.1),
                    "links": {"oneNoteWebUrl": {"href": format!("https://web/{id}")}}
                })
            })
            .collect();
        match (self.paged, query.contains("skip")) {
            (false, _) => ok(json!({ "value": all })),
            // First part, and a link to the rest.
            (true, false) => {
                let next = format!("http://{host}/v1.0/me/onenote/{path}&skip=1");
                ok(json!({"value": &all[..1], "@odata.nextLink": next}))
            }
            (true, true) => ok(json!({ "value": &all[1..] })),
        }
    }

    fn page(&self, id: &str) -> Answer {
        let Some(p) = self.pages.get(id) else { return gone() };
        ok(json!({"id": id, "lastModifiedDateTime": self.date(p.1)}))
    }

    fn content(&mut self, id: &str, fault: Option<Fault>) -> Answer {
        let Some(p) = self.pages.get_mut(id) else { return gone() };
        let html = p.0.clone();
        if fault == Some(Fault::EditedAfter) {
            *p = (p.0.replace("</title>", " edited</title>"), p.1 + 1);
        }
        let Some(ink) = self.ink.get(id) else { return (200, html) };
        let (a, b) = ("Content-Type: text/html", "Content-Type: application/inkml+xml");
        (200, format!("--B\r\n{a}\r\n\r\n{html}\r\n--B\r\n{b}\r\n\r\n{ink}\r\n--B--"))
    }

    /// Keep a file that came along, and give it an address.
    fn keep(&mut self, host: &str, key: String, data: &str) -> String {
        let url = format!("http://{host}/v1.0/me/onenote/resources/{key}/$value");
        self.files.insert(key, data.into());
        url
    }

    fn update(&mut self, host: &str, id: &str, body: &str, fault: Option<Fault>) -> Answer {
        let most = match fault {
            Some(Fault::Ignored) => return (204, String::new()),
            Some(Fault::Files(n)) => n,
            _ => usize::MAX,
        };
        if !self.pages.contains_key(id) {
            return gone();
        }
        let parts = parts(body);
        let mut json = parts.first().map_or(body, |p| p.1).to_string();
        for (name, data) in parts.iter().skip(1).take(most) {
            self.made += 1;
            let url = self.keep(host, format!("{id}-x{}", self.made), data);
            json = json.replace(&format!("name:{name}"), &url);
        }
        let mut ops: Vec<Value> = serde_json::from_str(&json).unwrap();
        if most < usize::MAX {
            // What it did not take changes nothing.
            ops.retain(|o| !o["content"].as_str().unwrap().contains("name:"));
        }
        let ops = ops.into();
        if Self::refuses(&ops) {
            return error(500, "Something failed");
        }
        self.patch(id, ops);
        (204, String::new())
    }

    fn make_page(&mut self, host: &str, section: &str, body: &str, fault: Option<Fault>) -> Answer {
        self.made += 1;
        let id = format!("made{}", self.made);
        self.homes.insert(id.clone(), section.into());
        let parts = parts(body);
        let mut html = parts.iter().find(|p| p.0 == "presentation").map_or(body, |p| p.1).to_string();
        for (name, data) in &parts {
            if let Some(n) = name.strip_prefix("part") {
                let url = self.keep(host, format!("{id}-{n}"), data);
                html = html.replace(&format!("name:{name}\""), &format!("{url}\""));
            } else if *name == "presentation-onenote-inkml" && fault != Some(Fault::NoInk) {
                self.ink.insert(id.clone(), data.to_string());
            }
        }
        let html = self.with_ids(&html);
        self.pages.insert(id.clone(), (html, 1));
        (201, json!({"id": id, "lastModifiedDateTime": "1"}).to_string())
    }

    fn delete(&mut self, id: &str) -> Answer {
        // Resources disappear together with their page.
        self.files.retain(|k, _| !k.starts_with(&format!("{id}-")));
        self.pages.remove(id);
        self.history.remove(id);
        (204, String::new())
    }

    fn resource(&mut self, id: &str) -> Answer {
        self.file_reads += 1;
        self.files.get(id).map_or_else(gone, |f| (200, f.clone()))
    }
}
