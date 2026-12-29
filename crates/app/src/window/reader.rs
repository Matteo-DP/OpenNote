//! Reading a page without distraction: large text, wide spacing, and one line
//! at a time.
use super::*;

struct Reader {
    view: gtk::TextView,
    size: Cell<f64>,
    wide: Cell<bool>,
    one: Cell<bool>,
}

impl Reader {
    fn tag(&self, name: &str) -> gtk::TextTag {
        self.view.buffer().tag_table().lookup(name).unwrap()
    }
    fn refresh(&self) {
        let all = self.tag("all");
        all.set_size_points(self.size.get());
        all.set_letter_spacing(if self.wide.get() { (self.size.get() * 140.0) as i32 } else { 0 });
        let gap = (self.size.get() * if self.wide.get() { 0.9 } else { 0.35 }) as i32;
        self.view.set_pixels_inside_wrap(gap);
        self.view.set_pixels_below_lines(gap * 2);
        self.show_line();
    }
    /// Dim everything but the line with the cursor.
    fn show_line(&self) {
        let b = self.view.buffer();
        let dim = self.tag("dim");
        b.remove_tag(&dim, &b.start_iter(), &b.end_iter());
        if !self.one.get() {
            return;
        }
        let mut a = b.iter_at_offset(b.cursor_position());
        self.view.backward_display_line_start(&mut a);
        let mut z = a;
        self.view.forward_display_line_end(&mut z);
        b.apply_tag(&dim, &b.start_iter(), &a);
        b.apply_tag(&dim, &z, &b.end_iter());
        self.view.scroll_to_iter(&mut a, 0.0, true, 0.0, 0.4);
    }
    fn step(&self, down: bool) {
        let b = self.view.buffer();
        let mut it = b.iter_at_offset(b.cursor_position());
        let moved =
            if down { self.view.forward_display_line(&mut it) } else { self.view.backward_display_line(&mut it) };
        if moved || !down {
            b.place_cursor(&it);
        }
        self.show_line();
    }
}

/// Plain signs for lists and tasks, as they look on a page.
fn marks(line: &str) -> String {
    let body = line.trim_start();
    let lead = &line[..line.len() - body.len()];
    let signs = [("[x] ", "☑ "), ("[ ] ", "☐ "), ("- ", "• ")];
    match signs.iter().find_map(|(a, b)| Some((b, body.strip_prefix(a)?))) {
        Some((sign, rest)) => format!("{lead}{sign}{rest}"),
        None => line.into(),
    }
}

impl Ui {
    pub(super) fn open_reader(self: &Rc<Self>) -> Option<gtk::Window> {
        let d = self.current()?;
        let text = opennote_core::export::to_text(&Doc { ink: vec![], ..d.clone() });
        if d.plain().trim().is_empty() {
            self.say("This page has no typed text to read");
            return None;
        }
        let view = gtk::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(40)
            .bottom_margin(300)
            .left_margin(20)
            .right_margin(20)
            .build();
        let text: Vec<String> = text.lines().map(marks).collect();
        let text = text.join("\n");
        let b = view.buffer();
        b.create_tag(Some("all"), &[]);
        b.create_tag(Some("dim"), &[("foreground-rgba", &gdk::RGBA::new(0.5, 0.5, 0.5, 0.35))]);
        b.insert_with_tags_by_name(&mut b.end_iter(), &text, &["all"]);
        b.place_cursor(&b.start_iter());
        let r = Rc::new(Reader { view, size: Cell::new(22.0), wide: Cell::new(false), one: Cell::new(false) });
        r.refresh();
        let bar = gtk::HeaderBar::builder().css_classes(["topbar"]).build();
        let button = |label: &str, tip: &str, f: Box<dyn Fn(&Reader)>| {
            let b = gtk::Button::builder().label(label).tooltip_text(tip).css_classes(["flat", "tool"]).build();
            b.set_focus_on_click(false);
            let r = Rc::downgrade(&r);
            b.connect_clicked(move |_| {
                if let Some(r) = r.upgrade() {
                    f(&r);
                    r.refresh();
                }
            });
            bar.pack_start(&b);
        };
        button("A−", "Smaller text", Box::new(|r| r.size.set((r.size.get() - 3.0).max(12.0))));
        button("A+", "Larger text", Box::new(|r| r.size.set((r.size.get() + 3.0).min(60.0))));
        button("Spacing", "More room between letters and lines", Box::new(|r| r.wide.set(!r.wide.get())));
        button("One line", "Show one line at a time; arrows move on", Box::new(|r| r.one.set(!r.one.get())));
        let scroll = gtk::ScrolledWindow::builder()
            .child(&r.view)
            .css_classes(["reader"])
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let paper = gtk::Button::builder().label("Paper").tooltip_text("Dark, sepia or white").build();
        paper.set_css_classes(&["flat", "tool"]);
        paper.connect_clicked(glib::clone!(
            #[weak]
            scroll,
            move |_| {
                let next = match () {
                    _ if scroll.has_css_class("sepia") => "white",
                    _ if scroll.has_css_class("white") => "",
                    _ => "sepia",
                };
                scroll.set_css_classes(&["reader", next]);
            }
        ));
        bar.pack_start(&paper);
        let w = gtk::Window::builder()
            .title("Reader")
            .transient_for(&self.win)
            .titlebar(&bar)
            .default_width(820)
            .default_height(700)
            .child(&scroll)
            .build();
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        // The window keeps the reader, until it closes.
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            w,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                match key {
                    gdk::Key::Escape => w.close(),
                    gdk::Key::Down | gdk::Key::space if r.one.get() => r.step(true),
                    gdk::Key::Up if r.one.get() => r.step(false),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        w.add_controller(keys);
        w.present();
        Some(w)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn signs_become_marks() {
        let m = super::marks;
        assert_eq!((m("[x] a"), m("  - b"), m("a - b")), ("☑ a".into(), "  • b".into(), "a - b".into()));
    }
}
