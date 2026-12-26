//! Widgets, menus, shortcuts and actions of the main window.
use super::{
    lists::{list, row, scrolled},
    pen::COLORS,
    *,
};

impl Ui {
    pub(super) fn build(self: &Rc<Self>, app: &gtk::Application) {
        let ui = self;
        // Header
        let header = gtk::HeaderBar::new();
        let button = |icon: &str, tip: &str, action: &str| {
            gtk::Button::builder().icon_name(icon).tooltip_text(tip).action_name(action).focus_on_click(false).build()
        };
        header.pack_start(&button("document-new-symbolic", "New page (Ctrl+N)", "win.new"));
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        tools.add_css_class("linked");
        for (icon, tip, act) in [
            ("format-text-bold-symbolic", "Bold (Ctrl+B)", "win.bold"),
            ("format-text-italic-symbolic", "Italic (Ctrl+I)", "win.italic"),
            ("format-text-underline-symbolic", "Underline (Ctrl+U)", "win.underline"),
            ("format-text-strikethrough-symbolic", "Strikethrough", "win.strike"),
            ("view-list-bullet-symbolic", "Bulleted list (Ctrl+.)", "win.bullet"),
            ("view-list-ordered-symbolic", "Numbered list (Ctrl+/)", "win.number"),
            ("checkbox-checked-symbolic", "To-do (Ctrl+1)", "win.todo"),
        ] {
            tools.append(&button(icon, tip, act));
        }
        let heads = gio::Menu::new();
        for (l, a) in
            [("Heading 1", "win.h1"), ("Heading 2", "win.h2"), ("Heading 3", "win.h3"), ("Normal text", "win.para")]
        {
            heads.append(Some(l), Some(a));
        }
        tools.append(&gtk::MenuButton::builder().label("Style").menu_model(&heads).build());
        header.pack_start(&tools);
        let pens = gio::Menu::new();
        let tools = gio::Menu::new();
        for (l, t) in [("Pen", "pen"), ("Highlighter", "highlighter"), ("Eraser", "eraser")] {
            tools.append(Some(l), Some(&format!("win.tool::{t}")));
        }
        pens.append_section(None, &tools);
        let colors = gio::Menu::new();
        for (l, c) in COLORS {
            colors.append(Some(l), Some(&format!("win.color::{c}")));
        }
        pens.append_section(None, &colors);
        let mouse = gio::Menu::new();
        mouse.append(Some("Draw with the mouse"), Some("win.draw"));
        pens.append_section(None, &mouse);
        header.pack_start(&gtk::MenuButton::builder().label("Pen").menu_model(&pens).build());
        let menu = gio::Menu::new();
        for (l, a) in [
            ("Connect account…", "win.connect"),
            ("Import PDF…", "win.import"),
            ("Sync now", "win.sync"),
            ("Delete page…", "win.delete"),
            ("Sign out…", "win.signout"),
        ] {
            menu.append(Some(l), Some(a));
        }
        header.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).build());
        ui.win.set_titlebar(Some(&header));

        // Lists
        let tree = list(&ui.tree_sel, |o, a, _| {
            let r: TreeRow = row(Some(o.clone())).unwrap();
            a.set_margin_start(r.depth * 14);
            let (class, text) = match r.node.kind {
                NodeKind::Section => ("section", r.node.name),
                k => (
                    if k == NodeKind::Notebook { "book" } else { "group" },
                    format!("{} {}", if r.open { "▾" } else { "▸" }, r.node.name),
                ),
            };
            a.set_css_classes(&[class]);
            a.set_text(&text);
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
        let left = scrolled(&tree);
        left.add_css_class("sidebar");
        left.set_size_request(200, -1);
        let mid = gtk::Box::new(gtk::Orientation::Vertical, 6);
        mid.add_css_class("pages");
        mid.set_size_request(240, -1);
        for m in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
            m(ui.search.upcast_ref(), 6);
        }
        mid.append(&ui.search);
        mid.append(&scrolled(&pages));
        let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
        right.append(&ui.notice);
        right.append(&ui.scroll);
        right.append(&ui.status);
        let pane = |a: &gtk::Widget, b: &gtk::Widget, pos| {
            gtk::Paned::builder()
                .start_child(a)
                .end_child(b)
                .position(pos)
                .resize_start_child(false)
                .shrink_start_child(false)
                .build()
        };
        let inner = pane(mid.upcast_ref(), right.upcast_ref(), 260);
        ui.win.set_child(Some(&pane(left.upcast_ref(), inner.upcast_ref(), 210)));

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
        let state = gio::SimpleAction::new_stateful("tool", Some(glib::VariantTy::STRING), &"pen".to_variant());
        state.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |a, v| {
                let Some(name) = v.and_then(|v| v.get::<String>()) else { return };
                ui.tool.set(match name.as_str() {
                    "highlighter" => Tool::Highlighter,
                    "eraser" => Tool::Eraser,
                    _ => Tool::Pen,
                });
                a.set_state(&name.to_variant());
            }
        ));
        ui.win.add_action(&state);
        let color = gio::SimpleAction::new_stateful("color", Some(glib::VariantTy::STRING), &COLORS[0].1.to_variant());
        color.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |a, v| {
                let Some(c) = v.and_then(|v| v.get::<String>()) else { return };
                a.set_state(&c.to_variant());
                *ui.color.borrow_mut() = c;
            }
        ));
        ui.win.add_action(&color);
        let draw = gio::SimpleAction::new_stateful("draw", None, &false.to_variant());
        draw.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |a, _| {
                ui.drawing.set(!ui.drawing.get());
                a.set_state(&ui.drawing.get().to_variant());
            }
        ));
        ui.win.add_action(&draw);
        app.set_accels_for_action("win.draw", &["<Ctrl>d"]);
        act("find", &["<Ctrl>f", "<Ctrl>e"], |u| {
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
