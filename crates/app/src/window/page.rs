//! Showing, editing and saving the open page.
use super::*;
use quire_core::store::PAST;

/// Where the pictures on the page are.
pub(super) fn picture_areas(canvas: &impl IsA<gtk::Widget>) -> Vec<gtk::graphene::Rect> {
    fn walk(w: &gtk::Widget, canvas: &gtk::Widget, out: &mut Vec<gtk::graphene::Rect>) {
        if w.has_css_class("picture") {
            out.extend(w.compute_bounds(canvas).filter(|r| r.width() > 1.0));
        }
        let mut c = w.first_child();
        while let Some(k) = c {
            walk(&k, canvas, out);
            c = k.next_sibling();
        }
    }
    let mut v = vec![];
    walk(canvas.upcast_ref(), canvas.upcast_ref(), &mut v);
    v
}

impl Ui {
    pub(super) fn empty(&self, text: &str) {
        self.notice.set_visible(false);
        self.past_bar.set_visible(false);
        self.scroll.set_child(Some(&gtk::Label::builder().label(text).wrap(true).css_classes(["empty"]).build()));
    }

    pub(super) fn open_id(&self) -> Option<String> {
        self.page.borrow().as_ref().map(|p| p.id.clone())
    }

    pub(super) fn open_page(self: &Rc<Self>, id: &str) {
        self.leave_sound();
        self.save();
        self.textures.borrow_mut().clear();
        let t = Instant::now();
        let doc = self.store.borrow().page(id);
        match doc {
            Ok(Some(d)) => {
                self.show(id, d);
                self.reset_history();
                self.show_past(id);
                if !id.starts_with(PAST) {
                    self.prefs.set("note:last", id);
                    let _ = self.store.borrow().mark_opened(id);
                }
                self.mark_search();
                // Start at the top, not where the last page was left.
                self.scroll.hadjustment().set_value(0.0);
                self.scroll.vadjustment().set_value(0.0);
            }
            Ok(None) => {
                // Remember the page, so it appears when it arrives.
                *self.page.borrow_mut() = Some(Open {
                    id: id.into(),
                    prev: Doc::default(),
                    title: gtk::Text::new(),
                    parts: vec![],
                    ink: None,
                    dirty: false,
                });
                self.empty("Downloading this page…");
            }
            Err(e) => self.empty(&e.to_string()),
        }
        self.send(Cmd::Open(id.into()));
        if self.opts.timing {
            println!("page built in {:.2?}", t.elapsed());
        }
    }

    /// The store has a newer copy of the open page.
    pub(super) fn reload(self: &Rc<Self>) {
        let Some((id, prev, focus)) = self.page.borrow().as_ref().map(|p| {
            let focus = p
                .outlines()
                .position(|o| o.view.has_focus())
                .map(|i| (i, p.outlines().nth(i).unwrap().buffer().cursor_position()));
            (p.id.clone(), p.prev.clone(), focus)
        }) else {
            return;
        };
        let Ok(Some(d)) = self.store.borrow().page(&id) else { return };
        if d.same(&prev) {
            return; // only ids changed; saving translates them
        }
        let scroll = self.scroll.vadjustment().value();
        self.show(&id, d);
        // Earlier states do not have what just arrived.
        self.reset_history();
        let o = focus.and_then(|(i, at)| Some((self.page.borrow().as_ref()?.outlines().nth(i)?.clone(), at)));
        if let Some((o, at)) = o {
            o.buffer().place_cursor(&o.buffer().iter_at_offset(at));
            o.view.grab_focus();
        }
        let adj = self.scroll.vadjustment();
        glib::idle_add_local_once(move || adj.set_value(scroll));
    }

    pub(super) fn show(self: &Rc<Self>, id: &str, doc: Doc) {
        self.waiting.borrow_mut().clear();
        self.clear_marks();
        self.notice.set_visible(doc.has_hidden);
        self.notice.set_text("This page has handwriting or other content that Microsoft does not share with other apps. It is safe, but not shown here.");
        let canvas: gtk::Fixed = self.sheet_for(id).upcast();
        let title = gtk::Text::builder()
            .text(&doc.title)
            .placeholder_text("Untitled page")
            .css_classes(["title"])
            .width_request(620)
            .enable_undo(false) // see history.rs
            .build();
        canvas.put(&title, 48.0, 48.0);
        canvas.put(&self.date_label(id), 48.0, 92.0);
        title.connect_changed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_| ui.edited()
        ));
        let weak = Rc::downgrade(self);
        let hooks = Rc::new(Hooks {
            embed: Box::new({
                let weak = weak.clone();
                move |u, v| match weak.upgrade() {
                    Some(ui) => ui.embed(&u.id, v),
                    None => gtk::Label::new(None).upcast(),
                }
            }),
            changed: Box::new({
                let weak = weak.clone();
                move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.edited();
                    }
                }
            }),
            reshaped: Box::new({
                let weak = weak.clone();
                move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.checkpoint();
                    }
                }
            }),
            moved: Box::new({
                let weak = weak.clone();
                move |_| {
                    if let Some(ui) = weak.upgrade() {
                        ui.show_format();
                    }
                }
            }),
            created: Box::new({
                let weak = weak.clone();
                move |o| {
                    if let Some(ui) = weak.upgrade() {
                        ui.clipboard_for(o);
                    }
                }
            }),
            follow: Box::new({
                let weak = weak.clone();
                move |url| {
                    if let Some(ui) = weak.upgrade() {
                        ui.open_link(url);
                    }
                }
            }),
            menu: Box::new({
                let weak = weak.clone();
                move |o, at| weak.upgrade().map(|ui| ui.context_menu(o, at)).unwrap_or_default()
            }),
            focused: Box::new(move |o| {
                if let Some(ui) = weak.upgrade() {
                    if let Some(p) = &*ui.page.borrow() {
                        // Only one cursor at a time, also around a table.
                        // GTK goes on drawing it when a cell takes the focus.
                        p.outlines().for_each(|b| {
                            if b.view == o.view {
                                b.view.remove_css_class("no-caret");
                            } else {
                                b.view.add_css_class("no-caret");
                            }
                        });
                    }
                    ui.focus.replace(Some(o.clone()));
                    ui.show_format();
                }
            }),
        });
        let table = gtk::TextTagTable::new();
        let mut parts = vec![];
        for item in &doc.items {
            if item.outline {
                let o = Outline::new(item, &table, hooks.clone(), None);
                self.text_frame(&canvas, &o);
                parts.push(Part::Text(o));
            } else {
                if let Some(Unit { id, body: Body::Opaque(v) }) = item.units.first() {
                    self.fixed_frame(&canvas, item, &self.embed(id, v));
                }
                parts.push(Part::Fixed(item.clone()));
            }
        }
        let first = parts.iter().find_map(|p| match p {
            Part::Text(o) => Some(o.clone()),
            _ => None,
        });
        *self.focus.borrow_mut() = first.clone();
        title.connect_activate(move |_| {
            if let Some(o) = &first {
                o.view.grab_focus();
            }
        });
        // Clicking empty paper continues writing.
        let click = gtk::GestureClick::new();
        click.connect_released(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            canvas,
            move |_, _, x, y| {
                if canvas.pick(x, y, gtk::PickFlags::DEFAULT).as_ref() != Some(canvas.upcast_ref()) {
                    return;
                }
                if ui.can_rewrite() && ui.tool.get() == Tool::Text {
                    return ui.new_box(x, y);
                }
                let o = ui.focus.borrow().clone();
                if let Some(o) = o {
                    let b = o.buffer();
                    let mut end = b.end_iter();
                    end.backward_char();
                    b.place_cursor(&if end.starts_line() { end } else { b.end_iter() });
                    o.view.grab_focus();
                }
            }
        ));
        canvas.add_controller(click);
        let brush = gtk::GestureClick::new();
        brush.set_propagation_phase(gtk::PropagationPhase::Capture);
        brush.connect_released(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_, _, _, _| {
                // Once the text has its selection.
                glib::idle_add_local_once(move || ui.use_painter());
            }
        ));
        canvas.add_controller(brush);
        let ui = self.clone();
        let ink = InkLayer::new(
            doc.ink.clone(),
            Rc::new(glib::clone!(
                #[weak]
                ui,
                move || {
                    ui.touch();
                    ui.ink_edited();
                }
            )),
        );
        canvas.put(&ink, 0.0, 0.0);
        self.pen_input(&canvas, &ink);
        self.desk.set_child(&canvas);
        if self.desk.parent().is_none() {
            self.scroll.set_child(Some(&self.desk));
        }
        *self.page.borrow_mut() = Some(Open { id: id.into(), prev: doc, title, parts, ink: Some(ink), dirty: false });
        self.apply_tool();
        self.show_format();
        self.check_spelling();
        self.place_pictures();
    }

    /// Read-only widget for content the editor does not change.
    pub(super) fn embed(self: &Rc<Self>, id: &str, v: &View) -> gtk::Widget {
        match v {
            View::Image { src, w, h, alt } => {
                let side = |v: f32, d: i32| if v > 0.0 { v.min(4000.0) as i32 } else { d };
                let p = gtk::Picture::builder()
                    .width_request(side(*w, 320))
                    .height_request(side(*h, 200))
                    .can_shrink(true)
                    .alternative_text(alt)
                    .css_classes(["picture"])
                    .build();
                let here = self.store.borrow().local_file(src);
                if let Some(t) = self.textures.borrow().get(src) {
                    p.set_paintable(Some(t));
                } else if let Some(path) = here {
                    self.waiting.borrow_mut().entry(src.clone()).or_default().push(p.downgrade());
                    self.resource_ready(src, path);
                } else if src.starts_with("http") {
                    self.waiting.borrow_mut().entry(src.clone()).or_default().push(p.downgrade());
                    self.send(Cmd::Resource(src.clone()));
                }
                self.picture_frame(id, &p)
            }
            View::File { name, url, mime } => self.file_widget(id, name, url, mime),
            View::Table(rows) => {
                let g = gtk::Grid::builder().css_classes(["ntable"]).build();
                for (y, r) in rows.iter().enumerate() {
                    for (x, c) in r.iter().enumerate() {
                        let l = gtk::Label::builder()
                            .label(c)
                            .xalign(0.0)
                            .yalign(0.0)
                            .selectable(true)
                            .wrap(true)
                            .max_width_chars(50)
                            .build();
                        g.attach(&l, x as i32, y as i32, 1, 1);
                    }
                }
                g.upcast()
            }
            View::Video { url, w, h } => {
                let name = url.split_once("//").map_or(url.as_str(), |u| u.1);
                let c = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                c.set_halign(gtk::Align::Center);
                c.append(&crate::icons::icon("replay"));
                c.append(&gtk::Label::builder().label(name).ellipsize(gtk::pango::EllipsizeMode::Middle).build());
                let b = gtk::Button::builder().child(&c).css_classes(["video"]).tooltip_text("Watch in the browser");
                let b =
                    b.width_request((*w as i32).clamp(200, 800)).height_request((*h as i32 / 3).clamp(60, 200)).build();
                let url = url.clone();
                b.connect_clicked(glib::clone!(
                    #[weak(rename_to = ui)]
                    self,
                    move |_| ui.browse(&url)
                ));
                b.upcast()
            }
            View::Text(t) => gtk::Label::builder()
                .label(t)
                .xalign(0.0)
                .wrap(true)
                .selectable(true)
                .css_classes(["locked"])
                .tooltip_text("Quire shows this block but cannot edit it")
                .build()
                .upcast(),
        }
    }

    pub(super) fn resource_ready(self: &Rc<Self>, url: &str, path: PathBuf) {
        let wanted = self.wanted.borrow_mut().remove(url);
        wanted.into_iter().flatten().for_each(|f| f(self, &path));
        let Some(pics) = self.waiting.borrow_mut().remove(url) else { return };
        let url = url.to_string();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            // Decode away from the interface thread.
            let t = gio::spawn_blocking(move || gdk::Texture::from_filename(path)).await;
            if let Ok(Ok(t)) = t {
                pics.iter().filter_map(|p| p.upgrade()).for_each(|p| p.set_paintable(Some(&t)));
                if let Some(ui) = weak.upgrade() {
                    ui.textures.borrow_mut().insert(url, t);
                }
            }
        });
    }

    pub(super) fn choose_pdf(self: &Rc<Self>) {
        let pdfs = gtk::FileFilter::new();
        pdfs.set_name(Some("PDF documents"));
        pdfs.add_mime_type("application/pdf");
        let d = gtk::FileDialog::builder().title("Import PDF").default_filter(&pdfs).build();
        d.open(
            Some(&self.win),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |r| {
                    if let Some(p) = r.ok().and_then(|f| f.path()) {
                        ui.import_pdf(p);
                    }
                }
            ),
        );
    }

    /// Import into the open section, without blocking the interface.
    pub(super) fn import_pdf(self: &Rc<Self>, pdf: PathBuf) {
        let section = self.section_here();
        if section.is_empty() {
            self.status.set_text("Choose a section first");
            return;
        }
        let store = match self.store.borrow().sibling() {
            Ok(s) => s,
            Err(e) => return self.status.set_text(&e.to_string()),
        };
        self.status.set_text("Importing the PDF…");
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            async move {
                let to = section.clone();
                let mut store = store;
                let r = gio::spawn_blocking(move || quire_core::pdf::import(&mut store, &to, &pdf)).await;
                match r {
                    Ok(Ok(ids)) => {
                        let n = ids.len();
                        ui.status.set_text(&format!("Imported as {n} page{}", if n == 1 { "" } else { "s" }));
                        // Do not pull the user away from another section.
                        if *ui.section.borrow() == section {
                            ui.search.set_text("");
                            ui.open_page(&ids[0]);
                            ui.load_pages();
                        }
                        ui.send(Cmd::Push);
                    }
                    Ok(Err(e)) => ui.status.set_text(&format!("Not imported: {e}")),
                    Err(_) => ui.status.set_text("Not imported: something went wrong"),
                }
            }
        ));
    }

    /// Open a web address. Notes can come from other people, so nothing else.
    pub(super) fn browse(&self, url: &str) {
        if ["https://", "http://"].iter().any(|p| url.starts_with(p)) {
            gtk::UriLauncher::new(url).launch(Some(&self.win), gio::Cancellable::NONE, |_| {});
        }
    }

    /// The open page was edited; save after a short pause.
    pub(super) fn touch(self: &Rc<Self>) {
        if let Some(p) = self.page.borrow_mut().as_mut() {
            p.dirty = true;
        }
        if self.timer.borrow().is_none() {
            let id = glib::timeout_add_local_once(
                Duration::from_millis(400),
                glib::clone!(
                    #[weak(rename_to = ui)]
                    self,
                    move || {
                        ui.timer.take();
                        ui.pause();
                        ui.check_spelling();
                        ui.save();
                    }
                ),
            );
            *self.timer.borrow_mut() = Some(id);
        }
    }

    pub(super) fn save(&self) {
        let tidy = self.can_rewrite();
        let mut cur = self.page.borrow_mut();
        let Some(p) = cur.as_mut().filter(|p| p.dirty) else { return };
        let doc = p.doc(tidy);
        if doc == p.prev {
            p.dirty = false;
            return;
        }
        self.keep_version(&p.id, &p.prev);
        let r = self.store.borrow_mut().save_local(&p.id, &p.prev, &doc);
        match r {
            Ok(true) => {
                let id = p.id.clone();
                let renamed = p.prev.title != doc.title;
                p.prev = doc;
                p.dirty = false;
                drop(cur);
                if renamed {
                    self.retitle(&id);
                }
                self.send(Cmd::Push);
            }
            Ok(false) => {} // being renamed; saved again when that event arrives
            Err(e) => self.status.set_text(&format!("Could not save: {e}")),
        }
    }

    /// The section where new pages go: the chosen one, or that of the open
    /// page while the lists are still loading. Can be empty.
    pub(super) fn section_here(&self) -> String {
        let s = self.section.borrow().clone();
        if !s.is_empty() {
            return s;
        }
        self.open_id().and_then(|id| self.store.borrow().section_of(&id).ok().flatten()).unwrap_or_default()
    }

    pub(super) fn new_page(self: &Rc<Self>) {
        let sec = self.section_here();
        if sec.is_empty() {
            self.say("Choose a section first");
            return;
        }
        self.save();
        let made = self.store.borrow_mut().create_page(&sec, "");
        match made {
            Ok(id) => {
                self.search.set_text("");
                self.prefs.set(&format!("note:lines:{id}"), &self.prefs.get("new-lines").unwrap_or_default());
                self.open_page(&id);
                self.load_pages();
                let o = self.focus.borrow().clone();
                o.inspect(|o| self.begin_style(o));
                if let Some(p) = &*self.page.borrow() {
                    p.title.grab_focus();
                }
                self.send(Cmd::Push);
            }
            Err(e) => self.status.set_text(&e.to_string()),
        }
    }
}
