//! OpenNote's own icons: thin outlines on a 20 by 20 grid, drawn in the text
//! colour. Kept as SVG path data, so they need no icon theme and stay sharp.
use gtk::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};

#[rustfmt::skip]
const ICONS: &[(&str, &str)] = &[
    ("undo", "M7.5 4 L4 7.5 L7.5 11 M4 7.5 H11.5 A4.5 4.5 0 0 1 11.5 16.5 H9"),
    ("redo", "M12.5 4 L16 7.5 L12.5 11 M16 7.5 H8.5 A4.5 4.5 0 0 0 8.5 16.5 H11"),
    ("panel", "M4.5 4 H15.5 A1.5 1.5 0 0 1 17 5.5 V14.5 A1.5 1.5 0 0 1 15.5 16 H4.5 A1.5 1.5 0 0 1 3 14.5 V5.5 A1.5 1.5 0 0 1 4.5 4 Z M8 4 V16"),
    ("search", "M13 8.5 A4.5 4.5 0 1 1 4 8.5 A4.5 4.5 0 1 1 13 8.5 Z M11.8 11.8 L16.5 16.5"),
    ("more", "M5 10 H5.1 M10 10 H10.1 M15 10 H15.1"),
    ("plus", "M10 4 V16 M4 10 H16"),
    ("close", "M5 5 L15 15 M15 5 L5 15"),
    ("up", "M5 12 L10 7 L15 12"),
    ("down", "M5 8 L10 13 L15 8"),
    ("full", "M4 8 V4 H8 M12 4 H16 V8 M16 12 V16 H12 M8 16 H4 V12"),
    ("page", "M5 3 H11 L15 7 V17 H5 Z M11 3 V7 H15"),
    ("page-add", "M9 17 H5 V3 H11 L15 7 V9.5 M11 3 V7 H15 M14 12 V18 M11 15 H17"),
    ("section", "M4 5 H9 L10.5 7 H16 V16 H4 Z"),
    ("sort", "M6 4 V16 M3.5 13.5 L6 16 L8.5 13.5 M11 5 H17 M11 10 H15 M11 15 H13"),
    ("bold", "M6.5 4 H10.5 A3 3 0 0 1 10.5 10 H6.5 Z M6.5 10 H11.3 A3 3 0 0 1 11.3 16 H6.5 Z M7 4 V16"),
    ("italic", "M9 4 H14 M6 16 H11 M11.7 4 L8.3 16"),
    ("underline", "M6 3.5 V9 A4 4 0 0 0 14 9 V3.5 M5 16.5 H15"),
    ("strike", "M13.5 6.5 A3.5 2.5 0 0 0 10 4 A3.2 2.8 0 0 0 7 8 M4 10 H16 M6.5 13.5 A3.5 2.5 0 0 0 10 16 A3.2 2.8 0 0 0 13 12"),
    ("sub", "M4 5 L11 13 M11 5 L4 13 M13.5 13.3 A1.7 1.7 0 0 1 16.8 13.8 C16.8 15 14.5 15.8 13.5 17.2 H17"),
    ("sup", "M4 7 L11 15 M11 7 L4 15 M13.5 3.8 A1.7 1.7 0 0 1 16.8 4.3 C16.8 5.5 14.5 6.3 13.5 7.7 H17"),
    ("text-colour", "M6 13 L10 3.5 L14 13 M7.3 10 H12.7"),
    ("highlight", "M7 11 L13.5 4 L16.5 7 L10 13.5 Z M7 11 L6 14.5 L10 13.5"),
    ("clear", "M4 4 H13 M8.5 4 L6.5 13 M11 12 L16 17 M16 12 L11 17"),
    ("bullets", "M8 5 H17 M8 10 H17 M8 15 H17 M4 5 H4.1 M4 10 H4.1 M4 15 H4.1"),
    ("numbers", "M9 5 H17 M9 10 H17 M9 15 H17 M3.5 4 L4.7 3.3 V7 M3.4 12.8 A1.2 1.2 0 0 1 5.7 13.3 C5.6 14.3 4 15 3.5 16.5 H5.9"),
    ("outdent", "M3 4 H17 M10 8 H17 M10 12 H17 M3 16 H17 M6.5 7.8 L4 10 L6.5 12.2"),
    ("indent", "M3 4 H17 M10 8 H17 M10 12 H17 M3 16 H17 M4 7.8 L6.5 10 L4 12.2"),
    ("left", "M3 5 H17 M3 10 H11 M3 15 H14"),
    ("centre", "M3 5 H17 M6 10 H14 M4.5 15 H15.5"),
    ("right", "M3 5 H17 M9 10 H17 M6 15 H17"),
    ("todo", "M5.5 4 H14.5 A1.5 1.5 0 0 1 16 5.5 V14.5 A1.5 1.5 0 0 1 14.5 16 H5.5 A1.5 1.5 0 0 1 4 14.5 V5.5 A1.5 1.5 0 0 1 5.5 4 Z M7 10 L9.2 12.3 L13.2 7.7"),
    ("tag", "M3.5 4 H10 L16.5 10.5 L10.5 16.5 L3.5 10 Z M7 7.3 H7.1"),
    ("paint", "M4 4 H14 V8 H4 Z M14 6 H16.5 V10.5 H9.5 V12.5 M8.3 12.5 H10.7 V17 H8.3 Z"),
    ("spell", "M3.5 11 L6.5 4 L9.5 11 M4.6 8.5 H8.4 M9 14 L11.5 16.5 L17 10"),
    ("find-replace", "M12 7.5 A4 4 0 1 1 4 7.5 A4 4 0 1 1 12 7.5 Z M10.8 10.5 L13 12.7 M12 16 H17 M15 14 L17 16 L15 18"),
    ("table", "M3.5 4.5 H16.5 V15.5 H3.5 Z M3.5 8 H16.5 M3.5 11.8 H16.5 M8 4.5 V15.5 M12.3 4.5 V15.5"),
    ("picture", "M3.5 4.5 H16.5 V15.5 H3.5 Z M4 14 L8 9.5 L11.5 13 L13.5 11 L16.3 13.6 M12.5 7.5 H12.6"),
    ("attach", "M15.5 9 L9.8 14.8 A3.2 3.2 0 0 1 5.2 10.2 L11 4.4 A2.2 2.2 0 0 1 14.1 7.5 L8.5 13.1 A1.1 1.1 0 0 1 6.9 11.5 L12 6.5"),
    ("pdf", "M5 3 H11 L15 7 V17 H5 Z M11 3 V7 H15 M7.5 11 H12.5 M7.5 13.8 H12.5"),
    ("link", "M8.5 11.5 L11.5 8.5 M9.5 6.5 L11.3 4.7 A2.8 2.8 0 0 1 15.3 8.7 L13.5 10.5 M10.5 13.5 L8.7 15.3 A2.8 2.8 0 0 1 4.7 11.3 L6.5 9.5"),
    ("clock", "M16.5 10 A6.5 6.5 0 1 1 3.5 10 A6.5 6.5 0 1 1 16.5 10 Z M10 6 V10 L13 12"),
    ("symbol", "M4.5 16 H8 V14.3 A5.2 5.2 0 1 1 12 14.3 V16 H15.5"),
    ("microphone", "M10 3 A2.3 2.3 0 0 1 12.3 5.3 V9.5 A2.3 2.3 0 0 1 7.7 9.5 V5.3 A2.3 2.3 0 0 1 10 3 Z M5.2 9.5 A4.8 4.8 0 0 0 14.8 9.5 M10 14.3 V17"),
    ("video", "M3.5 5.5 H12.5 V14.5 H3.5 Z M12.5 9 L16.5 6.5 V13.5 L12.5 11"),
    ("cursor", "M5.5 3.5 L15 10.5 L10.5 11.3 L8 15.5 Z"),
    ("text", "M5 4 H15 V6.5 M5 6.5 V4 M10 4 V16 M8 16 H12"),
    ("eraser", "M4 11.5 L11 4.5 A1.2 1.2 0 0 1 12.7 4.5 L15.8 7.6 A1.2 1.2 0 0 1 15.8 9.3 L9.5 15.6 H7.2 L4 12.8 A1 1 0 0 1 4 11.5 Z M7.3 8.2 L12.4 13.2 M9 15.6 H16"),
    ("lasso", "M7.5 13 C4.5 12.2 3 10.5 3 8.5 C3 5.7 6 3.8 10 3.8 S17 5.7 17 8.5 S14 13.2 10.5 13.2 M9.8 13.6 A1.7 1.7 0 1 1 6.4 13.6 A1.7 1.7 0 1 1 9.8 13.6 Z M8 15.3 C8 16.6 7 17.2 6 17.2"),
    ("shapes", "M3.5 3.5 H11 V11 H3.5 Z M16.8 12.4 A4.4 4.4 0 1 1 8 12.4 A4.4 4.4 0 1 1 16.8 12.4 Z"),
    ("wand", "M4 16 L12 8 M13.5 3.5 V6 M16.5 6.5 H14 M10.5 5 L11.3 5.8 M15.5 9.8 L14.8 9"),
    ("ruler", "M3.5 13 L13 3.5 L16.5 7 L7 16.5 Z M6 10.6 L7.6 12.2 M8.3 8.3 L9.9 9.9 M10.6 6 L12.2 7.6"),
    ("space", "M3 4 H17 M3 16 H17 M10 6.5 V13.5 M7.8 8.7 L10 6.5 L12.2 8.7 M7.8 11.3 L10 13.5 L12.2 11.3"),
    ("line", "M4 16 L16 4"),
    ("arrow", "M4 16 L16 4 M9.5 4 H16 V10.5"),
    ("arrows", "M4 16 L16 4 M10.5 4 H16 V9.5 M4 10.5 V16 H9.5"),
    ("rectangle", "M3.5 5 H16.5 V15 H3.5 Z"),
    ("ellipse", "M17 10 A7 5.5 0 1 1 3 10 A7 5.5 0 1 1 17 10 Z"),
    ("triangle", "M10 4 L16.5 15.5 H3.5 Z"),
    ("diamond", "M10 3 L16.5 10 L10 17 L3.5 10 Z"),
    ("axes", "M4.5 3.5 V15.5 H16.5 M2.5 5.5 L4.5 3.5 L6.5 5.5 M14.5 13.5 L16.5 15.5 L14.5 17.5"),
    ("axes3", "M8.5 3 V11.5 H17 M8.5 11.5 L3 17 M6.7 4.8 L8.5 3 L10.3 4.8 M15.2 9.7 L17 11.5 L15.2 13.3 M3 14.3 V17 H5.7"),
    ("ruled", "M4 3.5 H16 V16.5 H4 Z M4 7 H16 M4 10 H16 M4 13 H16"),
    ("palette", "M10 3.5 A6.5 6.5 0 1 0 10 16.5 C11.6 16.5 11.6 15.2 11 14.4 C10.3 13.4 11 12.2 12.2 12.2 H14 A2.6 2.6 0 0 0 16.5 9.6 A6.6 6.2 0 0 0 10 3.5 Z M6.5 10 H6.6 M8 6.8 H8.1 M12 6.8 H12.1"),
    ("book", "M10 5.5 C8.5 4.2 6 3.9 3.5 4.2 V15.2 C6 14.9 8.5 15.2 10 16.5 C11.5 15.2 14 14.9 16.5 15.2 V4.2 C14 3.9 11.5 4.2 10 5.5 Z M10 5.5 V16.5"),
    ("slides", "M3.5 4 H16.5 V12.5 H3.5 Z M6 16 H14 M10 12.5 V16"),
    ("grid", "M4 4 H8.5 V8.5 H4 Z M11.5 4 H16 V8.5 H11.5 Z M4 11.5 H8.5 V16 H4 Z M11.5 11.5 H16 V16 H11.5 Z"),
    ("fit-page", "M5.5 3.5 H14.5 V16.5 H5.5 Z M10 6 V14 M8.2 7.8 L10 6 L11.8 7.8 M8.2 12.2 L10 14 L11.8 12.2"),
    ("back", "M12 5 L7 10 L12 15"),
    ("forward", "M8 5 L13 10 L8 15"),
    ("touch", "M8 11 V5.2 A1.3 1.3 0 0 1 10.6 5.2 V9.5 L14.3 10.3 A1.5 1.5 0 0 1 15.5 12 L14.7 16.5 H8.8 L5.3 12.4 A1.1 1.1 0 0 1 7 11 L8 12"),
    ("replay", "M7 4.5 L15.5 10 L7 15.5 Z"),
    ("zoom-in", "M13 8.5 A4.5 4.5 0 1 1 4 8.5 A4.5 4.5 0 1 1 13 8.5 Z M11.8 11.8 L16.5 16.5 M6.5 8.5 H10.5 M8.5 6.5 V10.5"),
    ("zoom-out", "M13 8.5 A4.5 4.5 0 1 1 4 8.5 A4.5 4.5 0 1 1 13 8.5 Z M11.8 11.8 L16.5 16.5 M6.5 8.5 H10.5"),
    ("fit", "M3.5 5 V15 M16.5 5 V15 M6 10 H14 M8 8 L6 10 L8 12 M12 8 L14 10 L12 12"),
    ("rules", "M3.5 5 H16.5 M3.5 8.3 H16.5 M3.5 11.6 H16.5 M3.5 15 H16.5"),
    ("reader", "M10 6 C8.5 4.6 6 4.3 3.5 4.7 V15 C6 14.6 8.5 14.9 10 16.3 C11.5 14.9 14 14.6 16.5 15 V4.7 C14 4.3 11.5 4.6 10 6 Z M10 6 V16.3"),
    ("moon", "M15.8 11.6 A6.3 6.3 0 1 1 8.4 4.2 A5 5 0 0 0 15.8 11.6 Z"),
    ("history", "M4 6.5 A6.5 6.5 0 1 1 3.6 11 M4 3 V6.7 H7.7 M10 6.5 V10 L12.5 11.5"),
    ("trash", "M4 5.5 H16 M8 5.5 V3.5 H12 V5.5 M5.5 5.5 L6.3 16.5 H13.7 L14.5 5.5 M8.5 8.5 V13.5 M11.5 8.5 V13.5"),
    ("sync", "M4 9 A6.2 6.2 0 0 1 15.2 6.5 M15.8 3.5 V6.8 H12.5 M16 11 A6.2 6.2 0 0 1 4.8 13.5 M4.2 16.5 V13.2 H7.5"),
    ("laptop", "M5.5 4.5 H14.5 A1 1 0 0 1 15.5 5.5 V12.5 H4.5 V5.5 A1 1 0 0 1 5.5 4.5 Z M2.8 15.5 H17.2"),
    ("keyboard", "M2.5 5.5 H17.5 V14.5 H2.5 Z M5.5 8.5 H5.6 M8.5 8.5 H8.6 M11.5 8.5 H11.6 M14.5 8.5 H14.6 M6.5 11.8 H13.5"),
];

/// The logo of OneNote, simplified for small sizes: a notebook with three tabs.
/// Filled, in colours of its own, from back to front.
#[rustfmt::skip]
const ONENOTE: &[(&str, &str)] = &[
    ("#ca64ea", "M7 2 H16.5 A1.5 1.5 0 0 1 18 3.5 V6 H5.5 V3.5 A1.5 1.5 0 0 1 7 2 Z"),
    ("#ae4bd5", "M5.5 6 H18 V10 H5.5 Z"),
    ("#9332bf", "M5.5 10 H18 V14 H5.5 Z"),
    ("#7719aa", "M5.5 14 H18 V16.5 A1.5 1.5 0 0 1 16.5 18 H7 A1.5 1.5 0 0 1 5.5 16.5 Z"),
    ("#5b1284", "M3 5 H11 A1 1 0 0 1 12 6 V14 A1 1 0 0 1 11 15 H3 A1 1 0 0 1 2 14 V6 A1 1 0 0 1 3 5 Z"),
    ("#ffffff", "M4.4 12.9 V7.1 H6 L8.2 10.7 V7.1 H9.6 V12.9 H8 L5.8 9.3 V12.9 Z"),
];

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Icon {
        pub path: RefCell<Option<gsk::Path>>,
        pub weight: Cell<f32>,
        /// Drawn instead of the path.
        pub fills: RefCell<Vec<(gdk::RGBA, gsk::Path)>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Icon {
        const NAME: &'static str = "OpenNoteIcon";
        type Type = super::Icon;
        type ParentType = gtk::Widget;
        fn class_init(c: &mut Self::Class) {
            c.set_css_name("icon");
        }
    }
    impl ObjectImpl for Icon {}
    impl WidgetImpl for Icon {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            // The style sheet says how large; this is only the least.
            (12, 12, -1, -1)
        }
        fn snapshot(&self, s: &gtk::Snapshot) {
            let w = self.obj();
            let k = w.width().min(w.height()) as f32 / 20.0;
            s.translate(&graphene::Point::new(
                (w.width() as f32 - 20.0 * k) / 2.0,
                (w.height() as f32 - 20.0 * k) / 2.0,
            ));
            s.scale(k, k);
            for (c, p) in &*self.fills.borrow() {
                s.append_fill(p, gsk::FillRule::Winding, c);
            }
            let Some(p) = &*self.path.borrow() else { return };
            let line = gsk::Stroke::new(self.weight.get());
            line.set_line_cap(gsk::LineCap::Round);
            line.set_line_join(gsk::LineJoin::Round);
            s.append_stroke(p, &line, &w.color());
        }
    }
}

glib::wrapper! {
    pub struct Icon(ObjectSubclass<imp::Icon>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

pub fn icon(name: &str) -> Icon {
    let i: Icon = glib::Object::builder()
        .property("can-target", false)
        .property("halign", gtk::Align::Center)
        .property("valign", gtk::Align::Center)
        .build();
    let d = ICONS.iter().find(|n| n.0 == name).map(|n| n.1);
    debug_assert!(d.is_some(), "no icon called {name}");
    *i.imp().path.borrow_mut() = d.and_then(|d| gsk::Path::parse(d).ok());
    // Lone dots, and the letter for bold, need more weight.
    i.imp().weight.set(if matches!(name, "more" | "bold") { 2.0 } else { 1.35 });
    i
}

/// The logo of OneNote.
pub fn onenote() -> Icon {
    let i: Icon =
        glib::Object::builder().property("halign", gtk::Align::Center).property("valign", gtk::Align::Center).build();
    let part = |(c, d): &(&str, &str)| Some((gdk::RGBA::parse(*c).ok()?, gsk::Path::parse(d).ok()?));
    *i.imp().fills.borrow_mut() = ONENOTE.iter().filter_map(part).collect();
    i
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_icon_is_a_valid_path_with_its_own_name() {
        let mut seen = std::collections::HashSet::new();
        for (name, d) in super::ICONS {
            assert!(seen.insert(name), "{name} twice");
            let b = gtk::gsk::Path::parse(d).unwrap_or_else(|_| panic!("{name}")).bounds().unwrap();
            assert!(b.x() >= 2.0 && b.y() >= 2.0 && b.x() + b.width() <= 18.5 && b.y() + b.height() <= 18.5, "{name}");
        }
        assert!(
            super::ONENOTE
                .iter()
                .all(|(c, d)| { gtk::gdk::RGBA::parse(*c).is_ok() && gtk::gsk::Path::parse(d).is_ok() })
        );
    }
}
