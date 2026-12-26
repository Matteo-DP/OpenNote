//! The handwriting layer: draws strokes and turns pen input into new ones.
//!
//! Finished strokes become render nodes once and are then reused, so a new
//! point only redraws the stroke being written.
use crate::paper;
use gtk::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use quire_core::ink::{FULL, PX, Stroke};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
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

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct InkLayer {
        pub strokes: RefCell<Vec<Stroke>>,
        pub nodes: RefCell<Vec<Option<gsk::RenderNode>>>,
        pub undo: RefCell<Vec<Vec<Stroke>>>,
        pub redo: RefCell<Vec<Vec<Stroke>>>,
        /// State before the current gesture.
        pub before: RefCell<Option<Vec<Stroke>>>,
        pub live: RefCell<Option<Stroke>>,
        pub last: Cell<Option<(f32, f32)>>,
        /// Where pictures lie, in page pixels.
        pub pictures: RefCell<Vec<graphene::Rect>>,
        pub changed: OnceCell<Rc<dyn Fn()>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for InkLayer {
        const NAME: &'static str = "QuireInkLayer";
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
            let mut nodes = self.nodes.borrow_mut();
            for (n, s) in nodes.iter_mut().zip(self.strokes.borrow().iter()) {
                if n.is_none() {
                    *n = node(s, self.on_picture(s));
                }
                if let Some(n) = n {
                    snap.append_node(n);
                }
            }
            if let Some(n) = self.live.borrow().as_ref().and_then(|s| node(s, self.on_picture(s))) {
                snap.append_node(&n);
            }
        }
    }
}

impl imp::InkLayer {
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
        w.set(strokes);
        w
    }
    fn set(&self, s: Vec<Stroke>) {
        *self.imp().nodes.borrow_mut() = vec![None; s.len()];
        *self.imp().strokes.borrow_mut() = s;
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
    pub fn strokes(&self) -> Vec<Stroke> {
        self.imp().strokes.borrow().clone()
    }
    pub fn busy(&self) -> bool {
        self.imp().before.borrow().is_some()
    }

    /// Pen down, in page pixels; pressure 0–1. Without a pen, erase.
    pub fn begin(&self, pen: Option<&Pen>, x: f32, y: f32, force: f32) {
        let i = self.imp();
        *i.before.borrow_mut() = Some(i.strokes.borrow().clone());
        i.last.set(Some((x, y)));
        if let Some(p) = pen {
            *i.live.borrow_mut() = Some(Stroke {
                pts: vec![],
                width: p.width,
                height: p.width,
                color: p.color.clone(),
                transparency: if p.highlighter { 128 } else { 0 },
                highlighter: p.highlighter,
                rect: false,
            });
        }
        self.extend(x, y, force);
    }

    pub fn extend(&self, x: f32, y: f32, force: f32) {
        let i = self.imp();
        if let Some(s) = i.live.borrow_mut().as_mut() {
            let p = ((x / PX).round() as i32, (y / PX).round() as i32, (force.clamp(0.0, 1.0) * FULL as f32) as u16);
            if s.pts.last().is_none_or(|l| (l.0, l.1) != (p.0, p.1)) {
                s.pts.push(p);
            }
        } else if self.busy() {
            // Test along the path, so quick swipes do not skip strokes.
            let (lx, ly) = i.last.get().unwrap_or((x, y));
            let steps = ((x - lx).hypot(y - ly) / 4.0).ceil().max(1.0) as i32;
            let (mut st, mut nodes) = (i.strokes.borrow_mut(), i.nodes.borrow_mut());
            let mut k = 0;
            while k < st.len() {
                let hit = (0..=steps).any(|n| {
                    let t = n as f32 / steps as f32;
                    st[k].hit((lx + (x - lx) * t) / PX, (ly + (y - ly) * t) / PX, 5.0 / PX)
                });
                if hit {
                    st.remove(k);
                    nodes.remove(k);
                } else {
                    k += 1;
                }
            }
        }
        i.last.set(Some((x, y)));
        self.queue_draw();
    }

    /// Pen up. Returns whether anything changed.
    pub fn finish(&self) -> bool {
        let i = self.imp();
        let Some(before) = i.before.take() else { return false };
        if let Some(s) = i.live.take() {
            i.nodes.borrow_mut().push(None);
            i.strokes.borrow_mut().push(s);
        }
        if i.strokes.borrow().len() == before.len() {
            return false;
        }
        let mut u = i.undo.borrow_mut();
        u.push(before);
        if u.len() > 100 {
            u.remove(0);
        }
        drop(u);
        i.redo.borrow_mut().clear();
        self.queue_resize();
        self.queue_draw();
        (i.changed.get().unwrap())();
        true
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
    fn step(&self, from: &RefCell<Vec<Vec<Stroke>>>, to: &RefCell<Vec<Vec<Stroke>>>) -> bool {
        // Not in the middle of a stroke: finishing it would mix up the steps.
        if self.busy() {
            return false;
        }
        let Some(s) = from.borrow_mut().pop() else { return false };
        to.borrow_mut().push(self.strokes());
        self.set(s);
        (self.imp().changed.get().unwrap())();
        true
    }
    /// How far the writing reaches, in page pixels.
    pub fn right_edge(&self) -> f32 {
        self.imp().strokes.borrow().iter().map(|s| s.bounds().2 as f32 * PX).fold(0.0, f32::max)
    }
}
