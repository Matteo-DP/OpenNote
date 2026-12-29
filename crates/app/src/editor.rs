//! One text outline: a GtkTextView whose paragraphs mirror `doc::Line`s.
//!
//! Character styles are text tags. Paragraph data lives in `State::metas`, one
//! entry per buffer line, kept in step by the insert and delete signals. The
//! buffer always ends in one spare empty line that is not part of the page.
use crate::{
    paper,
    table::{TableView, WeakTable},
};
use gtk::{gdk, glib, graphene, pango, prelude::*, subclass::prelude::*};
use opennote_core::{
    doc::*,
    html,
    tags::{self, Tag},
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashSet,
    rc::Rc,
};

pub mod find;
pub mod format;
mod link;

const STEP: i32 = 26;

#[derive(Clone, Default)]
struct Meta {
    /// Paragraph attributes; `runs` stays empty.
    line: Line,
    unit: String,
    opaque: Option<Unit>,
    table: Option<TableView>,
}

impl Meta {
    fn gutter(&self) -> i32 {
        let list = if self.line.kind.is_list() { (self.line.indent as i32 + 1) * STEP } else { 0 };
        list + self.line.tags().len() as i32 * STEP
    }
}

#[derive(Default)]
pub struct State {
    metas: RefCell<Vec<Meta>>,
    loading: Cell<bool>,
    touched: Cell<Option<(usize, usize)>>,
    /// Style chosen without a selection, valid at one offset.
    typing: RefCell<Option<(i32, Style)>>,
    /// The same, for text that is being inserted right now.
    landing: RefCell<Option<(i32, Style)>>,
    /// Left, top and width on the page.
    place: Cell<(f32, f32, f32)>,
    hooks: OnceCell<Rc<Hooks>>,
    /// Set for table cells, which hold plain paragraphs only.
    parent: Option<WeakTable>,
}

/// What an outline needs from the page around it.
#[allow(clippy::type_complexity)] // the names say what they are
pub struct Hooks {
    /// The widget for a unit that is not text.
    pub embed: Box<dyn Fn(&Unit, &View) -> gtk::Widget>,
    /// A text box or cell was made.
    pub created: Box<dyn Fn(&Outline)>,
    pub changed: Box<dyn Fn()>,
    pub focused: Box<dyn Fn(&Outline)>,
    /// The cursor or the style at it changed.
    pub moved: Box<dyn Fn(&Outline)>,
    /// Called before and after a change that is a step of its own in undo.
    pub reshaped: Box<dyn Fn()>,
    /// Added to the right-click menu for a place in the text.
    /// A link was chosen. It can come from other people.
    pub follow: Box<dyn Fn(&str)>,
    pub menu: Box<dyn Fn(&Outline, i32) -> gtk::gio::Menu>,
}

impl Hooks {
    pub fn none() -> Hooks {
        Hooks {
            embed: Box::new(|_, _| gtk::Label::new(None).upcast()),
            created: Box::new(|_| {}),
            changed: Box::new(|| {}),
            focused: Box::new(|_| {}),
            moved: Box::new(|_| {}),
            reshaped: Box::new(|| {}),
            follow: Box::new(|_| {}),
            menu: Box::new(|_, _| gtk::gio::Menu::new()),
        }
    }
}

fn new_id() -> String {
    thread_local!(static N: Cell<u64> = Cell::new(glib::real_time() as u64));
    N.with(|n| {
        n.set(n.get() + 1);
        format!("new:{:x}", n.get())
    })
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct NoteView {
        pub state: OnceCell<Rc<State>>,
        /// Frames left in which to look at the height of tables.
        pub fitting: Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for NoteView {
        const NAME: &'static str = "OpenNoteNoteView";
        type Type = super::NoteView;
        type ParentType = gtk::TextView;
    }
    impl ObjectImpl for NoteView {}
    impl WidgetImpl for NoteView {
        fn size_allocate(&self, w: i32, h: i32, baseline: i32) {
            self.parent_size_allocate(w, h, baseline);
            self.fit_tables();
        }
    }
    impl TextViewImpl for NoteView {
        fn snapshot_layer(&self, layer: gtk::TextViewLayer, snapshot: gtk::Snapshot) {
            if layer == gtk::TextViewLayer::BelowText
                && let Some(st) = self.state.get()
            {
                self.markers(&st.metas.borrow(), &snapshot);
            }
            self.parent_snapshot_layer(layer, snapshot);
        }
    }

    impl NoteView {
        /// GTK measures a line once, but cells find their height some frames
        /// later. Look again for a while after every layout.
        pub fn fit_tables(&self) {
            let any = self
                .state
                .get()
                .is_some_and(|s| s.metas.try_borrow().is_ok_and(|m| m.iter().any(|m| m.table.is_some())));
            let idle = self.fitting.get() == 0;
            if any {
                self.fitting.set(20);
            }
            if !any || !idle {
                return;
            }
            self.obj().add_tick_callback(|view, _| {
                let left = &view.imp().fitting;
                left.set(left.get().saturating_sub(1));
                let buf = view.buffer();
                for n in view.imp().short_lines() {
                    if let Some(a) = buf.iter_at_line(n as i32) {
                        let mut b = a;
                        b.forward_to_line_end();
                        // Any change of a tag with a size measures it again.
                        let t = tag(&buf, "p:again");
                        buf.apply_tag(&t, &a, &b);
                        buf.remove_tag(&t, &a, &b);
                    }
                }
                // The text knows its new height before the view asks for it.
                let width = view.width().max(view.measure(gtk::Orientation::Horizontal, -1).0);
                if view.measure(gtk::Orientation::Vertical, width).1 > view.height() + 6 {
                    view.queue_resize();
                }
                if left.get() == 0 { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
            });
        }

        /// Lines lower than the table in them.
        fn short_lines(&self) -> Vec<usize> {
            let Some(metas) = self.state.get().and_then(|s| s.metas.try_borrow().ok()) else { return vec![] };
            let view = self.obj();
            let tables = metas.iter().enumerate().filter_map(|(n, m)| Some((n, m.table.as_ref()?.widget())));
            tables
                .filter_map(|(n, t)| {
                    let need = t
                        .measure(
                            gtk::Orientation::Vertical,
                            t.width().max(t.measure(gtk::Orientation::Horizontal, -1).0),
                        )
                        .1;
                    let (_, has) = view.line_yrange(&view.buffer().iter_at_line(n as i32)?);
                    (has < need).then_some(n)
                })
                .collect()
        }

        /// Bullets, numbers and check boxes, for visible lines only.
        fn markers(&self, metas: &[Meta], snap: &gtk::Snapshot) {
            let view = self.obj();
            let area = view.visible_rect();
            let (mut it, _) = view.line_at_y(area.y());
            let ink = paper::ink(&gdk::RGBA::new(0.1, 0.1, 0.1, 1.0));
            loop {
                let n = it.line() as usize;
                let (y, _) = view.line_yrange(&it);
                if y > area.y() + area.height() {
                    break;
                }
                let Some(m) = metas.get(n) else { break };
                let text = match m.line.kind {
                    Kind::Bullet => ["•", "◦", "▪"][m.line.indent as usize % 3].to_string(),
                    Kind::Number => ordinal(metas, n),
                    _ => String::new(),
                };
                let at = |x: f32, y: f32| graphene::Point::new(x, y);
                let first = view.iter_location(&it);
                if !text.is_empty() {
                    let l = view.create_pango_layout(Some(&text));
                    let x = (m.line.indent as i32 + 1) * STEP - 7 - l.pixel_size().0;
                    snap.save();
                    snap.translate(&at(x as f32, y as f32 + (first.height() - l.pixel_size().1).max(0) as f32 / 2.0));
                    snap.append_layout(&l, &ink);
                    snap.restore();
                }
                let tags = m.line.tags();
                for (k, (tag, done)) in tags.iter().enumerate() {
                    let x = (m.gutter() - (tags.len() - k) as i32 * STEP + 3) as f32;
                    let r = graphene::Rect::new(x, y as f32 + (first.height() as f32 - 14.0) / 2.0, 14.0, 14.0);
                    let colour = paper::ink(&gdk::RGBA::parse(tag.colour).unwrap_or(gdk::RGBA::BLACK));
                    let sign = |sign: &str, colour: &gdk::RGBA| {
                        let l = view.create_pango_layout(Some(sign));
                        let (w, h) = l.pixel_size();
                        snap.save();
                        snap.translate(&at(r.x() + (14.0 - w as f32) / 2.0, r.y() + (14.0 - h as f32) / 2.0));
                        snap.append_layout(&l, colour);
                        snap.restore();
                    };
                    let rr = gtk::gsk::RoundedRect::from_rect(r, 3.5);
                    if !tag.sign.is_empty() {
                        sign(tag.sign, &colour);
                    } else if *done {
                        snap.push_rounded_clip(&rr);
                        snap.append_color(&colour, &r);
                        snap.pop();
                        sign("✓", &paper::text_on(&colour));
                    } else {
                        snap.append_border(&rr, &[1.5; 4], &[colour; 4]);
                    }
                }
                if !it.forward_line() {
                    break;
                }
            }
        }
    }

    fn ordinal(metas: &[Meta], n: usize) -> String {
        let me = &metas[n].line;
        let mut k = 1;
        for m in metas[..n].iter().rev() {
            if !m.line.kind.is_list() || m.line.indent < me.indent {
                break;
            }
            if m.line.indent == me.indent {
                if m.line.kind != me.kind {
                    break;
                }
                k += 1;
            }
        }
        if me.indent % 2 == 1 && k <= 26 { format!("{}.", (b'a' + k as u8 - 1) as char) } else { format!("{k}.") }
    }
}

glib::wrapper! {
    pub struct NoteView(ObjectSubclass<imp::NoteView>)
        @extends gtk::TextView, gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleText, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

/// Look a tag up by name, creating it from its description when missing.
/// Names: `b i u s sup sub`, `css:…`, `href:…`, paragraph tags `p:…`, and
/// `x:…` for marks that are not part of the text.
fn tag(buf: &gtk::TextBuffer, name: &str) -> gtk::TextTag {
    let table = buf.tag_table();
    if let Some(t) = table.lookup(name) {
        return t;
    }
    let t = gtk::TextTag::new(Some(name));
    match name {
        "b" => t.set_weight(700),
        "i" => t.set_style(pango::Style::Italic),
        "u" => t.set_underline(pango::Underline::Single),
        "s" => t.set_strikethrough(true),
        "sup" | "sub" => {
            t.set_rise(if name == "sup" { 5 } else { -3 } * pango::SCALE);
            t.set_scale(0.75);
        }
        "x:found" | "x:here" => {
            t.set_background(Some(if name == "x:found" { "#6b5a10" } else { "#d98e04" }));
            t.set_foreground(Some(if name == "x:found" { "#ffffff" } else { "#1a1a1a" }));
        }
        "x:wrong" => {
            t.set_underline(pango::Underline::Error);
            t.set_underline_rgba(Some(&gdk::RGBA::new(0.95, 0.35, 0.3, 1.0)));
        }
        "p:ro" => t.set_editable(false),
        "p:again" => t.set_pixels_above_lines(1),
        "p:done" => t.set_foreground(Some("#8b9390")),
        _ => {
            if let Some(n) = name.strip_prefix("p:m") {
                t.set_left_margin(n.parse().unwrap_or(0));
            } else if let Some(n) = name.strip_prefix("p:h") {
                t.set_size_points([17.0, 14.0, 12.5, 12.0, 11.0, 11.0][(n.parse().unwrap_or(1) - 1usize).min(5)]);
                t.set_foreground_rgba(Some(&paper::heading()));
                t.set_pixels_above_lines(8);
            } else if name.starts_with("href:") {
                t.set_foreground_rgba(Some(&seen("#1a6fb0")));
                t.set_underline(pango::Underline::Single);
            } else if let Some(css) = name.strip_prefix("css:").or(name.strip_prefix("p:css:")) {
                let colour = |v: &str| gdk::RGBA::parse(v).ok();
                let mark =
                    html::css(css).find(|d| matches!(d.0, "background-color" | "background")).and_then(|d| colour(d.1));
                if let Some(m) = &mark {
                    t.set_foreground_rgba(Some(&paper::text_on(m)));
                }
                for (k, v) in html::css(css) {
                    match k {
                        "color" => {
                            // Marked text lies on the marker, not on the paper.
                            let c = colour(v).map(|c| if mark.is_some() { c } else { paper::ink(&c) });
                            t.set_foreground_rgba(c.as_ref())
                        }
                        "background-color" | "background" => t.set_background_rgba(colour(v).as_ref()),
                        "font-family" => t.set_family(Some(v)),
                        "font-size" => {
                            if let Some(px) = html::px(css, k).filter(|p| (4.0..400.0).contains(p)) {
                                t.set_size_points(px as f64 * 0.75);
                            }
                        }
                        "text-align" => t.set_justification(match v {
                            "center" => gtk::Justification::Center,
                            "right" => gtk::Justification::Right,
                            _ => gtk::Justification::Left,
                        }),
                        _ => {}
                    }
                }
            }
        }
    }
    table.add(&t);
    // Character styles win over paragraph styles.
    if name.starts_with("p:") {
        t.set_priority(0);
    }
    t
}

fn seen(c: &str) -> gdk::RGBA {
    paper::ink(&gdk::RGBA::parse(c).unwrap_or(gdk::RGBA::BLACK))
}

fn style_tags(s: &Style) -> Vec<String> {
    let mut v = vec![];
    for (on, n) in [
        (s.bold, "b"),
        (s.italic, "i"),
        (s.underline, "u"),
        (s.strike, "s"),
        (s.script > 0, "sup"),
        (s.script < 0, "sub"),
    ] {
        if on {
            v.push(n.to_string());
        }
    }
    if !s.css.is_empty() {
        v.push(format!("css:{}", s.css));
    }
    if !s.href.is_empty() {
        v.push(format!("href:{}", s.href));
    }
    v
}

fn style_at(it: &gtk::TextIter) -> Style {
    let mut s = Style::default();
    for t in it.tags() {
        let Some(n) = t.name() else { continue };
        match n.as_str() {
            "b" => s.bold = true,
            "i" => s.italic = true,
            "u" => s.underline = true,
            "s" => s.strike = true,
            "sup" => s.script = 1,
            "sub" => s.script = -1,
            n => {
                if let Some(c) = n.strip_prefix("css:") {
                    s.css = c.into();
                } else if let Some(h) = n.strip_prefix("href:") {
                    s.href = h.into();
                }
            }
        }
    }
    s
}

fn restyle_text(buf: &gtk::TextBuffer, a: &gtk::TextIter, b: &gtk::TextIter, st: &Style) {
    let mut old = HashSet::new();
    let mut it = *a;
    while it < *b {
        old.extend(
            it.tags().into_iter().filter(|t| t.name().is_some_and(|n| !n.starts_with("p:") && !n.starts_with("x:"))),
        );
        if !it.forward_to_tag_toggle(None::<&gtk::TextTag>) {
            break;
        }
    }
    old.iter().for_each(|t| buf.remove_tag(t, a, b));
    style_tags(st).iter().for_each(|n| buf.apply_tag(&tag(buf, n), a, b));
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mark {
    Bold,
    Italic,
    Underline,
    Strike,
}

#[derive(Clone)]
pub struct Outline {
    pub view: NoteView,
    item: Item,
    st: Rc<State>,
}

impl Outline {
    /// Give headings the accent of another colour scheme.
    pub fn recolour(&self) {
        self.view.buffer().tag_table().foreach(|t| {
            if t.name().is_some_and(|n| n.starts_with("p:h")) {
                t.set_foreground_rgba(Some(&paper::heading()));
            }
        });
    }

    /// `embed` supplies the widget that shows an opaque unit.
    pub fn new(item: &Item, table: &gtk::TextTagTable, hooks: Rc<Hooks>, parent: Option<WeakTable>) -> Outline {
        let buf = gtk::TextBuffer::new(Some(table));
        buf.set_enable_undo(false); // the window keeps one history for everything
        let view: NoteView = glib::Object::builder()
            .property("buffer", &buf)
            .property("wrap-mode", gtk::WrapMode::WordChar)
            .property("pixels-below-lines", 3)
            .property("accepts-tab", true)
            .build();
        if parent.is_none() {
            view.set_width_request(item.w.clamp(80.0, 4000.0) as i32);
            view.add_css_class("outline");
        } else {
            view.set_width_request(60);
        }
        let st = Rc::new(State { place: Cell::new((item.x, item.y, item.w)), parent, ..State::default() });
        let _ = st.hooks.set(hooks.clone());
        let _ = view.imp().state.set(st.clone());
        let o = Outline { view, item: Item { units: vec![], ..item.clone() }, st };
        o.load(&item.units, &hooks);
        let focus = gtk::EventControllerFocus::new();
        let (weak, h) = (o.downgrade(), hooks.clone());
        // Not when a cell inside gets the focus.
        focus.connect_is_focus_notify(move |f| {
            if let Some(o) = weak.upgrade().filter(|_| f.is_focus()) {
                (h.focused)(&o);
            }
        });
        o.view.add_controller(focus);
        for p in ["cursor-position", "has-selection"] {
            let weak = o.downgrade();
            o.buffer().connect_notify_local(Some(p), move |b, _| {
                let Some(o) = weak.upgrade().filter(|o| !o.st.loading.get()) else { return };
                // A style chosen for typing belongs to one place.
                let typing = &mut *o.st.typing.borrow_mut();
                if typing.as_ref().is_some_and(|t| t.0 != b.cursor_position()) {
                    *typing = None;
                }
                o.moved();
            });
        }
        o.connect(hooks.clone());
        (hooks.created)(&o);
        o
    }

    pub fn buffer(&self) -> gtk::TextBuffer {
        self.view.buffer()
    }

    pub fn id(&self) -> String {
        self.item.id.clone()
    }
    pub fn place(&self) -> (f32, f32, f32) {
        self.st.place.get()
    }
    pub fn set_place(&self, x: f32, y: f32, w: f32) {
        self.st.place.set((x, y, w));
    }
    /// The table this is a cell of.
    pub fn table(&self) -> Option<TableView> {
        TableView::upgrade(self.st.parent.as_ref()?)
    }
    pub fn has_table(&self, t: &TableView) -> bool {
        self.st.metas.borrow().iter().any(|m| m.table.as_ref().is_some_and(|o| o.widget() == t.widget()))
    }
    /// Put the cursor at a unit.
    pub fn go_to(&self, unit: &str) {
        let n = self.st.metas.borrow().iter().position(|m| m.unit == unit);
        if let Some(it) = n.and_then(|n| self.buffer().iter_at_line(n as i32)) {
            self.buffer().place_cursor(&it);
        }
    }
    pub fn table_at_cursor(&self) -> Option<TableView> {
        let b = self.buffer();
        self.table_at(b.iter_at_mark(&b.get_insert()).line() as usize)
    }
    pub fn table_at(&self, line: usize) -> Option<TableView> {
        self.st.metas.borrow().get(line)?.table.clone()
    }
    /// The unit id of a table in this outline.
    pub fn table_unit(&self, t: &TableView) -> Option<String> {
        let metas = self.st.metas.borrow();
        metas.iter().find(|m| m.table.as_ref().is_some_and(|o| o.widget() == t.widget())).map(|m| m.unit.clone())
    }
    pub fn table_of(&self, unit: &str) -> Option<TableView> {
        self.st.metas.borrow().iter().find(|m| m.unit == unit)?.table.clone()
    }
    /// Index of the unit with the cursor, and whether it is an empty line.
    pub fn cursor_unit(&self) -> (usize, bool) {
        let b = self.buffer();
        let line = b.iter_at_mark(&b.get_insert()).line() as usize;
        let units = self.item().units;
        let metas = self.st.metas.borrow();
        let Some(m) = metas.get(line) else { return (units.len(), true) };
        match units.iter().position(|u| u.id == m.unit) {
            Some(n) => (n, units[n].is_blank()),
            None => (units.len(), true), // the spare line at the end
        }
    }

    fn load(&self, units: &[Unit], hooks: &Rc<Hooks>) {
        let buf = self.buffer();
        self.st.loading.set(true);
        let mut metas = vec![];
        for u in units {
            if let Body::Opaque(v) = &u.body {
                let a = buf.create_child_anchor(&mut buf.end_iter());
                self.view.add_child_at_anchor(&(hooks.embed)(u, v), &a);
                buf.insert(&mut buf.end_iter(), "\n");
                metas.push(Meta { opaque: Some(u.clone()), unit: u.id.clone(), ..Default::default() });
            }
            if let Body::Table(t) = &u.body {
                let a = buf.create_child_anchor(&mut buf.end_iter());
                let t = TableView::new(t, &buf.tag_table(), hooks.clone());
                self.view.add_child_at_anchor(&t.widget(), &a);
                buf.insert(&mut buf.end_iter(), "\n");
                metas.push(Meta { opaque: Some(u.clone()), table: Some(t), unit: u.id.clone(), ..Default::default() });
            }
            for l in u.lines() {
                for r in &l.runs {
                    let start = buf.end_iter().offset();
                    buf.insert(&mut buf.end_iter(), &r.text.replace(['\n', '\r', '\u{2029}'], "\u{2028}"));
                    for n in style_tags(&r.style) {
                        buf.apply_tag(&tag(&buf, &n), &buf.iter_at_offset(start), &buf.end_iter());
                    }
                }
                buf.insert(&mut buf.end_iter(), "\n");
                metas.push(Meta { line: Line { runs: vec![], ..l.clone() }, unit: u.id.clone(), ..Default::default() });
            }
        }
        if self.st.parent.is_some() {
            // A cell ends with its text; there is no spare line to click on.
            let mut end = buf.end_iter();
            let mut a = end;
            if a.backward_char() {
                buf.delete(&mut a, &mut end);
            }
        } else {
            metas.push(Meta { unit: new_id(), ..Default::default() });
        }
        let n = metas.len();
        *self.st.metas.borrow_mut() = metas;
        self.restyle(0, n);
        self.st.loading.set(false);
    }

    fn line_bounds(&self, n: usize) -> Option<(gtk::TextIter, gtk::TextIter)> {
        let a = self.buffer().iter_at_line(n as i32)?;
        let mut b = a;
        b.forward_line();
        Some((a, b))
    }

    /// Reapply paragraph tags to lines `from..to`.
    fn restyle(&self, from: usize, to: usize) {
        let buf = self.buffer();
        let metas = self.st.metas.borrow();
        for (n, m) in metas.iter().enumerate().take(to).skip(from) {
            let Some((a, b)) = self.line_bounds(n) else { break };
            let mut it = a;
            let mut old = HashSet::new();
            while it < b {
                old.extend(it.tags().into_iter().filter(|t| t.name().is_some_and(|n| n.starts_with("p:"))));
                if !it.forward_to_tag_toggle(None::<&gtk::TextTag>) {
                    break;
                }
            }
            old.iter().for_each(|t| buf.remove_tag(t, &a, &b));
            let add = |n: &str| buf.apply_tag(&tag(&buf, n), &a, &b);
            if m.gutter() > 0 {
                add(&format!("p:m{}", m.gutter()));
            }
            if let Kind::Head(h) = m.line.kind {
                add(&format!("p:h{h}"));
            }
            if !m.line.css.is_empty() {
                add(&format!("p:css:{}", m.line.css));
            }
            if m.line.todo() == Some(true) {
                add("p:done");
            }
            if m.opaque.is_some() {
                add("p:ro");
            }
        }
    }

    fn connect(&self, hooks: Rc<Hooks>) {
        let buf = self.buffer();
        let st = self.st.clone();
        buf.connect_insert_text(move |buf, it, text| {
            if st.loading.get() {
                return;
            }
            st.landing.replace(st.typing.take());
            let (n, col) = (it.line() as usize, it.line_offset());
            let opaque = st.metas.borrow().get(n).is_some_and(|m| m.opaque.is_some());
            if opaque && !text.ends_with('\n') {
                // Never mix text into a locked line; give it its own.
                buf.stop_signal_emission_by_name("insert-text");
                buf.insert(it, &format!("{text}\n"));
                return;
            }
            // Count breaks the way GtkTextBuffer does.
            let k = text.replace("\r\n", "\n").matches(['\n', '\r', '\u{2029}']).count();
            let mut metas = st.metas.borrow_mut();
            if k > 0 && n < metas.len() {
                let mut proto = Meta { opaque: None, table: None, ..metas[n].clone() };
                proto.line.data_id.clear();
                // A new line below gets a box of its own, but no other tags.
                proto.line.only_boxes();
                proto.line.reopen_tags();
                if matches!(proto.line.kind, Kind::Head(_)) || opaque {
                    proto.line = Line::default();
                }
                // At column 0 the existing paragraph moves down, intact.
                let at = if col == 0 { n } else { n + 1 };
                metas.splice(
                    at..at,
                    (0..k).map(|_| {
                        let unit = if proto.line.kind.is_list() { proto.unit.clone() } else { new_id() };
                        Meta { unit, ..proto.clone() }
                    }),
                );
            }
            let (a, b) = st.touched.get().unwrap_or((n, n));
            st.touched.set(Some((a.min(n), b.max(n + k))));
        });

        let st = self.st.clone();
        buf.connect_local("insert-text", true, move |v| {
            // After insertion: typed text continues the style before it.
            if st.loading.get() {
                return None;
            }
            let buf = v[0].get::<gtk::TextBuffer>().unwrap();
            let end = v[1].get::<gtk::TextIter>().unwrap();
            let start = buf.iter_at_offset(end.offset() - v[2].get::<String>().unwrap().chars().count() as i32);
            let style = match st.landing.take() {
                Some((at, s)) if at == start.offset() => s,
                _ if start.starts_line() => return None,
                _ => {
                    let mut p = start;
                    p.backward_char();
                    let s = style_at(&p);
                    // Typing after a link does not extend it.
                    if s.href.is_empty() || style_at(&end).href == s.href { s } else { Style::default() }
                }
            };
            restyle_text(&buf, &start, &end, &style);
            None
        });

        let st = self.st.clone();
        buf.connect_delete_range(move |_, s, e| {
            if st.loading.get() {
                return;
            }
            let (a, b) = (s.line().min(e.line()) as usize, s.line().max(e.line()) as usize);
            let col = if s.line() <= e.line() { s.line_offset() } else { e.line_offset() };
            let mut metas = st.metas.borrow_mut();
            let b = b.min(metas.len() - 1);
            if b > a {
                // Whole lines removed from the start: what follows survives.
                if col == 0 {
                    metas.drain(a..b)
                } else {
                    metas.drain(a + 1..=b)
                };
            }
            let (x, y) = st.touched.get().unwrap_or((a, a));
            st.touched.set(Some((x.min(a), y.max(a))));
        });

        let me = self.downgrade();
        buf.connect_changed(move |_| {
            let Some(o) = me.upgrade().filter(|o| !o.st.loading.get()) else { return };
            if let Some((a, b)) = o.st.touched.take() {
                o.restyle(a, b + 1);
            }
            o.view.queue_draw();
            (hooks.changed)();
            let me = o.downgrade();
            // Outside the signal, which is about another edit.
            glib::idle_add_local_once(move || {
                let Some(o) = me.upgrade() else { return };
                let buf = o.buffer();
                let mut end = buf.end_iter();
                if !end.starts_line() && o.st.parent.is_none() {
                    let cursor = buf.cursor_position();
                    buf.insert(&mut end, "\n");
                    if let Some(m) = o.st.metas.borrow_mut().last_mut() {
                        *m = Meta { unit: new_id(), ..Default::default() };
                    }
                    buf.place_cursor(&buf.iter_at_offset(cursor));
                }
            });
        });

        let me = self.downgrade();
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_pressed(move |g, _, x, y| {
            let Some(o) = me.upgrade() else { return };
            let (bx, by) = o.view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            let (it, _) = o.view.line_at_y(by);
            let n = it.line() as usize;
            let hit = o.tag_at(n, bx).filter(|t| t.0.sign.is_empty());
            if let Some((tag, done)) = hit {
                o.edit_lines(n, n, |l| l.set_tag(tag.id, Some(!done)));
                g.set_state(gtk::EventSequenceState::Claimed);
            } else if g.current_event_state().contains(gdk::ModifierType::CONTROL_MASK)
                && let Some(it) = o.view.iter_at_location(bx, by)
            {
                let url = style_at(&it).href;
                if !url.is_empty() {
                    (o.st.hooks.get().unwrap().follow)(&url);
                }
                g.set_state(gtk::EventSequenceState::Claimed);
            }
        });
        self.view.add_controller(click);

        let me = self.downgrade();
        let ask = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        ask.set_propagation_phase(gtk::PropagationPhase::Capture);
        ask.connect_pressed(move |_, _, x, y| {
            let Some(o) = me.upgrade() else { return };
            let (bx, by) = o.view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            let at = o.view.iter_at_location(bx, by).map_or(-1, |i| i.offset());
            let menu = (o.st.hooks.get().unwrap().menu)(&o, at);
            o.view.set_extra_menu(Some(&menu));
        });
        self.view.add_controller(ask);

        // Say what a tag in the margin means.
        let me = self.downgrade();
        self.view.set_has_tooltip(true);
        self.view.connect_query_tooltip(move |v, x, y, _, tip| {
            let Some(o) = me.upgrade() else { return false };
            let (bx, by) = v.window_to_buffer_coords(gtk::TextWindowType::Widget, x, y);
            let tag = o.tag_at(v.line_at_y(by).0.line() as usize, bx);
            tip.set_text(tag.map(|t| t.0.name));
            tag.is_some()
        });

        let me = self.downgrade();
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(o) = me.upgrade() else { return glib::Propagation::Proceed };
            if key == gdk::Key::a && mods.contains(gdk::ModifierType::CONTROL_MASK) {
                o.select_more();
                return glib::Propagation::Stop;
            }
            if let Some(t) = o.table() {
                let enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
                match key {
                    gdk::Key::Tab => t.step(&o, false),
                    gdk::Key::ISO_Left_Tab => t.step(&o, true),
                    _ if enter && mods.contains(gdk::ModifierType::CONTROL_MASK) => {
                        if let Some((y, _)) = t.find(&o) {
                            t.insert_row(y + 1);
                        }
                    }
                    _ => return glib::Propagation::Proceed,
                }
                return glib::Propagation::Stop;
            }
            if mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
                return glib::Propagation::Proceed;
            }
            if o.special_key(key) { glib::Propagation::Stop } else { glib::Propagation::Proceed }
        });
        self.view.add_controller(keys);
    }

    fn special_key(&self, key: gdk::Key) -> bool {
        let buf = self.buffer();
        let it = buf.iter_at_mark(&buf.get_insert());
        let n = it.line() as usize;
        let Some(line) = self.st.metas.borrow().get(n).map(|m| m.line.clone()) else { return false };
        let marked = line.kind.is_list() || !line.tags().is_empty();
        match key {
            gdk::Key::Tab | gdk::Key::ISO_Left_Tab if line.kind.is_list() => {
                let (a, b) = self.selected_lines();
                self.edit_lines(a, b, |l| {
                    l.indent = if key == gdk::Key::Tab { (l.indent + 1).min(8) } else { l.indent.saturating_sub(1) }
                });
                true
            }
            // Leave a list from an empty entry, or by deleting its marker.
            gdk::Key::Return | gdk::Key::KP_Enter if marked && it.starts_line() && it.ends_line() => {
                self.plain(n);
                true
            }
            gdk::Key::BackSpace if marked && it.starts_line() && !buf.has_selection() => {
                self.plain(n);
                true
            }
            _ => false,
        }
    }

    fn plain(&self, n: usize) {
        self.edit_lines(n, n, |l| {
            l.kind = Kind::Para;
            l.indent = 0;
            l.tag.clear();
        });
    }

    fn selected_lines(&self) -> (usize, usize) {
        let buf = self.buffer();
        match buf.selection_bounds() {
            Some((a, mut b)) => {
                if b.starts_line() && b > a {
                    b.backward_char();
                }
                (a.line() as usize, b.line() as usize)
            }
            None => {
                let n = buf.iter_at_mark(&buf.get_insert()).line() as usize;
                (n, n)
            }
        }
    }

    /// Make what `f` does one step of its own in undo.
    fn step(&self, f: impl FnOnce()) {
        let hooks = self.st.hooks.get().unwrap();
        (hooks.reshaped)();
        f();
        (hooks.changed)();
        (hooks.reshaped)();
    }

    fn edit_lines(&self, a: usize, b: usize, f: impl Fn(&mut Line)) {
        self.step(|| self.change_lines(a, b, f));
    }

    fn change_lines(&self, a: usize, b: usize, f: impl Fn(&mut Line)) {
        for m in self.st.metas.borrow_mut().iter_mut().take(b + 1).skip(a).filter(|m| m.opaque.is_none()) {
            let was = m.line.kind;
            f(&mut m.line);
            if was != m.line.kind {
                // Heading and list styling does not carry over to another kind.
                m.line.css.clear();
                if was.is_list() != m.line.kind.is_list() {
                    m.unit = new_id();
                }
            }
        }
        // The spare last line has no newline to carry tags; make it real.
        let buf = self.buffer();
        if b + 1 == self.st.metas.borrow().len() && self.st.parent.is_none() {
            let at = buf.cursor_position();
            let line = self.st.metas.borrow()[b].line.clone();
            buf.insert(&mut buf.end_iter(), "\n");
            let mut metas = self.st.metas.borrow_mut();
            metas[b].line = line; // a new line does not take over everything
            if let Some(m) = metas.last_mut() {
                *m = Meta { unit: new_id(), ..Default::default() };
            }
            drop(metas);
            // Inserting at column 0 cloned the paragraph above itself.
            buf.place_cursor(&buf.iter_at_offset(at));
        }
        self.restyle(a, b + 1);
        self.view.queue_draw();
    }

    /// Toggle a paragraph kind on the selected lines.
    pub fn set_kind(&self, k: Kind) {
        if k.is_list() && self.st.parent.is_some() {
            return;
        }
        let (a, b) = self.selected_lines();
        let on = self.st.metas.borrow().iter().take(b + 1).skip(a).all(|m| m.line.kind == k);
        let k = if on { Kind::Para } else { k };
        self.edit_lines(a, b, |l| {
            l.kind = k;
            if !k.is_list() {
                l.indent = 0;
            }
        });
    }

    /// The tag under a point in the margin.
    pub fn tag_at(&self, line: usize, x: i32) -> Option<(&'static Tag, bool)> {
        let metas = self.st.metas.borrow();
        let m = metas.get(line)?;
        let tags = m.line.tags();
        let k = (x - (m.gutter() - tags.len() as i32 * STEP)).div_euclid(STEP);
        tags.get(usize::try_from(k).ok()?).copied()
    }

    /// Give the selected lines a tag. Boxes go from open to done to none.
    pub fn cycle_tag(&self, id: &str) {
        let (a, b) = self.selected_lines();
        let has_box = tags::find(id).is_some_and(|t| t.sign.is_empty());
        let next = match self.st.metas.borrow().get(a).and_then(|m| m.line.tag_state(id)) {
            None => Some(false),
            Some(false) if has_box => Some(true),
            _ => None,
        };
        self.edit_lines(a, b, |l| l.set_tag(id, next));
    }
    pub fn remove_tags(&self) {
        let (a, b) = self.selected_lines();
        self.edit_lines(a, b, |l| l.tag.clear());
    }

    pub fn toggle_mark(&self, m: Mark) {
        let buf = self.buffer();
        let flip = |s: &mut Style, on: Option<bool>| {
            let f = match m {
                Mark::Bold => &mut s.bold,
                Mark::Italic => &mut s.italic,
                Mark::Underline => &mut s.underline,
                Mark::Strike => &mut s.strike,
            };
            *f = on.unwrap_or(!*f);
            *f
        };
        let Some((a, b)) = buf.selection_bounds() else {
            let it = buf.iter_at_mark(&buf.get_insert());
            let mut s = self.style_here();
            flip(&mut s, None);
            self.st.typing.replace(Some((it.offset(), s)));
            self.moved();
            return;
        };
        let name = ["b", "i", "u", "s"][m as usize];
        let t = tag(&buf, name);
        // On unless the whole selection already has it.
        let mut end = a;
        let all = a.has_tag(&t) && (!end.forward_to_tag_toggle(Some(&t)) || end >= b);
        self.step(|| if all { buf.remove_tag(&t, &a, &b) } else { buf.apply_tag(&t, &a, &b) });
        self.moved();
    }

    /// Add the text between two places in one line to `l`.
    fn read_runs(&self, mut l: Line, mut it: gtk::TextIter, end: &gtk::TextIter) -> Line {
        let buf = self.buffer();
        while it < *end {
            let mut next = it;
            if !next.forward_to_tag_toggle(None::<&gtk::TextTag>) {
                next = buf.end_iter();
            }
            let next = next.min(*end);
            l.push(&buf.text(&it, &next, true).replace('\u{fffc}', ""), style_at(&it));
            it = next;
        }
        l
    }

    /// Read the outline back into the page model.
    pub fn item(&self) -> Item {
        let buf = self.buffer();
        let mut metas = self.st.metas.borrow_mut();
        let mut units: Vec<Unit> = vec![];
        let mut used = HashSet::new();
        let count = metas.len();
        let mut in_list = false;
        for (n, m) in metas.iter_mut().enumerate() {
            let Some(it) = buf.iter_at_line(n as i32) else { break };
            if n + 1 == count && it.is_end() && self.st.parent.is_none() {
                break;
            }
            if let Some(u) = &m.opaque {
                let mut u = u.clone();
                if let Some(t) = &m.table {
                    u.body = Body::Table(t.get());
                }
                units.push(u);
                in_list = false;
                continue;
            }
            let mut end = it;
            if !end.ends_line() {
                end.forward_to_line_end();
            }
            let mut l = self.read_runs(m.line.clone(), it, &end);
            if l.kind.is_list() {
                if in_list && let Some(Unit { id, body: Body::List(ls) }) = units.last_mut() {
                    let same_root = l.indent > 0 || ls[0].kind == l.kind;
                    let fresh = m.unit.starts_with("new:") || id.starts_with("new:");
                    if same_root && (m.unit == *id || (fresh && !used.contains(&m.unit))) {
                        if id.starts_with("new:") && !m.unit.starts_with("new:") {
                            id.clone_from(&m.unit);
                        }
                        used.insert(id.clone());
                        l.indent = l.indent.min(ls.last().unwrap().indent + 1);
                        ls.push(l);
                        continue;
                    }
                }
                l.indent = 0;
            }
            if !used.insert(m.unit.clone()) {
                m.unit = new_id();
                used.insert(m.unit.clone());
            }
            in_list = l.kind.is_list();
            let body = if in_list { Body::List(vec![l]) } else { Body::Text(l) };
            units.push(Unit { id: m.unit.clone(), body });
        }
        let (x, y, w) = self.st.place.get();
        Item { units, x, y, w, ..self.item.clone() }
    }

    pub fn downgrade(&self) -> Weak {
        Weak { view: self.view.downgrade(), item: self.item.clone(), st: self.st.clone() }
    }
}

/// Does not keep the view alive; for use in its own signal handlers.
#[derive(Clone)]
pub struct Weak {
    view: glib::WeakRef<NoteView>,
    item: Item,
    st: Rc<State>,
}
impl Weak {
    pub fn upgrade(&self) -> Option<Outline> {
        Some(Outline { view: self.view.upgrade()?, item: self.item.clone(), st: self.st.clone() })
    }
}
