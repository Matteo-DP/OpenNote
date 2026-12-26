//! How the page is shown: zoom and full page.
use super::*;

impl Ui {
    /// A short message that goes away by itself.
    pub(super) fn say(&self, text: &str) {
        self.status.set_text(text);
        self.show_status();
    }

    /// Undo or redo the last kind of change that was made.
    pub(super) fn step_history(self: &Rc<Self>, back: bool) {
        let ink = self.page.borrow().as_ref().and_then(|p| p.ink.clone());
        let done = match self.last_edit.get() {
            Last::Ink => ink.is_some_and(|i| if back { i.undo() } else { i.redo() }),
            Last::Layout => self.step_layout(back),
            Last::Text => false,
        };
        let focus = self.focus.borrow().clone();
        if let Some(o) = focus.filter(|_| !done) {
            if back { o.buffer().undo() } else { o.buffer().redo() }
        }
    }

    /// Zoom while the point (x, y) of the visible area stays where it is.
    pub(super) fn zoom_at(&self, level: f32, x: f64, y: f64) {
        let old = self.desk.level();
        let ratio = (self.desk.set_level(level) / old) as f64;
        for (a, p) in [(self.scroll.hadjustment(), x), (self.scroll.vadjustment(), y)] {
            let to = (a.value() + p) * ratio - p;
            // The new size is only known after layout; make room now, so the
            // position is not cut off.
            a.set_upper((a.upper() * ratio).max(a.page_size()));
            a.set_value(to);
        }
    }

    /// Only the page and the tools, on the whole screen.
    pub(super) fn toggle_full_page(&self) {
        let full = !self.full.get();
        self.full.set(full);
        // Come back to how it was before.
        if full {
            self.docked.set(self.drawer.state() == Lists::Docked);
        }
        self.dock_lists(!full && self.docked.get());
        self.win.set_fullscreened(full);
    }

    /// Lists beside the page, or out of the way.
    pub(super) fn dock_lists(&self, on: bool) {
        self.drawer.show(if on { Lists::Docked } else { Lists::Hidden });
    }

    pub(super) fn set_light_paper(self: &Rc<Self>, on: bool) {
        paper::set_light(on);
        if on {
            self.scroll.add_css_class("light");
        } else {
            self.scroll.remove_css_class("light");
        }
        // Colours are chosen while the page is built.
        self.save();
        let open = self.page.borrow().as_ref().map(|p| (p.id.clone(), p.prev.clone()));
        if let Some((id, doc)) = open.filter(|o| !o.1.items.is_empty()) {
            self.show(&id, doc);
        }
        self.redraw_pens();
    }

    /// Show the latest message for a moment. Problems stay until solved.
    pub(super) fn show_status(&self) {
        let text = self.status.text();
        if let Some(t) = self.fade.take() {
            t.remove();
        }
        let quiet = text.is_empty() || text == "Up to date";
        self.status.set_visible(!quiet);
        let stays = ["Not sent", "Offline", "Paused", "Signed out", "Not connected", "Could not"];
        if !quiet && !stays.iter().any(|s| text.starts_with(s)) {
            let l = self.status.downgrade();
            let fade = self.fade.clone();
            *self.fade.borrow_mut() = Some(glib::timeout_add_local_once(Duration::from_secs(4), move || {
                fade.take();
                if let Some(l) = l.upgrade() {
                    l.set_visible(false);
                }
            }));
        }
    }

    /// Zoom around the middle of what is visible.
    pub(super) fn zoom_to(&self, level: f32) {
        self.zoom_at(level, self.scroll.width() as f64 / 2.0, self.scroll.height() as f64 / 2.0);
    }

    /// Make everything on the page fit the width of the window.
    pub(super) fn zoom_fit(&self) {
        let wide = self.page.borrow().as_ref().map_or(0.0, |p| {
            let items = p.prev.items.iter().map(|i| {
                let pic = i.units.iter().map(|u| match &u.body {
                    Body::Opaque(View::Image { w, .. }) => *w,
                    _ => 0.0,
                });
                i.x + pic.fold(i.w, f32::max)
            });
            items.chain(p.ink.as_ref().map(|i| i.right_edge())).fold(0.0, f32::max)
        });
        if wide > 0.0 && self.scroll.width() > 0 {
            self.desk.set_level(self.scroll.width() as f32 / (wide + 24.0));
            self.scroll.hadjustment().set_value(0.0);
        }
    }

    /// Ctrl and scroll, or pinch on a touchpad or touch screen.
    pub(super) fn zoom_input(self: &Rc<Self>) {
        let at = Rc::new(Cell::new((0.0, 0.0)));
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[strong]
            at,
            move |_, x, y| at.set((x, y))
        ));
        self.scroll.add_controller(motion);
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        wheel.connect_scroll(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[strong]
            at,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |c, _, dy| {
                if !c.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) {
                    return glib::Propagation::Proceed;
                }
                // Touchpads count in pixels, wheels in clicks.
                let clicks = if c.unit() == gdk::ScrollUnit::Surface { dy / 40.0 } else { dy };
                let (x, y) = at.get();
                ui.zoom_at(ui.desk.level() * 1.1f32.powf(-clicks as f32), x, y);
                glib::Propagation::Stop
            }
        ));
        self.scroll.add_controller(wheel);
        let pinch = gtk::GestureZoom::new();
        let from = Rc::new(Cell::new(1.0f32));
        pinch.connect_begin(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[strong]
            from,
            move |_, _| from.set(ui.desk.level())
        ));
        pinch.connect_scale_changed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |g, s| {
                let (x, y) = g.bounding_box_center().unwrap_or(at.get());
                ui.zoom_at(from.get() * s as f32, x, y);
            }
        ));
        self.scroll.add_controller(pinch);
    }
}
