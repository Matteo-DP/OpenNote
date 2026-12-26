//! Pen and mouse input for handwriting.
use super::*;

pub(super) const COLORS: [(&str, &str); 5] =
    [("Ink blue", "#1d3f8c"), ("Black", "#20262a"), ("Red", "#c0392b"), ("Green", "#2f7d5b"), ("Yellow", "#f2c832")];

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
                let tool = if flipped { Tool::Eraser } else { ui.tool.get() };
                ink.begin(
                    tool,
                    &ui.color.borrow(),
                    x as f32,
                    y as f32,
                    g.axis(gdk::AxisUse::Pressure).unwrap_or(0.5) as f32,
                );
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
                if !ui.drawing.get() || ink.busy() {
                    return;
                }
                g.set_state(gtk::EventSequenceState::Claimed);
                if ui.may_ink() {
                    ink.begin(ui.tool.get(), &ui.color.borrow(), x as f32, y as f32, 0.5);
                }
            }
        ));
        mouse.connect_drag_update(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            ink,
            move |g, dx, dy| {
                if let Some((x, y)) = g.start_point().filter(|_| ui.drawing.get() && ink.busy()) {
                    ink.extend((x + dx) as f32, (y + dy) as f32, 0.5);
                }
            }
        ));
        mouse.connect_drag_end(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            ink,
            move |_, _, _| {
                if ui.drawing.get() {
                    ink.finish();
                }
            }
        ));
        canvas.add_controller(mouse);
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
