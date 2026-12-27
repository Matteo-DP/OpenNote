//! The pen toolbox on the Draw tab: a row of pens the user sets up once and
//! then picks from. Choosing the pen in hand again opens its settings.
use super::*;
use crate::ink::Pen;

/// Thickness presets in hundredths of a millimetre.
const PEN_WIDTHS: [u32; 5] = [25, 50, 100, 200, 350];
const HIGHLIGHTER_WIDTHS: [u32; 5] = [200, 300, 420, 600, 900];
pub(super) const COLORS: [(&str, &str); 16] = [
    ("Black", "#20262a"),
    ("Grey", "#6b757b"),
    ("Ink blue", "#1d3f8c"),
    ("Blue", "#1f7fd1"),
    ("Sky", "#4bb8e0"),
    ("Teal", "#138a86"),
    ("Green", "#2f7d5b"),
    ("Lime", "#8cc63f"),
    ("Yellow", "#f2c832"),
    ("Orange", "#ee8421"),
    ("Red", "#c0392b"),
    ("Pink", "#ee6fa3"),
    ("Magenta", "#b0318f"),
    ("Purple", "#6a43a8"),
    ("Brown", "#7a5136"),
    ("White", "#ffffff"),
];
const MAX_PENS: usize = 16;

pub(super) fn default_pens() -> Vec<Pen> {
    let pen = |color: &str, width, highlighter| Pen { color: color.into(), width, highlighter };
    vec![
        pen("#1d3f8c", 50, false),
        pen("#20262a", 50, false),
        pen("#c0392b", 50, false),
        pen("#2f7d5b", 50, false),
        pen("#f2c832", 420, true),
        pen("#ee6fa3", 420, true),
    ]
}

/// One pen per line: kind, colour, width.
fn write_pens(pens: &[Pen]) -> String {
    pens.iter()
        .map(|p| format!("{} {} {}\n", if p.highlighter { "highlighter" } else { "pen" }, p.color, p.width))
        .collect()
}

/// Lines that make no sense are skipped; no usable pens means the defaults.
pub(super) fn read_pens(s: &str) -> Vec<Pen> {
    let v: Vec<Pen> = s
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let [kind @ ("pen" | "highlighter"), color, width] = w[..] else { return None };
            let hex = color.strip_prefix('#').is_some_and(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
            let width = width.parse().ok().filter(|w| (1..=5000).contains(w))?;
            hex.then(|| Pen { color: color.into(), width, highlighter: kind == "highlighter" })
        })
        .take(MAX_PENS)
        .collect();
    if v.is_empty() { default_pens() } else { v }
}

/// Draw one pen, tip up: a black barrel, with the ink's colour on the tip.
fn draw_pen(cr: &gtk::cairo::Context, w: f64, h: f64, pen: &Pen, held: bool) {
    use gtk::cairo::{LineCap, LinearGradient};
    // As it will look on the page.
    let c = paper::ink(&gdk::RGBA::parse(&pen.color).unwrap_or(gdk::RGBA::BLACK));
    let ink = |cr: &gtk::cairo::Context| cr.set_source_rgb(c.red() as f64, c.green() as f64, c.blue() as f64);
    let top = if held { 3.0 } else { 9.0 };
    let (mid, half) = (w / 2.0, 7.5);
    // Where the tip ends and where the barrel reaches its full width.
    let (collar, shoulder) = (top + 9.0, top + 19.0);
    let neck = if pen.highlighter { 5.0 } else { 3.6 };
    let tip = |cr: &gtk::cairo::Context| {
        if pen.highlighter {
            cr.move_to(mid - neck, collar);
            cr.line_to(mid - neck, top + 4.0);
            cr.line_to(mid + neck, top);
            cr.line_to(mid + neck, collar);
        } else {
            let r = 0.7 + (pen.width as f64 / 100.0).min(3.5) * 0.6;
            cr.move_to(mid - neck, collar);
            cr.line_to(mid - r, top + r);
            cr.arc(mid, top + r, r, std::f64::consts::PI, 0.0);
            cr.line_to(mid + neck, collar);
        }
        cr.close_path();
    };
    let body = |cr: &gtk::cairo::Context| {
        cr.move_to(mid - neck, collar);
        cr.curve_to(mid - neck - 1.0, collar + 5.0, mid - half, shoulder - 5.0, mid - half, shoulder);
        cr.line_to(mid - half, h + 2.0);
        cr.line_to(mid + half, h + 2.0);
        cr.line_to(mid + half, shoulder);
        cr.curve_to(mid + half, shoulder - 5.0, mid + neck + 1.0, collar + 5.0, mid + neck, collar);
        cr.close_path();
    };
    // Light from the left keeps black apart from the dark toolbar.
    let shade = LinearGradient::new(mid - half, 0.0, mid + half, 0.0);
    for (at, v) in [(0.0, 0.12), (0.3, 0.36), (0.55, 0.10), (1.0, 0.01)] {
        shade.add_color_stop_rgb(at, v, v, v + 0.01);
    }
    body(cr);
    let _ = cr.set_source(&shade);
    let _ = cr.fill();
    tip(cr);
    ink(cr);
    let _ = cr.fill();
    // A glint along the barrel
    cr.set_line_cap(LineCap::Round);
    cr.set_line_width(1.2);
    cr.move_to(mid - half + 3.2, shoulder + 1.0);
    cr.line_to(mid - half + 3.2, h + 2.0);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
    let _ = cr.stroke();
}

fn describe(p: &Pen) -> String {
    let name = COLORS.iter().find(|c| c.1.eq_ignore_ascii_case(&p.color)).map_or(p.color.as_str(), |c| c.0);
    let kind = if p.highlighter { "highlighter" } else { "pen" };
    format!("{name} {kind}, {} mm", p.width as f32 / 100.0)
}

impl Ui {
    /// Fill the toolbox from the list of pens.
    pub(super) fn show_pens(self: &Rc<Self>) {
        while let Some(c) = self.pens_box.first_child() {
            self.pens_box.remove(&c);
        }
        let k = self.size("pens") as f64 / 100.0;
        let side = |n: f64| (n * k).round() as i32;
        for (i, p) in self.pens.borrow().iter().enumerate() {
            let area = gtk::DrawingArea::builder().content_width(side(26.0)).content_height(side(34.0)).build();
            area.set_draw_func(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |_, cr, w, h| {
                    if let Some(p) = ui.pens.borrow().get(i) {
                        cr.scale(k, k);
                        draw_pen(cr, w as f64 / k, h as f64 / k, p, ui.tool.get() == Tool::Pen && ui.pen.get() == i);
                    }
                }
            ));
            let b = gtk::ToggleButton::builder()
                .child(&area)
                .css_classes(["pen", "flat"])
                .focus_on_click(false)
                .action_name("win.tool")
                .action_target(&i.to_string().to_variant())
                .build();
            self.label_pen(&b, p);
            self.pens_box.append(&b);
        }
        let menu = gio::Menu::new();
        menu.append(Some("Pen"), Some("win.add-pen(false)"));
        menu.append(Some("Highlighter"), Some("win.add-pen(true)"));
        let add = gtk::MenuButton::builder()
            .child(&crate::icons::icon("plus"))
            .menu_model(&menu)
            .tooltip_text("Add a pen or highlighter")
            .css_classes(["flat", "tool"])
            .valign(gtk::Align::Center)
            .sensitive(self.pens.borrow().len() < MAX_PENS)
            .build();
        self.pens_box.append(&add);
    }

    fn label_pen(&self, b: &impl IsA<gtk::Widget>, p: &Pen) {
        let text = describe(p);
        b.set_tooltip_text(Some(&format!("{text}. Choose again for colour and thickness")));
        b.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Label(&text)]);
    }

    fn pen_button(&self, i: usize) -> Option<gtk::Widget> {
        let mut w = self.pens_box.first_child();
        for _ in 0..i {
            w = w?.next_sibling();
        }
        w
    }

    pub(super) fn redraw_pens(&self) {
        let mut w = self.pens_box.first_child();
        while let Some(b) = w {
            if let Some(a) = b.first_child() {
                a.queue_draw();
            }
            w = b.next_sibling();
        }
    }

    fn keep_pens(&self) {
        // Only a convenience; the pens in use are right either way.
        if let Err(e) = std::fs::write(self.config.join("pens"), write_pens(&self.pens.borrow())) {
            self.status.set_text(&format!("Your pens could not be saved: {e}"));
        }
    }

    pub(super) fn change_pen(&self, i: usize, f: impl FnOnce(&mut Pen)) {
        if let Some(p) = self.pens.borrow_mut().get_mut(i) {
            f(p);
            if let Some(b) = self.pen_button(i) {
                self.label_pen(&b, p);
            }
        }
        self.redraw_pens();
        self.keep_pens();
    }

    pub(super) fn add_pen(self: &Rc<Self>, highlighter: bool) {
        if self.pens.borrow().len() >= MAX_PENS {
            return;
        }
        let (color, width) = if highlighter { ("#8cc63f", 420) } else { ("#6a43a8", 50) };
        self.pens.borrow_mut().push(Pen { color: color.into(), width, highlighter });
        self.keep_pens();
        self.show_pens();
        self.choose_tool(&(self.pens.borrow().len() - 1).to_string());
    }

    pub(super) fn delete_pen(self: &Rc<Self>, i: usize) {
        if self.pens.borrow().len() < 2 || i >= self.pens.borrow().len() {
            return;
        }
        self.pens.borrow_mut().remove(i);
        self.keep_pens();
        self.show_pens();
        let next = i.min(self.pens.borrow().len() - 1);
        self.choose_tool(&next.to_string());
    }

    /// Thickness, colour and removal of one pen.
    pub(super) fn pen_settings(self: &Rc<Self>, i: usize) {
        let (Some(button), Some(pen)) = (self.pen_button(i), self.pens.borrow().get(i).cloned()) else { return };
        let pop = gtk::Popover::new();
        pop.set_parent(&button);
        pop.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        let all = gtk::Box::new(gtk::Orientation::Vertical, 10);
        let widths = gtk::Box::builder().homogeneous(true).build();
        let mut group: Option<gtk::ToggleButton> = None;
        for w in if pen.highlighter { HIGHLIGHTER_WIDTHS } else { PEN_WIDTHS } {
            let dot = gtk::DrawingArea::builder().content_width(34).content_height(30).build();
            dot.set_draw_func(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |a, cr, x, y| {
                    let hl = ui.pens.borrow().get(i).is_some_and(|p| p.highlighter);
                    let r = if hl { w as f64 / 75.0 } else { 1.5 + w as f64 / 40.0 };
                    let c = a.color();
                    cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, 0.9);
                    cr.arc(x as f64 / 2.0, y as f64 / 2.0, r, 0.0, std::f64::consts::TAU);
                    let _ = cr.fill();
                }
            ));
            let mm = format!("{} mm", w as f32 / 100.0);
            let b = gtk::ToggleButton::builder()
                .child(&dot)
                .css_classes(["flat", "width"])
                .tooltip_text(&mm)
                .active(w == pen.width)
                .build();
            b.update_property(&[gtk::accessible::Property::Label(&mm)]);
            b.set_group(group.as_ref());
            group.get_or_insert(b.clone());
            b.connect_toggled(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |b| {
                    if b.is_active() {
                        ui.change_pen(i, |p| p.width = w);
                    }
                }
            ));
            widths.append(&b);
        }
        all.append(&widths);
        let grid = gtk::Grid::builder().row_spacing(4).column_spacing(4).halign(gtk::Align::Center).build();
        for (n, (name, color)) in COLORS.into_iter().enumerate() {
            let dot = gtk::DrawingArea::builder().content_width(24).content_height(24).build();
            dot.set_draw_func(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |a, cr, w, h| {
                    let c = paper::ink(&gdk::RGBA::parse(color).unwrap_or(gdk::RGBA::BLACK));
                    let (x, y) = (w as f64 / 2.0, h as f64 / 2.0);
                    cr.set_source_rgb(c.red() as f64, c.green() as f64, c.blue() as f64);
                    cr.arc(x, y, 8.5, 0.0, std::f64::consts::TAU);
                    let _ = cr.fill_preserve();
                    cr.set_source_rgba(0.5, 0.5, 0.5, 0.7);
                    cr.set_line_width(1.0);
                    let _ = cr.stroke();
                    if ui.pens.borrow().get(i).is_some_and(|p| p.color.eq_ignore_ascii_case(color)) {
                        let c = a.color();
                        cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, 1.0);
                        cr.set_line_width(2.0);
                        cr.arc(x, y, 11.0, 0.0, std::f64::consts::TAU);
                        let _ = cr.stroke();
                    }
                }
            ));
            let b = gtk::Button::builder().child(&dot).css_classes(["flat", "swatch"]).tooltip_text(name).build();
            b.update_property(&[gtk::accessible::Property::Label(name)]);
            b.connect_clicked(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                #[weak]
                pop,
                move |_| {
                    ui.change_pen(i, |p| p.color = color.into());
                    pop.popdown();
                }
            ));
            grid.attach(&b, n as i32 % 8, n as i32 / 8, 1, 1);
        }
        all.append(&grid);
        let more = gtk::Button::builder().label("More colours…").css_classes(["flat"]).build();
        more.connect_clicked(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            pop,
            move |_| {
                pop.popdown();
                let now = gdk::RGBA::parse(&pen.color).ok();
                gtk::ColorDialog::builder().title("Pen colour").with_alpha(false).build().choose_rgba(
                    Some(&ui.win),
                    now.as_ref(),
                    gio::Cancellable::NONE,
                    glib::clone!(
                        #[weak]
                        ui,
                        move |r| {
                            if let Ok(c) = r {
                                let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                                let hex =
                                    format!("#{:02x}{:02x}{:02x}", byte(c.red()), byte(c.green()), byte(c.blue()));
                                ui.change_pen(i, |p| p.color = hex);
                            }
                        }
                    ),
                );
            }
        ));
        let delete = gtk::Button::builder()
            .label("Delete")
            .css_classes(["flat"])
            .tooltip_text("Remove from the toolbox")
            .build();
        delete.set_sensitive(self.pens.borrow().len() > 1);
        delete.connect_clicked(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            pop,
            move |_| {
                pop.popdown();
                // After the popover has let go of the button.
                glib::idle_add_local_once(move || ui.delete_pen(i));
            }
        ));
        let row = gtk::Box::builder().homogeneous(true).build();
        row.append(&more);
        row.append(&delete);
        all.append(&row);
        pop.set_child(Some(&all));
        pop.popup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pens_are_remembered_and_damage_is_ignored() {
        let pens = default_pens();
        assert_eq!(read_pens(&write_pens(&pens)), pens);
        assert_eq!(read_pens(""), pens);
        let odd = "pen #12345 50\npen #1234567 50\nbrush #123456 50\npen #123456 0\npen #é23456 50\nhighlighter #ABCDEF 300\n";
        assert_eq!(read_pens(odd), [Pen { color: "#ABCDEF".into(), width: 300, highlighter: true }]);
        assert_eq!(read_pens(&"pen #123456 50\n".repeat(99)).len(), MAX_PENS);
    }
}
