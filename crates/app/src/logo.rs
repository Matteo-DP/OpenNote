//! The logo, drawn from the same file that is installed as the icon, so it
//! needs no icon theme and stays sharp.
use gtk::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};

const FILE: &str = include_str!("../assets/io.github.nekros.OpenNote.svg");
/// Of the drawing, in its own units.
const SIDE: f32 = 256.0;

/// The values of an attribute, in the order of the file.
fn values<'a>(name: &str) -> impl Iterator<Item = &'a str> {
    let start = format!(" {name}=\"");
    FILE.match_indices(&start).map(|(i, s)| i + s.len()).collect::<Vec<_>>().into_iter().map(|i| {
        let rest = &FILE[i..];
        rest.split('"').next().unwrap_or(rest)
    })
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Logo;
    #[glib::object_subclass]
    impl ObjectSubclass for Logo {
        const NAME: &'static str = "OpenNoteLogo";
        type Type = super::Logo;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for Logo {}
    impl WidgetImpl for Logo {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (96, 96, -1, -1)
        }
        fn snapshot(&self, s: &gtk::Snapshot) {
            let w = self.obj();
            let k = w.width().min(w.height()) as f32 / SIDE;
            s.scale(k, k);
            let mut fills = values("fill").filter_map(|c| gdk::RGBA::parse(c).ok());
            let (Some(ground), Some(ink)) = (fills.next(), fills.next()) else { return };
            let round = values("rx").next().and_then(|r| r.parse().ok()).unwrap_or(0.0);
            let whole = graphene::Rect::new(0.0, 0.0, SIDE, SIDE);
            s.push_rounded_clip(&gsk::RoundedRect::from_rect(whole, round));
            s.append_color(&ground, &whole);
            s.pop();
            // As in the file: `translate(124 124) rotate(45)`.
            s.translate(&graphene::Point::new(124.0, 124.0));
            s.rotate(45.0);
            for p in values("d").filter_map(|d| gsk::Path::parse(d).ok()) {
                s.append_fill(&p, gsk::FillRule::EvenOdd, &ink);
            }
        }
    }
}

glib::wrapper! {
    pub struct Logo(ObjectSubclass<imp::Logo>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

pub fn logo() -> Logo {
    glib::Object::builder()
        .property("can-target", false)
        .property("halign", gtk::Align::Center)
        .property("valign", gtk::Align::Center)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_can_be_drawn_and_has_the_accent_colour() {
        assert!(FILE.contains("viewBox=\"0 0 256 256\"") && FILE.contains("translate(124 124) rotate(45)"));
        assert_eq!(values("d").filter(|d| gsk::Path::parse(d).is_ok()).count(), 3);
        let css = include_str!("style.css");
        let accent = css.split("@define-color accent ").nth(1).unwrap().split(';').next().unwrap();
        assert_eq!(values("fill").next(), Some(accent));
    }
}
