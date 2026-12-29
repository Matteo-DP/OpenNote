//! The paper of a page: a `GtkFixed` that can have lines or a grid.
use crate::paper;
use gtk::{gdk, glib, graphene, prelude::*, subclass::prelude::*};
use std::cell::Cell;

/// Name, what the menu calls it, distance in pixels, and whether lines go
/// down too.
pub const LINES: [(&str, &str, f32, bool); 7] = [
    ("", "None", 0.0, false),
    ("narrow", "Narrow lines", 24.0, false),
    ("college", "College lines", 27.0, false),
    ("wide", "Wide lines", 34.0, false),
    ("grid-small", "Small grid", 19.0, true),
    ("grid", "Medium grid", 28.0, true),
    ("grid-large", "Large grid", 38.0, true),
];

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Sheet {
        pub lines: Cell<usize>,
        /// Drawing for print, where repeated tiles would show seams.
        pub print: Cell<bool>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Sheet {
        const NAME: &'static str = "OpenNoteSheet";
        type Type = super::Sheet;
        type ParentType = gtk::Fixed;
    }
    impl ObjectImpl for Sheet {}
    impl WidgetImpl for Sheet {
        fn snapshot(&self, snap: &gtk::Snapshot) {
            let (_, _, gap, grid) = LINES[self.lines.get()];
            let (w, h) = (self.obj().width() as f32, self.obj().height() as f32);
            let c = if paper::is_light() {
                gdk::RGBA::new(0.35, 0.55, 0.8, 0.4)
            } else {
                gdk::RGBA::new(0.6, 0.72, 0.9, 0.17)
            };
            if gap > 0.0 && self.print.get() {
                for n in 1..=(h / gap) as usize {
                    snap.append_color(&c, &graphene::Rect::new(0.0, n as f32 * gap - 1.0, w, 1.0));
                }
                for n in 1..=(if grid { w / gap } else { 0.0 }) as usize {
                    snap.append_color(&c, &graphene::Rect::new(n as f32 * gap - 1.0, 0.0, 1.0, h));
                }
            } else if gap > 0.0 && w > 0.0 && h > 0.0 {
                // One tile, repeated by the renderer.
                let all = graphene::Rect::new(0.0, 0.0, w, h);
                snap.push_repeat(&all, Some(&graphene::Rect::new(0.0, 0.0, gap, gap)));
                snap.append_color(&c, &graphene::Rect::new(0.0, gap - 1.0, gap, 1.0));
                if grid {
                    snap.append_color(&c, &graphene::Rect::new(gap - 1.0, 0.0, 1.0, gap - 1.0));
                }
                snap.pop();
            }
            self.parent_snapshot(snap);
        }
    }
    impl FixedImpl for Sheet {}
}

glib::wrapper! {
    pub struct Sheet(ObjectSubclass<imp::Sheet>)
        @extends gtk::Fixed, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Sheet {
    pub fn new(lines: &str) -> Sheet {
        let s: Sheet = glib::Object::new();
        s.set_lines(lines);
        s
    }
    /// The paper and everything on it.
    pub fn drawing(&self) -> Option<gtk::gsk::RenderNode> {
        let snap = gtk::Snapshot::new();
        self.imp().print.set(true);
        self.imp().snapshot(&snap);
        self.imp().print.set(false);
        snap.to_node()
    }
    pub fn lines(&self) -> &'static str {
        LINES[self.imp().lines.get()].0
    }
    pub fn set_lines(&self, name: &str) {
        self.imp().lines.set(LINES.iter().position(|l| l.0 == name).unwrap_or(0));
        self.queue_draw();
    }
}
