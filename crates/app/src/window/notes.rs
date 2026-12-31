//! Pages, sections and notebooks as things to act on: their right-click
//! menus, moving and copying, sorting, colours, versions and deleted pages.
use super::*;
use opennote_core::onenote::{BAD_IN_NAMES, LONGEST_NAME};
use opennote_core::store::{PAST, PageMeta};

/// Names of the section colours, in the order of the `tint` styles.
const TINT_NAMES: [&str; 8] = ["Blue", "Red", "Orange", "Green", "Purple", "Pink", "Teal", "Sand"];
/// How to order pages: name of the choice, and what the menu calls it.
pub(super) const SORTS: [(&str, &str); 4] =
    [("", "As in OneNote"), ("name", "By name"), ("modified", "Last changed first"), ("created", "Newest first")];

fn item(m: &gio::Menu, label: &str, action: &str, target: &str) {
    let i = gio::MenuItem::new(Some(&label.replace('_', "__")), None);
    i.set_action_and_target_value(Some(action), Some(&target.to_variant()));
    m.append_item(&i);
}

/// Whether the service accepts this as the name of a section or notebook.
fn good_name(n: &str) -> bool {
    let n = n.trim();
    !n.is_empty() && n.chars().count() <= LONGEST_NAME && !n.contains(|c| BAD_IN_NAMES.contains(c))
}

/// Order pages, keeping subpages below their page.
pub(super) fn sorted(v: Vec<PageMeta>, by: &str) -> Vec<PageMeta> {
    let mut groups: Vec<Vec<PageMeta>> = vec![];
    for p in v {
        match groups.last_mut().filter(|_| p.level > 0) {
            Some(g) => g.push(p),
            None => groups.push(vec![p]),
        }
    }
    match by {
        "name" => groups.sort_by_cached_key(|g| g[0].title.to_lowercase()),
        "modified" => groups.sort_by_cached_key(|g| {
            // Pages that were not sent yet are the newest.
            std::cmp::Reverse(g.iter().map(|p| (p.modified.is_empty(), p.modified.clone())).max())
        }),
        "created" => groups.sort_by_cached_key(|g| std::cmp::Reverse((g[0].created.is_empty(), g[0].created.clone()))),
        _ => {}
    }
    groups.into_iter().flatten().collect()
}

pub(super) fn day(secs: i64) -> String {
    let t = glib::DateTime::from_unix_local(secs).and_then(|t| t.format("%x %H:%M"));
    t.map_or(String::new(), String::from)
}

impl Ui {
    // ---- menus ----

    /// Every section, by notebook, as targets of an action.
    pub(super) fn section_choice(&self, action: &str) -> gio::Menu {
        let nodes = self.store.borrow().nodes().unwrap_or_default();
        let books: Vec<_> = nodes.iter().filter(|n| n.kind == NodeKind::Notebook).collect();
        own::by_place(&books, self.has_server(), |all, b| {
            let m = gio::Menu::new();
            let mut stack = vec![(b, String::new())];
            while let Some((n, path)) = stack.pop() {
                if n.kind == NodeKind::Section {
                    item(&m, &format!("{path}{}", n.name), action, &n.id);
                }
                let path = if n.kind == NodeKind::Group { format!("{path}{} › ", n.name) } else { path };
                stack.extend(nodes.iter().rev().filter(|k| k.parent == n.id).map(|k| (k, path.clone())));
            }
            all.append_submenu(Some(&b.name.replace('_', "__")), &m);
        })
    }

    pub(super) fn page_menu(&self, id: &str) -> gio::Menu {
        if id.starts_with(PAST) {
            return ribbon::menu(&[("Restore", "win.page::restore")]);
        }
        if self.store.borrow().is_kept(id).unwrap_or(false) {
            return ribbon::sections(&[
                &[
                    ("Restore", "win.page::restore"),
                    ("Copy link to page", "win.page::link"),
                    ("Open in the browser", "win.page::browse"),
                ],
                &[("Delete page…", "win.page::delete")],
            ]);
        }
        let m = match is_own(id) {
            true => ribbon::sections(&[
                &[("Versions", "win.page::versions")],
                &[
                    ("Move up", "win.page::up"),
                    ("Move down", "win.page::down"),
                    ("Make subpage", "win.page::sub"),
                    ("Make a page of its own", "win.page::top"),
                ],
            ]),
            false => ribbon::sections(&[&[
                ("Copy link to page", "win.page::link"),
                ("Open in the browser", "win.page::browse"),
                ("Versions", "win.page::versions"),
            ]]),
        };
        let put = gio::Menu::new();
        put.append_submenu(Some("Move to"), &self.section_choice("win.move-page"));
        put.append_submenu(Some("Copy to"), &self.section_choice("win.copy-page"));
        m.append_section(None, &put);
        m.append_section(None, &ribbon::menu(&[("Delete page…", "win.page::delete")]));
        m
    }

    pub(super) fn node_menu_of(n: &Node) -> gio::Menu {
        let m = gio::Menu::new();
        if n.kind == NodeKind::Section {
            m.append_section(None, &ribbon::menu(&[("New page", "win.new"), ("Import PDF…", "win.import")]));
            let c = gio::Menu::new();
            for (i, name) in TINT_NAMES.iter().enumerate() {
                item(&c, name, "win.tint", &i.to_string());
            }
            let look = gio::Menu::new();
            look.append_submenu(Some("Colour"), &c);
            m.append_section(None, &look);
        }
        m.append_section(None, &Self::own_items(&n.id, ""));
        m.append_section(None, &Self::make_menu());
        m
    }

    /// What can be made. Goes into the notebook, or the group right-clicked.
    pub(super) fn make_menu() -> gio::Menu {
        ribbon::menu(&[
            ("New section…", "win.make::section"),
            ("New section group…", "win.make::group"),
            ("New notebook…", "win.make::notebook"),
        ])
    }

    // ---- pages ----

    /// Act on the page that was right-clicked.
    pub(super) fn page_action(self: &Rc<Self>, what: &str) {
        let id = self.pointed.borrow().clone();
        let web = || self.store.borrow().links(&id).unwrap_or_default().0;
        match what {
            "versions" => self.show_versions(&id),
            "delete" => self.confirm_delete_of(&id),
            "restore" => self.restore(&id),
            "up" | "down" | "sub" | "top" => self.arrange_page(&id, what),
            _ if is_own(&id) => self.say("Only pages in OneNote have an address"),
            _ if web().is_empty() => self.say("A page gets its address after it was sent to OneNote. Try again later"),
            "link" => {
                self.win.clipboard().set_text(&web());
                self.say("Link copied");
            }
            "browse" => self.browse(&web()),
            _ => {}
        }
    }

    /// The open page, for menus that are not about a row in the list.
    pub(super) fn point_at_open_page(&self) -> bool {
        let id = self.open_id().filter(|i| !i.starts_with(PAST));
        *self.pointed.borrow_mut() = id.clone().unwrap_or_default();
        id.is_some()
    }

    pub(super) fn show_versions(self: &Rc<Self>, id: &str) {
        self.save();
        let none = self.store.borrow().search(&format!("versions:{id}"), "", 1).is_ok_and(|v| v.is_empty());
        if none {
            return self.say("No earlier versions of this page were kept on this computer yet");
        }
        self.dock_lists(true);
        *self.versions_of.borrow_mut() = id.into();
        self.search.set_text("versions:");
        self.search_now();
    }

    pub(super) fn copy_to(self: &Rc<Self>, section: &str) {
        self.save();
        let id = self.pointed.borrow().clone();
        let here = |a: &str| Some(sync::cache_path(&self.cache, a)).filter(|p| p.exists());
        let made = self.store.borrow_mut().copy_page(&id, Some(section), here);
        match made {
            Ok(Some(_)) => {
                self.load_pages();
                self.send(Cmd::Push);
                self.say("Page copied");
            }
            Ok(None) => self.say("This page has not been downloaded yet"),
            Err(e) => self.say(&e.to_string()),
        }
    }

    pub(super) fn move_to(self: &Rc<Self>, section: &str) {
        self.save();
        let id = self.pointed.borrow().clone();
        let moved = self.store.borrow_mut().move_page(&id, section);
        match moved {
            Ok(Some(new)) => {
                self.carry_look(&id, &new);
                if self.open_id().as_ref() == Some(&id) && new != id {
                    self.open_page(&new);
                }
                self.load_pages();
                self.send(Cmd::Push);
                self.say("Page moved");
            }
            Ok(None) if is_own(&id) != is_own(section) => {
                self.say("Pages are copied between OneNote and OpenNote, not moved: choose Copy to")
            }
            Ok(None) => self.say(
                "Pages made in OneNote, or still being sent, can only be copied: parts that OpenNote cannot see would be lost",
            ),
            Err(e) => self.say(&e.to_string()),
        }
    }

    // ---- order and colours ----

    pub(super) fn set_sort(&self, by: &str) {
        self.prefs.set("sort", by);
        if let Some(a) = self.win.lookup_action("sort").and_downcast::<gio::SimpleAction>() {
            a.set_state(&by.to_variant());
        }
        if self.search.text().is_empty() {
            self.load_pages();
        }
    }

    pub(super) fn tint_of(&self, id: &str) -> String {
        self.prefs.get(&format!("note:tint:{id}")).map_or_else(|| lists::tint(id), |n| format!("tint{n}"))
    }

    pub(super) fn set_tint(&self, n: &str) {
        self.prefs.set(&format!("note:tint:{}", self.pointed.borrow()), n);
        self.load_tree();
    }

    // ---- new sections and notebooks ----

    /// `section`, `group` or `notebook`; with `here:` in the open notebook,
    /// not in what was right-clicked last.
    pub(super) fn make_dialog(self: &Rc<Self>, what: &str) {
        let what = what.strip_prefix("here:").inspect(|_| _ = self.pointed.take()).unwrap_or(what);
        let (kind, title) = match what {
            "notebook" => return self.notebook_dialog(),
            "group" => (NodeKind::Group, "New section group"),
            _ => (NodeKind::Section, "New section"),
        };
        self.form(title, &[("Name", "")], "Create", move |ui, v| ui.make_node(kind, v[0].trim()));
    }

    /// Returns false for a name that the service refuses.
    pub(super) fn make_node(self: &Rc<Self>, kind: NodeKind, name: &str) -> bool {
        let nodes = self.store.borrow().nodes().unwrap_or_default();
        let find = |id: &str| nodes.iter().find(|n| n.id == id).cloned();
        // In the group that was right-clicked, or beside the section.
        let near = find(&self.pointed.borrow()).and_then(|n| match n.kind {
            NodeKind::Section => find(&n.parent),
            _ => Some(n),
        });
        let parent = near.or_else(|| find(&self.notebook.borrow())).filter(|_| kind != NodeKind::Notebook);
        if let Some(p) = parent.as_ref().filter(|p| is_own(&p.id)) {
            return self.make_own(kind, &p.id, name);
        }
        if !good_name(name) {
            self.say("Names have at most 50 characters, without ? * \\ / : < > | & # ' % ~");
            return false;
        }
        if parent.is_none() && kind != NodeKind::Notebook {
            self.say("Make a notebook first");
        } else if self.opts.demo || self.opts.bulk > 0 {
            let parent = parent.map_or(String::new(), |p| p.id);
            let n = Node { id: blocks::new_id(), kind, parent, name: name.into(), modified: String::new() };
            let _ = self.store.borrow_mut().add_node(&n);
            self.made(&n);
        } else if self.engine.borrow().is_none() {
            self.say("Connect your account first");
        } else {
            self.say(&format!("Making {name}…"));
            self.send(Cmd::Make(parent, kind, name.into()));
        }
        true
    }

    /// A section or notebook exists now: go there.
    pub(super) fn made(self: &Rc<Self>, n: &Node) {
        self.load_tree();
        match n.kind {
            NodeKind::Notebook => self.choose_notebook(&n.id),
            NodeKind::Section => {
                self.search.set_text("");
                self.open_section(&n.id);
                self.load_tree();
            }
            NodeKind::Group => {}
        }
    }

    // ---- what was ----

    /// Keep the state of a page before it is changed, away from the
    /// interface. The store decides whether it is time for another.
    pub(super) fn keep_version(&self, id: &str, was: &Arc<Doc>) {
        let mut kept = self.kept.borrow_mut();
        if kept.get(id).is_some_and(|t| t.elapsed() < Duration::from_secs(600)) {
            return;
        }
        kept.insert(id.into(), Instant::now());
        let Ok(store) = self.store.borrow().sibling() else { return };
        let (id, was, cache) = (id.to_string(), was.clone(), self.cache.clone());
        std::thread::spawn(move || {
            let here = |a: &str| Some(sync::cache_path(&cache, a)).filter(|p| p.exists());
            let _ = store.keep_version(&id, &was, here, false);
        });
    }

    /// Say what an old state is, above it.
    pub(super) fn show_past(&self, id: &str) {
        let p = self.store.borrow().past(id).ok().flatten();
        let until = self.store.borrow().kept_until(id).ok().flatten();
        self.past_bar.set_visible(p.is_some() || until.is_some());
        let what = match (p, until) {
            (None, None) => return,
            (None, Some(t)) => format!("Replaced by a newer version, and in OneNote until {}", day(t)),
            (Some(p), _) if p.unsent => format!("Not sent to OneNote, and kept {}", day(p.at)),
            (Some(p), _) if p.deleted => format!("Deleted {}", day(p.at)),
            (Some(p), _) => format!("Version from before {}", day(p.at)),
        };
        self.past_text.set_text(&format!("{what}. Restore it to change it."));
        // It can be read and scrolled, not edited.
        if let Some(c) = self.ink().and_then(|i| i.parent()) {
            c.set_can_target(false);
            c.set_can_focus(false);
        }
        self.focus.take();
    }

    pub(super) fn restore(self: &Rc<Self>, id: &str) {
        if !id.starts_with(PAST) && !self.store.borrow().is_kept(id).unwrap_or(false) {
            return;
        }
        let section = self.section.borrow().clone();
        let r = self.store.borrow_mut().restore(id, &section);
        match r {
            Ok(Some(new)) => {
                self.search.set_text("");
                self.go_to_page(&new);
                self.send(Cmd::Push);
                self.say("Page restored");
            }
            Ok(None) => self.say("This version is no longer there"),
            Err(e) => self.say(&e.to_string()),
        }
    }

    /// Open a page wherever it is, with its section and notebook.
    pub(super) fn go_to_page(self: &Rc<Self>, id: &str) -> bool {
        let Ok(Some(section)) = self.store.borrow().section_of(id) else { return false };
        let nodes = self.store.borrow().nodes().unwrap_or_default();
        let mut top = section.clone();
        while let Some(n) = nodes.iter().find(|n| n.id == top).filter(|n| !n.parent.is_empty()) {
            top = n.parent.clone();
        }
        *self.notebook.borrow_mut() = top;
        *self.section.borrow_mut() = section.clone();
        self.load_tree();
        self.open_page(id);
        self.open_section(&section);
        true
    }

    /// Continue where the last session ended.
    pub(super) fn reopen(self: &Rc<Self>) -> bool {
        let Some(id) = self.prefs.get("note:last") else { return false };
        let y: f64 = self.prefs.get("note:scroll").and_then(|y| y.parse().ok()).unwrap_or(0.0);
        if !self.go_to_page(&id) {
            return false;
        }
        let tries = Cell::new(0);
        glib::timeout_add_local(
            Duration::from_millis(30),
            glib::clone!(
                #[weak(rename_to = ui)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    // Not before the page has its size, or once another is open.
                    let a = ui.scroll.vadjustment();
                    tries.set(tries.get() + 1);
                    if ui.open_id().as_ref() != Some(&id) || tries.get() > 40 || a.value() > 0.0 {
                        return glib::ControlFlow::Break;
                    }
                    a.set_value(y.min(a.upper() - a.page_size()));
                    glib::ControlFlow::Continue
                }
            ),
        );
        true
    }

    pub(super) fn remember_place(&self) {
        self.remember_slide();
        self.keep_widths();
        self.prefs.set("note:scroll", &format!("{:.0}", self.scroll.vadjustment().value()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_sort_with_their_subpages() {
        let p = |t: &str, level, m: &str| PageMeta {
            id: t.into(),
            title: t.into(),
            level,
            modified: m.into(),
            created: m.into(),
            ..Default::default()
        };
        let v = vec![p("pear", 0, "2"), p("a leaf", 1, "9"), p("Apple", 0, "3"), p("new", 0, "")];
        let ids = |by: &str| sorted(v.clone(), by).into_iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(ids(""), ["pear", "a leaf", "Apple", "new"]);
        assert_eq!(ids("name"), ["Apple", "new", "pear", "a leaf"]);
        assert_eq!(ids("modified"), ["new", "pear", "a leaf", "Apple"]);
        assert_eq!(ids("created"), ["new", "Apple", "pear", "a leaf"]);
    }

    #[test]
    fn names_follow_the_rules_of_the_service() {
        assert!(good_name("Physics 2") && good_name(&"é".repeat(50)));
        assert!(!good_name(" ") && !good_name("a/b") && !good_name("50%") && !good_name(&"x".repeat(51)));
    }
}
