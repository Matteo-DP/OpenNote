//! Importing notebooks and sections from OneNote's own files.
use super::*;
use opennote_core::onenote::{self, Imported};

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

impl Ui {
    /// `own` is for a notebook in OpenNote, whatever is open.
    pub(super) fn choose_onenote(self: &Rc<Self>, own: bool) {
        let kinds = gtk::FileFilter::new();
        kinds.set_name(Some("OneNote notebooks and sections"));
        ["onepkg", "onetoc2", "one"].iter().for_each(|e| kinds.add_suffix(e));
        let d = gtk::FileDialog::builder().title("Import notebook").default_filter(&kinds).build();
        d.open(
            Some(&self.win),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |r| {
                    if let Some(p) = r.ok().and_then(|f| f.path()) {
                        ui.import_onenote(p, own);
                    }
                }
            ),
        );
    }

    /// Import without blocking the interface. A single section goes into the
    /// open notebook.
    pub(super) fn import_onenote(self: &Rc<Self>, file: PathBuf, own: bool) {
        let mut store = match self.store.borrow().sibling() {
            Ok(s) => s,
            Err(e) => return self.say(&e.to_string()),
        };
        let into = self.import_into(own);
        self.say("Importing…");
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            async move {
                match gio::spawn_blocking(move || onenote::import(&mut store, &into, &file)).await {
                    Ok(Ok(i)) => ui.imported(&i),
                    Ok(Err(e)) => ui.say(&format!("Not imported: {e}")),
                    Err(_) => ui.say("Not imported: something went wrong"),
                }
            }
        ));
    }

    fn imported(self: &Rc<Self>, i: &Imported) {
        self.made(&i.node);
        if self.pages.n_items() > 0 && self.pages_sel.selected() == gtk::INVALID_LIST_POSITION {
            self.pages_sel.set_selected(0);
        }
        self.send(Cmd::Push);
        self.tell_imported("Imported", i);
    }

    pub(super) fn tell_imported(self: &Rc<Self>, verb: &str, i: &Imported) {
        let mut what = format!("{verb} {} in {}", count(i.pages, "page"), count(i.sections, "section"));
        for (n, one) in [(i.strokes, "pen stroke"), (i.files, "attachment")] {
            if n > 0 {
                what += &format!(", {}", count(n, one));
            }
        }
        if i.notes.is_empty() {
            return self.say(&what);
        }
        let list = gtk::Label::builder().label(i.notes.join("\n")).wrap(true).selectable(true).xalign(0.0).build();
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).build();
        col.append(&gtk::Label::builder().label(format!("{what}. Not everything could be taken over:")).build());
        let scroll = lists::scrolled(&list);
        scroll.set_min_content_height(160);
        scroll.set_min_content_width(420);
        col.append(&scroll);
        self.dialog(verb, &col, "Close", |_| true);
    }

    /// A section or notebook that was made here has its id on the server now.
    pub(super) fn node_moved(self: &Rc<Self>, old: &str, new: &str) {
        for at in [&self.notebook, &self.section, &self.pointed] {
            if *at.borrow() == old {
                *at.borrow_mut() = new.into();
            }
        }
        if self.collapsed.borrow_mut().remove(old) {
            self.collapsed.borrow_mut().insert(new.into());
        }
        // The colour stays the one it had, chosen or not.
        let tint = self.tint_of(old);
        self.prefs.set(&format!("note:tint:{new}"), tint.trim_start_matches("tint"));
        self.prefs.set(&format!("note:tint:{old}"), "");
        self.load_tree();
    }
}
