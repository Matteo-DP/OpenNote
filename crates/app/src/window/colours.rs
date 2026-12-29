//! Colour schemes: five colours, from which the style sheet makes all others.
//! The window stays dark, because its text and icons are light.
use super::*;

/// Behind the title bar, the tools, the lists and a dark page; and the colour
/// of what is chosen.
type Scheme = [gdk::RGBA; 5];

/// Name in the style sheet, words, and explanation.
const COLOURS: [(&str, &str, &str); 5] = [
    ("bar", "Title bar", ""),
    ("tools", "Tools and menus", ""),
    ("side", "Lists and dialogs", ""),
    ("paper", "Page", "While pages are dark, and without a paper colour of their own"),
    ("accent", "Accent", "What is chosen, and headings"),
];

pub(super) const NORMAL: &str = "OpenNote";
#[rustfmt::skip]
pub(super) const SCHEMES: &[(&str, &str)] = &[
    (NORMAL,     "#1b1b1b #262626 #212121 #1a1a1a #5fc09a"),
    ("Black",    "#000000 #0f0f0f #080808 #000000 #5fc09a"),
    ("Graphite", "#23262b #2f333a #292d33 #1f2226 #9fb3c8"),
    ("Midnight", "#10151f #1a2130 #151b28 #0f141d #7aa7f0"),
    ("Ocean",    "#0f1a1d #18272b #132124 #0e181b #4fc3d0"),
    ("Forest",   "#131a15 #1d2720 #18211b #121814 #9ccb6b"),
    ("Plum",     "#1c1522 #2a2033 #231a2b #1a141f #c393e6"),
    ("Rose",     "#1f1518 #2e2024 #261a1e #1c1316 #ee8aa6"),
    ("Ember",    "#1f1713 #2d221c #261c17 #1c1512 #f0955a"),
];
/// Where the accent is among the colours.
const ACCENT: usize = 4;

fn read(s: &str) -> Option<Scheme> {
    let v: Vec<_> = s.split(' ').map_while(|c| gdk::RGBA::parse(c).ok()).collect();
    let v: Scheme = v.try_into().ok()?;
    Some(std::array::from_fn(|i| legible(i, &v[i])))
}

fn hex(c: &gdk::RGBA) -> String {
    let n = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", n(c.red()), n(c.green()), n(c.blue()))
}

fn write(s: &Scheme) -> String {
    s.each_ref().map(hex).join(" ")
}

/// How bright a colour looks, from 0 to 1, as in the web's rules for contrast.
fn luminance(c: &gdk::RGBA) -> f32 {
    let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * f(c.red()) + 0.7152 * f(c.green()) + 0.0722 * f(c.blue())
}

/// The colour itself, or the nearest that can be read: light text goes on the
/// first four, and the accent goes on those.
fn legible(which: usize, c: &gdk::RGBA) -> gdk::RGBA {
    let (to, enough): (f32, fn(f32) -> bool) =
        if which == ACCENT { (1.0, |l| l >= 0.25) } else { (0.0, |l| l <= 0.05) };
    let mix = |v: f32, k: f32| v + (to - v) * k;
    (0..=50)
        .map(|n| n as f32 / 50.0)
        .map(|k| gdk::RGBA::new(mix(c.red(), k), mix(c.green(), k), mix(c.blue(), k), 1.0))
        .find(|c| enough(luminance(c)))
        .unwrap_or(*c)
}

/// A small window in these colours.
fn preview(cr: &gtk::cairo::Context, w: f64, h: f64, s: &Scheme) {
    let fill = |c: &gdk::RGBA, x: f64, y: f64, w: f64, h: f64| {
        cr.set_source_rgb(c.red().into(), c.green().into(), c.blue().into());
        cr.rectangle(x, y, w, h);
        let _ = cr.fill();
    };
    let [bar, tools, side, paper, accent] = s;
    fill(paper, 0.0, 0.0, w, h);
    fill(side, 0.0, 0.0, w * 0.34, h);
    fill(tools, 0.0, 0.0, w, 19.0);
    fill(bar, 0.0, 0.0, w, 10.0);
    fill(accent, 6.0, 8.0, 16.0, 2.0);
    fill(accent, w * 0.34 + 9.0, 27.0, 34.0, 4.0);
    let words = gdk::RGBA::new(0.75, 0.75, 0.75, 1.0);
    for (x, y, long) in [(6.0, 27.0, 18.0), (6.0, 35.0, 13.0), (w * 0.34 + 9.0, 37.0, 50.0)] {
        fill(&words, x, y, long, 2.0);
    }
}

impl Ui {
    /// Name of the scheme in use.
    pub(super) fn scheme(&self) -> String {
        let name = self.prefs.get("ui:scheme").unwrap_or_default();
        if self.scheme_of(&name).is_some() { name } else { NORMAL.into() }
    }

    fn own_scheme(&self, name: &str) -> Option<Scheme> {
        self.prefs.get(&format!("scheme:{name}")).and_then(|s| read(&s))
    }

    fn scheme_of(&self, name: &str) -> Option<Scheme> {
        let given = SCHEMES.iter().find(|s| s.0 == name).and_then(|s| read(s.1));
        given.or_else(|| self.own_scheme(name))
    }

    fn colours(&self) -> Scheme {
        self.scheme_of(&self.scheme()).expect("the scheme in use exists")
    }

    /// The colours, as names for the style sheet.
    pub(super) fn colour_css(&self) -> String {
        let all = self.colours();
        COLOURS.iter().zip(&all).map(|((name, ..), c)| format!("@define-color {name} {};\n", hex(c))).collect()
    }

    pub(super) fn use_scheme(&self, name: &str) {
        if self.scheme_of(name).is_none() {
            return;
        }
        self.prefs.set("ui:scheme", if name == NORMAL { "" } else { name });
        self.restyle();
        self.show_colours();
    }

    /// Bring what is drawn without the style sheet up to date.
    pub(super) fn show_colours(&self) {
        let [.., page, accent] = self.colours();
        if !paper::set_scheme(page, accent) {
            return;
        }
        if let Some(p) = self.page.borrow().as_ref() {
            // All text on a page shares its styles.
            if let Some(o) = p.outlines().next() {
                o.recolour();
            }
            if let Some(i) = &p.ink {
                i.queue_draw();
            }
        }
        self.desk.queue_draw();
    }

    /// A free name like this one.
    fn new_scheme_name(&self, like: &str) -> String {
        // What the file of preferences cannot hold.
        let like = like.replace(['=', '\n', '\r'], " ");
        let like = Some(like.trim()).filter(|l| !l.is_empty()).unwrap_or("My colours");
        let mut names = (1..).map(|n| if n == 1 { like.to_string() } else { format!("{like} {n}") });
        names.find(|n| self.scheme_of(n).is_none()).unwrap()
    }

    /// Change one colour. The given schemes stay as they are: changing one
    /// makes a scheme of your own.
    pub(super) fn set_colour(&self, which: usize, c: &gdk::RGBA) {
        let mut all = self.colours();
        all[which] = legible(which, c);
        let now = self.scheme();
        let name = if self.own_scheme(&now).is_some() { now } else { self.new_scheme_name("My colours") };
        self.prefs.set(&format!("scheme:{name}"), &write(&all));
        self.use_scheme(&name);
    }

    pub(super) fn rename_scheme(&self, to: &str) {
        let from = self.scheme();
        let Some(all) = self.own_scheme(&from).filter(|_| to.trim() != from) else { return };
        let name = self.new_scheme_name(to);
        self.prefs.set(&format!("scheme:{name}"), &write(&all));
        self.use_scheme(&name);
        self.prefs.set(&format!("scheme:{from}"), "");
    }

    pub(super) fn delete_scheme(&self) {
        let name = self.scheme();
        self.use_scheme(NORMAL);
        self.prefs.set(&format!("scheme:{name}"), "");
    }

    pub(super) fn colours_page(self: &Rc<Self>) -> gtk::Box {
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(14).build();
        let now = self.scheme();
        let grid = gtk::Grid::builder().row_spacing(6).column_spacing(6).column_homogeneous(true).build();
        let own = self.prefs.names("scheme:");
        let names = SCHEMES.iter().map(|s| s.0.to_string()).chain(own);
        for (n, (name, s)) in names.filter_map(|n| self.scheme_of(&n).map(|s| (n, s))).enumerate() {
            let area = gtk::DrawingArea::builder().content_width(120).content_height(50).build();
            area.set_draw_func(move |_, cr, w, h| preview(cr, w as f64, h as f64, &s));
            let card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(5).build();
            card.append(&area);
            card.append(&gtk::Label::builder().label(&name).ellipsize(gtk::pango::EllipsizeMode::End).build());
            let b = gtk::ToggleButton::builder().child(&card).active(name == now).css_classes(["scheme"]).build();
            b.connect_clicked(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |_| {
                    ui.use_scheme(&name);
                    ui.refill_soon();
                }
            ));
            grid.attach(&b, n as i32 % 3, n as i32 / 3, 1, 1);
        }
        col.append(&grid);

        let mine = self.own_scheme(&now).is_some();
        if mine {
            let row = gtk::Box::builder().spacing(6).build();
            let name = gtk::Entry::builder().text(&now).hexpand(true).build();
            name.update_property(&[gtk::accessible::Property::Label("Name of these colours")]);
            let rename = gtk::Button::with_label("Rename");
            let apply = glib::clone!(
                #[weak(rename_to = ui)]
                self,
                #[weak]
                name,
                move || {
                    ui.rename_scheme(&name.text());
                    ui.refill_soon();
                }
            );
            let a = apply.clone();
            name.connect_activate(move |_| a());
            rename.connect_clicked(move |_| apply());
            let delete = gtk::Button::with_label("Delete");
            delete.connect_clicked(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |_| {
                    ui.delete_scheme();
                    ui.refill_soon();
                }
            ));
            row.append(&name);
            row.append(&rename);
            row.append(&delete);
            col.append(&row);
        }
        let hint = if mine {
            "Colours too light for the text on them are made darker."
        } else {
            "Change a colour to make a scheme of your own. Colours too light for the text on them are made darker."
        };
        col.append(&gtk::Label::builder().label(hint).wrap(true).xalign(0.0).css_classes(["dim-label"]).build());
        for (i, ((_, label, detail), c)) in COLOURS.iter().zip(self.colours()).enumerate() {
            let dialog = gtk::ColorDialog::builder().title(*label).with_alpha(false).build();
            let b = gtk::ColorDialogButton::builder().dialog(&dialog).rgba(&c).valign(gtk::Align::Center).build();
            b.update_property(&[gtk::accessible::Property::Label(label)]);
            b.connect_rgba_notify(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |b| {
                    ui.set_colour(i, &b.rgba());
                    ui.refill_soon();
                }
            ));
            col.append(&custom::choice_row(label, detail, &b));
        }
        col
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_schemes_can_be_read() {
        for (name, text) in SCHEMES {
            let s = read(text).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(write(&s), *text, "{name} needs no correction");
            // Text on all four, and the accent on them.
            let contrast = |a: f32, b: f32| (a + 0.05) / (b + 0.05);
            for c in &s[..ACCENT] {
                assert!(contrast(0.79, luminance(c)) > 7.0, "{name}");
                assert!(contrast(luminance(&s[ACCENT]), luminance(c)) > 4.5, "{name}");
            }
        }
    }

    #[test]
    fn colours_are_kept_legible() {
        let c = |s: &str| gdk::RGBA::parse(s).unwrap();
        assert!(luminance(&legible(0, &c("#ffffff"))) <= 0.05);
        assert!(luminance(&legible(ACCENT, &c("#000000"))) >= 0.25);
        assert_eq!(hex(&legible(3, &c("#102030"))), "#102030");
        assert!(read("").is_none() && read("#111111 #222222").is_none() && read("a b c d e").is_none());
    }
}
