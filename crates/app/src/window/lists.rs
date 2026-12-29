//! The two columns: sections of one notebook, and pages or search hits.
use super::*;

pub(super) fn row<T: 'static + Clone>(o: Option<glib::Object>) -> Option<T> {
    Some(o?.downcast::<glib::BoxedAnyObject>().ok()?.borrow::<T>().clone())
}

pub(super) fn fill<T: 'static>(store: &gio::ListStore, rows: Vec<T>) {
    let v: Vec<_> = rows.into_iter().map(glib::BoxedAnyObject::new).collect();
    store.splice(0, store.n_items(), &v);
}

/// A virtualised list whose rows are a title, an optional second line, and
/// a sign for where it is kept.
pub(super) fn list(
    sel: &gtk::SingleSelection,
    bind: impl Fn(&glib::Object, &gtk::Label, &gtk::Label, &gtk::Box) + 'static,
    menu: impl Fn(glib::Object) -> gio::Menu + 'static,
) -> gtk::ListView {
    let f = gtk::SignalListItemFactory::new();
    let menu = Rc::new(menu);
    f.connect_setup(move |_, li| {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 1);
        let line = || gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let (top, title) = (gtk::Box::builder().spacing(6).build(), line());
        title.set_hexpand(true);
        top.append(&title);
        top.append(&own::sign());
        b.append(&top);
        b.append(&line());
        let li = li.downcast_ref::<gtk::ListItem>().unwrap();
        let ask = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        ask.connect_pressed(glib::clone!(
            #[weak]
            li,
            #[weak]
            b,
            #[strong]
            menu,
            move |g, _, x, y| {
                if let Some(o) = li.item() {
                    g.set_state(gtk::EventSequenceState::Claimed);
                    ribbon::menu_at(&b, &menu(o), x, y);
                }
            }
        ));
        b.add_controller(ask);
        li.set_child(Some(&b));
    });
    f.connect_bind(move |_, li| {
        let li = li.downcast_ref::<gtk::ListItem>().unwrap();
        let top = li.child().and_then(|c| c.first_child()).unwrap();
        let a = top.first_child().and_downcast::<gtk::Label>().unwrap();
        let sign = top.last_child().and_downcast::<gtk::Box>().unwrap();
        let b = top.next_sibling().and_downcast::<gtk::Label>().unwrap();
        b.set_visible(false);
        b.set_css_classes(&["snippet"]);
        bind(&li.item().unwrap(), &a, &b, &sign);
    });
    gtk::ListView::new(Some(sel.clone()), Some(f))
}

pub(super) fn scrolled(w: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder().child(w).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build()
}

const TINTS: u32 = 8;

/// A colour per section, to recognise it by. The service does not share the
/// colours chosen in OneNote, so this follows from the id: it differs from
/// OneNote, but is the same every time.
pub(super) fn tint(id: &str) -> String {
    let h = id.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    format!("tint{}", (h ^ (h >> 16)) % TINTS)
}

impl Ui {
    pub(super) fn load_tree(&self) {
        let Ok(nodes) = self.store.borrow().nodes() else { return };
        let collapsed = self.collapsed.borrow();
        let mut kids: HashMap<&str, Vec<&Node>> = HashMap::new();
        for n in &nodes {
            kids.entry(&n.parent).or_default().push(n);
        }
        let books: Vec<&Node> = kids.get("").into_iter().flatten().copied().collect();
        let mut book = self.notebook.borrow_mut();
        if !books.iter().any(|b| b.id == *book) {
            *book = books.first().map(|b| b.id.clone()).unwrap_or_default();
        }
        self.show_notebooks(&books, &book);
        let mut rows = vec![];
        let top = if book.is_empty() { None } else { kids.get(book.as_str()) };
        let mut stack: Vec<(&Node, i32)> = top.into_iter().flatten().rev().map(|n| (*n, 0)).collect();
        while let Some((n, depth)) = stack.pop() {
            let open = !collapsed.contains(&n.id);
            rows.push(TreeRow { node: n.clone(), depth, open, tint: self.tint_of(&n.id) });
            if open {
                stack.extend(kids.get(n.id.as_str()).into_iter().flatten().rev().map(|k| (*k, depth + 1)));
            }
        }
        let at = rows.iter().position(|r| r.node.id == *self.section.borrow());
        self.quiet.set(true);
        fill(&self.tree, rows);
        self.tree_sel.set_selected(at.map_or(gtk::INVALID_LIST_POSITION, |i| i as u32));
        self.quiet.set(false);
    }

    /// The switcher above the sections.
    fn show_notebooks(&self, books: &[&Node], open: &str) {
        let synced = self.has_server();
        let menu = {
            let all = own::by_place(books, synced, |m, b| {
                let i = gio::MenuItem::new(Some(&b.name.replace('_', "__")), None);
                i.set_action_and_target_value(Some("win.notebook"), Some(&b.id.to_variant()));
                m.append_item(&i);
            });
            all.append_section(
                None,
                &ribbon::menu(&[("Recent pages", "win.recent"), ("Deleted pages", "win.deleted")]),
            );
            if !open.is_empty() {
                let this = gio::Menu::new();
                this.append_submenu(Some("This notebook"), &Self::own_items(open, "here:"));
                all.append_section(None, &this);
            }
            all.append_section(
                None,
                &ribbon::menu(&[
                    ("New section…", "win.make::here:section"),
                    ("New section group…", "win.make::here:group"),
                    ("New notebook…", "win.make::here:notebook"),
                    ("Import notebook…", "win.import-notebook"),
                ]),
            );
            all
        };
        let name = books.iter().find(|b| b.id == open).map_or("No notebooks", |b| &b.name);
        self.book_name.set_text(name);
        let at = (!open.is_empty()).then(|| self.home_of(open));
        own::show_sign(&self.book_place, at);
        self.books.set_tooltip_text(Some(at.map_or("Switch notebook", own::Home::tip)));
        self.books.set_menu_model(Some(&menu));
        if let Some(a) = self.win.lookup_action("notebook").and_downcast::<gio::SimpleAction>() {
            a.set_state(&open.to_variant());
        }
    }

    pub(super) fn choose_notebook(self: &Rc<Self>, id: &str) {
        if *self.notebook.borrow() == id {
            return;
        }
        *self.notebook.borrow_mut() = id.into();
        self.section.borrow_mut().clear();
        self.search.set_text("");
        self.load_tree();
        self.first_section();
        if self.section.borrow().is_empty() {
            self.load_pages(); // a notebook without sections
        }
    }

    pub(super) fn first_section(self: &Rc<Self>) {
        for i in 0..self.tree.n_items() {
            if row::<TreeRow>(self.tree.item(i)).is_some_and(|r| r.node.kind == NodeKind::Section) {
                self.tree_sel.set_selected(i);
                if self.pages.n_items() > 0 {
                    self.pages_sel.set_selected(self.opts.page.min(self.pages.n_items() - 1));
                }
                return;
            }
        }
    }

    pub(super) fn open_section(&self, id: &str) {
        *self.section.borrow_mut() = id.into();
        self.load_pages();
        // Requests are limited per hour; do not ask again on every click.
        let mut listed = self.listed.borrow_mut();
        if listed.get(id).is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            listed.insert(id.into(), Instant::now());
            self.send(Cmd::Section(id.into()));
        }
    }

    pub(super) fn load_pages(&self) {
        let v = self.store.borrow().pages(&self.section.borrow()).unwrap_or_default();
        let v = notes::sorted(v, &self.prefs.get("sort").unwrap_or_default());
        self.set_pages(
            v.into_iter()
                .map(|p| PageRow { id: p.id, title: p.title, snippet: String::new(), level: p.level, place: None })
                .collect(),
        );
    }

    /// What is being searched for, and where.
    pub(super) fn query(&self) -> Query {
        let within = match self.prefs.get("search-in").as_deref() {
            Some("notebook") => self.notebook.borrow().clone(),
            Some("section") => self.section.borrow().clone(),
            _ => String::new(),
        };
        match self.search.text().as_str() {
            "versions:" => (format!("versions:{}", self.versions_of.borrow()), String::new()),
            q => (q.into(), within),
        }
    }

    pub(super) fn search_now(&self) {
        match self.query() {
            q if q.0.is_empty() => self.load_pages(),
            q => drop(self.find.send(q)),
        }
    }

    /// Search in `all` notes, this `notebook` or this `section`.
    pub(super) fn set_scope(&self, to: &str) {
        self.prefs.set("search-in", if to == "all" { "" } else { to });
        if let Some(a) = self.win.lookup_action("scope").and_downcast::<gio::SimpleAction>() {
            a.set_state(&to.to_variant());
        }
        self.search.set_placeholder_text(Some(match to {
            "notebook" => "Search this notebook",
            "section" => "Search this section",
            _ => "Search all notes",
        }));
        if !self.search.text().is_empty() {
            self.search_now();
        }
    }

    pub(super) fn scope_menu(&self) -> gtk::MenuButton {
        let m = ribbon::sections(&[
            &[
                ("All notes", "win.scope::all"),
                ("This notebook", "win.scope::notebook"),
                ("This section", "win.scope::section"),
            ],
            &[("On this page…", "win.find-page"), ("Tagged notes", "win.find-tags")],
        ]);
        gtk::MenuButton::builder()
            .menu_model(&m)
            .tooltip_text("Where to search")
            .valign(gtk::Align::Center)
            .css_classes(["flat", "tool", "arrow"])
            .build()
    }

    /// Mark the words of a search on the page that was just opened.
    pub(super) fn mark_search(self: &Rc<Self>) {
        let (q, _) = self.query();
        let list = ["tag:", "recent:", "deleted:", "versions:"].iter().any(|l| q.starts_with(l));
        if q.is_empty() || list {
            return;
        }
        // Phrases together, other words apart.
        let words = q.split('"').enumerate().flat_map(|(n, p)| match n % 2 {
            1 => vec![p.trim()],
            _ => p.split_whitespace().collect(),
        });
        let words: Vec<_> = words.filter(|w| !w.is_empty()).collect();
        // On a slide, its text is all there is to go by.
        let on = |s: &opennote_core::deck::Slide| {
            let t = s.text.to_lowercase();
            words.iter().any(|w| t.contains(&w.to_lowercase()))
        };
        let at = self.slides.all.borrow().iter().position(on);
        if let Some(at) = at {
            self.mark_words(&words);
            let first = self.slide_number() - self.slides.at.get();
            return self.go_to_slide(first + at);
        }
        if self.mark_words(&words) > 0
            && let Some((o, at)) = self.first_hit()
        {
            // Not before the page has its size.
            glib::idle_add_local_once(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move || ui.scroll_to(&o, at)
            ));
        }
    }

    pub(super) fn step_page(&self, by: i32) {
        let n = self.pages.n_items() as i32;
        let at = match self.pages_sel.selected() {
            gtk::INVALID_LIST_POSITION => -1,
            i => i as i32,
        };
        if (0..n).contains(&(at + by)) {
            self.pages_sel.set_selected((at + by) as u32);
        }
    }

    pub(super) fn show_hits(&self, hits: Vec<Hit>) {
        if hits.is_empty() && self.search.text() == "deleted:" {
            self.say("No pages were deleted here in the last 60 days");
        }
        // These two lists cover everything, whatever the scope is.
        let text = self.search.text();
        let mixed = !text.starts_with("versions:")
            && (self.query().1.is_empty() || text.starts_with("recent:") || text.starts_with("deleted:"));
        self.set_pages(
            hits.into_iter()
                .map(|h| {
                    let place = mixed.then(|| self.home_of(&h.section));
                    let past = h.id.starts_with(opennote_core::store::PAST);
                    let snippet = if past { notes::day(h.snippet.parse().unwrap_or(0)) } else { h.snippet };
                    PageRow { id: h.id, title: h.title, snippet, level: 0, place }
                })
                .collect(),
        );
    }

    pub(super) fn set_pages(&self, rows: Vec<PageRow>) {
        let cur = self.page.borrow().as_ref().map(|p| p.id.clone());
        let at = rows.iter().position(|r| Some(&r.id) == cur.as_ref());
        self.quiet.set(true);
        fill(&self.pages, rows);
        self.pages_sel.set_selected(at.map_or(gtk::INVALID_LIST_POSITION, |i| i as u32));
        self.quiet.set(false);
    }

    /// Refresh one title in the page list without rebuilding it.
    pub(super) fn retitle(&self, id: &str, title: &str) {
        for i in 0..self.pages.n_items() {
            let Some(mut r) = row::<PageRow>(self.pages.item(i)).filter(|r| r.id == id) else { continue };
            if r.title != title {
                r.title = title.into();
                let sel = self.pages_sel.selected();
                self.quiet.set(true);
                self.pages.splice(i, 1, &[glib::BoxedAnyObject::new(r)]);
                self.pages_sel.set_selected(sel);
                self.quiet.set(false);
            }
            return;
        }
    }
}
