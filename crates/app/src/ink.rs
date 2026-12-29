//! The handwriting layer: draws strokes and turns pen input into new ones.
//!
//! Finished strokes become render nodes once and are then reused, so a new
//! point only redraws the stroke being written.
use crate::paper;
use gtk::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use opennote_core::{
    draw::{self, Form, P},
    ink::{FULL, PX, Stroke},
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Instant,
};

/// A pen or highlighter from the toolbox.
#[derive(Clone, PartialEq, Debug)]
pub struct Pen {
    /// `#rrggbb`
    pub color: String,
    /// In hundredths of a millimetre.
    pub width: u32,
    pub highlighter: bool,
}

impl Pen {
    fn stroke(&self) -> Stroke {
        Stroke {
            id: opennote_core::doc::fresh_id(""),
            pts: vec![],
            width: self.width,
            height: self.width,
            color: self.color.clone(),
            transparency: if self.highlighter { 128 } else { 0 },
            highlighter: self.highlighter,
            rect: false,
        }
    }
}

/// What a stroke over the paper does.
#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Draw(Pen),
    /// Straight lines only.
    Rule(Pen),
    Shape(Pen, Form),
    /// Removes whole strokes.
    Erase,
    /// Rubs out what is within this many pixels.
    Rub(f32),
    /// Selects with a loop; inside a selection, moves it.
    Lasso,
    /// Pushes everything below apart, or closes a gap.
    Space,
}

/// A gesture under way. Places are in page pixels.
pub enum Live {
    Free(Stroke),
    /// From where to where, and the strokes it would make.
    Form(Pen, Form, (f32, f32), Vec<Stroke>),
    Erase,
    Rub(f32),
    Loop(Vec<(f32, f32)>),
    Move((f32, f32), (f32, f32)),
    /// The pulled corner, and how much larger things get.
    Scale((f32, f32), (f32, f32)),
    Space(f32, f32),
}

/// Unchanged strokes are shared between the page and its undo steps, so a
/// step costs little even on a page full of writing.
type Strokes = Vec<Rc<Held>>;

/// A stroke with its bounds, which are asked for with every move of the pen.
#[derive(Clone)]
pub struct Held {
    stroke: Stroke,
    bounds: (i32, i32, i32, i32),
}

impl Held {
    fn new(stroke: Stroke) -> Rc<Held> {
        Rc::new(Held { bounds: stroke.bounds(), stroke })
    }
    /// As `Stroke::bounds`, but known already.
    fn bounds(&self) -> (i32, i32, i32, i32) {
        self.bounds
    }
    fn transform(self: &mut Rc<Self>, from: P, scale: P, by: P) {
        let h = Rc::make_mut(self);
        draw::transform(&mut h.stroke, from, scale, by);
        h.bounds = h.stroke.bounds();
    }
}

impl std::ops::Deref for Held {
    type Target = Stroke;
    fn deref(&self) -> &Stroke {
        &self.stroke
    }
}

/// Room around a selection, and size of its corner.
const EDGE: f32 = 6.0;
const CORNER: f32 = 14.0;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct InkLayer {
        pub strokes: RefCell<Strokes>,
        pub nodes: RefCell<Vec<Option<gsk::RenderNode>>>,
        pub undo: RefCell<Vec<Strokes>>,
        pub redo: RefCell<Vec<Strokes>>,
        /// State before the current gesture.
        pub before: RefCell<Option<Strokes>>,
        pub live: RefCell<Option<Live>>,
        /// Numbers of the selected strokes, in order.
        pub picked: RefCell<Vec<usize>>,
        /// Make neat shapes out of rough ones.
        pub neat: Cell<bool>,
        /// Start and length in seconds of a replay.
        pub replay: Cell<Option<(Instant, f32)>>,
        pub last: Cell<Option<(f32, f32)>>,
        /// Where pictures lie, in page pixels.
        pub pictures: RefCell<Vec<graphene::Rect>>,
        /// Top and bottom of what has to be drawn, in page pixels.
        pub view: Cell<Option<(f32, f32)>>,
        /// Left, top, width and height that writing cannot leave.
        pub fence: Cell<Option<(f32, f32, f32, f32)>>,
        /// Height of what the last undo or redo changed.
        pub stepped: Cell<Option<f32>>,
        pub changed: OnceCell<Rc<dyn Fn()>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for InkLayer {
        const NAME: &'static str = "OpenNoteInkLayer";
        type Type = super::InkLayer;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for InkLayer {}
    impl WidgetImpl for InkLayer {
        fn measure(&self, o: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let far =
                self.strokes.borrow().iter().map(|s| s.bounds()).fold((0, 0), |a, b| (a.0.max(b.2), a.1.max(b.3)));
            let n = match o {
                gtk::Orientation::Horizontal => ((far.0 as f32 * PX) as i32 + 40).max(700),
                // Always leave fresh paper below the last line.
                _ => (far.1 as f32 * PX) as i32 + 700,
            };
            (n, n, -1, -1)
        }
        fn snapshot(&self, snap: &gtk::Snapshot) {
            if let Some((start, length)) = self.replay.get() {
                return self.draw_replay(snap, start.elapsed().as_secs_f32() / length);
            }
            let mut nodes = self.nodes.borrow_mut();
            let live = self.live.borrow();
            let picked = self.picked.borrow();
            let strokes = self.strokes.borrow();
            let corner = self.obj().selection();
            let (top, end) = self.view.get().unwrap_or((f32::MIN, f32::MAX));
            for (k, (n, s)) in nodes.iter_mut().zip(strokes.iter()).enumerate() {
                let (_, a, _, b) = s.bounds();
                // Selected ones may be dragged here from elsewhere.
                let far = (b as f32 * PX) < top - 40.0 || a as f32 * PX > end + 40.0;
                if far && picked.binary_search(&k).is_err() {
                    continue;
                }
                if n.is_none() {
                    *n = node(s, self.on_picture(s));
                }
                let Some(n) = n else { continue };
                // Selected strokes follow the hand before they really move.
                let shift = match &*live {
                    Some(Live::Move(_, by)) if picked.binary_search(&k).is_ok() => {
                        gsk::Transform::new().translate(&graphene::Point::new(by.0, by.1))
                    }
                    Some(Live::Scale(_, z)) if picked.binary_search(&k).is_ok() => {
                        let o = corner.map_or((0.0, 0.0), |c| (c.x() + EDGE, c.y() + EDGE));
                        gsk::Transform::new()
                            .translate(&graphene::Point::new(o.0, o.1))
                            .scale(z.0, z.1)
                            .translate(&graphene::Point::new(-o.0, -o.1))
                    }
                    Some(Live::Space(from, to)) if s.bounds().1 as f32 * PX >= *from => {
                        gsk::Transform::new().translate(&graphene::Point::new(0.0, to - from))
                    }
                    _ => {
                        snap.append_node(n);
                        continue;
                    }
                };
                snap.save();
                snap.transform(Some(&shift));
                snap.append_node(n);
                snap.restore();
            }
            let accent = crate::paper::accent();
            let dashed = gsk::Stroke::builder(1.3).dash(&[5.0, 4.0]).build();
            match &*live {
                Some(Live::Free(s)) => {
                    if let Some(n) = node(s, self.on_picture(s)) {
                        snap.append_node(&n);
                    }
                }
                Some(Live::Form(_, _, _, v)) => {
                    v.iter().filter_map(|s| node(s, self.on_picture(s))).for_each(|n| snap.append_node(&n))
                }
                Some(Live::Rub(r)) => {
                    if let Some((x, y)) = self.last.get() {
                        let b = gsk::PathBuilder::new();
                        b.add_circle(&graphene::Point::new(x, y), *r);
                        snap.append_stroke(&b.to_path(), &gsk::Stroke::new(1.0), &accent);
                    }
                }
                Some(Live::Loop(v)) if v.len() > 1 => {
                    let b = gsk::PathBuilder::new();
                    b.move_to(v[0].0, v[0].1);
                    v[1..].iter().for_each(|p| b.line_to(p.0, p.1));
                    snap.append_stroke(&b.to_path(), &dashed, &accent);
                }
                Some(Live::Space(from, to)) => {
                    let w = self.obj().width() as f32;
                    for y in [from, to] {
                        snap.append_color(&accent, &graphene::Rect::new(0.0, *y, w, 1.5));
                    }
                    let (a, b) = (from.min(*to), from.max(*to));
                    snap.append_color(&accent.with_alpha(0.12), &graphene::Rect::new(0.0, a, w, b - a));
                }
                _ => {}
            }
            if let Some(mut r) = corner {
                match &*live {
                    Some(Live::Move(_, by)) => r.offset(by.0, by.1),
                    Some(Live::Scale(_, z)) => r = graphene::Rect::new(r.x(), r.y(), r.width() * z.0, r.height() * z.1),
                    _ => {}
                }
                let b = gsk::PathBuilder::new();
                b.add_rect(&r);
                snap.append_stroke(&b.to_path(), &dashed, &accent);
                let h = graphene::Rect::new(r.x() + r.width() - 5.0, r.y() + r.height() - 5.0, 10.0, 10.0);
                snap.append_color(&accent, &h);
            }
        }
    }
}

impl imp::InkLayer {
    /// The strokes as far as they were written at `t`, from 0 to 1.
    fn draw_replay(&self, snap: &gtk::Snapshot, t: f32) {
        let strokes = self.strokes.borrow();
        let mut left = (t * strokes.iter().map(|s| s.pts.len()).sum::<usize>() as f32) as usize;
        for s in strokes.iter() {
            let part = Stroke { pts: s.pts[..left.min(s.pts.len())].to_vec(), ..(***s).clone() };
            if let Some(n) = node(&part, self.on_picture(s)) {
                snap.append_node(&n);
            }
            if left <= s.pts.len() {
                return;
            }
            left -= s.pts.len();
        }
    }

    fn on_picture(&self, s: &Stroke) -> bool {
        let Some(p) = s.pts.get(s.pts.len() / 2) else { return false };
        let p = graphene::Point::new(p.0 as f32 * PX, p.1 as f32 * PX);
        self.pictures.borrow().iter().any(|r| r.contains_point(&p))
    }
}

glib::wrapper! {
    pub struct InkLayer(ObjectSubclass<imp::InkLayer>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

fn node(s: &Stroke, on_picture: bool) -> Option<gsk::RenderNode> {
    let mut c = gdk::RGBA::parse(&s.color).unwrap_or(gdk::RGBA::BLACK);
    // Pictures keep their colours, and so does what is written on them:
    // black ink made white would vanish on a white slide.
    if !on_picture {
        c = paper::ink(&c);
    }
    let alpha = 1.0 - s.transparency.min(256) as f32 / 256.0;
    c.set_alpha(if s.highlighter { alpha.min(0.45) } else { alpha });
    let path = outline(s)?;
    let snap = gtk::Snapshot::new();
    snap.append_fill(&path, gsk::FillRule::Winding, &c);
    snap.to_node()
}

/// The stroke as a filled shape whose width follows the pressure.
fn outline(s: &Stroke) -> Option<gsk::Path> {
    let mut pts: Vec<(f32, f32, f32)> = vec![];
    for p in &s.pts {
        let force = if s.highlighter { 1.0 } else { 0.35 + 0.65 * p.2 as f32 / FULL as f32 };
        let r = (s.width.max(s.height) as f32 * PX * force / 2.0).max(0.35);
        let q = (p.0 as f32 * PX, p.1 as f32 * PX, r);
        if pts.last().is_none_or(|l| (l.0 - q.0).hypot(l.1 - q.1) > 0.15) {
            pts.push(q);
        }
    }
    let b = gsk::PathBuilder::new();
    let dot = |p: &(f32, f32, f32)| b.add_circle(&graphene::Point::new(p.0, p.1), p.2);
    let (first, last) = (pts.first()?, pts.last()?);
    dot(first);
    if pts.len() > 1 {
        dot(last);
        let dir = |a: &(f32, f32, f32), b: &(f32, f32, f32)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = dx.hypot(dy).max(1e-6);
            (dx / l, dy / l)
        };
        let (mut left, mut right) = (vec![], vec![]);
        for i in 0..pts.len() {
            let p = &pts[i];
            let a = dir(&pts[i.saturating_sub(1)], &pts[i.max(1)]);
            let z = dir(&pts[i.min(pts.len() - 2)], &pts[(i + 1).min(pts.len() - 1)]);
            let sum = (a.0 + z.0, a.1 + z.1);
            let l = sum.0.hypot(sum.1);
            if l < 1.6 {
                dot(p); // a sharp turn: round the corner
            }
            let (nx, ny) = if l > 0.05 { (-sum.1 / l, sum.0 / l) } else { (-z.1, z.0) };
            left.push((p.0 + nx * p.2, p.1 + ny * p.2));
            right.push((p.0 - nx * p.2, p.1 - ny * p.2));
        }
        // Clockwise, like the circles, so overlaps add up when filled.
        b.move_to(left[0].0, left[0].1);
        right.iter().chain(left.iter().rev()).for_each(|p| b.line_to(p.0, p.1));
        b.close();
    }
    Some(b.to_path())
}

impl InkLayer {
    pub fn new(strokes: Vec<Stroke>, changed: Rc<dyn Fn()>) -> InkLayer {
        let w: InkLayer = glib::Object::builder().property("can-target", false).build();
        let _ = w.imp().changed.set(changed);
        w.set(strokes.into_iter().map(Held::new).collect());
        w
    }
    fn set(&self, s: Strokes) {
        self.imp().picked.borrow_mut().clear();
        *self.imp().nodes.borrow_mut() = vec![None; s.len()];
        *self.imp().strokes.borrow_mut() = s;
        self.queue_resize();
        self.queue_draw();
    }
    /// The page changed from `was` to `now` on another device. What can be
    /// undone here changes along, so undoing never takes that away.
    pub fn take_in(&self, was: &[Stroke], now: &[Stroke]) {
        let i = self.imp();
        let old: HashMap<&str, &Stroke> = was.iter().map(|s| (s.id.as_str(), s)).collect();
        let kept: HashSet<&str> = now.iter().map(|s| s.id.as_str()).collect();
        let news: Vec<Rc<Held>> =
            now.iter().filter(|s| old.get(s.id.as_str()) != Some(s)).map(|s| Held::new(s.clone())).collect();
        let new: HashMap<&str, &Rc<Held>> = news.iter().map(|s| (s.id.as_str(), s)).collect();
        for step in i.undo.borrow_mut().iter_mut().chain(i.redo.borrow_mut().iter_mut()) {
            step.retain(|s| kept.contains(s.id.as_str()) || !old.contains_key(s.id.as_str()));
            for s in step.iter_mut() {
                if let Some(n) = new.get(s.id.as_str()) {
                    *s = (*n).clone();
                }
            }
            step.extend(news.iter().filter(|s| !old.contains_key(s.id.as_str())).cloned());
        }
        // Drawings of strokes that stay as they were are used again.
        let mut drawn: HashMap<String, (Rc<Held>, Option<gsk::RenderNode>)> =
            i.strokes.take().into_iter().zip(i.nodes.take()).map(|(s, n)| (s.id.clone(), (s, n))).collect();
        let (mut strokes, mut nodes) = (vec![], vec![]);
        for s in now {
            let same = drawn.remove(&s.id).filter(|d| **d.0 == *s);
            let (s, n) = same.unwrap_or_else(|| {
                (new.get(s.id.as_str()).map_or_else(|| Held::new(s.clone()), |n| (*n).clone()), None)
            });
            strokes.push(s);
            nodes.push(n);
        }
        i.picked.borrow_mut().clear();
        *i.strokes.borrow_mut() = strokes;
        *i.nodes.borrow_mut() = nodes;
        self.queue_resize();
        self.queue_draw();
    }
    pub fn set_pictures(&self, r: Vec<graphene::Rect>) {
        if *self.imp().pictures.borrow() != r {
            *self.imp().pictures.borrow_mut() = r;
            self.imp().nodes.borrow_mut().iter_mut().for_each(|n| *n = None);
            self.queue_draw();
        }
    }
    /// Draw only what reaches between these heights.
    pub fn look_at(&self, top: f32, end: f32) {
        let i = self.imp();
        if i.view.replace(Some((top, end))) != Some((top, end)) {
            self.queue_draw();
        }
    }
    /// Keep the pen inside an area: what is outside cannot be seen.
    pub fn set_fence(&self, f: Option<(f32, f32, f32, f32)>) {
        self.imp().fence.set(f);
    }
    fn fenced(&self, x: f32, y: f32) -> (f32, f32) {
        match self.imp().fence.get() {
            Some((l, t, w, h)) => (x.clamp(l, l + w), y.clamp(t, t + h)),
            None => (x, y),
        }
    }
    /// Where the last undo or redo changed something.
    pub fn changed_at(&self) -> Option<f32> {
        self.imp().stepped.take()
    }
    /// How many strokes were prepared for drawing.
    pub fn drawn(&self) -> usize {
        self.imp().nodes.borrow().iter().flatten().count()
    }
    pub fn strokes(&self) -> Vec<Stroke> {
        self.imp().strokes.borrow().iter().map(|s| (***s).clone()).collect()
    }
    /// Bounds of all strokes with something in them, in himetric.
    pub fn all_bounds(&self) -> Vec<(i32, i32, i32, i32)> {
        self.imp().strokes.borrow().iter().filter(|s| !s.pts.is_empty()).map(|s| s.bounds()).collect()
    }
    pub fn busy(&self) -> bool {
        self.imp().before.borrow().is_some()
    }

    /// Pen down, in page pixels; pressure 0–1.
    pub fn begin(&self, act: &Act, x: f32, y: f32, force: f32) {
        self.stop_replay();
        let (x, y) = self.fenced(x, y);
        let i = self.imp();
        *i.before.borrow_mut() = Some(i.strokes.borrow().clone());
        i.last.set(Some((x, y)));
        let live = match act {
            Act::Draw(p) => Live::Free(p.stroke()),
            Act::Rule(p) => Live::Form(p.clone(), Form::Line, (x, y), vec![]),
            Act::Shape(p, f) => Live::Form(p.clone(), *f, (x, y), vec![]),
            Act::Erase => Live::Erase,
            Act::Rub(r) => Live::Rub(*r),
            Act::Space => Live::Space(y, y),
            Act::Lasso => match self.selection() {
                Some(r) if self.on_corner(x, y) => Live::Scale((r.x() + r.width(), r.y() + r.height()), (1.0, 1.0)),
                Some(r) if r.contains_point(&graphene::Point::new(x, y)) => Live::Move((x, y), (0.0, 0.0)),
                _ => Live::Loop(vec![]),
            },
        };
        if !matches!(live, Live::Move(..) | Live::Scale(..)) {
            i.picked.borrow_mut().clear();
        }
        *i.live.borrow_mut() = Some(live);
        self.extend(x, y, force);
    }

    pub fn extend(&self, x: f32, y: f32, force: f32) {
        let (x, y) = self.fenced(x, y);
        let i = self.imp();
        let mut live = i.live.borrow_mut();
        let box_ = self.selection();
        match live.as_mut() {
            Some(Live::Free(s)) => {
                let p =
                    ((x / PX).round() as i32, (y / PX).round() as i32, (force.clamp(0.0, 1.0) * FULL as f32) as u16);
                if s.pts.last().is_none_or(|l| (l.0, l.1) != (p.0, p.1)) {
                    s.pts.push(p);
                }
            }
            Some(Live::Form(pen, kind, from, made)) => {
                *made = draw::form(*kind, (from.0 / PX, from.1 / PX), (x / PX, y / PX))
                    .iter()
                    .map(|v| Stroke { pts: draw::points(v), ..pen.stroke() })
                    .collect();
            }
            Some(Live::Loop(v)) => v.push((x, y)),
            Some(Live::Move(from, by)) => *by = (x - from.0, y - from.1),
            Some(Live::Scale(corner, z)) => {
                if let Some(r) = box_ {
                    let side = |to: f32, from: f32, size: f32| ((size + to - from) / size.max(1.0)).clamp(0.1, 20.0);
                    let (a, b) = (side(x, corner.0, r.width()), side(y, corner.1, r.height()));
                    // Writing keeps its proportions.
                    *z = (a.max(b), a.max(b));
                }
            }
            Some(Live::Space(_, to)) => *to = y.max(0.0),
            Some(Live::Erase | Live::Rub(_)) => self.rub(&live, x, y),
            None => {}
        }
        drop(live);
        i.last.set(Some((x, y)));
        self.queue_draw();
    }

    /// Erase along the path, so quick swipes do not skip strokes.
    fn rub(&self, live: &Option<Live>, x: f32, y: f32) {
        let i = self.imp();
        let (lx, ly) = i.last.get().unwrap_or((x, y));
        let (a, b) = ((lx / PX, ly / PX), (x / PX, y / PX));
        let (mut st, mut nodes) = (i.strokes.borrow_mut(), i.nodes.borrow_mut());
        let mut k = 0;
        while k < st.len() {
            let left = match live {
                Some(Live::Rub(r)) => draw::cut(&st[k], a, b, r / PX),
                _ => draw::cut(&st[k], a, b, 5.0 / PX).map(|_| vec![]),
            };
            let Some(left) = left else {
                k += 1;
                continue;
            };
            let n = left.len();
            st.splice(k..=k, left.into_iter().map(Held::new));
            nodes.splice(k..=k, vec![None; n]);
            k += n;
        }
    }

    /// Pen up. Returns whether the writing changed.
    pub fn finish(&self) -> bool {
        let i = self.imp();
        let Some(before) = i.before.take() else { return false };
        let live = i.live.take();
        let last = i.last.get();
        match live {
            Some(Live::Free(s)) => {
                let s = if i.neat.get() { draw::tidy(&s).unwrap_or(s) } else { s };
                self.add(vec![s]);
            }
            // A tap is not a shape.
            Some(Live::Form(_, _, from, v)) if last.is_some_and(|l| (l.0 - from.0).hypot(l.1 - from.1) > 4.0) => {
                self.add(v)
            }
            Some(Live::Loop(v)) => {
                self.pick_in(&v);
                self.queue_draw();
                return false;
            }
            Some(Live::Move(_, by)) if by != (0.0, 0.0) => self.transform((0.0, 0.0), (1.0, 1.0), by),
            Some(Live::Scale(_, z)) if z != (1.0, 1.0) => {
                let o = self.selection().map_or((0.0, 0.0), |r| (r.x() + EDGE, r.y() + EDGE));
                self.transform(o, z, (0.0, 0.0));
            }
            Some(Live::Space(from, to)) if from != to => {
                for (s, n) in i.strokes.borrow_mut().iter_mut().zip(i.nodes.borrow_mut().iter_mut()) {
                    if s.bounds().1 as f32 * PX >= from {
                        s.transform((0.0, 0.0), (1.0, 1.0), (0.0, (to - from) / PX));
                        *n = None;
                    }
                }
            }
            _ => {}
        }
        self.done(before)
    }

    /// Record a step when something changed.
    fn done(&self, before: Strokes) -> bool {
        let i = self.imp();
        self.queue_resize();
        self.queue_draw();
        let same = {
            let now = i.strokes.borrow();
            now.len() == before.len() && now.iter().zip(&before).all(|(a, b)| Rc::ptr_eq(a, b))
        };
        if same {
            return false;
        }
        let mut u = i.undo.borrow_mut();
        u.push(before);
        if u.len() > 300 {
            u.remove(0);
        }
        drop(u);
        i.redo.borrow_mut().clear();
        (i.changed.get().unwrap())();
        true
    }

    fn add(&self, v: Vec<Stroke>) {
        self.imp().nodes.borrow_mut().extend(v.iter().map(|_| None));
        self.imp().strokes.borrow_mut().extend(v.into_iter().map(Held::new));
    }

    fn transform(&self, origin: (f32, f32), scale: (f32, f32), by: (f32, f32)) {
        let i = self.imp();
        let (mut st, mut nodes) = (i.strokes.borrow_mut(), i.nodes.borrow_mut());
        for k in i.picked.borrow().iter() {
            st[*k].transform((origin.0 / PX, origin.1 / PX), scale, (by.0 / PX, by.1 / PX));
            nodes[*k] = None;
        }
    }

    /// The space being made: from where, to where.
    pub fn gap(&self) -> Option<(f32, f32)> {
        match &*self.imp().live.borrow() {
            Some(Live::Space(from, to)) => Some((*from, *to)),
            _ => None,
        }
    }

    // ---- selection ----

    /// Box around the selected strokes.
    pub fn selection(&self) -> Option<graphene::Rect> {
        let i = self.imp();
        let (st, picked) = (i.strokes.borrow(), i.picked.borrow());
        let b = draw::bounds(picked.iter().filter_map(|k| st.get(*k)).map(|s| &***s))?;
        let e = EDGE;
        Some(graphene::Rect::new(b.0 * PX - e, b.1 * PX - e, (b.2 - b.0) * PX + 2.0 * e, (b.3 - b.1) * PX + 2.0 * e))
    }
    pub fn on_corner(&self, x: f32, y: f32) -> bool {
        self.selection()
            .is_some_and(|r| (x - r.x() - r.width()).abs() < CORNER && (y - r.y() - r.height()).abs() < CORNER)
    }
    /// Whether a gesture here would change the selection's strokes.
    pub fn on_selection(&self, x: f32, y: f32) -> bool {
        self.on_corner(x, y) || self.selection().is_some_and(|r| r.contains_point(&graphene::Point::new(x, y)))
    }

    /// Select what a loop surrounds, or the stroke under a tap.
    fn pick_in(&self, ring: &[(f32, f32)]) {
        let i = self.imp();
        let ring: Vec<P> = ring.iter().map(|p| (p.0 / PX, p.1 / PX)).collect();
        let far = ring.iter().map(|p| (p.0 - ring[0].0).hypot(p.1 - ring[0].1)).fold(0.0, f32::max);
        let st = i.strokes.borrow();
        *i.picked.borrow_mut() = if far * PX < 5.0 {
            let at = ring.first().copied().unwrap_or_default();
            st.iter().rposition(|s| s.hit(at.0, at.1, 6.0 / PX)).into_iter().collect()
        } else {
            (0..st.len()).filter(|k| draw::inside(&st[*k], &ring)).collect()
        };
    }
    pub fn pick_all(&self) {
        *self.imp().picked.borrow_mut() = (0..self.imp().strokes.borrow().len()).collect();
        self.queue_draw();
    }
    pub fn pick_none(&self) {
        self.imp().picked.borrow_mut().clear();
        self.queue_draw();
    }
    pub fn picked(&self) -> Vec<Stroke> {
        let st = self.imp().strokes.borrow();
        self.imp().picked.borrow().iter().filter_map(|k| st.get(*k)).map(|s| (***s).clone()).collect()
    }

    /// Change the selected strokes; `None` removes one.
    pub fn edit_picked(&self, f: impl Fn(Stroke) -> Option<Stroke>) {
        let i = self.imp();
        let before = i.strokes.borrow().clone();
        let picked = i.picked.take();
        let mut now = vec![];
        let (mut st, mut nodes) = (vec![], vec![]);
        for (k, (s, n)) in before.iter().zip(i.nodes.take()).enumerate() {
            if picked.binary_search(&k).is_err() {
                st.push(s.clone());
                nodes.push(n);
            } else if let Some(s) = f((***s).clone()) {
                now.push(st.len());
                st.push(Held::new(s));
                nodes.push(None);
            }
        }
        *i.strokes.borrow_mut() = st;
        *i.nodes.borrow_mut() = nodes;
        *i.picked.borrow_mut() = now;
        self.done(before);
    }

    /// Add strokes with their top left corner at a place, and select them.
    pub fn insert(&self, mut v: Vec<Stroke>, x: f32, y: f32) {
        let Some(b) = draw::bounds(v.iter()) else { return };
        for s in &mut v {
            // A copy, not the stroke it was made from.
            s.id = opennote_core::doc::fresh_id("");
            draw::transform(s, (0.0, 0.0), (1.0, 1.0), (x / PX - b.0, y / PX - b.1));
        }
        let before = self.imp().strokes.borrow().clone();
        let n = before.len();
        self.add(v);
        *self.imp().picked.borrow_mut() = (n..self.imp().strokes.borrow().len()).collect();
        self.done(before);
    }

    /// Strokes as a picture for other programs, in their stored colours.
    pub fn draw(v: &[Stroke]) -> Option<gsk::RenderNode> {
        let snap = gtk::Snapshot::new();
        v.iter().filter_map(|s| node(s, true)).for_each(|n| snap.append_node(n));
        snap.to_node()
    }

    pub fn set_neat(&self, on: bool) {
        self.imp().neat.set(on);
    }

    // ---- replay ----

    /// Write everything again, in the order it was written.
    pub fn play(&self) {
        let i = self.imp();
        let points: usize = i.strokes.borrow().iter().map(|s| s.pts.len()).sum();
        if points == 0 || i.replay.get().is_some() {
            return self.stop_replay();
        }
        // About as fast as writing, but nobody waits longer than this.
        i.replay.set(Some((Instant::now(), (points as f32 / 250.0).clamp(1.5, 20.0))));
        self.add_tick_callback(|w, _| {
            w.queue_draw();
            match w.imp().replay.get() {
                Some((start, length)) if start.elapsed().as_secs_f32() < length => glib::ControlFlow::Continue,
                _ => {
                    w.imp().replay.set(None);
                    glib::ControlFlow::Break
                }
            }
        });
    }
    pub fn stop_replay(&self) {
        if self.imp().replay.take().is_some() {
            self.queue_draw();
        }
    }
    pub fn playing(&self) -> bool {
        self.imp().replay.get().is_some()
    }

    /// Continue the undo history of the layer this one replaces.
    pub fn take_history(&self, old: &InkLayer) {
        self.imp().undo.replace(old.imp().undo.take());
        self.imp().redo.replace(old.imp().redo.take());
    }

    pub fn undo(&self) -> bool {
        self.step(&self.imp().undo, &self.imp().redo)
    }
    pub fn redo(&self) -> bool {
        self.step(&self.imp().redo, &self.imp().undo)
    }
    fn step(&self, from: &RefCell<Vec<Strokes>>, to: &RefCell<Vec<Strokes>>) -> bool {
        // Not in the middle of a stroke: finishing it would mix up the steps.
        if self.busy() {
            return false;
        }
        let Some(s) = from.borrow_mut().pop() else { return false };
        let now = self.imp().strokes.borrow().clone();
        // The first stroke that is only in one of the two states.
        let differs = |a: &Strokes, b: &Strokes| {
            let k = a.iter().zip(b).take_while(|(a, b)| Rc::ptr_eq(a, b)).count();
            a.get(k).filter(|s| !b.iter().any(|o| Rc::ptr_eq(s, o))).cloned()
        };
        let at = differs(&now, &s).or_else(|| differs(&s, &now));
        self.imp().stepped.set(at.map(|s| s.bounds()).map(|b| (b.1 + b.3) as f32 / 2.0 * PX));
        to.borrow_mut().push(now);
        self.set(s);
        (self.imp().changed.get().unwrap())();
        true
    }
    /// How far the writing reaches, in page pixels.
    pub fn right_edge(&self) -> f32 {
        self.imp().strokes.borrow().iter().map(|s| s.bounds().2 as f32 * PX).fold(0.0, f32::max)
    }
}
