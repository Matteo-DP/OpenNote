//! Documents one slide at a time.
//!
//! The page underneath stays as it is, with all slides below each other. The
//! desk shows a part of it, so every tool works as on any page, and other
//! clients see an ordinary printout with writing on it. Earlier versions made
//! several pages of a long document; `opennote_core::deck` finds the others by
//! their titles.
use super::*;
use opennote_core::deck::{self, Part, Slide};

/// How a slide is fitted to the window.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) enum Fit {
    #[default]
    Page,
    Width,
    /// As the user zoomed.
    Free,
}

/// A document, and the number and text of its slides.
type Texts = (Vec<Part>, Vec<(usize, String)>);

/// Slides to download before they are needed.
const AHEAD: usize = 6;

/// Pause between slides turned by one long movement on a touchpad.
const TURN: Duration = Duration::from_millis(350);

pub(super) struct Slides {
    /// Those on the open page. Empty when it is shown as a normal page.
    pub all: RefCell<Vec<Slide>>,
    pub at: Cell<usize>,
    pub fit: Cell<Fit>,
    /// Slide to open the next page at; `usize::MAX` is the last.
    pub next: Cell<Option<usize>>,
    /// Zoom of normal pages, while a document is shown.
    pub flat: Cell<f32>,
    /// Neighbouring pages that were read already, and their first pictures.
    pub ahead: RefCell<Vec<(String, Doc)>>,
    pub ahead_pics: RefCell<HashSet<String>>,
    pub bar: gtk::Box,
    entry: gtk::Entry,
    total: gtk::Label,
    turned: Cell<Option<Instant>>,
    pulled: Cell<f64>,
    /// Text of every slide of the document, by number, once searched.
    texts: RefCell<Option<Texts>>,
}

impl Slides {
    pub fn new() -> Slides {
        Slides {
            all: RefCell::default(),
            at: Cell::new(0),
            fit: Cell::default(),
            next: Cell::default(),
            flat: Cell::new(1.0),
            ahead: RefCell::default(),
            ahead_pics: RefCell::default(),
            bar: gtk::Box::builder()
                .css_classes(["slidebar"])
                .halign(gtk::Align::End)
                .valign(gtk::Align::End)
                .visible(false)
                .build(),
            entry: gtk::Entry::builder()
                .width_chars(3)
                .max_width_chars(4)
                .xalign(1.0)
                .tooltip_text("Type a page number")
                .input_purpose(gtk::InputPurpose::Digits)
                .build(),
            total: gtk::Label::new(None),
            turned: Cell::default(),
            pulled: Cell::default(),
            texts: RefCell::default(),
        }
    }
}

impl Ui {
    pub(super) fn in_slides(&self) -> bool {
        !self.slides.all.borrow().is_empty()
    }

    pub(super) fn slides_on(&self) -> bool {
        !self.prefs.is("no-slides")
    }

    // ---- showing ----

    /// Show the open page as slides if it is a document. Called for every new
    /// state of the page.
    pub(super) fn frame_page(self: &Rc<Self>, all: Vec<Slide>) {
        let s = &self.slides;
        let was = self.in_slides();
        let n = all.len();
        *s.all.borrow_mut() = all;
        self.show_page_bar();
        if n == 0 {
            self.desk.set_frame(None);
            if was {
                self.scroll.remove_css_class("slides");
                self.desk.set_level(s.flat.get());
            }
            return;
        }
        if !was {
            self.scroll.add_css_class("slides");
            s.flat.set(self.desk.level());
        }
        s.at.set(s.at.get().min(n - 1));
        self.frame_slide();
        let parts = self.parts();
        let total = parts.last().map_or(n, |p| p.last);
        s.total.set_text(&format!("/ {total}"));
    }

    pub(super) fn show_page_bar(&self) {
        self.slides.bar.set_visible(self.in_slides() && !self.is_hidden("page-bar"));
    }

    /// Point the desk at the current slide.
    fn frame_slide(self: &Rc<Self>) {
        let (at, all) = (self.slides.at.get(), self.slides.all.borrow().clone());
        let frame = {
            let page = self.page.borrow();
            let Some(p) = page.as_ref().filter(|_| at < all.len()) else { return };
            let ink = p.ink.as_ref().map(|i| i.all_bounds()).unwrap_or_default();
            let f = deck::frame_with(&p.blocks(false), ink, &all, at);
            if let Some(ink) = &p.ink {
                ink.set_fence(Some(f));
            }
            f
        };
        self.desk.set_frame(Some(frame));
        self.fit_slide();
        if !self.slides.entry.has_focus() && self.slides.entry.focus_child().is_none() {
            self.slides.entry.set_text(&self.slide_number().to_string());
        }
        // New things go on this slide, not in a text box out of sight.
        let away = self.focus.borrow().as_ref().is_some_and(|o| !self.in_frame(o));
        if away {
            let o = self.focus.take();
            if o.is_some_and(|o| o.view.has_focus()) {
                self.scroll.grab_focus();
            }
        }
        self.near_soon();
        self.look_ahead();
    }

    fn in_frame(&self, o: &Outline) -> bool {
        let o = self.outer(o).unwrap_or_else(|| o.clone());
        let (x, y, _) = o.place();
        self.desk.frame().is_none_or(|f| x < f.0 + f.2 && y >= f.1 - 1.0 && y < f.1 + f.3)
    }

    /// Fit again after the window or the slide changed.
    pub(super) fn fit_slide(&self) {
        let Some(f) = self.desk.frame() else { return };
        let (w, h) = (self.scroll.width() as f32, self.scroll.height() as f32);
        if w < 1.0 || h < 1.0 {
            return;
        }
        let z = match self.slides.fit.get() {
            Fit::Page => (w / f.2).min(h / f.3),
            Fit::Width => w / f.2,
            Fit::Free => return,
        };
        // A hair smaller, so rounding never makes it scroll.
        let z = z * 0.999;
        if (z - self.desk.level()).abs() > 1e-4 {
            self.desk.set_level(z);
        }
    }

    pub(super) fn set_fit(self: &Rc<Self>, fit: Fit) {
        self.slides.fit.set(fit);
        self.fit_slide();
        self.scroll.hadjustment().set_value(0.0);
        self.near_soon();
    }

    /// From the top of which slide to the end of which one to be ready.
    pub(super) fn slides_near(&self) -> Option<(f32, f32)> {
        let all = self.slides.all.borrow();
        let at = self.slides.at.get().min(all.len().checked_sub(1)?);
        let (a, b) = (all[at.saturating_sub(1)].area, all[(at + 2).min(all.len() - 1)].area);
        Some((a.1, b.1 + b.3))
    }

    /// Pictures to have on this computer, most urgent first. Downloads take
    /// far longer than decoding, so this reaches further than `slides_near`.
    pub(super) fn slides_to_fetch(&self) -> Vec<String> {
        let (all, at) = (self.slides.all.borrow(), self.slides.at.get());
        let order = [at, at + 1, at + 2, at.wrapping_sub(1)].into_iter().chain(at + 3..=at + AHEAD);
        order.filter_map(|k| all.get(k)).map(|s| s.src.clone()).collect()
    }

    // ---- going ----

    /// The pages of this document.
    pub(super) fn parts(&self) -> Vec<Part> {
        let Some(id) = self.open_id() else { return vec![] };
        let store = self.store.borrow();
        let section = store.section_of(&id).ok().flatten().unwrap_or_default();
        let pages: Vec<_> = store.pages(&section).unwrap_or_default().into_iter().map(|p| (p.id, p.title)).collect();
        deck::parts(&pages, &id, |p| {
            if p == id {
                return self.slides.all.borrow().len();
            }
            store.page(p).ok().flatten().map_or(0, |d| deck::slides(&d).len())
        })
    }

    /// Number of the current slide in the whole document.
    pub(super) fn slide_number(&self) -> usize {
        let id = self.open_id().unwrap_or_default();
        self.parts().iter().find(|p| p.id == id).map_or(1, |p| p.first) + self.slides.at.get()
    }

    fn set_slide(self: &Rc<Self>, at: usize, bottom: bool) {
        self.slides.at.set(at);
        self.frame_slide();
        self.scroll.hadjustment().set_value(0.0);
        let a = self.scroll.vadjustment();
        let page = a.page_size();
        let size = self.desk.frame().map_or(0.0, |f| (f.3 * self.desk.level()) as f64).max(page);
        // The new size is only known after layout.
        a.set_upper(size);
        a.set_value(if bottom { size - page } else { 0.0 });
    }

    /// Open another page of the document at one of its slides.
    fn open_part(self: &Rc<Self>, id: &str, at: usize) {
        self.slides.next.set(Some(at));
        self.open_page(id);
        self.slides.next.set(None);
        let row = (0..self.pages.n_items())
            .find(|i| lists::row::<PageRow>(self.pages.item(*i)).is_some_and(|r| r.id == id))
            .unwrap_or(gtk::INVALID_LIST_POSITION);
        self.quiet.set(true);
        self.pages_sel.set_selected(row);
        self.quiet.set(false);
    }

    /// The next slide or the one before. Returns false at the end.
    pub(super) fn turn(self: &Rc<Self>, forward: bool, bottom: bool) -> bool {
        let (at, n) = (self.slides.at.get(), self.slides.all.borrow().len());
        if self.ink().is_some_and(|i| i.busy()) {
            return false;
        }
        match forward {
            true if at + 1 < n => self.set_slide(at + 1, false),
            false if at > 0 => self.set_slide(at - 1, bottom),
            _ => {
                let id = self.open_id().unwrap_or_default();
                let parts = self.parts();
                let Some(k) = parts.iter().position(|p| p.id == id) else { return false };
                let to = if forward { Some(k + 1) } else { k.checked_sub(1) };
                let Some(p) = to.and_then(|k| parts.get(k)) else { return false };
                self.open_part(&p.id, if forward { 0 } else { usize::MAX });
            }
        }
        true
    }

    /// Go to a slide by its number in the whole document.
    pub(super) fn go_to_slide(self: &Rc<Self>, n: usize) {
        let parts = self.parts();
        let Some(last) = parts.last().map(|p| p.last) else { return };
        let n = n.clamp(1, last.max(1));
        let Some(p) = parts.iter().find(|p| p.last >= n) else { return };
        let at = n.saturating_sub(p.first);
        if self.open_id().as_ref() == Some(&p.id) {
            self.set_slide(at.min(self.slides.all.borrow().len().saturating_sub(1)), false);
        } else {
            self.open_part(&p.id, at);
        }
    }

    /// Bring a height on the page into view, if it is on another slide.
    pub(super) fn show_height(self: &Rc<Self>, y: f32) {
        let Some(f) = self.desk.frame() else { return };
        if y >= f.1 && y <= f.1 + f.3 {
            return;
        }
        let at = self.slides.all.borrow().iter().rposition(|s| s.area.1 <= y + 20.0).unwrap_or(0);
        if at != self.slides.at.get() {
            self.set_slide(at, false);
        }
    }

    /// Remember which slide was open, for the next time.
    pub(super) fn remember_slide(&self) {
        if let Some(id) = self.open_id().filter(|_| self.in_slides()) {
            let at = self.slides.at.get();
            self.prefs.set(&format!("note:slide:{id}"), &if at == 0 { String::new() } else { at.to_string() });
        }
    }

    /// Where a new block goes when no text on this slide has the cursor.
    pub(super) fn slide_spot(&self) -> Option<(f32, f32)> {
        let f = self.desk.frame().filter(|_| self.focus.borrow().is_none())?;
        Some((f.0 + 40.0, f.1 + 40.0))
    }

    // ---- being ready ----

    /// Near the end of a page, read the next one of the document already.
    fn look_ahead(self: &Rc<Self>) {
        let (at, n) = (self.slides.at.get(), self.slides.all.borrow().len());
        let id = self.open_id().unwrap_or_default();
        if at + 3 <= n && at >= 2 {
            return;
        }
        let parts = self.parts();
        let Some(k) = parts.iter().position(|p| p.id == id) else { return };
        let mut want = vec![];
        if at + 3 > n {
            want.extend(parts.get(k + 1).map(|p| (p.id.clone(), true)));
        }
        if at < 2 {
            want.extend(k.checked_sub(1).map(|k| (parts[k].id.clone(), false)));
        }
        self.slides.ahead.borrow_mut().retain(|a| want.iter().any(|w| w.0 == a.0));
        want.retain(|w| !self.slides.ahead.borrow().iter().any(|a| a.0 == w.0));
        for (of, start) in want {
            let Ok(store) = self.store.borrow().sibling() else { return };
            let (weak, open) = (Rc::downgrade(self), id.clone());
            glib::spawn_future_local(async move {
                let key = of.clone();
                let d = gio::spawn_blocking(move || store.page(&of)).await;
                let Some(ui) = weak.upgrade().filter(|u| u.open_id().as_ref() == Some(&open)) else { return };
                let Ok(Ok(Some(d))) = d else { return };
                let all = deck::slides(&d);
                let near: Vec<_> = if start {
                    all.iter().take(2).map(|s| s.src.clone()).collect()
                } else {
                    all.iter().rev().take(2).map(|s| s.src.clone()).collect()
                };
                ui.slides.ahead_pics.borrow_mut().extend(near);
                let mut ahead = ui.slides.ahead.borrow_mut();
                ahead.retain(|a| a.0 != key);
                ahead.push((key, d));
                drop(ahead);
                ui.near_soon();
            });
        }
    }

    /// A page that was read ahead, if it still counts.
    pub(super) fn read_ahead(&self, id: &str) -> Option<Doc> {
        self.slides.ahead_pics.borrow_mut().clear();
        self.slides.ahead.take().into_iter().find(|a| a.0 == id).map(|a| a.1)
    }

    // ---- searching ----

    /// Find words on the slides of the whole document. Returns false when the
    /// page is no document or text is about to be replaced.
    pub(super) fn find_on_slides(self: &Rc<Self>, words: &str, step: Option<bool>) -> bool {
        if !self.in_slides() {
            return false;
        }
        let parts = self.parts();
        let known = self.slides.texts.borrow().as_ref().is_some_and(|t| t.0 == parts);
        if !known {
            self.read_texts(parts, words.to_string());
            return true;
        }
        let look = words.trim().to_lowercase();
        let now = self.slide_number();
        let hits: Vec<usize> = match &*self.slides.texts.borrow() {
            Some((_, t)) if !look.is_empty() => t.iter().filter(|t| t.1.contains(&look)).map(|t| t.0).collect(),
            _ => vec![],
        };
        let to = match step {
            None => hits.iter().find(|n| **n >= now).or(hits.first()),
            Some(true) => hits.iter().find(|n| **n > now).or(hits.first()),
            Some(false) => hits.iter().rev().find(|n| **n < now).or(hits.last()),
        };
        let text = match to {
            None if look.is_empty() => String::new(),
            None => "Nothing".into(),
            Some(n) => format!("{} of {}", hits.iter().position(|h| h == n).unwrap_or(0) + 1, hits.len()),
        };
        if let Some(n) = to.filter(|n| **n != now) {
            self.go_to_slide(*n);
        }
        self.mark_words(&[words]);
        self.finder.count.set_text(&text);
        true
    }

    pub(super) fn forget_texts(&self) {
        self.slides.texts.take();
    }

    fn read_texts(self: &Rc<Self>, parts: Vec<Part>, words: String) {
        self.save();
        let Ok(store) = self.store.borrow().sibling() else { return };
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let of = parts.clone();
            let work = move || {
                let mut v = vec![];
                for p in &of {
                    let Ok(Some(d)) = store.page(&p.id) else { continue };
                    let all = deck::slides(&d);
                    let mut texts: Vec<String> = all.iter().map(|s| s.text.to_lowercase()).collect();
                    // What was typed belongs to the slide it is on.
                    for i in d.items.iter().filter(|i| i.outline) {
                        let k = all.iter().rposition(|s| s.area.1 <= i.y + 20.0).unwrap_or(0);
                        let Some(t) = texts.get_mut(k) else { continue };
                        for u in &i.units {
                            t.push('\n');
                            let mut s = String::new();
                            u.plain(&mut s);
                            t.push_str(&s.to_lowercase());
                        }
                    }
                    v.extend(texts.into_iter().enumerate().map(|(k, t)| (p.first + k, t)));
                }
                v
            };
            let Ok(v) = gio::spawn_blocking(work).await else { return };
            let Some(ui) = weak.upgrade() else { return };
            // The document may have changed or closed; then this is no use.
            if ui.parts() == parts {
                *ui.slides.texts.borrow_mut() = Some((parts, v));
                if ui.finder.entry.text() == words {
                    ui.find_on_slides(&words, None);
                } else {
                    ui.find_again(true);
                }
            }
        });
    }

    // ---- controls ----

    pub(super) fn slide_action(self: &Rc<Self>, what: &str) {
        if !self.in_slides() {
            return self.say(match self.slides_on() {
                true => "This page is not a document with slides",
                false => "Turn on View › Slides first",
            });
        }
        match what {
            "next" => drop(self.turn(true, false)),
            "previous" => drop(self.turn(false, false)),
            "first" => self.go_to_slide(1),
            "last" => self.go_to_slide(usize::MAX),
            "fit" => self.set_fit(if self.slides.fit.get() == Fit::Page { Fit::Width } else { Fit::Page }),
            "overview" => self.toggle_overview(),
            "text" => {
                let text = self.slides.all.borrow()[self.slides.at.get()].text.clone();
                if text.is_empty() {
                    return self.say("This page has no text to copy");
                }
                self.win.clipboard().set_text(&text);
                self.say("Copied the text of this page");
            }
            n => {
                if let Ok(n) = n.parse() {
                    self.go_to_slide(n);
                }
            }
        }
    }

    /// Slide view on or off, for every document on this computer.
    pub(super) fn switch_slides(self: &Rc<Self>, on: bool) {
        self.save();
        self.remember_slide();
        self.close_overview();
        let top = self.slides.all.borrow().get(self.slides.at.get()).map(|s| s.area.1);
        let height = (self.scroll.vadjustment().value() as f32 + 60.0) / self.desk.level();
        self.prefs.set("no-slides", if on { "" } else { "1" });
        let Some((id, doc)) = self.page.borrow().as_ref().map(|p| (p.id.clone(), Doc::clone(&p.prev))) else { return };
        if doc.items.is_empty() {
            return;
        }
        // Stay at the same place of the document.
        if on {
            let all = deck::slides(&doc);
            self.slides.at.set(all.iter().rposition(|s| s.area.1 <= height).unwrap_or(0));
        }
        self.show(&id, doc);
        let a = self.scroll.vadjustment();
        let to = top.filter(|_| !on).map_or(0.0, |y| ((y - 12.0) * self.desk.level()) as f64);
        a.set_upper((to + a.page_size()).max(a.upper()));
        a.set_value(to);
        self.near_soon();
    }

    /// As if the hand had rested for a while, for tests.
    pub(super) fn slides_rest(&self) {
        self.slides.turned.set(None);
        self.slides.pulled.set(0.0);
    }

    /// Turn by wheel or touchpad at the edge of a slide. Returns whether the
    /// movement was used.
    pub(super) fn pull(self: &Rc<Self>, dy: f64, smooth: bool) -> bool {
        if !self.in_slides() || dy == 0.0 {
            return false;
        }
        let (a, s) = (self.scroll.vadjustment(), &self.slides);
        let edge = if dy > 0.0 { a.value() + a.page_size() >= a.upper() - 1.0 } else { a.value() <= 0.0 };
        if !edge {
            s.pulled.set(0.0);
            return false;
        }
        if smooth {
            if s.turned.get().is_some_and(|t| t.elapsed() < TURN) {
                return true; // the tail of the movement that turned the slide
            }
            let sum = if s.pulled.get() * dy < 0.0 { dy } else { s.pulled.get() + dy };
            s.pulled.set(sum);
            if sum.abs() < 50.0 {
                return true;
            }
        }
        s.pulled.set(0.0);
        s.turned.set(Some(Instant::now()));
        self.turn(dy > 0.0, true);
        true
    }

    /// Move over a slide that is taller than the window. Returns false when
    /// there is nothing left to see on that side.
    fn scroll_slide(&self, down: bool) -> bool {
        let a = self.scroll.vadjustment();
        let end = (a.upper() - a.page_size()).max(0.0);
        let to = (a.value() + if down { 0.2 } else { -0.2 } * a.page_size()).clamp(0.0, end);
        let moves = (to - a.value()).abs() > 1.0;
        if moves {
            a.set_value(to);
        }
        moves
    }

    /// Keys for paging. Returns whether the key was used.
    pub(super) fn slide_key(self: &Rc<Self>, key: gdk::Key, mods: gdk::ModifierType) -> bool {
        use gdk::Key;
        let busy = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK;
        if !self.in_slides() || mods.intersects(busy) {
            return false;
        }
        if self.overview.is_visible() {
            if key == Key::Escape {
                self.close_overview();
                return true;
            }
            return false;
        }
        let at = gtk::prelude::GtkWindowExt::focus(&self.win);
        // Arrows turn pages wherever the focus is, unless something there has
        // its own use for them.
        let along = matches!(key, Key::Left | Key::Right | Key::KP_Left | Key::KP_Right);
        let across = matches!(key, Key::Up | Key::Down | Key::KP_Up | Key::KP_Down);
        if (along || across) && mods.contains(gdk::ModifierType::SHIFT_MASK) {
            return false;
        }
        if along || across {
            let inside = |t: glib::Type| at.as_ref().is_some_and(|w| w.type_().is_a(t) || w.ancestor(t).is_some());
            let list = inside(gtk::ListView::static_type());
            let own = [
                gtk::TextView::static_type(),
                gtk::Text::static_type(),
                gtk::Popover::static_type(),
                gtk::Range::static_type(),
                gtk::GridView::static_type(),
            ];
            if own.into_iter().any(inside) || (list && across) {
                return false;
            }
            let forward = matches!(key, Key::Right | Key::KP_Right | Key::Down | Key::KP_Down);
            if along {
                self.turn(forward, false);
            } else if !self.scroll_slide(forward) {
                self.turn(forward, true);
            }
            return true;
        }
        // Lists, menus and other fields have their own use for these.
        let on_page = at.as_ref().is_none_or(|w| w == &self.scroll || w.is_ancestor(&self.scroll));
        let button = at.as_ref().is_some_and(|w| w.is_ancestor(&self.slides.bar) && !w.is::<gtk::Text>());
        if !on_page && !button {
            return false;
        }
        let typing = at.is_some_and(|w| w.is::<gtk::TextView>() || w.is::<gtk::Text>());
        let to = match key {
            Key::Page_Down | Key::KP_Page_Down => "next",
            Key::Page_Up | Key::KP_Page_Up => "previous",
            _ if typing => return false,
            Key::space if !button => "next",
            Key::BackSpace if !button => "previous",
            Key::Home => "first",
            Key::End => "last",
            _ => return false,
        };
        self.slide_action(to);
        true
    }

    pub(super) fn build_slides(self: &Rc<Self>) -> &gtk::Box {
        let s = &self.slides;
        for (icon, tip, act) in [
            ("grid", "All pages (Ctrl+Alt+G)", "win.slide::overview"),
            ("fit-page", "Whole page, or full width", "win.slide::fit"),
            ("back", "Previous page (← or Page Up)", "win.slide::previous"),
        ] {
            s.bar.append(&ribbon::button(icon, tip, act));
        }
        s.bar.append(&s.entry);
        s.bar.append(&s.total);
        s.bar.append(&ribbon::button("forward", "Next page (→ or Page Down)", "win.slide::next"));
        s.entry.connect_activate(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |e| {
                let n = e.text().trim().parse::<usize>();
                ui.scroll.grab_focus();
                if let Ok(n) = n {
                    ui.go_to_slide(n);
                }
                ui.slides.entry.set_text(&ui.slide_number().to_string());
            }
        ));
        self.scroll.set_focusable(true);
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        wheel.connect_scroll(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |c, _, dy| {
                let zoom = c.current_event_state().contains(gdk::ModifierType::CONTROL_MASK);
                match !zoom && ui.pull(dy, c.unit() == gdk::ScrollUnit::Surface) {
                    true => glib::Propagation::Stop,
                    false => glib::Propagation::Proceed,
                }
            }
        ));
        self.scroll.add_controller(wheel);
        let swipe =
            gtk::GestureSwipe::builder().touch_only(true).propagation_phase(gtk::PropagationPhase::Capture).build();
        swipe.connect_swipe(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_, x, y| {
                let a = ui.scroll.hadjustment();
                let free = a.upper() > a.page_size() + 1.0; // then a finger moves the slide
                if ui.in_slides() && !free && !ui.touch_draws.get() && x.abs() > 300.0 && x.abs() > y.abs() * 1.5 {
                    ui.turn(x < 0.0, false);
                }
            }
        ));
        self.scroll.add_controller(swipe);
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, mods| match ui.slide_key(key, mods) {
                true => glib::Propagation::Stop,
                false => glib::Propagation::Proceed,
            }
        ));
        self.win.add_controller(keys);
        &s.bar
    }

    /// Fill the page with writing and time what a user would wait for. With
    /// `--demo --timing --do sample-pdf::30 --do measure-slides`.
    pub(super) fn measure_slides(self: &Rc<Self>) {
        let Some(ink) = self.ink().filter(|_| self.in_slides()) else { return };
        let strokes: Vec<_> = (0..84).flat_map(|k| demo::scribble(12, k)).take(6000).collect();
        ink.insert(strokes, 60.0, 130.0);
        self.save();
        let time = |what: &str, f: &dyn Fn()| {
            let mut v: Vec<_> = (0..20)
                .map(|_| {
                    let t = Instant::now();
                    f();
                    t.elapsed()
                })
                .collect();
            v.sort();
            println!("{what}: median {:.2?}, longest {:.2?}", v[10], v[19]);
        };
        time("turn a slide", &|| {
            self.turn(self.slides.at.get() == 0, false);
        });
        time("save aside, on this thread", &|| {
            self.save();
            self.touch();
            self.save_aside();
        });
        time("save and wait", &|| {
            self.touch();
            self.save();
        });
    }
}
