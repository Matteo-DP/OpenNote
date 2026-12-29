//! The page with the lists beside it. The lists slide: docked they push the
//! page aside, and hidden ones float over the page while they are needed.
use gtk::{gdk, glib, gsk, prelude::*, subclass::prelude::*};
use std::cell::{Cell, OnceCell, RefCell};

pub const MIN_WIDTH: i32 = 290;
pub const MAX_WIDTH: i32 = 700;
/// Pointer this close to the left edge brings hidden lists out.
const EDGE: f64 = 8.0;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Lists {
    #[default]
    Docked,
    Hidden,
    /// Over the page, until the pointer leaves.
    Floating,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Drawer {
        pub lists: OnceCell<gtk::Widget>,
        pub page: OnceCell<gtk::Widget>,
        pub grip: OnceCell<gtk::Widget>,
        pub state: Cell<Lists>,
        pub width: Cell<i32>,
        /// How long a slide takes, in milliseconds.
        pub time: Cell<i32>,
        /// Whether the left edge brings hidden lists out.
        pub edge: Cell<bool>,
        /// Share of the lists that is visible, and of the page's push aside.
        pub shown: Cell<f32>,
        pub pushed: Cell<f32>,
        pub slide: RefCell<Option<gtk::TickCallbackId>>,
        /// Waiting to come out or go away.
        pub wait: RefCell<Option<glib::SourceId>>,
        pub pointer: Cell<f64>,
        /// Says whether the lists are in use, and must not go away yet.
        pub hold: OnceCell<Box<dyn Fn() -> bool>>,
        /// Says whether the page is in use, and must not be covered.
        pub busy: OnceCell<Box<dyn Fn() -> bool>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Drawer {
        const NAME: &'static str = "OpenNoteDrawer";
        type Type = super::Drawer;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for Drawer {
        fn dispose(&self) {
            if let Some(w) = self.wait.take() {
                w.remove();
            }
            [&self.lists, &self.page, &self.grip].into_iter().filter_map(|w| w.get()).for_each(|w| w.unparent());
        }
    }
    impl WidgetImpl for Drawer {
        fn measure(&self, o: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let size = |w: &OnceCell<gtk::Widget>| w.get().map_or((0, 0), |w| (w.measure(o, -1).0, w.measure(o, -1).1));
            let (a, b) = (size(&self.lists), size(&self.page));
            (a.0.max(b.0), a.1.max(b.1), -1, -1)
        }
        fn size_allocate(&self, w: i32, h: i32, _: i32) {
            let (Some(lists), Some(page), Some(grip)) = (self.lists.get(), self.page.get(), self.grip.get()) else {
                return;
            };
            let wide = self.obj().wide().min(w);
            let least = |c: &gtk::Widget| c.measure(gtk::Orientation::Horizontal, -1).0;
            let at = |x: f32| Some(gsk::Transform::new().translate(&gtk::graphene::Point::new(x, 0.0)));
            let push = (wide as f32 * self.pushed.get()).round();
            page.allocate((w - push as i32).max(least(page)), h, -1, at(push));
            let shown = self.shown.get();
            // Out of sight is also out of reach of the keyboard.
            lists.set_child_visible(shown > 0.0);
            grip.set_child_visible(shown == 1.0);
            if shown > 0.0 {
                let x = (wide as f32 * (shown - 1.0)).round();
                lists.allocate(wide.max(least(lists)), h, -1, at(x));
                grip.allocate(6.max(least(grip)), h, -1, at(x + wide as f32 - 3.0));
            }
        }
    }
}

glib::wrapper! {
    pub struct Drawer(ObjectSubclass<imp::Drawer>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Drawer {
    pub fn new() -> Drawer {
        let d: Drawer = glib::Object::builder().property("overflow", gtk::Overflow::Hidden).build();
        let i = d.imp();
        i.width.set(360);
        i.time.set(220);
        i.edge.set(true);
        i.shown.set(1.0);
        i.pushed.set(1.0);
        d
    }

    pub fn fill(
        &self,
        lists: &impl IsA<gtk::Widget>,
        page: &impl IsA<gtk::Widget>,
        hold: impl Fn() -> bool + 'static,
        busy: impl Fn() -> bool + 'static,
    ) {
        let i = self.imp();
        let grip = gtk::Box::builder().css_classes(["grip"]).build();
        grip.set_cursor_from_name(Some("col-resize"));
        // In drawing order: the lists lie over the page.
        page.set_parent(self);
        lists.set_parent(self);
        grip.set_parent(self);
        let _ = i.page.set(page.clone().upcast());
        let _ = i.lists.set(lists.clone().upcast());
        let _ = i.hold.set(Box::new(hold));
        let _ = i.busy.set(Box::new(busy));

        let drag = gtk::GestureDrag::new();
        let from = Cell::new(0);
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = d)]
            self,
            move |g, _, _| {
                // The grip moves along, so measure against the drawer.
                let Some(x) = g
                    .widget()
                    .zip(g.point(None))
                    .and_then(|(w, (x, y))| w.compute_point(&d, &gtk::graphene::Point::new(x as f32, y as f32)))
                else {
                    return;
                };
                if from.replace(x.x() as i32) != x.x() as i32 {
                    d.imp().width.set((x.x() as i32).clamp(MIN_WIDTH, MAX_WIDTH));
                    d.queue_allocate();
                }
            }
        ));
        grip.add_controller(drag);
        let _ = i.grip.set(grip.upcast());

        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        let moved = glib::clone!(
            #[weak(rename_to = d)]
            self,
            move |c: &gtk::EventControllerMotion, x: f64, _: f64| {
                // Dragging something, such as a selection, is not asking for the lists.
                let pressed = gdk::ModifierType::BUTTON1_MASK | gdk::ModifierType::BUTTON3_MASK;
                d.pointer_at(x, c.current_event_state().intersects(pressed));
            }
        );
        motion.connect_enter(moved.clone());
        motion.connect_motion(moved);
        motion.connect_leave(glib::clone!(
            #[weak(rename_to = d)]
            self,
            move |_| {
                // Leaving past the left edge still means the lists are wanted.
                if d.imp().pointer.get() > EDGE {
                    d.pointer_at(f64::MAX, false);
                }
            }
        ));
        self.add_controller(motion);
    }

    /// The chosen width.
    pub fn width(&self) -> i32 {
        self.imp().width.get()
    }
    /// The width in use: large text can need more than was chosen.
    fn wide(&self) -> i32 {
        let least = self.imp().lists.get().map_or(0, |l| l.measure(gtk::Orientation::Horizontal, -1).0);
        self.width().clamp(MIN_WIDTH, MAX_WIDTH).max(least)
    }
    pub fn set_width(&self, w: i32) {
        self.imp().width.set(w.clamp(MIN_WIDTH, MAX_WIDTH));
        self.queue_allocate();
    }
    pub fn set_slide(&self, ms: i32) {
        self.imp().time.set(ms.max(1));
    }
    pub fn set_edge(&self, on: bool) {
        self.imp().edge.set(on);
    }

    pub fn state(&self) -> Lists {
        self.imp().state.get()
    }

    /// The pointer is `x` from the left edge.
    pub fn pointer_at(&self, x: f64, pressed: bool) {
        let i = self.imp();
        i.pointer.set(x);
        let wide = self.wide() as f64;
        let wanted = match i.state.get() {
            Lists::Docked => return,
            Lists::Hidden => i.edge.get() && x <= EDGE && !pressed && !i.busy.get().is_some_and(|b| b()),
            Lists::Floating => x > wide + 12.0 && !pressed,
        };
        if !wanted {
            if let Some(w) = i.wait.take() {
                w.remove();
            }
        } else if i.wait.borrow().is_none() {
            // Short pauses, so passing by does not make the lists flicker.
            let ms = if i.state.get() == Lists::Hidden { 90 } else { 280 };
            let d = self.downgrade();
            let id = glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
                let Some(d) = d.upgrade() else { return };
                d.imp().wait.take();
                match d.state() {
                    Lists::Hidden => d.show(Lists::Floating),
                    Lists::Floating => d.release(),
                    Lists::Docked => {}
                }
            });
            *i.wait.borrow_mut() = Some(id);
        }
    }

    /// Put floating lists away, unless the pointer or something else holds them.
    pub fn release(&self) {
        let i = self.imp();
        let away = i.pointer.get() > self.wide() as f64 + 12.0;
        if self.state() == Lists::Floating && away && !i.hold.get().is_some_and(|h| h()) {
            self.show(Lists::Hidden);
        }
    }

    pub fn show(&self, to: Lists) {
        let i = self.imp();
        if let Some(w) = i.wait.take() {
            w.remove();
        }
        if i.state.replace(to) == to {
            return;
        }
        if let Some(l) = i.lists.get() {
            // Keep the look of floating lists until they are gone.
            match to {
                Lists::Floating => l.add_css_class("floating"),
                Lists::Docked => l.remove_css_class("floating"),
                Lists::Hidden => {}
            }
        }
        if let Some(t) = i.slide.take() {
            t.remove();
        }
        let (a0, b0) = (i.shown.get(), i.pushed.get());
        let (a1, b1) = match to {
            Lists::Docked => (1.0, 1.0),
            Lists::Hidden => (0.0, 0.0),
            Lists::Floating => (1.0, 0.0),
        };
        let set = move |d: &Drawer, t: f32| {
            let e = 1.0 - (1.0 - t).powi(3);
            // Exact at the end: visibility depends on it.
            let mix = |a: f32, b: f32| if t >= 1.0 { b } else { a + (b - a) * e };
            d.imp().shown.set(mix(a0, a1));
            d.imp().pushed.set(mix(b0, b1));
            d.queue_allocate();
        };
        if !self.settings().is_gtk_enable_animations() || !self.is_mapped() {
            return set(self, 1.0);
        }
        let start = Cell::new(None);
        let time = i.time.get() as f32;
        let tick = self.add_tick_callback(move |d, clock| {
            let now = clock.frame_time();
            let t = (now - start.get().unwrap_or(now)) as f32 / 1000.0 / time;
            if start.get().is_none() {
                start.set(Some(now));
            }
            set(d, t.min(1.0));
            if t < 1.0 {
                return glib::ControlFlow::Continue;
            }
            d.imp().slide.take();
            glib::ControlFlow::Break
        });
        *i.slide.borrow_mut() = Some(tick);
    }
}
