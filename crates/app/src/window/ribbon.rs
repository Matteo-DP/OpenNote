//! The top of the window. Tabs live in the title bar to save a row, and the
//! row of tools below them can be hidden. The arrangement follows OneNote for
//! the web.
use super::*;
use crate::icons::icon;

pub(super) fn button(name: &str, tip: &str, action: &str) -> gtk::Button {
    let b = gtk::Button::builder()
        .child(&icon(name))
        .tooltip_text(tip)
        .focus_on_click(false)
        .valign(gtk::Align::Center)
        .css_classes(["flat", "tool"])
        .build();
    b.set_detailed_action_name(action);
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    b
}

/// A button with words, for actions an icon does not explain.
pub(super) fn worded(name: &str, label: &str, tip: &str, action: &str) -> gtk::Button {
    let b = button(name, tip, action);
    b.set_child(Some(&labelled(name, label)));
    b
}

pub(super) fn labelled(name: &str, label: &str) -> gtk::Box {
    let c = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    c.append(&icon(name));
    c.append(&gtk::Label::new(Some(label)));
    c
}

/// A button that is on while `action` has the value `target`.
pub(super) fn choice(name: &str, tip: &str, action: &str, target: Option<&str>) -> gtk::ToggleButton {
    let b = gtk::ToggleButton::builder()
        .child(&icon(name))
        .tooltip_text(tip)
        .focus_on_click(false)
        .valign(gtk::Align::Center)
        .css_classes(["flat", "tool"])
        .build();
    if let Some(t) = target {
        b.set_action_target_value(Some(&t.to_variant()));
    }
    b.set_action_name(Some(action));
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    b
}

pub(super) fn menu(items: &[(&str, &str)]) -> gio::Menu {
    let m = gio::Menu::new();
    items.iter().for_each(|(l, a)| m.append(Some(l), Some(a)));
    m
}

/// Several groups with a line between them.
pub(super) fn sections(groups: &[&[(&str, &str)]]) -> gio::Menu {
    let m = gio::Menu::new();
    groups.iter().for_each(|g| m.append_section(None, &menu(g)));
    m
}

pub(super) fn drop_down(child: &impl IsA<gtk::Widget>, tip: &str, model: &gio::Menu) -> gtk::MenuButton {
    gtk::MenuButton::builder()
        .child(child)
        .menu_model(model)
        .tooltip_text(tip)
        .valign(gtk::Align::Center)
        .always_show_arrow(true)
        .css_classes(["flat", "tool"])
        .build()
}

/// A menu at a place on a widget, as after a right click.
pub(super) fn menu_at(w: &impl IsA<gtk::Widget>, m: &gio::Menu, x: f64, y: f64) {
    let pop = gtk::PopoverMenu::from_model(Some(m));
    pop.set_parent(w);
    pop.set_has_arrow(false);
    pop.set_halign(gtk::Align::Start);
    pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    // The chosen action still needs its place in the window.
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    pop.popup();
}

pub(super) fn divider() -> gtk::Separator {
    gtk::Separator::builder().orientation(gtk::Orientation::Vertical).margin_top(7).margin_bottom(7).build()
}

pub(super) fn strip() -> gtk::Box {
    gtk::Box::builder().spacing(1).css_classes(["strip"]).build()
}

impl Ui {
    /// Title bar with tabs. Returns the row of tools below it.
    pub(super) fn build_ribbon(self: &Rc<Self>) -> gtk::Revealer {
        let header = gtk::HeaderBar::builder().css_classes(["topbar"]).build();
        header.set_title_widget(Some(&gtk::Label::new(None)));
        let panel = button("panel", "Show or hide the lists (F9)", "win.nav");
        self.part("panel", &panel);
        header.pack_start(&panel);
        header.pack_start(
            &gtk::MenuButton::builder()
                .label("File")
                .menu_model(&self.file_menu())
                .always_show_arrow(false)
                .css_classes(["flat", "tab"])
                .valign(gtk::Align::Center)
                .build(),
        );
        self.tabs.set_hexpand(true);
        type Tools = fn(&Rc<Ui>) -> gtk::Box;
        let tabs: [(&str, &str, Tools); 4] = [
            ("Home", "tab:Home", |u| u.home_tab()),
            ("Insert", "tab:Insert", |u| u.insert_tab()),
            ("Draw", "tab:Draw", |u| u.draw_tab()),
            ("View", "tab:View", |u| u.view_tab()),
        ];
        for (name, id, tools) in tabs {
            // Narrow windows scroll the tools instead of refusing to shrink.
            let s = gtk::ScrolledWindow::builder()
                .vscrollbar_policy(gtk::PolicyType::Never)
                .hscrollbar_policy(gtk::PolicyType::External)
                .build();
            let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            wheel.connect_scroll(glib::clone!(
                #[weak]
                s,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, _, dy| {
                    let a = s.hadjustment();
                    a.set_value(a.value() + dy * 40.0);
                    glib::Propagation::Stop
                }
            ));
            s.add_controller(wheel);
            self.tabs.add_named(&s, Some(name));
            // Only the open tab is needed for the first frame. The others are
            // made when opened, or else shortly after.
            let fill = glib::clone!(
                #[weak(rename_to = ui)]
                self,
                #[weak]
                s,
                move || {
                    if s.child().is_none() {
                        let strip = tools(&ui);
                        ui.finish_strip(&strip);
                        s.set_child(Some(&strip));
                    }
                }
            );
            glib::timeout_add_local_once(Duration::from_millis(400), fill.clone());
            let tab = gtk::Button::builder()
                .label(name)
                .css_classes(["flat", "tab"])
                .focus_on_click(false)
                .valign(gtk::Align::Center)
                .build();
            tab.connect_clicked(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |_| {
                    let open = ui.tabs.visible_child_name().is_some_and(|n| n == name);
                    // Tools that hide by themselves are already out by now.
                    let away = open && ui.ribbon.reveals_child() && !ui.custom.floating.get();
                    ui.show_ribbon(!away);
                    ui.tabs.set_visible_child_name(name);
                }
            ));
            self.part(id, &tab);
            header.pack_start(&tab);
            let mark = glib::clone!(
                #[weak]
                tab,
                move |t: &gtk::Stack| {
                    if t.visible_child_name().is_some_and(|n| n == name) {
                        tab.add_css_class("open");
                        fill();
                    } else {
                        tab.remove_css_class("open");
                    }
                }
            );
            mark(&self.tabs);
            self.tabs.connect_visible_child_name_notify(mark);
        }
        for (name, tip, action) in [
            ("full", "Full page (F11)", "win.full-page"),
            ("redo", "Redo (Ctrl+Y)", "win.redo"),
            ("undo", "Undo (Ctrl+Z)", "win.undo"),
        ] {
            let b = button(name, tip, action);
            self.part(name, &b);
            header.pack_end(&b);
        }
        self.win.set_titlebar(Some(&header));

        self.tabs.connect_visible_child_name_notify(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |t| {
                // Typing tools with a pen in hand would do nothing.
                if matches!(t.visible_child_name().as_deref(), Some("Home" | "Insert")) {
                    ui.choose_tool("text");
                }
            }
        ));
        let row = gtk::Box::builder().css_classes(["ribbon"]).build();
        row.append(&self.tabs);
        self.put(&row, "up", &button("up", "Hide the toolbar (Ctrl+F1)", "win.ribbon"));
        self.ribbon.set_child(Some(&row));
        self.ribbon.set_reveal_child(!self.prefs.is("ribbon-hidden"));
        self.ribbon.clone()
    }

    pub(super) fn show_ribbon(&self, on: bool) {
        self.ribbon.set_reveal_child(on);
        if !self.custom.floating.get() {
            self.prefs.set("ribbon-hidden", if on { "" } else { "1" });
        }
    }

    fn file_menu(&self) -> gio::Menu {
        let m = gio::Menu::new();
        let new = menu(&[("New page", "win.new")]);
        self.fill_templates();
        new.append_submenu(Some("New from template"), &self.templates);
        new.append(Some("Import PDF…"), Some("win.import"));
        new.append(Some("Import notebook…"), Some("win.import-notebook"));
        new.append(Some("Import notebook into OpenNote…"), Some("win.import-own"));
        m.append_section(None, &new);
        let rest = sections(&[
            &[
                ("Print… (Ctrl+P)", "win.export::print"),
                ("Export as PDF…", "win.export::pdf"),
                ("Export as web page…", "win.export::html"),
                ("Export as text…", "win.export::txt"),
            ],
            &[
                ("Copy link to page", "win.open-page::link"),
                ("Open in the browser", "win.open-page::browse"),
                ("Page versions", "win.open-page::versions"),
            ],
            &[("Sync now", "win.sync"), ("Delete page…", "win.delete")],
            &[
                ("Customise…", "win.customise"),
                ("Settings for new pages…", "win.settings"),
                ("Commands and shortcuts (F1)", "win.commands"),
            ],
            &[("Backups…", "win.backups"), ("OneNote pages…", "win.replaced")],
            &[("Connect OpenNote server…", "win.server"), ("Disconnect server…", "win.server-off")],
            &[("Connect Microsoft account…", "win.connect"), ("Sign out of Microsoft…", "win.signout")],
        ]);
        m.append_section(None, &rest);
        m
    }

    fn insert_tab(self: &Rc<Self>) -> gtk::Box {
        let s = strip();
        self.put(&s, "page", &worded("page-add", "Page", "New page (Ctrl+N)", "win.new"));
        s.append(&divider());
        self.put(&s, "table", &self.table_button());
        self.put(
            &s,
            "edit-table",
            &drop_down(
                &gtk::Label::new(Some("Edit table")),
                "Rows, columns and look of the table",
                &insert::table_menu(),
            ),
        );
        s.append(&divider());
        self.put(&s, "picture", &worded("picture", "Picture", "Insert pictures from files", "win.insert-picture"));
        self.put(&s, "file", &worded("attach", "File", "Attach files", "win.attach"));
        self.put(&s, "pdf", &worded("pdf", "PDF", "Import a PDF to write on (Ctrl+O)", "win.import"));
        s.append(&divider());
        self.put(&s, "link", &worded("link", "Link", "Link to a web address (Ctrl+K)", "win.link"));
        self.put(
            &s,
            "clock",
            &drop_down(
                &labelled("clock", "Date"),
                "Date and time",
                &menu(&[
                    ("Date (Alt+Shift+D)", "win.date::date"),
                    ("Time (Alt+Shift+T)", "win.date::time"),
                    ("Date and time (Alt+Shift+F)", "win.date::both"),
                ]),
            ),
        );
        self.put(&s, "symbols", &self.symbols_button());
        s.append(&divider());
        let record = choice("microphone", "Record sound; choose again to stop", "win.record", None);
        record.set_child(Some(&labelled("microphone", "Record")));
        self.put(&s, "record", &record);
        self.put(&s, "video", &worded("video", "Video", "Online video, by its address", "win.video"));
        s
    }

    fn draw_tab(self: &Rc<Self>) -> gtk::Box {
        let s = strip();
        self.put(&s, "text", &choice("text", "Text: click to type (Ctrl+D switches)", "win.tool", Some("text")));
        self.put(
            &s,
            "lasso",
            &choice("lasso", "Lasso: select handwriting to move, resize or copy", "win.tool", Some("lasso")),
        );
        let held = |name: &'static str, b: gtk::MenuButton| {
            self.kinds.borrow_mut().push((name, b.clone()));
            b
        };
        self.put(&s, "eraser", &choice("eraser", "Eraser: removes whole strokes", "win.tool", Some("eraser")));
        self.put(
            &s,
            "erasers",
            &held(
                "rub",
                drop_down(
                    &gtk::Label::new(None),
                    "More erasers",
                    &sections(&[
                        &[("Whole strokes", "win.tool::eraser")],
                        &[
                            ("Rub out, small", "win.tool::rub:4"),
                            ("Rub out, medium", "win.tool::rub:9"),
                            ("Rub out, large", "win.tool::rub:20"),
                        ],
                    ]),
                ),
            ),
        );
        s.append(&divider());
        self.put(&s, "pens", &self.pens_box);
        self.show_pens();
        s.append(&divider());
        self.put(&s, "shapes", &held("shape", self.shapes_button()));
        self.put(
            &s,
            "neat",
            &choice("wand", "Neat shapes: circles, boxes and lines you draw become exact", "win.neat", None),
        );
        self.put(&s, "ruler", &choice("ruler", "Straight lines", "win.ruler", None));
        self.put(
            &s,
            "space",
            &choice("space", "Insert space: drag down to make room, up to close it", "win.tool", Some("space")),
        );
        s.append(&divider());
        self.put(
            &s,
            "selection",
            &drop_down(&labelled("cursor", "Selection"), "What to do with selected handwriting", &select::menu()),
        );
        self.put(&s, "replay", &button("replay", "Replay the handwriting on this page", "win.ink::replay"));
        self.put(&s, "touch", &choice("touch", "Draw with touch. Off: a finger moves the page", "win.touch", None));
        s
    }

    fn view_tab(&self) -> gtk::Box {
        let s = strip();
        self.put(&s, "zoom", &button("zoom-out", "Zoom out (Ctrl+minus)", "win.zoom-out"));
        self.put(&s, "zoom", &button("zoom-in", "Zoom in (Ctrl+plus)", "win.zoom-in"));
        self.put(
            &s,
            "zoom",
            &gtk::Button::builder()
                .label("100%")
                .tooltip_text("Actual size (Ctrl+0)")
                .action_name("win.zoom-reset")
                .focus_on_click(false)
                .valign(gtk::Align::Center)
                .css_classes(["flat", "tool"])
                .build(),
        );
        self.put(&s, "fit", &worded("fit", "Fit width", "Fit the page to the window", "win.zoom-fit"));
        s.append(&divider());
        self.put(&s, "spelling", &self.spelling_menu());
        s.append(&divider());
        let dark =
            choice("moon", "Dark page. Off: white paper, with colours as they are stored", "win.dark-page", None);
        dark.set_child(Some(&labelled("moon", "Dark page")));
        self.put(&s, "dark", &dark);
        let [lines, paper] = self.look_buttons();
        self.put(&s, "lines", &lines);
        self.put(&s, "paper", &paper);
        let slides = choice("slides", "Show PDFs and printouts one page at a time", "win.slides", None);
        slides.set_child(Some(&labelled("slides", "Slides")));
        self.put(&s, "slides", &slides);
        s.append(&divider());
        self.put(
            &s,
            "reader",
            &worded("book", "Reader", "Read the text of this page without distraction", "win.reader"),
        );
        s
    }
}
