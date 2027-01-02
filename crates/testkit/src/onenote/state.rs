//! What the imitation remembers, and how an update changes a page.
use super::faults::Faults;
use std::collections::HashMap;

#[derive(Default)]
pub struct Server {
    /// What a test wants to go wrong.
    pub faults: Faults,
    pub pages: HashMap<String, (String, u32)>, // html, version
    pub ink: HashMap<String, String>,
    pub files: HashMap<String, String>,
    /// Sections of pages outside "s".
    pub homes: HashMap<String, String>,
    /// Notebooks, groups and sections that were made: where, and the name.
    pub nodes: Vec<(String, String)>,
    /// Earlier states of each page. As in OneNote they belong to the page, and
    /// go with it. The interface does not show them.
    pub history: HashMap<String, Vec<String>>,
    /// Dates of pages stay as they are when a page changes, as seen on the
    /// service on 2027-01-02.
    pub stuck_dates: bool,
    /// Lists of pages come in two parts.
    pub paged: bool,

    // What was asked of it.
    pub requests: usize,
    pub tokens: usize,
    pub file_reads: usize,
    pub largest: usize,
    pub patches: Vec<serde_json::Value>,

    pub(super) made: usize,
    next_id: u32,
}

impl Server {
    pub(super) fn date(&self, version: u32) -> String {
        if self.stuck_dates { "1".into() } else { version.to_string() }
    }
    /// Give elements without an id a fresh one, as the service does.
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
    /// The service refuses an update that adds something beside a block and
    /// replaces that block too.
    pub fn refuses(ops: &serde_json::Value) -> bool {
        let all = || ops.as_array().into_iter().flatten();
        let to = |action: &'static str| all().filter(move |o| o["action"] == action).map(|o| &o["target"]);
        to("insert").any(|t| to("replace").any(|r| r == t))
    }

    pub fn patch(&mut self, id: &str, ops: serde_json::Value) {
        let mut h = self.pages[id].0.clone();
        for o in ops.as_array().unwrap() {
            let (t, action) = (o["target"].as_str().unwrap(), o["action"].as_str().unwrap());
            let content = o["content"].as_str().unwrap();
            if t == "title" {
                let (a, b) = (h.find("<title>").unwrap() + 7, h.find("</title>").unwrap());
                // Titles are plain text, not HTML.
                let mut text = String::new();
                opennote_core::html::escape(content, &mut text);
                h.replace_range(a..b, &text);
                continue;
            }
            let content = self.with_ids(content);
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
}
