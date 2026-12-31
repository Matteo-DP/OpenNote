//! What happens to pages of OneNote that a new version took the place of.
use super::*;
use opennote_core::store::REPLACED;

/// Settings: copy them to a section of their own, and show them.
const APART: &str = "replaced-apart";
const SHOW: &str = "replaced-show";

/// Grey, with the day it goes. Rows are reused, so this also takes that away.
pub(super) fn show_as(a: &gtk::Label, until: Option<i64>) {
    a.set_css_classes(if until.is_some() { &["replaced"] } else { &[] });
    let tip = until.map(|t| format!("Replaced by a newer version. Deleted from OneNote after {}", notes::day(t)));
    a.set_tooltip_text(tip.as_deref());
}

impl Ui {
    /// Tell the sync thread where they go.
    pub(super) fn apply_replaced(&self) {
        if let Some(e) = &*self.engine.borrow() {
            e.keep_apart(self.prefs.is(APART));
        }
    }

    /// The rows of the open section.
    pub(super) fn page_rows(&self) -> Vec<PageRow> {
        let store = self.store.borrow();
        let section = self.section.borrow();
        let all = match self.prefs.is(SHOW) {
            true => store.pages_and_kept(&section).unwrap_or_default(),
            false => store.pages(&section).unwrap_or_default().into_iter().map(|p| (p, false)).collect(),
        };
        let (old, now): (Vec<_>, Vec<_>) = all.into_iter().partition(|p| p.1);
        let now = notes::sorted(now.into_iter().map(|p| p.0).collect(), &self.prefs.get("sort").unwrap_or_default());
        let row = |p: opennote_core::store::PageMeta, until| PageRow {
            id: p.id,
            title: p.title,
            snippet: String::new(),
            level: p.level,
            place: None,
            until,
        };
        let old = old.into_iter().map(|(p, _)| {
            let until = store.kept_until(&p.id).ok().flatten();
            row(p, until)
        });
        now.into_iter().map(|p| row(p, None)).chain(old).collect()
    }

    /// Sections with only replaced pages, and whether to list them.
    pub(super) fn replaced_sections(&self) -> (Vec<String>, bool) {
        (self.store.borrow().replaced_sections().unwrap_or_default(), self.prefs.is(SHOW))
    }

    pub(super) fn replaced_dialog(self: &Rc<Self>) {
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        let why = "Handwriting can only be sent to OneNote with a new page. The first page that is replaced on a day \
                   stays in OneNote for 30 days, with its older versions.";
        col.append(&gtk::Label::builder().label(why).xalign(0.0).wrap(true).max_width_chars(50).build());

        let apart = format!("Copy to a section named {REPLACED}");
        let place = gtk::DropDown::from_strings(&["Keep in their section", &apart]);
        place.set_selected(self.prefs.is(APART) as u32);
        place.set_valign(gtk::Align::Center);
        place.update_property(&[gtk::accessible::Property::Label("Replaced pages")]);
        let what = "Copies in a section of their own most likely lose the older versions that OneNote has";
        col.append(&custom::choice_row("Replaced pages", what, &place));

        let show = gtk::Switch::builder().active(self.prefs.is(SHOW)).valign(gtk::Align::Center).build();
        show.update_property(&[gtk::accessible::Property::Label("Show replaced pages")]);
        let what = "In grey, below the other pages. OneNote itself always shows them";
        col.append(&custom::choice_row("Show replaced pages", what, &show));

        self.dialog("OneNote pages", &col, "Save", move |ui| {
            ui.set_replaced(place.selected() == 1, show.is_active());
            true
        });
    }

    pub(super) fn set_replaced(&self, apart: bool, show: bool) {
        for (key, on) in [(APART, apart), (SHOW, show)] {
            self.prefs.set(key, if on { "1" } else { "" });
        }
        self.apply_replaced();
        self.load_tree();
        if self.search.text().is_empty() {
            self.load_pages();
        }
    }
}
