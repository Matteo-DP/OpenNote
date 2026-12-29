//! Pictures: resizing, turning, cropping, describing, saving.
use super::*;
use opennote_core::picture::{self, Change};

fn menu() -> gio::Menu {
    let m = ribbon::sections(&[
        &[("Copy", "win.picture::copy"), ("Save as…", "win.picture::save"), ("Description…", "win.picture::describe")],
        &[("Rotate left", "win.picture::left"), ("Rotate right", "win.picture::right"), ("Crop…", "win.picture::crop")],
    ]);
    let size = ribbon::menu(&[
        ("Quarter", "win.picture::size:25"),
        ("Half", "win.picture::size:50"),
        ("Original", "win.picture::size:100"),
        ("Double", "win.picture::size:200"),
        ("As wide as the text", "win.picture::fit"),
    ]);
    let last = gio::Menu::new();
    last.append_submenu(Some("Size"), &size);
    last.append(Some("Delete"), Some("win.picture::delete"));
    m.append_section(None, &last);
    m
}

impl Ui {
    /// Around a picture: a corner to pull and a right-click menu.
    pub(super) fn picture_frame(self: &Rc<Self>, id: &str, p: &gtk::Picture) -> gtk::Widget {
        let all = gtk::Overlay::builder().child(p).css_classes(["pic"]).build();
        let grip = gtk::Box::builder()
            .css_classes(["grip"])
            .width_request(14)
            .height_request(14)
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .tooltip_text("Drag to resize")
            .build();
        grip.set_cursor_from_name(Some("nwse-resize"));
        all.add_overlay(&grip);

        let pull = gtk::GestureDrag::new();
        pull.connect_drag_begin(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[strong(rename_to = id)]
            id.to_string(),
            move |g, _, _| {
                g.set_state(gtk::EventSequenceState::Claimed);
                if !ui.may_change(&id) {
                    g.set_state(gtk::EventSequenceState::Denied);
                }
            }
        ));
        pull.connect_drag_update(glib::clone!(
            #[weak]
            all,
            #[weak]
            p,
            move |g, _, _| {
                // The corner moves along, so measure from the picture.
                let Some((x, y)) = g.point(None) else { return };
                let at = g.widget().and_then(|w| w.compute_point(&all, &gtk::graphene::Point::new(x as f32, y as f32)));
                if let Some(at) = at {
                    let (w, h) = (p.width_request().max(1) as f32, p.height_request().max(1) as f32);
                    let by = (at.x() / w).max(at.y() / h);
                    let by = by.clamp((24.0 / w.min(h)).min(1.0), (4000.0 / w.max(h)).max(1.0));
                    p.set_size_request((w * by).round() as i32, (h * by).round() as i32);
                }
            }
        ));
        pull.connect_drag_end(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            p,
            #[strong(rename_to = id)]
            id.to_string(),
            move |_, _, _| {
                let (w, h) = (p.width_request() as f32, p.height_request() as f32);
                // After the gesture: this replaces the widget it runs on.
                glib::idle_add_local_once(glib::clone!(
                    #[strong]
                    id,
                    move || ui.size_picture(&id, w, h)
                ));
            }
        ));
        grip.add_controller(pull);

        let ask = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        ask.connect_pressed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            all,
            #[strong(rename_to = id)]
            id.to_string(),
            move |g, _, x, y| {
                g.set_state(gtk::EventSequenceState::Claimed);
                *ui.pointed.borrow_mut() = id.clone();
                ribbon::menu_at(&all, &menu(), x, y);
            }
        ));
        all.add_controller(ask);
        all.upcast()
    }

    /// Whether a block can be changed; offers a copy of the page if not.
    fn may_change(self: &Rc<Self>, id: &str) -> bool {
        self.current().is_some_and(|d| d.units().any(|u| u.id == id && u.is_added())) || self.may_ink()
    }

    fn size_picture(self: &Rc<Self>, id: &str, w: f32, h: f32) {
        self.edit_unit(id, |u| {
            if let Body::Opaque(View::Image { w: a, h: b, .. }) = &mut u.body
                && w > 0.0
                && h > 0.0
            {
                (*a, *b) = (w, h);
            }
            true
        });
    }

    /// Address, size and description of a picture on the page.
    pub(super) fn picture(&self, id: &str) -> Option<(String, f32, f32, String)> {
        self.current()?.units().find(|u| u.id == id).and_then(|u| match &u.body {
            Body::Opaque(View::Image { src, w, h, alt }) => Some((src.clone(), *w, *h, alt.clone())),
            _ => None,
        })
    }

    /// Act on the picture that was right-clicked.
    pub(super) fn picture_action(self: &Rc<Self>, what: &str) {
        let id = self.pointed.borrow().clone();
        let Some((src, w, h, alt)) = self.picture(&id) else { return };
        let Some(t) = self.textures.borrow().get(&src).cloned() else {
            return self.say("This picture has not been downloaded yet");
        };
        let (tw, th) = (t.width() as f32, t.height() as f32);
        match what {
            "copy" => self.win.clipboard().set_texture(&t),
            "save" => self.save_picture(t, &alt),
            "delete" => self.edit_unit(&id, |_| false),
            "describe" => self.form("Description", &[("What the picture shows", &alt)], "Save", move |ui, v| {
                ui.describe(&id, &v[0]);
                true
            }),
            "left" => self.change_picture(&id, Change::Left),
            "right" => self.change_picture(&id, Change::Right),
            "crop" => self.crop_dialog(&id, &t),
            "fit" => {
                let by = 600.0 / w.max(1.0);
                self.size_picture(&id, 600.0, (h * by).round());
            }
            _ => {
                if let Some(p) = what.strip_prefix("size:").and_then(|p| p.parse::<f32>().ok()) {
                    let by = (p / 100.0).min(4000.0 / tw.max(th));
                    self.size_picture(&id, (tw * by).round(), (th * by).round());
                }
            }
        }
    }

    pub(super) fn describe(self: &Rc<Self>, id: &str, text: &str) {
        self.edit_unit(id, |u| {
            if let Body::Opaque(View::Image { alt, .. }) = &mut u.body {
                *alt = text.into();
            }
            true
        });
    }

    fn save_picture(self: &Rc<Self>, t: gdk::Texture, name: &str) {
        let name: String = name.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(60).collect();
        let name = if name.trim().is_empty() { "Picture" } else { name.trim() };
        self.save_as(&format!("{name}.png"), move |ui, p| {
            let r = t.save_to_png(p);
            ui.say(
                &r.map_or_else(|e| format!("Could not save the picture: {e}"), |_| format!("Saved {}", p.display())),
            );
        });
    }

    /// Turn or crop a picture, away from the interface thread.
    pub(super) fn change_picture(self: &Rc<Self>, id: &str, c: Change) {
        let Some((src, w, h, _)) = self.picture(id) else { return };
        let Some(t) = self.textures.borrow().get(&src).cloned() else { return };
        if !self.may_change(id) {
            return;
        }
        let (ui, id, page) = (self.clone(), id.to_string(), self.open_id());
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || picture::change(&t.save_to_png_bytes(), c)).await;
            let Ok(Some(data)) = r else { return ui.say("This picture could not be changed") };
            if ui.open_id() != page {
                return; // another page is open by now
            }
            let kept = ui.store.borrow().keep_file(&data);
            let Ok(new) = kept else { return ui.say("Could not keep the picture") };
            if let Ok(t) = gdk::Texture::from_bytes(&glib::Bytes::from_owned(data)) {
                ui.textures.borrow_mut().insert(new.clone(), t);
            }
            let size = match c {
                Change::Crop(l, t, r, b) => (w * (r - l), h * (b - t)),
                _ => (h, w),
            };
            ui.edit_unit(&id, |u| {
                if let Body::Opaque(View::Image { src, w, h, .. }) = &mut u.body {
                    *src = new;
                    (*w, *h) = (size.0.round(), size.1.round());
                    // To the service this is another picture.
                    u.id = blocks::new_id();
                }
                true
            });
        });
    }

    fn crop_dialog(self: &Rc<Self>, id: &str, t: &gdk::Texture) {
        type Area = (f64, f64, f64, f64);
        let area: Rc<Cell<Area>> = Rc::new(Cell::new((0.0, 0.0, 1.0, 1.0)));
        let by = (760.0 / t.width() as f64).min(520.0 / t.height() as f64).min(4.0);
        let size = ((t.width() as f64 * by) as i32, (t.height() as f64 * by) as i32);
        let p = gtk::Picture::builder().paintable(t).width_request(size.0).height_request(size.1).build();
        let shade = gtk::DrawingArea::new();
        shade.set_cursor_from_name(Some("crosshair"));
        shade.set_draw_func(glib::clone!(
            #[strong]
            area,
            move |_, cr, w, h| {
                let (w, h, (l, t, r, b)) = (w as f64, h as f64, area.get());
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.6);
                cr.rectangle(0.0, 0.0, w, h);
                cr.rectangle(l * w, t * h, (r - l) * w, (b - t) * h);
                cr.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
                let _ = cr.fill();
                cr.set_source_rgb(1.0, 1.0, 1.0);
                cr.rectangle(l * w, t * h, (r - l) * w, (b - t) * h);
                let _ = cr.stroke();
            }
        ));
        let drag = gtk::GestureDrag::new();
        drag.connect_drag_update(glib::clone!(
            #[weak]
            shade,
            #[strong]
            area,
            move |g, dx, dy| {
                let Some((x, y)) = g.start_point() else { return };
                let (w, h) = (shade.width() as f64, shade.height() as f64);
                let part = |a: f64, b: f64, n: f64| ((a.min(b) / n).clamp(0.0, 1.0), (a.max(b) / n).clamp(0.0, 1.0));
                let ((l, r), (t, b)) = (part(x, x + dx, w), part(y, y + dy, h));
                area.set((l, t, r, b));
                shade.queue_draw();
            }
        ));
        shade.add_controller(drag);
        let all = gtk::Overlay::builder().child(&p).halign(gtk::Align::Center).build();
        all.add_overlay(&shade);
        let id = id.to_string();
        self.dialog("Drag over the part to keep", &all, "Crop", move |ui| {
            let (l, t, r, b) = area.get();
            if (r - l) > 0.01 && (b - t) > 0.01 && (l, t, r, b) != (0.0, 0.0, 1.0, 1.0) {
                ui.change_picture(&id, Change::Crop(l as f32, t as f32, r as f32, b as f32));
            }
            true
        });
    }
}
