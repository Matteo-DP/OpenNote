//! The top of the window. Tabs live in the title bar to save a row, and the
//! row of tools below them can be hidden. The arrangement follows OneNote for
//! the web.
use super::*;
use crate::icons::icon;

pub(super) fn button(name: &str, tip: &str, action: &str) -> gtk::Button {
    let b = gtk::Button::builder()
        .child(&icon(name))
        .tooltip_text(tip)
        .action_name(action)
        .focus_on_click(false)
        .valign(gtk::Align::Center)
        .css_classes(["flat", "tool"])
        .build();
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

fn divider() -> gtk::Separator {
    gtk::Separator::builder().orientation(gtk::Orientation::Vertical).margin_top(7).margin_bottom(7).build()
}

fn strip() -> gtk::Box {
    gtk::Box::builder().spacing(1).css_classes(["strip"]).build()
}

impl Ui {
    /// Title bar with tabs. Returns the row of tools below it.
    pub(super) fn build_ribbon(self: &Rc<Self>) -> gtk::Revealer {
        let header = gtk::HeaderBar::builder().css_classes(["topbar"]).build();
        header.set_title_widget(Some(&gtk::Label::new(None)));
        header.pack_start(&button("panel", "Show or hide the lists (F9)", "win.nav"));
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
        for (name, strip) in [
            ("Home", self.home_tab()),
            ("Insert", self.insert_tab()),
            ("Draw", self.draw_tab()),
            ("View", self.view_tab()),
        ] {
            // Narrow windows scroll the tools instead of refusing to shrink.
            let s = gtk::ScrolledWindow::builder()
                .child(&strip)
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
                    ui.show_ribbon(!(open && ui.ribbon.reveals_child()));
                    ui.tabs.set_visible_child_name(name);
                }
            ));
            header.pack_start(&tab);
            let mark = glib::clone!(
                #[weak]
                tab,
                move |t: &gtk::Stack| {
                    if t.visible_child_name().is_some_and(|n| n == name) {
                        tab.add_css_class("open");
                    } else {
                        tab.remove_css_class("open");
                    }
                }
            );
            mark(&self.tabs);
            self.tabs.connect_visible_child_name_notify(mark);
        }
        header.pack_end(&button("full", "Full page (F11)", "win.full-page"));
        header.pack_end(&button("redo", "Redo (Ctrl+Y)", "win.redo"));
        header.pack_end(&button("undo", "Undo (Ctrl+Z)", "win.undo"));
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
        row.append(&button("up", "Hide the toolbar (Ctrl+F1)", "win.ribbon"));
        self.ribbon.set_child(Some(&row));
        self.ribbon.set_reveal_child(!self.prefs.is("ribbon-hidden"));
        self.ribbon.clone()
    }

    pub(super) fn show_ribbon(&self, on: bool) {
        self.ribbon.set_reveal_child(on);
        self.prefs.set("ribbon-hidden", if on { "" } else { "1" });
    }

    fn file_menu(&self) -> gio::Menu {
        sections(&[
            &[("New page", "win.new"), ("Import PDF…", "win.import")],
            &[("Sync now", "win.sync"), ("Delete page…", "win.delete")],
            &[("Connect account…", "win.connect"), ("Sign out…", "win.signout")],
        ])
    }

    fn home_tab(&self) -> gtk::Box {
        let s = strip();
        for (name, tip, act) in [
            ("bold", "Bold (Ctrl+B)", "win.bold"),
            ("italic", "Italic (Ctrl+I)", "win.italic"),
            ("underline", "Underline (Ctrl+U)", "win.underline"),
            ("strike", "Strikethrough (Ctrl+Shift+X)", "win.strike"),
        ] {
            s.append(&button(name, tip, act));
        }
        s.append(&divider());
        for (name, tip, act) in
            [("bullets", "Bulleted list (Ctrl+.)", "win.bullet"), ("numbers", "Numbered list (Ctrl+/)", "win.number")]
        {
            s.append(&button(name, tip, act));
        }
        s.append(&divider());
        let heads = menu(&[
            ("Normal text", "win.para"),
            ("Heading 1", "win.h1"),
            ("Heading 2", "win.h2"),
            ("Heading 3", "win.h3"),
        ]);
        s.append(&drop_down(&gtk::Label::new(Some("Styles")), "Style of the paragraph", &heads));
        s.append(&divider());
        s.append(&worded("todo", "To do", "To-do (Ctrl+1)", "win.todo"));
        s
    }

    fn insert_tab(self: &Rc<Self>) -> gtk::Box {
        let s = strip();
        s.append(&worded("page-add", "Page", "New page (Ctrl+N)", "win.new"));
        s.append(&divider());
        s.append(&self.table_button());
        s.append(&drop_down(
            &gtk::Label::new(Some("Edit table")),
            "Rows, columns and look of the table",
            &insert::table_menu(),
        ));
        s.append(&divider());
        s.append(&worded("pdf", "PDF", "Import a PDF to write on (Ctrl+O)", "win.import"));
        s
    }

    fn draw_tab(self: &Rc<Self>) -> gtk::Box {
        let s = strip();
        s.append(&choice("text", "Text: click to type (Ctrl+D switches)", "win.tool", Some("text")));
        s.append(&choice("eraser", "Eraser: removes whole strokes", "win.tool", Some("eraser")));
        s.append(&divider());
        s.append(&self.pens_box);
        self.show_pens();
        s.append(&divider());
        s.append(&choice("touch", "Draw with touch. Off: a finger moves the page", "win.touch", None));
        s
    }

    fn view_tab(&self) -> gtk::Box {
        let s = strip();
        s.append(&button("zoom-out", "Zoom out (Ctrl+minus)", "win.zoom-out"));
        s.append(&button("zoom-in", "Zoom in (Ctrl+plus)", "win.zoom-in"));
        s.append(
            &gtk::Button::builder()
                .label("100%")
                .tooltip_text("Actual size (Ctrl+0)")
                .action_name("win.zoom-reset")
                .focus_on_click(false)
                .valign(gtk::Align::Center)
                .css_classes(["flat", "tool"])
                .build(),
        );
        s.append(&worded("fit", "Fit width", "Fit the page to the window", "win.zoom-fit"));
        s.append(&divider());
        let dark =
            choice("moon", "Dark page. Off: white paper, with colours as they are stored", "win.dark-page", None);
        dark.set_child(Some(&labelled("moon", "Dark page")));
        s.append(&dark);
        s
    }
}
