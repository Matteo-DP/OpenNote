//! Confirmations and the account dialog.
use super::*;
use quire_core::auth::Tokens;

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

    pub(super) fn confirm_delete(self: &Rc<Self>) {
        let Some(title) = self.page.borrow().as_ref().map(|p| p.title.text()) else { return };
        let title = if title.is_empty() { "this page".into() } else { format!("“{title}”") };
        self.ask(
            &format!("Delete {title}?"),
            "It is also deleted from your Microsoft account.",
            "Delete",
            Ui::delete_open_page,
        );
    }

    pub(super) fn confirm_sign_out(self: &Rc<Self>) {
        self.save();
        let n = self.store.borrow().pending_count().unwrap_or(0);
        let detail = match n {
            0 => "Notes stored on this computer are removed. Your account keeps them.".to_string(),
            n => format!("{n} page(s) have changes that were not sent yet. Signing out loses those changes."),
        };
        self.ask("Sign out?", &detail, "Sign out", |ui| {
            ui.engine.take();
            ui.page.take();
            ui.section.borrow_mut().clear();
            // Choices about notes go with the notes.
            ui.prefs.clear("note:");
            // The keyring holds the real account; sample notebooks have none.
            let sample = ui.opts.demo || ui.opts.bulk > 0;
            let tokens = if sample { Tokens::file_only(ui.dir.clone()) } else { Tokens::system(ui.dir.clone()) };
            let r = sync::sign_out(&tokens, &ui.cache, &mut ui.store.borrow_mut());
            ui.status.set_text(&r.map_or_else(|e| e.to_string(), |_| "Signed out".into()));
            ui.load_tree();
            ui.load_pages();
            ui.empty("Connect a Microsoft account from the menu to see your notebooks.");
        });
    }

    pub(super) fn connect_dialog(self: &Rc<Self>) {
        if self.opts.demo || self.opts.bulk > 0 {
            self.status.set_text("Start Quire without --demo to connect an account");
            return;
        }
        let w = gtk::Window::builder()
            .title("Connect account")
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
            .label("Quire signs in with an app registration that you own. The README lists the steps; it takes a few minutes and is free. Paste its Application (client) ID here.")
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
    pub(super) fn delete_open_page(self: &Rc<Self>) {
        let ui = self;
        let Some(p) = ui.page.take() else { return };
        if let Err(e) = ui.store.borrow_mut().delete_page(&p.id) {
            ui.status.set_text(&e.to_string());
        }
        ui.empty("Select a page.");
        ui.load_pages();
        ui.send(Cmd::Push);
    }
}
