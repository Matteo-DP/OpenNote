//! Pages on real paper, as a PDF, as a web page and as text.
//!
//! Printing uses the page as the screen shows it, on white: the same widgets
//! draw it, so handwriting stays exactly on the text it belongs to. Text and
//! ink remain shapes, not pixels.
use super::*;
use gtk::{cairo, gsk};
use opennote_core::export;
use std::path::Path;

/// The open page as a drawing.
pub(super) struct Drawing {
    node: gsk::RenderNode,
    width: f32,
    /// Where each sheet begins, and the end of the last.
    spans: Vec<(f32, f32)>,
    height: f32,
}

/// Where to cut a long page into sheets: not through a line of text, a stroke
/// or a picture if there is a gap in the lower part of the sheet.
fn cuts(spans: &[(f32, f32)], height: f32, sheet: f32) -> Vec<f32> {
    let mut v = vec![0.0];
    let mut top = 0.0;
    while top + sheet < height {
        let mut cut = top + sheet;
        while let Some(up) = spans.iter().filter(|s| s.0 < cut && cut < s.1).map(|s| s.0).reduce(f32::min) {
            cut = up;
        }
        if cut < top + sheet * 0.5 {
            cut = top + sheet;
        }
        v.push(cut);
        top = cut;
    }
    v.push(height);
    v
}

impl Ui {
    /// Draw the open page on white paper.
    async fn draw_page(self: &Rc<Self>) -> Option<Drawing> {
        self.save();
        let id = self.open_id()?;
        self.fetch_all(false).await;
        let place = (self.scroll.hadjustment().value(), self.scroll.vadjustment().value());
        let dark = !paper::is_light();
        if dark {
            self.set_light_paper(true);
        }
        self.all_pics.set(true);
        self.load_near();
        // Tables need some frames to find their height, pictures to load.
        for n in 0..200 {
            glib::timeout_future(Duration::from_millis(25)).await;
            if n > 20 && self.pictures_ready() {
                break;
            }
        }
        let d = if self.open_id().as_ref() == Some(&id) { self.drawing() } else { None };
        self.all_pics.set(false);
        if dark {
            self.set_light_paper(false);
            self.scroll.hadjustment().set_value(place.0);
            self.scroll.vadjustment().set_value(place.1);
        }
        self.near_soon();
        d
    }

    fn drawing(&self) -> Option<Drawing> {
        let page = self.page.borrow();
        let page = page.as_ref()?;
        let ink = page.ink.as_ref()?;
        let canvas = ink.parent()?;
        page.outlines().for_each(|o| o.view.add_css_class("no-caret"));
        // The window may not have had a frame since the page was last changed.
        let (_, w, ..) = canvas.measure(gtk::Orientation::Horizontal, -1);
        let (_, h, ..) = canvas.measure(gtk::Orientation::Vertical, w);
        canvas.allocate(w.max(canvas.width()), h.max(canvas.height()), -1, None);
        canvas.queue_allocate();
        let (mut spans, mut width, mut height) = (vec![], 0f32, 0f32);
        let mut c = canvas.first_child();
        while let Some(w) = c {
            if &w != ink.upcast_ref::<gtk::Widget>()
                && let Some(b) = w.compute_bounds(&canvas)
            {
                width = width.max(b.x() + b.width());
                height = height.max(b.y() + b.height());
            }
            c = w.next_sibling();
        }
        for s in ink.strokes() {
            let (b, px) = (s.bounds(), opennote_core::ink::PX);
            spans.push((b.1 as f32 * px, b.3 as f32 * px));
            width = width.max(b.2 as f32 * px);
            height = height.max(b.3 as f32 * px);
        }
        spans.extend(page::picture_areas(&canvas).iter().map(|r| (r.y(), r.y() + r.height())));
        for o in page.outlines() {
            let mut it = o.buffer().start_iter();
            loop {
                let r = o.view.iter_location(&it);
                let (_, y) = o.view.buffer_to_window_coords(gtk::TextWindowType::Widget, r.x(), r.y());
                if let Some(p) = o.view.compute_point(&canvas, &gtk::graphene::Point::new(0.0, y as f32)) {
                    spans.push((p.y(), p.y() + r.height() as f32));
                }
                if !o.view.forward_display_line(&mut it) {
                    break;
                }
            }
        }
        let node = canvas.downcast_ref::<crate::sheet::Sheet>()?.drawing()?;
        Some(Drawing { node, width: width + 12.0, height: height + 12.0, spans })
    }

    /// Print, or write a PDF to `to`.
    pub(super) async fn print_page(self: Rc<Self>, to: Option<PathBuf>) -> bool {
        self.say("Preparing the page…");
        let Some(d) = self.draw_page().await else {
            self.say("There is no page to print");
            return false;
        };
        let missing = self.not_here(false);
        let d = Rc::new(d);
        let op = gtk::PrintOperation::builder().unit(gtk::Unit::Points).embed_page_setup(true).build();
        op.set_job_name(&self.page.borrow().as_ref().map_or("Page".into(), |p| p.title.text()));
        let sheets: Rc<RefCell<(f32, Vec<f32>)>> = Rc::default();
        op.connect_begin_print(glib::clone!(
            #[strong]
            d,
            #[strong]
            sheets,
            move |op, c| {
                // Pixels are 1/96 inch, points 1/72. Shrink wide pages.
                let scale = (c.width() as f32 / d.width).min(0.75);
                let v = cuts(&d.spans, d.height, c.height() as f32 / scale);
                op.set_n_pages(v.len() as i32 - 1);
                *sheets.borrow_mut() = (scale, v);
            }
        ));
        op.connect_draw_page(move |_, c, n| {
            let (scale, v) = &*sheets.borrow();
            let (top, end) = (v[n as usize], v[n as usize + 1]);
            let cr: cairo::Context = c.cairo_context();
            cr.scale(*scale as f64, *scale as f64);
            cr.rectangle(0.0, 0.0, d.width as f64, (end - top) as f64);
            cr.clip();
            cr.translate(0.0, -top as f64);
            d.node.draw(&cr);
        });
        let action = match &to {
            Some(p) => {
                op.set_export_filename(p);
                gtk::PrintOperationAction::Export
            }
            None => gtk::PrintOperationAction::PrintDialog,
        };
        let r = op.run(action, Some(&self.win));
        match (&r, &to) {
            (Err(e), _) => self.say(&format!("Not printed: {e}")),
            (Ok(_), Some(_)) if missing > 0 => {
                self.say(&format!("Saved without {missing} pictures that did not arrive"))
            }
            (Ok(_), Some(p)) => self.say(&format!("Saved {}", p.display())),
            (Ok(gtk::PrintOperationResult::Apply), None) if missing > 0 => {
                self.say(&format!("Printed without {missing} pictures that did not arrive"))
            }
            (Ok(gtk::PrintOperationResult::Apply), None) => self.say("Sent to the printer"),
            _ => self.say(""),
        }
        r.is_ok()
    }

    /// `print`, or export as `pdf`, `html` or `txt`.
    pub(super) fn export_action(self: &Rc<Self>, what: &str) {
        let Some(title) = self.page.borrow().as_ref().map(|p| p.title.text().to_string()) else {
            return self.say("Open a page first");
        };
        if what == "print" {
            glib::spawn_future_local(self.clone().print_page(None));
            return;
        }
        // For checking the result by eye: `--demo --do export::/tmp/page.pdf`.
        if self.opts.demo && what.starts_with('/') {
            glib::spawn_future_local(self.clone().print_page(Some(what.into())));
            return;
        }
        let name: String = title.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(80).collect();
        let name = if name.trim().is_empty() { "Page" } else { name.trim() };
        let kind = what.to_string();
        self.save_as(&format!("{name}.{what}"), move |ui, p| {
            if kind == "pdf" {
                glib::spawn_future_local(ui.clone().print_page(Some(p.into())));
            } else {
                let (ui, kind, to) = (ui.clone(), kind.clone(), p.to_path_buf());
                glib::spawn_future_local(async move {
                    let id = ui.open_id();
                    if kind == "html" {
                        ui.fetch_all(true).await;
                    }
                    if ui.open_id() == id {
                        ui.export_to(&kind, &to);
                    }
                });
            }
        });
    }

    pub(super) fn export_to(&self, kind: &str, to: &Path) {
        self.save();
        let Some(d) = self.current() else { return };
        let missing = d.attachments().iter().filter(|a| self.file_here(a).is_none()).count();
        let text = match kind {
            "html" => export::to_html(&d, |a| std::fs::read(self.file_here(a)?).ok()),
            _ => export::to_text(&d),
        };
        match std::fs::write(to, text) {
            Err(e) => self.say(&format!("Could not save: {e}")),
            Ok(_) if missing > 0 && kind == "html" => {
                self.say(&format!("Saved, but {missing} pictures or files were not downloaded yet"))
            }
            Ok(_) => self.say(&format!("Saved {}", to.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheets_are_cut_between_lines() {
        assert_eq!(cuts(&[], 250.0, 100.0), [0.0, 100.0, 200.0, 250.0]);
        // A line over the first cut, and one over the place above it
        assert_eq!(cuts(&[(95.0, 105.0), (88.0, 97.0)], 150.0, 100.0), [0.0, 88.0, 150.0]);
        // Something larger than half a sheet is cut after all
        assert_eq!(cuts(&[(20.0, 180.0)], 180.0, 100.0), [0.0, 100.0, 180.0]);
        assert_eq!(cuts(&[], 80.0, 100.0), [0.0, 80.0]);
    }
}
