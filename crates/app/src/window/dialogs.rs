//! Confirmations and the account dialog.
use super::*;
use opennote_core::auth::Tokens;

impl Ui {
    pub(super) fn ask(self: &Rc<Self>, title: &str, detail: &str, verb: &str, then: fn(&Rc<Ui>)) {
        let d = gtk::AlertDialog::builder()
            .message(title)
            .detail(detail)
            .buttons(["Cancel", verb])
            .cancel_button(0)
            .default_button(0)
            .modal(true)
            .build();
        d.choose(
            Some(&self.win),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |r| {
                    if r == Ok(1) {
                        then(&ui);
                    }
                }
            ),
        );
    }

    /// A small window around `content`. `then` says whether it may close.
    pub(super) fn dialog(
        self: &Rc<Self>,
        title: &str,
        content: &impl IsA<gtk::Widget>,
        verb: &str,
        then: impl Fn(&Rc<Ui>) -> bool + 'static,
    ) {
        self.dialog_or("Cancel", title, content, verb, then);
    }

    /// The same, with another word for closing it.
    pub(super) fn dialog_or(
        self: &Rc<Self>,
        close: &str,
        title: &str,
        content: &impl IsA<gtk::Widget>,
        verb: &str,
        then: impl Fn(&Rc<Ui>) -> bool + 'static,
    ) {
        let w = gtk::Window::builder()
            .title(title)
            .transient_for(&self.win)
            .modal(true)
            .default_width(420)
            .resizable(false)
            .build();
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        col.add_css_class("form");
        col.append(content);
        let row = gtk::Box::builder().spacing(8).halign(gtk::Align::End).build();
        let no = gtk::Button::with_label(close);
        let yes = gtk::Button::builder().label(verb).css_classes(["suggested-action"]).build();
        row.append(&no);
        row.append(&yes);
        col.append(&row);
        w.set_child(Some(&col));
        w.set_default_widget(Some(&yes));
        no.connect_clicked(glib::clone!(
            #[weak]
            w,
            move |_| w.close()
        ));
        yes.connect_clicked(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            w,
            move |_| {
                if then(&ui) {
                    w.close();
                }
            }
        ));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            w,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    w.close();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        w.add_controller(keys);
        w.present();
    }

    /// Ask for a few words. `fields` are labels with their first text.
    pub(super) fn form(
        self: &Rc<Self>,
        title: &str,
        fields: &[(&str, &str)],
        verb: &str,
        then: impl Fn(&Rc<Ui>, &[String]) -> bool + 'static,
    ) {
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
        let entries: Vec<gtk::Entry> = fields
            .iter()
            .map(|(label, text)| {
                col.append(&gtk::Label::builder().label(*label).xalign(0.0).css_classes(["dim-label"]).build());
                let e = gtk::Entry::builder().text(*text).activates_default(true).hexpand(true).build();
                col.append(&e);
                e
            })
            .collect();
        // Start where something is still missing.
        if let Some(e) = entries.iter().find(|e| e.text().is_empty()).or(entries.last()) {
            let e = e.clone();
            glib::idle_add_local_once(move || {
                e.grab_focus();
            });
        }
        self.dialog(title, &col, verb, move |ui| {
            let ok = then(ui, &entries.iter().map(|e| e.text().to_string()).collect::<Vec<_>>());
            if !ok && let Some(e) = entries.last() {
                e.add_css_class("error");
            }
            ok
        });
    }

    pub(super) fn confirm_delete(self: &Rc<Self>) {
        if self.point_at_open_page() {
            let id = self.pointed.borrow().clone();
            self.confirm_delete_of(&id);
        }
    }

    /// Ask, then delete the page `pointed` names.
    pub(super) fn confirm_delete_of(self: &Rc<Self>, id: &str) {
        self.save();
        let title = self.store.borrow().page(id).ok().flatten().map(|d| d.title).unwrap_or_default();
        let title = if title.is_empty() { "this page".into() } else { format!("“{title}”") };
        let detail = match is_own(id) {
            true => {
                "It is deleted on all your devices. OpenNote keeps a copy on this computer for 60 days, \
                         under Deleted pages in the notebook menu."
            }
            false => {
                "It is also deleted from your Microsoft account. OpenNote keeps a copy on this computer for \
                          60 days, under Deleted pages in the notebook menu."
            }
        };
        // Someone who deletes a page may count on all of it being gone.
        let older = match self.store.borrow().kept_of(id).unwrap_or(0) {
            0 => "",
            _ => {
                "\n\nOlder versions that were replaced stay in OneNote for up to 30 days. To delete them now, show \
                  them with File › OneNote pages…"
            }
        };
        self.ask(&format!("Delete {title}?"), &format!("{detail}{older}"), "Delete", |ui| {
            let id = ui.pointed.borrow().clone();
            ui.delete_page(&id);
        });
    }

    pub(super) fn confirm_sign_out(self: &Rc<Self>) {
        self.save();
        let n = self.store.borrow().unsent().map_or(0, |v| v.len());
        let mut detail = String::from(
            "Notes from OneNote are removed from this computer. Your account keeps them. Notebooks in OpenNote stay.",
        );
        if n > 0 {
            let (s, have) = if n == 1 { ("", "has") } else { ("s", "have") };
            detail += &format!(
                "\n\n{n} page{s} {have} changes that were not sent yet. A copy of each is kept for 60 days, under Deleted \
                 pages in the notebook menu."
            );
        }
        let to = self.backup_folder();
        if !opennote_core::backup::list(&to).is_empty() {
            detail += &format!(
                "\n\nEarlier backups still contain notes from OneNote. They go as new ones take their place, or when you \
                 delete the folder {}.",
                to.display()
            );
        }
        self.ask("Sign out?", &detail, "Sign out", |ui| ui.sign_out());
    }

    pub(super) fn sign_out(self: &Rc<Self>) {
        let Ok(mut store) = self.store.borrow().sibling() else { return };
        self.engine.take();
        // Nothing can be edited until it is done.
        self.close_page("Signing out…");
        self.section.borrow_mut().clear();
        self.lock(true);
        // The keyring holds the real account; sample notebooks have none.
        let sample = self.opts.demo || self.opts.bulk > 0;
        let (dir, cache) = (self.dir.clone(), self.cache.clone());
        let account = client_id().filter(|_| !sample);
        let work = gio::spawn_blocking(move || {
            let tokens = if sample { Tokens::file_only(dir.clone()) } else { Tokens::system(dir.clone()) };
            let client = account.map(|id| Client::new(&id, &tenant(), dir));
            sync::sign_out(&tokens, &cache, &mut store, client.as_ref())
        });
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let r = work.await.unwrap_or_else(|_| Err(opennote_core::Error::Other("signing out failed".into())));
            ui.lock(false);
            match r {
                Ok(kept) => {
                    // Choices about notes go with the notes.
                    ui.prefs.clear_but("note:", opennote_core::store::OWN);
                    ui.say(&match kept {
                        0 => "Signed out".into(),
                        n => format!("Signed out. {n} unsent page(s) are under Deleted pages"),
                    });
                }
                Err(e) => {
                    ui.say(&format!("Not signed out, and nothing was removed: {e}"));
                    if let Some(id) = client_id().filter(|_| !sample) {
                        ui.start_engine(&id);
                    }
                }
            }
            ui.load_tree();
            ui.load_pages();
            ui.empty("Select a page.");
            ui.no_account();
        });
    }

    pub(super) fn connect_dialog(self: &Rc<Self>) {
        if self.opts.demo || self.opts.bulk > 0 {
            self.status.set_text("Start OpenNote without --demo to connect an account");
            return;
        }
        let w = gtk::Window::builder()
            .title("Connect Microsoft account")
            .transient_for(&self.win)
            .modal(true)
            .default_width(460)
            .build();
        let b = gtk::Box::new(gtk::Orientation::Vertical, 12);
        for m in [
            gtk::Widget::set_margin_top,
            gtk::Widget::set_margin_bottom,
            gtk::Widget::set_margin_start,
            gtk::Widget::set_margin_end,
        ] {
            m(b.upcast_ref(), 18);
        }
        b.append(&gtk::Label::builder()
            .label("OpenNote signs in with an app registration that you own. The README lists the steps; it takes a few minutes and is free. Paste its Application (client) ID here.")
            .wrap(true)
            .xalign(0.0)
            .build());
        let e = gtk::Entry::builder().placeholder_text("Application (client) ID").activates_default(true).build();
        e.set_text(&client_id().unwrap_or_default());
        b.append(&e);
        let org = gtk::Entry::builder()
            .placeholder_text("Organisation domain, if the app is only for one")
            .activates_default(true)
            .build();
        org.set_text(&tenant());
        b.append(&org);
        let go = gtk::Button::builder()
            .label("Sign in with browser")
            .css_classes(["suggested-action"])
            .halign(gtk::Align::End)
            .build();
        b.append(&go);
        w.set_child(Some(&b));
        w.set_default_widget(Some(&go));
        go.connect_clicked(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            w,
            move |_| {
                let id = e.text().trim().to_string();
                if id.len() != 36 || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
                    e.add_css_class("error");
                    return;
                }
                let saved = std::fs::write(ui.config.join("client_id"), &id)
                    .and_then(|_| std::fs::write(ui.config.join("tenant"), org.text().trim()));
                if let Err(e) = saved {
                    ui.status.set_text(&e.to_string());
                }
                ui.start_engine(&id);
                ui.send(Cmd::SignIn);
                w.close();
            }
        ));
        w.present();
    }

    /// Delete the open page here now, and on the server at the next send.
    pub(super) fn delete_page(self: &Rc<Self>, id: &str) {
        self.save();
        if self.open_id().as_deref() == Some(id) {
            self.page.take();
            self.focus.take();
            self.empty("Select a page.");
        }
        if let Err(e) = self.store.borrow_mut().delete_page(id) {
            self.status.set_text(&e.to_string());
        }
        self.load_pages();
        self.send(Cmd::Push);
    }
}
