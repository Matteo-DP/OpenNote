//! Notebooks of our own, which are kept here and on the user's own server, and
//! not in OneNote: making, renaming, moving and deleting them, and connecting.
use super::*;
use opennote_core::{
    auth::Tokens,
    doc::LOCAL_FILE,
    onenote::Imported,
    own_sync::{Link, OwnEngine, good_address},
    store::{OWN, is_own},
};

/// Longest name of a notebook or section of our own.
const LONGEST: usize = 200;

/// Where a notebook or page is kept.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Home {
    OneNote,
    /// Ours, without a server.
    Local,
    /// Ours, and on the server. The normal case, so it has no mark.
    Synced,
}

impl Home {
    pub fn tip(self) -> &'static str {
        match self {
            Home::OneNote => "Only on OneNote",
            Home::Local => "OpenNote, only local",
            Home::Synced => "Synced with OpenNote",
        }
    }
}

/// A small sign for a place, with an explanation when the pointer rests on it.
pub(super) fn sign() -> gtk::Box {
    let b = gtk::Box::builder().visible(false).valign(gtk::Align::Center).css_classes(["place"]).build();
    b.append(&crate::icons::onenote());
    b.append(&crate::icons::icon("laptop"));
    b
}

pub(super) fn show_sign(b: &gtk::Box, at: Option<Home>) {
    b.set_visible(matches!(at, Some(Home::OneNote | Home::Local)));
    b.set_tooltip_text(at.map(Home::tip));
    for (w, p) in [(b.first_child(), Home::OneNote), (b.last_child(), Home::Local)] {
        w.inspect(|w| w.set_visible(at == Some(p)));
    }
}

/// A menu of notebooks under a heading for each place, ours first.
/// `synced`: ours have a server to go to.
pub(super) fn by_place(books: &[&Node], synced: bool, add: impl Fn(&gio::Menu, &Node)) -> gio::Menu {
    let all = gio::Menu::new();
    for ours in [true, false] {
        let part = gio::Menu::new();
        books.iter().filter(|b| is_own(&b.id) == ours).for_each(|b| add(&part, b));
        if part.n_items() > 0 {
            let head = match (ours, synced) {
                (true, true) => "In OpenNote",
                (true, false) => "In OpenNote, on this computer only",
                (false, _) => "In OneNote",
            };
            all.append_section(Some(head), &part);
        }
    }
    all
}

impl Ui {
    // ---- the server ----

    fn server_token(&self) -> Tokens {
        let sample = self.opts.demo || self.opts.bulk > 0;
        if sample { Tokens::file_only(self.dir.clone()) } else { Tokens::system(self.dir.clone()) }.of_server()
    }

    fn server_address(&self) -> Option<String> {
        let s = std::fs::read_to_string(self.config.join("server")).ok()?;
        Some(s.trim().to_string()).filter(|s| !s.is_empty())
    }

    pub(super) fn home_of(&self, id: &str) -> Home {
        match is_own(id) {
            false => Home::OneNote,
            true if self.has_server() => Home::Synced,
            true => Home::Local,
        }
    }

    /// Whether our own notebooks have a server, also while it is out of reach.
    pub(super) fn has_server(&self) -> bool {
        self.server_address().is_some()
    }

    /// Start talking to the server, if there is one.
    pub(super) fn start_own(&self) {
        let Some(address) = self.server_address() else { return };
        let Some(token) = self.server_token().load() else {
            return self.say("Connect your OpenNote server again from the menu");
        };
        if let Err(e) = self.run_own(&address, &token) {
            self.say(&e.to_string());
        }
    }

    pub(super) fn run_own(&self, address: &str, token: &str) -> opennote_core::Result<()> {
        let tx = self.events.clone();
        let notify = Arc::new(move |e| drop(tx.send_blocking(e)));
        // The one before stops first.
        self.own.take();
        let e = OwnEngine::start(Link::new(address, token)?, &self.store.borrow(), notify)?;
        *self.own.borrow_mut() = Some(e);
        Ok(())
    }

    pub(super) fn server_dialog(self: &Rc<Self>) {
        if self.opts.demo || self.opts.bulk > 0 {
            return self.say("Start OpenNote without --demo to connect a server");
        }
        let address = self.server_address().unwrap_or_default();
        let fields = [("Address of your OpenNote server", address.as_str()), ("Token of this device", "")];
        self.form("Connect OpenNote server", &fields, "Connect", |ui, v| ui.connect_server(&v[0], &v[1]));
    }

    /// Returns false when the dialog has to stay.
    fn connect_server(self: &Rc<Self>, address: &str, token: &str) -> bool {
        let link = match good_address(address).and_then(|a| Ok((Link::new(&a, token)?, a))) {
            Ok(l) if !token.trim().is_empty() => l,
            Ok(_) => {
                self.say("Make a token on the server: opennote-server device add NAME");
                return false;
            }
            Err(e) => {
                self.say(&e.to_string());
                return false;
            }
        };
        let (link, address) = link;
        let token = token.trim().to_string();
        self.say("Connecting…");
        let ui = self.clone();
        glib::spawn_future_local(async move {
            // Kept only when it works.
            let r = gio::spawn_blocking(move || link.hello()).await;
            match r {
                Ok(Ok(_)) => {
                    let kept = ui
                        .server_token()
                        .save(&token)
                        .and_then(|_| Ok(std::fs::write(ui.config.join("server"), &address)?))
                        .and_then(|_| ui.run_own(&address, &token));
                    // The notebooks are no longer here only.
                    ui.load_tree();
                    ui.say(&kept.map_or_else(|e| e.to_string(), |_| "Connected to your server".into()));
                }
                Ok(Err(opennote_core::Error::SignedOut)) => ui.say("The server does not know this token"),
                Ok(Err(e)) => ui.say(&format!("Not connected: {e}")),
                Err(_) => ui.say("Not connected"),
            }
        });
        true
    }

    pub(super) fn confirm_disconnect(self: &Rc<Self>) {
        if self.server_address().is_none() {
            return self.say("No server is connected");
        }
        self.ask(
            "Disconnect from your server?",
            "Your notebooks stay on this computer and on the server. Changes are no longer sent.",
            "Disconnect",
            |ui| {
                ui.own.take();
                ui.server_token().clear();
                let _ = std::fs::remove_file(ui.config.join("server"));
                ui.load_tree();
                ui.say("Disconnected");
            },
        );
    }

    /// How it goes with the server. Empty when all is well.
    pub(super) fn server_says(&self, s: &str) {
        let was = self.own_trouble.replace(!s.is_empty());
        if !s.is_empty() {
            self.status.set_text(s);
        } else if was {
            self.status.set_text("Up to date with your server");
        }
    }

    // ---- notebooks and sections ----

    /// Ask for a name, and where the notebook should live.
    pub(super) fn notebook_dialog(self: &Rc<Self>) {
        if self.engine.borrow().is_none() && !self.opts.demo {
            // Without an account there is only one place.
            let name = [("Name", "")];
            return self.form("New notebook", &name, "Create", |ui, v| ui.make_own(NodeKind::Notebook, "", &v[0]));
        }
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
        let label = |t: &str| gtk::Label::builder().label(t).xalign(0.0).css_classes(["dim-label"]).build();
        let name = gtk::Entry::builder().activates_default(true).hexpand(true).build();
        let place = gtk::DropDown::from_strings(&["OpenNote: this computer and your own server", "OneNote"]);
        col.append(&label("Name"));
        col.append(&name);
        col.append(&label("Keep it in"));
        col.append(&place);
        let e = name.clone();
        glib::idle_add_local_once(move || {
            e.grab_focus();
        });
        self.dialog("New notebook", &col, "Create", move |ui| {
            let ok = match place.selected() {
                0 => ui.make_own(NodeKind::Notebook, "", &name.text()),
                _ => ui.make_node(NodeKind::Notebook, name.text().trim()),
            };
            if !ok {
                name.add_css_class("error");
            }
            ok
        });
    }

    /// Returns false for a name that cannot be.
    pub(super) fn make_own(self: &Rc<Self>, kind: NodeKind, parent: &str, name: &str) -> bool {
        let name = name.trim();
        if !self.good_own_name(name) {
            return false;
        }
        let made = self.store.borrow_mut().add_own_node(kind, parent, name);
        match made {
            Ok(n) => {
                // A notebook without a section has no place for pages.
                let first = (kind == NodeKind::Notebook)
                    .then(|| self.store.borrow_mut().add_own_node(NodeKind::Section, &n.id, "Notes"));
                self.made(&n);
                if let Some(Ok(s)) = first {
                    self.made(&s);
                }
                self.send(Cmd::Push);
            }
            Err(e) => self.say(&e.to_string()),
        }
        true
    }

    fn good_own_name(&self, name: &str) -> bool {
        let good = !name.is_empty() && name.chars().count() <= LONGEST && !name.contains('\n');
        if !good {
            self.say(&format!("A name has 1 to {LONGEST} characters"));
        }
        good
    }

    /// Items for the menu of a section or notebook, by where it lives.
    pub(super) fn own_items(id: &str, start: &str) -> gio::Menu {
        let m = gio::Menu::new();
        let put = |label: &str, what: &str| m.append(Some(label), Some(&format!("win.node::{start}{what}")));
        if !is_own(id) {
            put("Copy to OpenNote", "copy");
            return m;
        }
        put("Rename…", "rename");
        put("Move up", "up");
        put("Move down", "down");
        put("Delete…", "delete");
        m
    }

    /// Act on the section that was right-clicked; with `here:` on the open
    /// notebook.
    pub(super) fn node_action(self: &Rc<Self>, what: &str) {
        let what = match what.strip_prefix("here:") {
            Some(w) => {
                *self.pointed.borrow_mut() = self.notebook.borrow().clone();
                w
            }
            None => what,
        };
        let id = self.pointed.borrow().clone();
        let node = self.store.borrow().nodes().unwrap_or_default().into_iter().find(|n| n.id == id);
        let Some(node) = node else { return };
        match what {
            "copy" => self.copy_node(&node),
            _ if !is_own(&id) => self.say("Other apps cannot do this with notebooks in OneNote"),
            "up" | "down" => {
                let r = self.store.borrow_mut().shift_node(&id, what == "up");
                r.map_or_else(|e| self.say(&e.to_string()), |_| self.load_tree());
                self.send(Cmd::Push);
            }
            "rename" => {
                let name = node.name.clone();
                self.form("Rename", &[("Name", &name)], "Rename", move |ui, v| {
                    let name = v[0].trim();
                    if !ui.good_own_name(name) {
                        return false;
                    }
                    let r = ui.store.borrow_mut().rename_node(&id, name);
                    r.map_or_else(|e| ui.say(&e.to_string()), |_| ui.load_tree());
                    ui.send(Cmd::Push);
                    true
                });
            }
            "delete" => self.ask(
                &format!("Delete “{}” and everything in it?", node.name),
                "It is deleted on all your devices. OpenNote keeps the pages on this computer for 60 days, \
                 under Deleted pages in the notebook menu.",
                "Delete",
                |ui| {
                    let id = ui.pointed.borrow().clone();
                    ui.delete_node(&id);
                },
            ),
            _ => {}
        }
    }

    pub(super) fn delete_node(self: &Rc<Self>, id: &str) {
        self.save();
        let r = self.store.borrow_mut().delete_node(id);
        if let Err(e) = r {
            return self.say(&e.to_string());
        }
        self.send(Cmd::Push);
        self.load_tree();
        self.leave_what_is_gone();
    }

    /// Close the page and leave the section if they no longer exist.
    pub(super) fn leave_what_is_gone(self: &Rc<Self>) {
        let gone = |id: &str| self.store.borrow().page(id).is_ok_and(|p| p.is_none());
        let open = self.open_id().filter(|i| is_own(i) && gone(i));
        if open.is_some() && self.ink().is_some_and(|i| i.busy()) {
            return; // `reload` sees to it after the stroke
        }
        if open.is_some() && self.unsaved() {
            // Written on just now: that brings it back.
            self.save();
            self.send(Cmd::Push);
        }
        if open.is_some_and(|id| gone(&id)) {
            self.close_page("Select a page.");
        }
        let section = self.section.borrow().clone();
        if is_own(&section) && !self.store.borrow().nodes().is_ok_and(|v| v.iter().any(|n| n.id == section)) {
            self.section.borrow_mut().clear();
            self.first_section();
            if self.section.borrow().is_empty() {
                self.load_pages();
            }
        }
    }

    pub(super) fn close_page(&self, why: &str) {
        self.page.take();
        self.focus.take();
        self.empty(why);
    }

    /// Whether the open page is one of ours.
    pub(super) fn on_own(&self) -> bool {
        self.page.borrow().as_ref().is_some_and(|p| is_own(&p.id))
    }

    // ---- pages ----

    /// Things that only pages of our own can do.
    pub(super) fn arrange_page(self: &Rc<Self>, id: &str, what: &str) {
        self.save();
        let r = {
            let mut s = self.store.borrow_mut();
            match what {
                "up" | "down" => s.shift_page(id, what == "up").map(drop),
                _ => s.set_level(id, (what == "sub") as u8),
            }
        };
        if let Err(e) = r {
            self.say(&e.to_string());
        }
        self.load_pages();
        self.send(Cmd::Push);
    }

    // ---- from OneNote ----

    fn copy_node(self: &Rc<Self>, n: &Node) {
        if self.engine.borrow().is_none() {
            return self.say("Connect your account first");
        }
        self.save();
        let r = self.store.borrow().want_copy(&n.id);
        match r {
            Ok(()) => {
                self.say(&format!("Copying “{}” to a notebook in OpenNote…", n.name));
                self.send(Cmd::Copy);
            }
            Err(e) => self.say(&e.to_string()),
        }
    }

    pub(super) fn copied(self: &Rc<Self>, i: &Imported) {
        self.load_tree();
        self.send(Cmd::Push);
        self.tell_imported("Copied", i);
    }

    /// Where an imported file goes: into the open notebook, or to where that
    /// one lives. `own` asks for a notebook of our own.
    pub(super) fn import_into(&self, own: bool) -> String {
        let open = self.notebook.borrow().clone();
        let sample = self.opts.demo || self.opts.bulk > 0;
        let only_own = self.engine.borrow().is_none() && !sample;
        if (own || only_own) && !is_own(&open) { OWN.into() } else { open }
    }
}

/// Whether this can be downloaded.
pub(super) fn from_afar(address: &str) -> bool {
    address.starts_with("http") || address.starts_with(LOCAL_FILE)
}
