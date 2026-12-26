//! Pen and mouse input for handwriting.
use super::*;
use crate::ink::Pen;

impl Ui {
    pub(super) fn pen_input(self: &Rc<Self>, canvas: &gtk::Fixed, ink: &InkLayer) {
        let pen = gtk::GestureStylus::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        pen.connect_down(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            ink,
            move |g, x, y| {
                g.set_state(gtk::EventSequenceState::Claimed);
                if !ui.may_ink() {
                    return;
                }
                let flipped = g.device_tool().is_some_and(|t| t.tool_type() == gdk::DeviceToolType::Eraser);
                let force = g.axis(gdk::AxisUse::Pressure).unwrap_or(0.5) as f32;
                let erase = flipped || ui.tool.get() == Tool::Eraser;
                ink.begin((!erase).then(|| ui.pen_in_hand()).as_ref(), x as f32, y as f32, force);
                // Bring out the pens; someone holding one wants them.
                ui.tabs.set_visible_child_name("Draw");
            }
        ));
        pen.connect_motion(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            ink,
            move |g, x, y| {
                if !ink.busy() {
                    return;
                }
                let force = |v: Option<f64>| v.unwrap_or(0.5) as f32;
                // Every sample the pen reported, not just one per frame. The
                // samples are in surface coordinates; move them to the page.
                if let Some(log) = g.backlog().filter(|l| !l.is_empty()) {
                    let last = log.last().unwrap().axes();
                    let zoom = ui.desk.level() as f64;
                    let place =
                        |now: f64, a: &[f64], axis: u32| (now + (a[axis as usize] - last[axis as usize]) / zoom) as f32;
                    for t in &log[..log.len() - 1] {
                        let a = t.axes();
                        ink.extend(
                            place(x, a, gdk::ffi::GDK_AXIS_X as u32),
                            place(y, a, gdk::ffi::GDK_AXIS_Y as u32),
                            a[gdk::ffi::GDK_AXIS_PRESSURE as usize] as f32,
                        );
                    }
                }
                ink.extend(x as f32, y as f32, force(g.axis(gdk::AxisUse::Pressure)));
            }
        ));
        pen.connect_up(glib::clone!(
            #[weak]
            ink,
            move |_, _, _| {
                ink.finish();
            }
        ));
        pen.connect_cancel(glib::clone!(
            #[weak]
            ink,
            move |_, _| {
                ink.finish();
            }
        ));
        canvas.add_controller(pen);

        let mouse = gtk::GestureDrag::builder().propagation_phase(gtk::PropagationPhase::Capture).button(1).build();
        mouse.connect_drag_begin(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            ink,
            move |g, x, y| {
                let finger = g.current_event().is_some_and(|e| e.event_type() == gdk::EventType::TouchBegin);
                if ui.tool.get() == Tool::Text || ink.busy() || (finger && !ui.touch_draws.get()) {
                    g.set_state(gtk::EventSequenceState::Denied);
                    return;
                }
                g.set_state(gtk::EventSequenceState::Claimed);
                if ui.may_ink() {
                    let pen = (ui.tool.get() == Tool::Pen).then(|| ui.pen_in_hand());
                    ink.begin(pen.as_ref(), x as f32, y as f32, 0.5);
                }
            }
        ));
        mouse.connect_drag_update(glib::clone!(
            #[weak]
            ink,
            move |g, dx, dy| {
                if let Some((x, y)) = g.start_point().filter(|_| ink.busy()) {
                    ink.extend((x + dx) as f32, (y + dy) as f32, 0.5);
                }
            }
        ));
        mouse.connect_drag_end(glib::clone!(
            #[weak]
            ink,
            move |_, _, _| {
                ink.finish();
            }
        ));
        canvas.add_controller(mouse);
    }

    fn pen_in_hand(&self) -> Pen {
        let pens = self.pens.borrow();
        pens[self.pen.get().min(pens.len() - 1)].clone()
    }

    /// `text`, `eraser`, or the number of a pen in the toolbox.
    pub(super) fn choose_tool(&self, name: &str) {
        self.tool.set(match name {
            "text" => Tool::Text,
            "eraser" => Tool::Eraser,
            _ => {
                let Some(i) = name.parse().ok().filter(|i| *i < self.pens.borrow().len()) else { return };
                self.pen.set(i);
                Tool::Pen
            }
        });
        if let Some(a) = self.win.lookup_action("tool").and_downcast::<gio::SimpleAction>() {
            a.set_state(&name.to_variant());
        }
        self.redraw_pens();
        self.apply_tool();
    }

    /// While drawing, the mouse goes to the paper, not to what lies on it.
    pub(super) fn apply_tool(&self) {
        let page = self.page.borrow();
        let Some(ink) = page.as_ref().and_then(|p| p.ink.as_ref()) else { return };
        let Some(canvas) = ink.parent() else { return };
        let text = self.tool.get() == Tool::Text;
        canvas.set_cursor_from_name(if text { None } else { Some("crosshair") });
        let mut w = canvas.first_child();
        while let Some(c) = w {
            if &c != ink.upcast_ref::<gtk::Widget>() {
                c.set_can_target(text);
            }
            w = c.next_sibling();
        }
    }

    /// Whether the open page takes ink; if not, offer a copy that does.
    pub(super) fn may_ink(self: &Rc<Self>) -> bool {
        let Some(id) = self.page.borrow().as_ref().map(|p| p.id.clone()) else { return false };
        if self.opts.demo || self.opts.bulk > 0 || self.store.borrow().can_ink(&id).unwrap_or(false) {
            return true;
        }
        self.ask(
            "Write on a copy of this page?",
            "Microsoft gives other apps no way to add handwriting to a page made in OneNote. \
             Quire can make its own copy, with pictures, files and the handwriting it can see. \
             Tables lose their styling. The original stays as it is.",
            "Make a copy",
            |ui| {
                ui.save();
                let Some(id) = ui.page.borrow().as_ref().map(|p| p.id.clone()) else { return };
                let made = ui.store.borrow_mut().copy_page(&id);
                match made {
                    Ok(Some(new)) => {
                        ui.open_page(&new);
                        ui.load_pages();
                        ui.send(Cmd::Push);
                    }
                    Ok(None) => {}
                    Err(e) => ui.status.set_text(&e.to_string()),
                }
            },
        );
        false
    }
}
