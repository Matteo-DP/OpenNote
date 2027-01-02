//! A store with notes, and a worker that syncs it with the imitation.
use super::{Fault, On, Server, http};
use crate::{
    fixture::{self, Folder},
    trace::{Recorder, Recording},
};
use opennote_core::{
    auth::Tokens,
    doc::{Doc, Line},
    graph::{Client, Priority},
    html,
    ink::{self, Stroke},
    store::Store,
    sync::Worker,
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

/// Names in diagrams.
pub const US: &str = "OpenNote";
pub const ONENOTE: &str = "OneNote";
pub const OTHERS: &str = "Another app";

pub struct Rig {
    pub rec: Recording,
    pub srv: Arc<Mutex<Server>>,
    pub w: Worker,
    pub dir: Folder,
    pub url: String,
}

/// What is on the page "p" that the imitation starts with.
pub const BODY: &str = "<p id=\"a\">one</p><p id=\"b\">two</p><table id=\"t\"><tr><td>x</td></tr></table>";

/// Secrets that can be recognised wherever they turn up.
fn client(url: &str, dir: &Path, rec: &Recorder) -> Client {
    let c = Client::with_urls("SECRET-client", Tokens::file_only(dir.into()), &format!("{url}/v1.0"), url);
    c.observers.add(rec.between(US, ONENOTE));
    c
}

/// It waits for nothing, unlike in the application.
fn worker(url: &str, dir: &Path, store: Store, rec: &Recorder) -> Worker {
    let mut w = Worker::new(Arc::new(client(url, dir, rec)), store, dir.into(), Arc::new(|_| {}));
    w.ink_quiet = 0;
    w.sending.shows_up = 0;
    w
}

pub fn rig(name: &str, body: &str) -> Rig {
    let dir = Folder::new(name);
    std::fs::write(dir.join("token"), "SECRET-refresh").unwrap();
    let srv = Arc::new(Mutex::new(Server::default()));
    srv.lock().unwrap().pages.insert(
        "p".into(),
        (format!("<html><head><title>T</title></head><body><div id=\"d\">{body}</div></body></html>"), 1),
    );
    let url = http::serve(srv.clone());
    let rec = Recording::new(name, Recorder::default());
    let w = worker(&url, &dir, Store::open(&dir.join("db")).unwrap(), &rec.recorder);
    let mut r = Rig { rec, srv, w, dir, url };
    r.w.refresh().unwrap();
    r.rec.recorder.take(); // the same in every test
    r
}

impl Rig {
    /// From now on this goes wrong, until `mend`.
    pub fn fault(&self, on: On, what: Fault) {
        self.srv.lock().unwrap().faults.add(on, what, false);
    }
    pub fn fault_once(&self, on: On, what: Fault) {
        self.srv.lock().unwrap().faults.add(on, what, true);
    }
    pub fn mend(&self) {
        self.srv.lock().unwrap().faults.clear();
    }

    /// Another sign-in with the same account.
    pub fn client(&self) -> Client {
        client(&self.url, &self.dir, &self.rec.recorder)
    }
    /// Another worker with the same store.
    pub fn worker(&self) -> Worker {
        worker(&self.url, &self.dir, self.w.store.sibling().unwrap(), &self.rec.recorder)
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
        self.rec.recorder.act(OTHERS, ONENOTE, "changes page p");
        let mut s = self.srv.lock().unwrap();
        let p = s.pages.get_mut("p").unwrap();
        assert!(p.0.contains(from));
        *p = (p.0.replace(from, to), p.1 + 1);
    }
    /// The mock never says that a section changed, so list it here.
    pub fn fetch_again(&mut self) {
        let list = self.w.client.pages(Priority::Interactive, "s").unwrap();
        self.w.store.set_pages("s", "", &list).unwrap();
        self.w.refresh().unwrap();
    }
    pub fn sync(&mut self) {
        for _ in 0..3 {
            self.w.push_all().unwrap();
        }
        self.w.refresh().unwrap();
    }
    pub fn edit(&mut self, id: &str, f: impl FnOnce(&mut Doc)) {
        self.rec.recorder.note(US, &format!("the user edits page {id}"));
        fixture::edit(&mut self.w.store, id, f);
    }
    pub fn draw(&mut self, id: &str, f: impl FnOnce(&mut Vec<Stroke>)) {
        self.rec.recorder.note(US, &format!("the user writes on page {id}"));
        fixture::edit(&mut self.w.store, id, |d| f(&mut d.ink));
    }
    /// Change what the store remembers, such as to let time pass.
    pub fn sql(&self, what: &str) {
        rusqlite::Connection::open(self.dir.join("db")).unwrap().execute_batch(what).unwrap();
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
        self.rec.recorder.act(OTHERS, ONENOTE, &format!("changes the title of page {id}"));
        let mut s = self.srv.lock().unwrap();
        let p = s.pages.get_mut(id).unwrap();
        *p = (p.0.replace("</title>", " edited</title>"), p.1 + 1);
    }
    /// Someone else adds a line, and leaves the title.
    pub fn server_write(&self, id: &str, text: &str) {
        self.rec.recorder.act(OTHERS, ONENOTE, &format!("adds a line to page {id}"));
        let op =
            serde_json::json!([{"target": "body", "action": "append", "content": format!("<div><p>{text}</p></div>")}]);
        self.srv.lock().unwrap().patch(id, op);
    }
    pub fn all_ids(&self) -> Vec<String> {
        let mut v: Vec<_> = self.srv.lock().unwrap().pages.keys().cloned().collect();
        v.sort();
        v
    }
    /// Data of the pictures on a page of the server, from top to bottom.
    pub fn server_pictures(&self, id: &str) -> Vec<String> {
        let s = self.srv.lock().unwrap();
        let slides = opennote_core::deck::slides(&html::parse(&s.pages[id].0));
        let key = |src: &str| src.split("/resources/").nth(1).unwrap().split('/').next().unwrap().to_string();
        slides.iter().map(|p| s.files[&key(&p.src)].clone()).collect()
    }
}
