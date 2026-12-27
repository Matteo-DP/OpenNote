//! Shows one child larger or smaller. Input reaches the child in its own
//! coordinates, so nothing on the page has to know about the zoom.
use gtk::{glib, gsk, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};

pub const MIN: f32 = 0.25;
pub const MAX: f32 = 4.0;

mod imp {
    use super::*;

    pub struct Zoom {
        pub child: RefCell<Option<gtk::Widget>>,
        pub level: Cell<f32>,
        /// The part of the child to show, instead of all of it.
        pub frame: Cell<Option<(f32, f32, f32, f32)>>,
    }
    impl Default for Zoom {
        fn default() -> Self {
            Zoom { child: RefCell::default(), level: Cell::new(1.0), frame: Cell::default() }
        }
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Zoom {
        const NAME: &'static str = "QuireZoom";
        type Type = super::Zoom;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for Zoom {
        fn dispose(&self) {
            if let Some(c) = self.child.take() {
                c.unparent();
            }
        }
    }
    impl WidgetImpl for Zoom {
        fn measure(&self, o: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            if let Some((_, _, w, h)) = self.frame.get() {
                let n = if o == gtk::Orientation::Horizontal { w } else { h };
                let n = (n * self.level.get()).floor() as i32;
                return (n, n, -1, -1);
            }
            let n = self.child.borrow().as_ref().map_or(0, |c| c.measure(o, -1).1);
            let n = (n as f32 * self.level.get()).ceil() as i32;
            (n, n, -1, -1)
        }
        fn size_allocate(&self, w: i32, h: i32, _: i32) {
            let z = self.level.get();
            if let (Some((x, y, ..)), Some(c)) = (self.frame.get(), &*self.child.borrow()) {
                let (_, cw, ..) = c.measure(gtk::Orientation::Horizontal, -1);
                let (_, ch, ..) = c.measure(gtk::Orientation::Vertical, cw);
                let pad = self.obj().pad((w as f32, h as f32));
                let at = gtk::graphene::Point::new(pad.0 - x * z, pad.1 - y * z);
                c.allocate(cw, ch, -1, Some(gsk::Transform::new().translate(&at).scale(z, z)));
                return;
            }
            if let Some(c) = &*self.child.borrow() {
                // At least what the child needs, whatever the rounding does.
                let side = |n: i32, o| ((n as f32 / z).ceil() as i32).max(c.measure(o, -1).0);
                let (w, h) = (side(w, gtk::Orientation::Horizontal), side(h, gtk::Orientation::Vertical));
                c.allocate(w, h, -1, Some(gsk::Transform::new().scale(z, z)));
            }
        }
        fn snapshot(&self, snap: &gtk::Snapshot) {
            let Some(area) = self.obj().area() else { return self.parent_snapshot(snap) };
            // Nothing of the slides above and below.
            snap.push_clip(&area);
            let paper = if crate::paper::is_light() { 1.0 } else { 0.1 };
            snap.append_color(&gtk::gdk::RGBA::new(paper, paper, paper, 1.0), &area);
            self.parent_snapshot(snap);
            snap.pop();
        }
        /// Beside the frame there is nothing to click.
        fn contains(&self, x: f64, y: f64) -> bool {
            match self.obj().area() {
                Some(a) => a.contains_point(&gtk::graphene::Point::new(x as f32, y as f32)),
                None => self.parent_contains(x, y),
            }
        }
    }
}

glib::wrapper! {
    pub struct Zoom(ObjectSubclass<imp::Zoom>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Zoom {
    pub fn new() -> Zoom {
        glib::Object::builder().property("overflow", gtk::Overflow::Hidden).build()
    }
    pub fn set_child(&self, c: &impl IsA<gtk::Widget>) {
        if let Some(old) = self.imp().child.replace(Some(c.clone().upcast())) {
            old.unparent();
        }
        c.set_parent(self);
    }
    pub fn level(&self) -> f32 {
        self.imp().level.get()
    }
    /// Returns the level that was set, within the limits.
    pub fn set_level(&self, z: f32) -> f32 {
        let z = if z.is_finite() { z.clamp(MIN, MAX) } else { 1.0 };
        self.imp().level.set(z);
        self.queue_resize();
        z
    }
    /// Show only a part of the child, given in its own coordinates.
    pub fn set_frame(&self, f: Option<(f32, f32, f32, f32)>) {
        if self.imp().frame.replace(f) != f {
            self.queue_resize();
            self.queue_draw();
        }
    }
    pub fn frame(&self) -> Option<(f32, f32, f32, f32)> {
        self.imp().frame.get()
    }
    /// Room left of and above the frame when it is smaller than `size`.
    pub fn pad(&self, size: (f32, f32)) -> (f32, f32) {
        let z = self.level();
        self.frame().map_or((0.0, 0.0), |(_, _, w, h)| {
            (((size.0 - w * z) / 2.0).max(0.0).floor(), ((size.1 - h * z) / 2.0).max(0.0).floor())
        })
    }
    /// Where the frame is on the widget.
    fn area(&self) -> Option<gtk::graphene::Rect> {
        let (_, _, w, h) = self.frame()?;
        let (x, y) = self.pad((self.width() as f32, self.height() as f32));
        Some(gtk::graphene::Rect::new(x, y, w * self.level(), h * self.level()))
    }
}
