//! Backups by themselves, once a day, and the window to see and restore them.
use super::*;
use opennote_core::{
    backup::{self, Backup, Ready},
    store::now,
};
use std::path::Path;

/// Name of the folder, also inside one that was chosen: it is ours alone.
const FOLDER: &str = "opennote-backups";

#[derive(Default)]
pub(super) struct Backups {
    busy: Cell<bool>,
    /// Why the last one was not made.
    error: RefCell<String>,
    /// What the window shows, while it is open.
    list: glib::WeakRef<gtk::ListBox>,
    note: glib::WeakRef<gtk::Label>,
}

fn ours(chosen: &Path) -> PathBuf {
    if chosen.file_name().is_some_and(|n| n == FOLDER) { chosen.into() } else { chosen.join(FOLDER) }
}

impl Ui {
    pub(super) fn backup_folder(&self) -> PathBuf {
        let own = if self.opts.demo || self.opts.bulk > 0 { self.dir.join("x") } else { self.dir.clone() };
        self.prefs.get("backup-folder").map_or_else(|| own.with_file_name(FOLDER), PathBuf::from)
    }

    /// Look now and then whether it is time. Not at once: starting comes first.
    pub(super) fn start_backups(self: &Rc<Self>) {
        for (first, every) in [(true, 10), (false, 3600)] {
            glib::timeout_add_seconds_local(
                every,
                glib::clone!(
                    #[weak(rename_to = ui)]
                    self,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        if !ui.prefs.is("backup-off") && backup::due(&ui.backup_folder(), now()) {
                            ui.back_up(false);
                        }
                        if first { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
                    }
                ),
            );
        }
    }

    /// Make one now, away from the interface. `asked` says so when it is done.
    pub(super) fn back_up(self: &Rc<Self>, asked: bool) {
        let Ok(store) = self.store.borrow().sibling() else { return };
        if self.backups.busy.replace(true) {
            return;
        }
        if asked {
            self.save();
        }
        self.show_backups();
        let (config, to) = (self.config.clone(), self.backup_folder());
        let work = gio::spawn_blocking(move || backup::make(&store, &config, &to, now()));
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let r = work.await.unwrap_or_else(|_| Err(opennote_core::Error::Other("it stopped".into())));
            ui.backups.busy.set(false);
            *ui.backups.error.borrow_mut() = r.as_ref().err().map(|e| e.to_string()).unwrap_or_default();
            match r {
                Ok(_) if asked => ui.say("Backup made"),
                Ok(_) => {}
                Err(e) => ui.say(&format!("No backup was made: {e}")),
            }
            ui.show_backups();
        });
    }

    pub(super) fn backups_dialog(self: &Rc<Self>) {
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        let on = gtk::Switch::builder().active(!self.prefs.is("backup-off")).valign(gtk::Align::Center).build();
        on.update_property(&[gtk::accessible::Property::Label("Back up every day")]);
        on.connect_active_notify(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |b| {
                ui.prefs.set("backup-off", if b.is_active() { "" } else { "1" });
                ui.show_backups();
            }
        ));
        let what =
            "The last of each of 7 days, and of 4 weeks. All notes on this computer with their files, and settings";
        col.append(&custom::choice_row("Back up every day", what, &on));

        let change = gtk::Button::builder().label("Change…").valign(gtk::Align::Center).build();
        let place = gtk::Label::builder()
            .label(self.backup_folder().display().to_string())
            .xalign(0.0)
            .hexpand(true)
            .selectable(true)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        change.connect_clicked(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            place,
            move |_| ui.choose_backup_folder(&place)
        ));
        let row = gtk::Box::builder().spacing(8).build();
        row.append(&place);
        row.append(&change);
        col.append(&row);
        let advice =
            "On the same disk, backups do not help when that disk fails. Choose a folder on another one if you can.";
        let small = || gtk::Label::builder().xalign(0.0).wrap(true).max_width_chars(50).css_classes(["dim-label"]);
        col.append(&small().label(advice).build());

        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        let scroll = gtk::ScrolledWindow::builder().child(&list).max_content_height(260).propagate_natural_height(true);
        col.append(&scroll.hscrollbar_policy(gtk::PolicyType::Never).build());
        let note = small().build();
        col.append(&note);
        self.backups.list.set(Some(&list));
        self.backups.note.set(Some(&note));
        self.show_backups();
        self.dialog_or("Close", "Backups", &col, "Back up now", |ui| {
            ui.back_up(true);
            false
        });
    }

    fn choose_backup_folder(self: &Rc<Self>, place: &gtk::Label) {
        gtk::FileDialog::builder().title("Folder for backups").build().select_folder(
            place.root().and_downcast::<gtk::Window>().as_ref(),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = ui)]
                self,
                #[weak]
                place,
                move |r| {
                    let Some(p) = r.ok().and_then(|f| f.path()) else { return };
                    ui.prefs.set("backup-folder", &ours(&p).display().to_string());
                    place.set_label(&ui.backup_folder().display().to_string());
                    ui.say("Backups go there from now on. Earlier ones stay where they are");
                    ui.show_backups();
                }
            ),
        );
    }

    /// Bring the window up to date, if it is open.
    fn show_backups(self: &Rc<Self>) {
        let (Some(list), Some(note)) = (self.backups.list.upgrade(), self.backups.note.upgrade()) else { return };
        list.remove_all();
        let all = backup::list(&self.backup_folder());
        // Not an empty box.
        list.ancestor(gtk::ScrolledWindow::static_type()).iter().for_each(|s| s.set_visible(!all.is_empty()));
        for b in &all {
            let row = gtk::Box::builder().spacing(8).build();
            row.append(&gtk::Label::builder().label(notes::day(b.at)).xalign(0.0).hexpand(true).build());
            let go = gtk::Button::with_label("Restore…");
            let b = b.clone();
            go.connect_clicked(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |g| ui.confirm_restore(g.root().and_downcast::<gtk::Window>(), &b)
            ));
            row.append(&go);
            list.append(&row);
        }
        let error = self.backups.error.borrow();
        note.set_label(&match (self.backups.busy.get(), error.as_str()) {
            (true, _) => "Making a backup…".into(),
            (_, "") if all.is_empty() => "There is no backup yet.".into(),
            (_, "") if self.prefs.is("backup-off") => "No new backups are made by themselves.".into(),
            (_, "") => String::new(),
            (_, e) => format!("The last backup was not made: {e}"),
        });
        note.set_visible(!note.label().is_empty());
    }

    fn confirm_restore(self: &Rc<Self>, over: Option<gtk::Window>, b: &Backup) {
        let mut detail = String::from(
            "All notes on this computer go back to how they were then. How they are now is put in a backup first. \
             OpenNote closes when it is ready; start it again to see them.\n\n\
             For OneNote, what your account has comes back by itself. Changes that were waiting to be sent at that time \
             go to Deleted pages, because they may have been sent since.",
        );
        if self.has_server() {
            detail += "\n\nNotebooks on your OpenNote server also catch up with the server again, so what was deleted \
                       there is deleted here too.";
        }
        let d = gtk::AlertDialog::builder()
            .message(format!("Restore the backup of {}?", notes::day(b.at)))
            .detail(detail)
            .buttons(["Cancel", "Restore and close"])
            .cancel_button(0)
            .default_button(0)
            .modal(true)
            .build();
        let b = b.clone();
        d.choose(
            over.as_ref(),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = ui)]
                self,
                #[strong]
                over,
                move |r| {
                    if r == Ok(1) {
                        over.iter().for_each(|w| w.close());
                        ui.restore_backup(&b.name, |ui| ui.win.close());
                    }
                }
            ),
        );
    }

    /// `then` runs when all is ready for the next start.
    pub(super) fn restore_backup(self: &Rc<Self>, name: &str, then: fn(&Rc<Ui>)) {
        let Ok(store) = self.store.borrow().sibling() else { return };
        if self.backups.busy.replace(true) {
            return self.say("A backup is being made. Try again in a moment");
        }
        self.save();
        // What changes from here on would be lost, so nothing may.
        self.engine.take();
        self.own.take();
        self.close_page("Getting the backup ready. OpenNote closes by itself…");
        self.lock(true);
        let (config, from, data, cache) =
            (self.config.clone(), self.backup_folder(), self.dir.clone(), self.cache.clone());
        let name = name.to_string();
        let work = gio::spawn_blocking(move || -> opennote_core::Result<Ready> {
            // First the one that was chosen: a new backup can make old ones go.
            let ready = backup::prepare(&from, &name, &data, &cache)?;
            if let Err(e) = backup::make(&store, &config, &from, now()) {
                backup::forget(&data);
                return Err(e);
            }
            Ok(ready)
        });
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let r = work.await.unwrap_or_else(|_| Err(opennote_core::Error::Other("it stopped".into())));
            ui.backups.busy.set(false);
            ui.lock(false);
            match r {
                Ok(ready) => {
                    // Told at the next start.
                    let lost = if ready.missing > 0 { ready.missing.to_string() } else { String::new() };
                    let _ = std::fs::write(ui.dir.join("restored"), format!("{} {lost}", ready.unsent));
                    then(&ui);
                }
                Err(e) => {
                    ui.empty("Select a page.");
                    if let Some(id) = client_id().filter(|_| !ui.opts.demo) {
                        ui.start_engine(&id);
                    }
                    if !ui.opts.demo {
                        ui.start_own();
                    }
                    ui.say(&format!("Nothing was restored: {e}"));
                }
            }
        });
    }

    /// Say what came of it, after the start that put the backup in place.
    pub(super) fn tell_restored(&self) {
        let Ok(t) = std::fs::read_to_string(self.dir.join("restored")) else { return };
        let _ = std::fs::remove_file(self.dir.join("restored"));
        let mut n = t.split_whitespace().map(|n| n.parse::<usize>().unwrap_or(0));
        let (unsent, missing) = (n.next().unwrap_or(0), n.next().unwrap_or(0));
        let mut s = String::from("The backup was restored");
        if unsent > 0 {
            s += &format!(". {unsent} page(s) with unsent changes are under Deleted pages");
        }
        if missing > 0 {
            s += &format!(". {missing} picture(s) or file(s) were missing or damaged in it");
        }
        self.say(&s);
    }

    /// Whether anything can be clicked or typed.
    pub(super) fn lock(&self, on: bool) {
        self.win.child().iter().for_each(|c| c.set_sensitive(!on));
    }
}
