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
    }
    impl Default for Zoom {
        fn default() -> Self {
            Zoom { child: RefCell::default(), level: Cell::new(1.0) }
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
            let n = self.child.borrow().as_ref().map_or(0, |c| c.measure(o, -1).1);
            let n = (n as f32 * self.level.get()).ceil() as i32;
            (n, n, -1, -1)
        }
        fn size_allocate(&self, w: i32, h: i32, _: i32) {
            let z = self.level.get();
            if let Some(c) = &*self.child.borrow() {
                // At least what the child needs, whatever the rounding does.
                let side = |n: i32, o| ((n as f32 / z).ceil() as i32).max(c.measure(o, -1).0);
                let (w, h) = (side(w, gtk::Orientation::Horizontal), side(h, gtk::Orientation::Vertical));
                c.allocate(w, h, -1, Some(gsk::Transform::new().scale(z, z)));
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
}
