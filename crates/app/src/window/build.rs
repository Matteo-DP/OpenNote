//! Widgets, menus, shortcuts and actions of the main window.
use super::{
    lists::{list, row, scrolled, tint},
    *,
};

impl Ui {
    pub(super) fn build(self: &Rc<Self>, app: &gtk::Application) {
        let ui = self;
        let ribbon = ui.build_ribbon();

        // Lists
        let tree = list(&ui.tree_sel, |o, a, _| {
            let r: TreeRow = row(Some(o.clone())).unwrap();
            a.set_margin_start(r.depth * 14);
            if r.node.kind == NodeKind::Section {
                a.set_css_classes(&["section", &tint(&r.node.id)]);
                a.set_text(&r.node.name);
            } else {
                a.set_css_classes(&["group"]);
                a.set_text(&format!("{} {}", if r.open { "▾" } else { "▸" }, r.node.name));
            }
        });
        let pages = list(&ui.pages_sel, |o, a, b| {
            let r: PageRow = row(Some(o.clone())).unwrap();
            a.set_margin_start(r.level as i32 * 16);
            a.set_text(if r.title.is_empty() { "Untitled page" } else { &r.title });
            b.set_visible(!r.snippet.is_empty());
            b.set_text(&r.snippet);
        });
        ui.tree_sel.connect_selected_item_notify(glib::clone!(
            #[weak]
            ui,
            move |s| {
                let Some(r) = row::<TreeRow>(s.selected_item()).filter(|_| !ui.quiet.get()) else { return };
                if r.node.kind == NodeKind::Section {
                    ui.search.set_text("");
                    ui.open_section(&r.node.id);
                } else {
                    let mut c = ui.collapsed.borrow_mut();
                    if !c.remove(&r.node.id) {
                        c.insert(r.node.id);
                    }
                    drop(c);
                    // Not from inside the list's own notification.
                    glib::idle_add_local_once(glib::clone!(
                        #[weak]
                        ui,
                        move || ui.load_tree()
                    ));
                }
            }
        ));
        ui.pages_sel.connect_selected_item_notify(glib::clone!(
            #[weak]
            ui,
            move |s| {
                if let Some(r) = row::<PageRow>(s.selected_item()).filter(|_| !ui.quiet.get()) {
                    ui.open_page(&r.id);
                }
            }
        ));
        ui.search.connect_search_changed(glib::clone!(
            #[weak]
            ui,
            move |e| match e.text() {
                t if t.is_empty() => ui.load_pages(),
                t => drop(ui.find.send(t.into())),
            }
        ));
        ui.search.set_search_delay(40);

        // Layout
        let left = gtk::Box::new(gtk::Orientation::Vertical, 0);
        left.add_css_class("sidebar");
        left.set_size_request(170, -1);
        left.append(&ui.books);
        left.append(&scrolled(&tree));
        let mid = gtk::Box::new(gtk::Orientation::Vertical, 6);
        mid.add_css_class("pages");
        mid.set_size_request(200, -1);
        for m in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
            m(ui.search.upcast_ref(), 6);
        }
        mid.append(&ui.search);
        mid.append(&scrolled(&pages));
        let add = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        add.append(&gtk::Image::from_icon_name("list-add-symbolic"));
        add.append(&gtk::Label::new(Some("Page")));
        mid.append(
            &gtk::Button::builder()
                .child(&add)
                .css_classes(["flat", "add"])
                .tooltip_text("New page in this section (Ctrl+N)")
                .action_name("win.new")
                .focus_on_click(false)
                .build(),
        );
        let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
        right.append(&ui.notice);
        right.append(&ui.scroll);
        right.append(&ui.status);
        let lists = gtk::Paned::builder()
            .start_child(&left)
            .end_child(&mid)
            .position(190)
            .resize_start_child(false)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .css_classes(["lists"])
            .build();
        ui.drawer.set_vexpand(true);
        ui.drawer.fill(
            &lists,
            &right,
            glib::clone!(
                #[weak]
                ui,
                #[upgrade_or]
                false,
                move || {
                    let menu = ui.books.popover().is_some_and(|p| p.is_visible());
                    menu || ui.search.focus_child().is_some()
                }
            ),
            glib::clone!(
                #[weak]
                ui,
                #[upgrade_or]
                false,
                move || ui.page.borrow().as_ref().and_then(|p| p.ink.as_ref()).is_some_and(|i| i.busy())
            ),
        );
        // What held the lists open may let go while the pointer is elsewhere.
        let release = glib::clone!(
            #[weak(rename_to = d)]
            ui.drawer,
            move || {
                glib::idle_add_local_once(move || d.release());
            }
        );
        let focus = gtk::EventControllerFocus::new();
        let r = release.clone();
        focus.connect_leave(move |_| r());
        ui.search.add_controller(focus);
        ui.books.connect_active_notify(move |b| {
            if !b.is_active() {
                release();
            }
        });
        ui.search.connect_stop_search(glib::clone!(
            #[weak]
            ui,
            move |e| {
                e.set_text("");
                ui.scroll.child_focus(gtk::DirectionType::TabForward);
            }
        ));
        let all = gtk::Box::new(gtk::Orientation::Vertical, 0);
        all.append(&ribbon);
        all.append(&ui.drawer);
        ui.win.set_child(Some(&all));

        // Actions
        let act = |name: &str, keys: &[&str], f: fn(&Rc<Ui>)| {
            let a = gio::SimpleAction::new(name, None);
            a.connect_activate(glib::clone!(
                #[weak]
                ui,
                move |_, _| f(&ui)
            ));
            ui.win.add_action(&a);
            app.set_accels_for_action(&format!("win.{name}"), keys);
        };
        fn with(ui: &Rc<Ui>, f: impl Fn(&Outline)) {
            let o = ui.focus.borrow().clone();
            if let Some(o) = o {
                f(&o);
                o.view.grab_focus();
            }
        }
        act("bold", &["<Ctrl>b"], |u| with(u, |o| o.toggle_mark(Mark::Bold)));
        act("italic", &["<Ctrl>i"], |u| with(u, |o| o.toggle_mark(Mark::Italic)));
        act("underline", &["<Ctrl>u"], |u| with(u, |o| o.toggle_mark(Mark::Underline)));
        act("strike", &["<Ctrl><Shift>x"], |u| with(u, |o| o.toggle_mark(Mark::Strike)));
        act("bullet", &["<Ctrl>period"], |u| with(u, |o| o.set_kind(Kind::Bullet)));
        act("number", &["<Ctrl>slash"], |u| with(u, |o| o.set_kind(Kind::Number)));
        act("todo", &["<Ctrl>1"], |u| with(u, |o| o.toggle_todo()));
        act("h1", &["<Ctrl><Alt>1"], |u| with(u, |o| o.set_kind(Kind::Head(1))));
        act("h2", &["<Ctrl><Alt>2"], |u| with(u, |o| o.set_kind(Kind::Head(2))));
        act("h3", &["<Ctrl><Alt>3"], |u| with(u, |o| o.set_kind(Kind::Head(3))));
        act("para", &["<Ctrl><Shift>n"], |u| with(u, |o| o.set_kind(Kind::Para)));
        act("undo", &["<Ctrl>z"], |u| {
            let ink = u.page.borrow().as_ref().and_then(|p| p.ink.clone());
            if !(u.ink_last.get() && ink.is_some_and(|i| i.undo())) {
                let o = u.focus.borrow().clone();
                if let Some(o) = o {
                    o.buffer().undo();
                }
            }
        });
        act("redo", &["<Ctrl><Shift>z", "<Ctrl>y"], |u| {
            let ink = u.page.borrow().as_ref().and_then(|p| p.ink.clone());
            if !(u.ink_last.get() && ink.is_some_and(|i| i.redo())) {
                let o = u.focus.borrow().clone();
                if let Some(o) = o {
                    o.buffer().redo();
                }
            }
        });
        act("zoom-in", &["<Ctrl>plus", "<Ctrl>equal", "<Ctrl>KP_Add"], |u| u.zoom_to(u.desk.level() * 1.25));
        act("zoom-out", &["<Ctrl>KP_Subtract", "<Ctrl>minus"], |u| u.zoom_to(u.desk.level() / 1.25));
        act("zoom-reset", &["<Ctrl>0"], |u| u.zoom_to(1.0));
        act("zoom-fit", &["<Ctrl>9"], |u| u.zoom_fit());
        let tool = gio::SimpleAction::new_stateful("tool", Some(glib::VariantTy::STRING), &"text".to_variant());
        tool.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |a, v| {
                let Some(name) = v.and_then(|v| v.get::<String>()) else { return };
                let again = a.state().and_then(|s| s.get::<String>()).as_ref() == Some(&name);
                match name.parse() {
                    Ok(i) if again => ui.pen_settings(i),
                    _ => ui.choose_tool(&name),
                }
            }
        ));
        ui.win.add_action(&tool);
        let touch = gio::SimpleAction::new_stateful("touch", None, &false.to_variant());
        touch.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |a, _| {
                ui.touch_draws.set(!ui.touch_draws.get());
                a.set_state(&ui.touch_draws.get().to_variant());
            }
        ));
        ui.win.add_action(&touch);
        let add = gio::SimpleAction::new("add-pen", Some(glib::VariantTy::BOOLEAN));
        add.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |_, v| ui.add_pen(v.and_then(|v| v.get()).unwrap_or(false))
        ));
        ui.win.add_action(&add);
        act("draw", &["<Ctrl>d"], |u| {
            if u.tool.get() == Tool::Text {
                u.tabs.set_visible_child_name("Draw");
                u.choose_tool(&u.pen.get().to_string());
            } else {
                u.choose_tool("text");
            }
        });
        act("full-page", &["F11"], |u| u.toggle_full_page());
        let book = gio::SimpleAction::new_stateful("notebook", Some(glib::VariantTy::STRING), &"".to_variant());
        book.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |_, v| {
                if let Some(id) = v.and_then(|v| v.get::<String>()) {
                    ui.choose_notebook(&id);
                }
            }
        ));
        ui.win.add_action(&book);
        act("nav", &["F9"], |u| u.dock_lists(u.drawer.state() != Lists::Docked));
        act("find", &["<Ctrl>f", "<Ctrl>e"], |u| {
            if u.drawer.state() == Lists::Hidden {
                u.drawer.show(Lists::Floating);
            }
            u.search.grab_focus();
        });
        act("sync", &["F5"], |u| {
            u.save();
            u.send(Cmd::Refresh);
        });
        act("new", &["<Ctrl>n"], Ui::new_page);
        act("import", &["<Ctrl>o"], Ui::choose_pdf);
        act("delete", &[], Ui::confirm_delete);
        act("connect", &[], Ui::connect_dialog);
        act("signout", &[], Ui::confirm_sign_out);
        act("close", &["<Ctrl>w", "<Ctrl>q"], |u| u.win.close());
    }
}
