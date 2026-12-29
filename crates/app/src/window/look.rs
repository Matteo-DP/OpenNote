//! How a page looks here: paper, lines, its date, and settings for new pages.
//! The service has no place for these, so they stay on this computer.
use super::*;
use crate::sheet::{LINES, Sheet};
use opennote_core::templates::TEMPLATES;

pub(super) const PAPERS: [(&str, &str); 7] = [
    ("", "None"),
    ("yellow", "Yellow"),
    ("green", "Green"),
    ("blue", "Blue"),
    ("purple", "Purple"),
    ("pink", "Pink"),
    ("grey", "Grey"),
];
/// Choices that follow a page when it gets another id.
const NOTES: [&str; 3] = ["lines", "paper", "slide"];
/// Lines of a page that follows the default for all pages.
const DEFAULT: &str = "default";
/// Lines of a page that has none, whatever the default is.
const NONE: &str = "none";

fn choices(all: impl Iterator<Item = (&'static str, &'static str)>, action: &str) -> gio::Menu {
    let m = gio::Menu::new();
    for (name, label) in all {
        let i = gio::MenuItem::new(Some(label), None);
        i.set_action_and_target_value(Some(action), Some(&name.to_variant()));
        m.append_item(&i);
    }
    m
}

impl Ui {
    fn note(&self, what: &str, id: &str) -> String {
        self.prefs.get(&format!("note:{what}:{id}")).unwrap_or_default()
    }

    pub(super) fn carry_look(&self, old: &str, new: &str) {
        for n in NOTES {
            let v = self.note(n, old);
            self.prefs.set(&format!("note:{n}:{new}"), &v);
            if old != new {
                self.prefs.set(&format!("note:{n}:{old}"), "");
            }
        }
    }

    /// The paper for a page, with its lines and colour.
    pub(super) fn sheet_for(&self, id: &str) -> Sheet {
        self.show_look(id);
        Sheet::new(&self.lines_of(id))
    }

    /// Lines for pages without a choice of their own.
    pub(super) fn default_lines(&self) -> String {
        self.prefs.get("ui:lines").unwrap_or_default()
    }

    fn lines_of(&self, id: &str) -> String {
        Some(self.note("lines", id)).filter(|l| !l.is_empty()).unwrap_or_else(|| self.default_lines())
    }

    pub(super) fn set_default_lines(&self, name: &str) {
        self.prefs.set("ui:lines", name);
        self.show_lines();
    }

    /// Bring the lines of the open page up to date.
    pub(super) fn show_lines(&self) {
        if let Some(a) = self.win.lookup_action("all-lines").and_downcast::<gio::SimpleAction>() {
            a.set_state(&self.default_lines().to_variant());
        }
        let Some(id) = self.open_id() else { return };
        if let Some(s) = self.ink().and_then(|i| i.parent()).and_downcast::<Sheet>() {
            s.set_lines(&self.lines_of(&id));
        }
    }

    fn show_look(&self, id: &str) {
        let paper = self.note("paper", id);
        for (name, _) in &PAPERS[1..] {
            let class = format!("paper-{name}");
            if *name == paper {
                self.scroll.add_css_class(&class);
            } else {
                self.scroll.remove_css_class(&class);
            }
        }
        let lines = match self.note("lines", id).as_str() {
            "" => DEFAULT.to_string(),
            NONE => String::new(),
            l => l.to_string(),
        };
        for (action, v) in [("lines", lines), ("paper", paper)] {
            if let Some(a) = self.win.lookup_action(action).and_downcast::<gio::SimpleAction>() {
                a.set_state(&v.to_variant());
            }
        }
    }

    pub(super) fn set_look(&self, what: &str, name: &str) {
        let Some(id) = self.open_id() else { return };
        let name = match (what, name) {
            ("lines", "") => NONE,
            ("lines", DEFAULT) => "",
            _ => name,
        };
        self.prefs.set(&format!("note:{what}:{id}"), name);
        self.show_look(&id);
        self.show_lines();
    }

    pub(super) fn look_buttons(&self) -> [gtk::MenuButton; 2] {
        let lines = || LINES.iter().map(|l| (l.0, l.1));
        let menu = gio::Menu::new();
        menu.append_section(
            Some("This page"),
            &choices([(DEFAULT, "As all pages")].into_iter().chain(lines()), "win.lines"),
        );
        let all = gio::Menu::new();
        all.append_submenu(Some("All pages"), &choices(lines(), "win.all-lines"));
        menu.append_section(None, &all);
        [
            ribbon::drop_down(
                &ribbon::labelled("ruled", "Lines"),
                "Lines or a grid on this page, or on all pages",
                &menu,
            ),
            ribbon::drop_down(
                &ribbon::labelled("palette", "Paper"),
                "Colour of this page",
                &choices(PAPERS.into_iter(), "win.paper"),
            ),
        ]
    }

    /// The day a page was made, under its title.
    pub(super) fn date_label(&self, id: &str) -> gtk::Label {
        let made = self.store.borrow().created(id).unwrap_or_default();
        let text = glib::DateTime::from_iso8601(&made, None)
            .and_then(|t| t.to_local())
            .and_then(|t| t.format("%A %e %B %Y   %H:%M"));
        gtk::Label::builder()
            .label(text.map(String::from).unwrap_or_default())
            .css_classes(["date"])
            .can_target(false)
            .build()
    }

    // ---- new pages ----

    /// Give new text the chosen font.
    pub(super) fn begin_style(&self, o: &Outline) {
        // The style belongs to a place, so go to where typing starts.
        o.buffer().place_cursor(&o.buffer().start_iter());
        if let Some(f) = self.prefs.get("font") {
            o.set_css("font-family", Some(&f));
        }
        if let Some(s) = self.prefs.get("font-size") {
            o.set_css("font-size", Some(&format!("{s}pt")));
        }
    }

    pub(super) fn settings_dialog(self: &Rc<Self>) {
        let grid = gtk::Grid::builder().row_spacing(8).column_spacing(14).build();
        let mut names: Vec<String> =
            self.win.pango_context().list_families().iter().map(|f| f.name().to_string()).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        names.insert(0, "Calibri, as in OneNote".into());
        let sizes = ["9", "10", "11", "12", "14", "16", "18", "20"];
        let pick = |list: &[&str], at: Option<usize>| {
            let d = gtk::DropDown::from_strings(list);
            d.set_selected(at.unwrap_or(0) as u32);
            d.set_hexpand(true);
            d
        };
        let list: Vec<&str> = names.iter().map(String::as_str).collect();
        let now = self.prefs.get("font");
        let font = pick(&list, now.and_then(|f| names.iter().position(|n| *n == f)));
        font.set_enable_search(true);
        font.set_expression(Some(gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            None::<&gtk::Expression>,
            "string",
        )));
        let now = self.prefs.get("font-size").unwrap_or("11".into());
        let size = pick(&sizes, sizes.iter().position(|s| *s == now));
        for (y, (label, w)) in [("Font", &font), ("Size", &size)].into_iter().enumerate() {
            grid.attach(&gtk::Label::builder().label(label).xalign(0.0).build(), 0, y as i32, 1, 1);
            grid.attach(w, 1, y as i32, 1, 1);
        }
        self.dialog("Settings for new pages", &grid, "Save", move |ui| {
            let at = font.selected() as usize;
            ui.prefs.set("font", if at == 0 { "" } else { names.get(at).map_or("", |n| n) });
            let s = sizes[(size.selected() as usize).min(sizes.len() - 1)];
            ui.prefs.set("font-size", if s == "11" { "" } else { s });
            true
        });
    }

    // ---- templates ----

    pub(super) fn fill_templates(&self) {
        let m = &self.templates;
        m.remove_all();
        let item = |m: &gio::Menu, label: &str, action: &str, v: &str| {
            let i = gio::MenuItem::new(Some(&label.replace('_', "__")), None);
            i.set_action_and_target_value(Some(action), Some(&v.to_variant()));
            m.append_item(&i);
        };
        let given = gio::Menu::new();
        TEMPLATES.iter().for_each(|t| item(&given, t.0, "win.template", t.0));
        m.append_section(None, &given);
        let own = self.store.borrow().templates().unwrap_or_default();
        let (mine, gone) = (gio::Menu::new(), gio::Menu::new());
        for (id, name) in &own {
            let name = if name.is_empty() { "Untitled" } else { name };
            item(&mine, name, "win.template", id);
            item(&gone, name, "win.forget-template", id);
        }
        m.append_section(None, &mine);
        let keep = gio::Menu::new();
        keep.append(Some("Save this page as a template"), Some("win.keep-template"));
        if !own.is_empty() {
            keep.append_submenu(Some("Remove a template"), &gone);
        }
        m.append_section(None, &keep);
    }

    pub(super) fn new_from_template(self: &Rc<Self>, name: &str) {
        let (doc, lines) = match TEMPLATES.iter().find(|t| t.0 == name) {
            Some((_, lines, content)) => (Some(opennote_core::templates::page(content)), lines.to_string()),
            None => (self.store.borrow().page(name).ok().flatten(), String::new()),
        };
        let section = self.section_here();
        let Some(doc) = doc.filter(|_| !section.is_empty()) else { return self.say("Choose a section first") };
        self.save();
        let made = self.store.borrow_mut().add_pages(&section, &[doc]);
        match made {
            Ok(ids) => {
                self.prefs.set(&format!("note:lines:{}", ids[0]), &lines);
                self.search.set_text("");
                self.open_page(&ids[0]);
                self.load_pages();
                self.send(Cmd::Push);
            }
            Err(e) => self.say(&e.to_string()),
        }
    }

    pub(super) fn keep_template(self: &Rc<Self>) {
        self.save();
        if self.not_here(true) > 0 {
            let ui = self.clone();
            glib::spawn_future_local(async move {
                match ui.fetch_all(true).await {
                    0 => ui.keep_template(),
                    n => ui.say(&format!("Not saved: {n} pictures could not be downloaded")),
                }
            });
            return;
        }
        let Some(d) = self.open_id().and_then(|id| self.store.borrow().page(&id).ok().flatten()) else { return };
        let r = self.store.borrow().keep_template(&d, |a| self.file_here(a));
        self.fill_templates();
        self.say(&r.map_or_else(|e| e.to_string(), |_| "Saved. Find it under File › New from template".into()));
    }

    /// Where an attachment is on this computer, if it was downloaded.
    pub(super) fn file_here(&self, a: &str) -> Option<PathBuf> {
        let p = self.store.borrow().local_file(a);
        p.or_else(|| Some(sync::cache_path(&self.cache, a))).filter(|p| p.exists())
    }
}
