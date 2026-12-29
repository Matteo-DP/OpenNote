//! Copying notebooks from OneNote into notebooks of our own. Nothing in
//! OneNote changes.
//!
//! Pages and pictures that are not on this computer yet come through the
//! service and its request limit, so a large notebook takes hours. What is
//! done is remembered: it goes on where it was after a restart.
use crate::{
    Error, Result,
    doc::{Body, LOCAL_FILE, Line, Style, View},
    graph::Priority,
    onenote::Imported,
    store::{Node, NodeKind, Store, is_own},
    sync::{Event, Worker, cache_path},
};

/// Key of the list of notebooks and sections to copy.
const JOBS: &str = "copy";
/// Start of the keys that say what a node or page became.
const DONE: &str = "copied:";
/// Start of the keys of what could not be taken over.
const NOTE: &str = "copy-note:";

impl Store {
    fn jobs(&self) -> Result<Vec<String>> {
        Ok(self.own_state(JOBS)?.map_or(vec![], |s| s.lines().map(String::from).collect()))
    }

    /// Ask for a copy of a notebook, group or section.
    pub fn want_copy(&self, id: &str) -> Result<()> {
        let mut v = self.jobs()?;
        if !v.iter().any(|j| j == id) {
            v.push(id.into());
        }
        self.set_own_state(JOBS, &v.join("\n"))
    }

    fn copied(&self, id: &str) -> Result<Option<String>> {
        self.own_state(&format!("{DONE}{id}"))
    }

    /// The node in our own notebooks that stands for `n`, made if needed.
    fn stand_in(&mut self, n: &Node, parent: &str, kind: NodeKind) -> Result<String> {
        if let Some(id) = self.copied(&n.id)? {
            return Ok(id);
        }
        let id = self.add_own_node(kind, parent, &n.name)?.id;
        self.set_own_state(&format!("{DONE}{}", n.id), &id)?;
        Ok(id)
    }

    /// Copy one page whose pictures are all here.
    fn adopt_page(&mut self, id: &str, level: u8, created: &str, section: &str, w: &Worker) -> Result<()> {
        let Some(mut d) = self.page(id)? else { return Ok(()) };
        let title = if d.title.is_empty() { "A page without a title".to_string() } else { d.title.clone() };
        let mut notes = vec![];
        if d.has_hidden {
            notes.push(format!("{title}: has handwriting or other content that Microsoft does not share"));
        }
        self.keep_attachments(&mut d, |a| Some(cache_path(&w.cache, a)).filter(|p| p.exists()));
        for u in d.items.iter_mut().flat_map(|i| &mut i.units) {
            let text = match &u.body {
                Body::Opaque(View::Text(t)) => t.replace('\n', "\u{2028}"),
                Body::Opaque(View::Image { src, .. }) if !src.starts_with(LOCAL_FILE) => {
                    notes.push(format!("{title}: a picture is not on the server any more"));
                    "[a picture that could not be copied]".into()
                }
                Body::Opaque(View::File { url, name, .. }) if !url.starts_with(LOCAL_FILE) => {
                    notes.push(format!("{title}: the file {name} is not on the server any more"));
                    format!("[a file that could not be copied: {name}]")
                }
                _ => continue,
            };
            let mut l = Line::default();
            l.push(&text, Style::default());
            u.body = Body::Text(l);
        }
        d.has_hidden = false;
        self.add_own_page(section, &d, level, created, &format!("{DONE}{id}"))?;
        if !notes.is_empty() {
            self.set_own_state(&format!("{NOTE}{id}"), &notes.join("\n"))?;
        }
        Ok(())
    }
}

impl Worker {
    /// Work on the copies that were asked for. Ends with an error when it has
    /// to wait, for the network or the request limit; call it again then.
    pub fn copy_waiting(&mut self) -> Result<()> {
        while let Some(root) = self.store.jobs()?.first().cloned() {
            let nodes = self.store.nodes()?;
            let left: Vec<String> = self.store.jobs()?.into_iter().skip(1).collect();
            let Some(top) = nodes.iter().find(|n| n.id == root && !is_own(&n.id)) else {
                // Deleted in the meantime.
                self.store.set_own_state(JOBS, &left.join("\n"))?;
                continue;
            };
            let made = self.copy_tree(top, &nodes)?;
            self.store.set_own_state(JOBS, &left.join("\n"))?;
            (self.notify)(Event::Copied(made));
        }
        Ok(())
    }

    fn copy_tree(&mut self, top: &Node, nodes: &[Node]) -> Result<Imported> {
        // Anything but a notebook gets a notebook of its own.
        let (book, first) = match top.kind {
            NodeKind::Notebook => (self.store.stand_in(top, "", NodeKind::Notebook)?, vec![]),
            _ => {
                let shell = Node { id: format!("{}:book", top.id), ..top.clone() };
                (self.store.stand_in(&shell, "", NodeKind::Notebook)?, vec![top])
            }
        };
        (self.notify)(Event::Tree);
        let mut todo: Vec<(&Node, String)> = match first.is_empty() {
            true => nodes.iter().rev().filter(|n| n.parent == top.id).map(|n| (n, book.clone())).collect(),
            false => first.into_iter().map(|n| (n, book.clone())).collect(),
        };
        let mut sections = vec![];
        while let Some((n, parent)) = todo.pop() {
            let id = self.store.stand_in(n, &parent, n.kind)?;
            match n.kind {
                NodeKind::Section => sections.push((n, id)),
                _ => todo.extend(nodes.iter().rev().filter(|k| k.parent == n.id).map(|k| (k, id.clone()))),
            }
        }
        let mut all = vec![];
        for (n, to) in &sections {
            if !n.id.starts_with(crate::store::LOCAL) {
                self.list(Priority::Background, &n.id, "")?;
            }
            all.extend(self.store.pages(&n.id)?.into_iter().map(|p| (p, to.clone())));
        }
        let count = all.len();
        for (i, (p, to)) in all.iter().enumerate() {
            if self.store.copied(&p.id)?.is_some() {
                continue;
            }
            (self.notify)(Event::Status(format!("Copying “{}”: page {} of {count}", top.name, i + 1)));
            if !self.store.is_current(&p.id)? && !p.id.starts_with(crate::store::LOCAL) {
                match self.fetch(Priority::Background, &p.id) {
                    // Removed since the list was made.
                    Err(Error::Http(404, _)) => continue,
                    // Trying again would not help, and the others can go on.
                    Err(Error::Http(c, m)) if (400..500).contains(&c) && c != 401 && c != 429 => {
                        let note = format!("{}: could not be read: {m}", p.title);
                        self.store.set_own_state(&format!("{NOTE}{}", p.id), &note)?;
                        continue;
                    }
                    r => r?,
                }
            }
            for a in self.store.page(&p.id)?.unwrap_or_default().attachments() {
                match self.download(a) {
                    Err(Error::Http(404 | 410, _)) => {}
                    r => drop(r?),
                }
            }
            let mut store = self.store.sibling()?;
            store.adopt_page(&p.id, p.level, &p.created, to, self)?;
            (self.notify)(Event::Pages(to.clone()));
        }
        let (mut notes, mut pages, mut strokes, mut files) = (vec![], 0, 0, 0);
        for (p, _) in &all {
            // Counted from the copies, not from what there was to copy.
            if let Some(d) = self.store.copied(&p.id)?.map(|id| self.store.page(&id)).transpose()?.flatten() {
                pages += 1;
                strokes += d.ink.len();
                files += d.attachments().len();
            }
            notes.extend(
                self.store.own_state(&format!("{NOTE}{}", p.id))?.iter().flat_map(|s| s.lines().map(String::from)),
            );
        }
        // Another copy, later, is a new one.
        self.store.clear_own_state(DONE)?;
        self.store.clear_own_state(NOTE)?;
        let node = self.store.nodes()?.into_iter().find(|n| n.id == book);
        let node = node.ok_or_else(|| Error::Other("the copy was deleted while it was made".into()))?;
        Ok(Imported { node, sections: sections.len(), pages, strokes, files, notes })
    }
}
