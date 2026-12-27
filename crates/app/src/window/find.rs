//! Finding and replacing on the open page.
use super::*;
use crate::editor::find::Range;

pub(super) struct FindBar {
    pub(super) bar: gtk::Revealer,
    pub(super) entry: gtk::Entry,
    with: gtk::Entry,
    pub(super) count: gtk::Label,
    second: gtk::Box,
    /// Text boxes and cells with hits, and which hit is shown.
    hits: RefCell<Vec<(Outline, Vec<Range>)>>,
    at: Cell<usize>,
}

impl FindBar {
    pub fn new() -> FindBar {
        let entry = |hint: &str| gtk::Entry::builder().placeholder_text(hint).width_chars(22).build();
        FindBar {
            bar: gtk::Revealer::builder()
                .halign(gtk::Align::End)
                .valign(gtk::Align::Start)
                .transition_type(gtk::RevealerTransitionType::SlideDown)
                .build(),
            entry: entry("Find on this page"),
            with: entry("Replace with"),
            count: gtk::Label::builder().width_chars(8).css_classes(["snippet"]).build(),
            second: gtk::Box::builder().spacing(4).build(),
            hits: RefCell::default(),
            at: Cell::new(0),
        }
    }
}

impl Ui {
    pub(super) fn build_find(self: &Rc<Self>) -> &gtk::Revealer {
        let f = &self.finder;
        let first = gtk::Box::builder().spacing(4).build();
        first.append(&f.entry);
        first.append(&f.count);
        for (icon, tip, act) in [
            ("up", "Previous (Shift+Enter)", "win.find-previous"),
            ("down", "Next (Enter)", "win.find-next"),
            ("find-replace", "Replace (Ctrl+H)", "win.replace"),
            ("close", "Close (Esc)", "win.find-close"),
        ] {
            first.append(&ribbon::button(icon, tip, act));
        }
        f.second.append(&f.with);
        for (label, act) in [("Replace", "win.replace-one"), ("Replace all", "win.replace-all")] {
            let b = gtk::Button::builder().label(label).action_name(act).css_classes(["flat", "tool"]).build();
            f.second.append(&b);
        }
        f.second.set_visible(false);
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).css_classes(["find"]).build();
        col.append(&first);
        col.append(&f.second);
        f.bar.set_child(Some(&col));
        f.entry.connect_changed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_| ui.find_again(true)
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, mods| {
                match key {
                    gdk::Key::Escape => ui.close_find(),
                    gdk::Key::Return | gdk::Key::KP_Enter if ui.finder.with.has_focus() => ui.replace_one(),
                    gdk::Key::Return | gdk::Key::KP_Enter => {
                        ui.find_step(!mods.contains(gdk::ModifierType::SHIFT_MASK))
                    }
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        f.bar.add_controller(keys);
        &f.bar
    }

    pub(super) fn open_find(self: &Rc<Self>, replace: bool) {
        let f = &self.finder;
        // Start with the selected words.
        let o = self.focus.borrow().clone();
        if let Some((a, b)) = o.as_ref().and_then(|o| o.buffer().selection_bounds())
            && a.line() == b.line()
        {
            f.entry.set_text(&o.unwrap().buffer().text(&a, &b, false));
        }
        self.forget_texts();
        f.second.set_visible(replace || (f.bar.reveals_child() && f.second.is_visible()));
        f.bar.set_reveal_child(true);
        f.entry.grab_focus();
        self.find_again(true);
    }

    pub(super) fn close_find(self: &Rc<Self>) {
        self.finder.bar.set_reveal_child(false);
        self.finder.second.set_visible(false);
        self.clear_marks();
        let o = self.focus.borrow().clone();
        if let Some(o) = o {
            o.view.grab_focus();
        }
    }

    pub(super) fn clear_marks(&self) {
        for (o, _) in self.finder.hits.take() {
            o.mark("x:found", &[]);
            o.mark("x:here", &[]);
        }
    }

    /// All text on the page, in order, cells included.
    pub(super) fn texts(&self) -> Vec<Outline> {
        self.page.borrow().iter().flat_map(|p| p.outlines()).flat_map(|o| o.with_cells()).collect()
    }

    /// Look for the words again. `first` goes to the first hit.
    pub(super) fn find_again(self: &Rc<Self>, first: bool) {
        let words = self.finder.entry.text();
        if !self.finder.second.is_visible() && self.find_on_slides(&words, None) {
            return;
        }
        self.mark_words(&[words.as_str()]);
        if first {
            self.finder.at.set(0);
        }
        self.show_hit();
    }

    /// Mark words on the page. Returns how many there are.
    pub(super) fn mark_words(&self, words: &[&str]) -> usize {
        self.clear_marks();
        let mut hits = vec![];
        for o in self.texts() {
            let mut r: Vec<Range> = words.iter().filter(|w| !w.is_empty()).flat_map(|w| o.find(w)).collect();
            r.sort();
            if !r.is_empty() {
                o.mark("x:found", &r);
                hits.push((o, r));
            }
        }
        let n = hits.iter().map(|h| h.1.len()).sum();
        *self.finder.hits.borrow_mut() = hits;
        n
    }

    pub(super) fn first_hit(&self) -> Option<(Outline, i32)> {
        self.finder.hits.borrow().first().map(|(o, r)| (o.clone(), r[0].0))
    }

    fn hit(&self) -> Option<(Outline, Range)> {
        let hits = self.finder.hits.borrow();
        let all = hits.iter().flat_map(|(o, r)| r.iter().map(move |r| (o, *r)));
        all.clone().nth(self.finder.at.get()).map(|(o, r)| (o.clone(), r))
    }

    fn show_hit(self: &Rc<Self>) {
        let f = &self.finder;
        let n: usize = f.hits.borrow().iter().map(|h| h.1.len()).sum();
        f.at.set(f.at.get().min(n.saturating_sub(1)));
        f.count.set_text(&match n {
            0 if f.entry.text().is_empty() => String::new(),
            0 => "Nothing".into(),
            _ => format!("{} of {n}", f.at.get() + 1),
        });
        f.hits.borrow().iter().for_each(|h| h.0.mark("x:here", &[]));
        if let Some((o, r)) = self.hit() {
            o.mark("x:here", &[r]);
            self.scroll_to(&o, r.0);
        }
    }

    /// Bring a place in the text into view.
    pub(super) fn scroll_to(self: &Rc<Self>, o: &Outline, offset: i32) {
        self.show_height(self.outer(o).unwrap_or_else(|| o.clone()).place().1);
        let r = o.place_of(offset);
        let p = gtk::graphene::Point::new(r.x() as f32, (r.y() + r.height() / 2) as f32);
        let Some(p) = o.view.compute_point(&self.desk, &p) else { return };
        for (a, at) in [(self.scroll.hadjustment(), p.x()), (self.scroll.vadjustment(), p.y())] {
            let (at, from, size) = (at as f64, a.value(), a.page_size());
            if at < from + 40.0 || at > from + size - 60.0 {
                a.set_value(at - size / 3.0);
            }
        }
    }

    pub(super) fn find_step(self: &Rc<Self>, forward: bool) {
        if !self.finder.second.is_visible() && self.find_on_slides(&self.finder.entry.text(), Some(forward)) {
            return;
        }
        // The page may have changed since.
        self.find_again(false);
        let n: usize = self.finder.hits.borrow().iter().map(|h| h.1.len()).sum();
        if n > 0 {
            let at = self.finder.at.get();
            self.finder.at.set(if forward { (at + 1) % n } else { (at + n - 1) % n });
            self.show_hit();
        }
    }

    pub(super) fn replace_one(self: &Rc<Self>) {
        self.find_again(false);
        if let Some((o, r)) = self.hit() {
            o.replace(&[r], &self.finder.with.text());
            self.find_again(false);
        }
    }

    pub(super) fn replace_all(self: &Rc<Self>) {
        self.find_again(false);
        let with = self.finder.with.text();
        let hits = self.finder.hits.take();
        let n: usize = hits.iter().map(|h| h.1.len()).sum();
        hits.iter().for_each(|(o, r)| o.replace(r, &with));
        self.find_again(true);
        self.say(&format!("Replaced {n}"));
    }

    /// Words in the selection, or on the page.
    pub(super) fn count_words(self: &Rc<Self>) {
        let count = |t: &str| t.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
        let plural = |n: usize, s: &str| format!("{n} {s}{}", if n == 1 { "" } else { "s" });
        let o = self.focus.borrow().clone();
        let picked = o.and_then(|o| {
            let (a, b) = o.buffer().selection_bounds()?;
            Some(o.buffer().text(&a, &b, false).to_string())
        });
        let Some(d) = self.current() else { return };
        let all = d.plain();
        let mut s = plural(count(&all), "word");
        s += &format!(", {} on this page", plural(all.chars().filter(|c| !c.is_whitespace()).count(), "character"));
        if let Some(p) = picked {
            s = format!("{} selected; {s}", plural(count(&p), "word"));
        }
        if !d.ink.is_empty() {
            s += &format!(", {} of handwriting", plural(d.ink.len(), "stroke"));
        }
        self.say(&s);
    }
}
