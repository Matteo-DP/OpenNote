//! The top of the window: tabs in the title bar, and below it the tools of the
//! chosen tab. The arrangement follows OneNote on the iPad; sizes, tooltips
//! and shortcuts are for a mouse and keyboard.
use super::*;

fn button(icon: &str, tip: &str, action: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tip)
        .action_name(action)
        .focus_on_click(false)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build()
}

/// A button with words, for actions an icon does not explain.
fn worded(icon: &str, label: &str, tip: &str, action: &str) -> gtk::Button {
    let b = button(icon, tip, action);
    let c = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    c.append(&gtk::Image::from_icon_name(icon));
    c.append(&gtk::Label::new(Some(label)));
    b.set_child(Some(&c));
    b
}

fn divider() -> gtk::Separator {
    gtk::Separator::builder().orientation(gtk::Orientation::Vertical).margin_top(8).margin_bottom(8).build()
}

fn strip() -> gtk::Box {
    gtk::Box::builder().spacing(2).css_classes(["strip"]).build()
}

/// There is no eraser among the standard icons.
fn eraser_icon() -> gtk::DrawingArea {
    let a = gtk::DrawingArea::builder().content_width(20).content_height(20).build();
    a.set_draw_func(|a, cr, _, _| {
        let c = a.color();
        cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, c.alpha() as f64);
        cr.set_line_width(1.5);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        for p in [(2.0, 12.0), (11.0, 3.0), (17.0, 9.0), (9.0, 17.0), (7.0, 17.0)] {
            cr.line_to(p.0, p.1);
        }
        cr.close_path();
        let _ = cr.stroke();
        cr.move_to(6.5, 7.5);
        cr.line_to(12.5, 13.5);
        cr.move_to(9.0, 17.0);
        cr.line_to(17.0, 17.0);
        let _ = cr.stroke();
    });
    a
}

impl Ui {
    /// Tabs and global buttons. Returns the row of tools below them.
    pub(super) fn build_ribbon(self: &Rc<Self>) -> gtk::Box {
        let header = gtk::HeaderBar::builder().css_classes(["topbar"]).build();
        header.pack_start(&button("sidebar-show-symbolic", "Show or hide the lists (F9)", "win.nav"));
        header.pack_start(&button("edit-undo-symbolic", "Undo (Ctrl+Z)", "win.undo"));
        header.pack_start(&button("edit-redo-symbolic", "Redo (Ctrl+Shift+Z)", "win.redo"));
        header.set_title_widget(Some(&gtk::StackSwitcher::builder().stack(&self.tabs).build()));
        let menu = gio::Menu::new();
        for (l, a) in [
            ("Connect account…", "win.connect"),
            ("Sync now", "win.sync"),
            ("Delete page…", "win.delete"),
            ("Sign out…", "win.signout"),
        ] {
            menu.append(Some(l), Some(a));
        }
        header.pack_end(
            &gtk::MenuButton::builder()
                .icon_name("open-menu-symbolic")
                .menu_model(&menu)
                .tooltip_text("Menu")
                .valign(gtk::Align::Center)
                .build(),
        );
        self.win.set_titlebar(Some(&header));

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
            self.tabs.add_titled(&s, Some(name), name);
        }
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
        let full = button("view-fullscreen-symbolic", "Full page (F11)", "win.full-page");
        full.set_margin_end(6);
        row.append(&full);
        row
    }

    fn home_tab(&self) -> gtk::Box {
        let s = strip();
        let heads = gio::Menu::new();
        for (l, a) in
            [("Heading 1", "win.h1"), ("Heading 2", "win.h2"), ("Heading 3", "win.h3"), ("Normal text", "win.para")]
        {
            heads.append(Some(l), Some(a));
        }
        s.append(
            &gtk::MenuButton::builder()
                .label("Style")
                .menu_model(&heads)
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build(),
        );
        s.append(&divider());
        for (icon, tip, act) in [
            ("format-text-bold-symbolic", "Bold (Ctrl+B)", "win.bold"),
            ("format-text-italic-symbolic", "Italic (Ctrl+I)", "win.italic"),
            ("format-text-underline-symbolic", "Underline (Ctrl+U)", "win.underline"),
            ("format-text-strikethrough-symbolic", "Strikethrough (Ctrl+Shift+X)", "win.strike"),
        ] {
            s.append(&button(icon, tip, act));
        }
        s.append(&divider());
        for (icon, tip, act) in [
            ("view-list-bullet-symbolic", "Bulleted list (Ctrl+.)", "win.bullet"),
            ("view-list-ordered-symbolic", "Numbered list (Ctrl+/)", "win.number"),
            ("checkbox-checked-symbolic", "To-do (Ctrl+1)", "win.todo"),
        ] {
            s.append(&button(icon, tip, act));
        }
        s
    }

    fn insert_tab(&self) -> gtk::Box {
        let s = strip();
        s.append(&worded("document-new-symbolic", "Page", "New page (Ctrl+N)", "win.new"));
        s.append(&worded("x-office-document-symbolic", "PDF", "Import a PDF to write on (Ctrl+O)", "win.import"));
        s
    }

    fn draw_tab(self: &Rc<Self>) -> gtk::Box {
        let s = strip();
        let tool = |tip: &str, name: &str| {
            let b = gtk::ToggleButton::builder()
                .tooltip_text(tip)
                .focus_on_click(false)
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .action_name("win.tool")
                .action_target(&name.to_variant())
                .build();
            b.update_property(&[gtk::accessible::Property::Label(tip)]);
            b
        };
        let text = tool("Text: click to type (Ctrl+D switches)", "text");
        text.set_label("Text");
        s.append(&text);
        let eraser = tool("Eraser: removes whole strokes", "eraser");
        eraser.set_child(Some(&eraser_icon()));
        s.append(&eraser);
        s.append(&divider());
        s.append(&self.pens_box);
        self.show_pens();
        s.append(&divider());
        let touch = gtk::ToggleButton::builder()
            .label("Draw with touch")
            .tooltip_text("Off: a finger moves the page. A pen always draws")
            .focus_on_click(false)
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .action_name("win.touch")
            .build();
        s.append(&touch);
        s
    }

    fn view_tab(&self) -> gtk::Box {
        let s = strip();
        s.append(&button("zoom-out-symbolic", "Zoom out (Ctrl+minus)", "win.zoom-out"));
        s.append(&button("zoom-in-symbolic", "Zoom in (Ctrl+plus)", "win.zoom-in"));
        s.append(&worded("zoom-original-symbolic", "100%", "Actual size (Ctrl+0)", "win.zoom-reset"));
        s.append(&worded("zoom-fit-best-symbolic", "Fit width", "Fit the page to the window (Ctrl+9)", "win.zoom-fit"));
        s
    }
}
