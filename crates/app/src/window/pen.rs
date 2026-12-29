//! Pen and mouse input for handwriting.
use super::*;
use crate::ink::{Act, Pen};

/// `text`, `eraser`, `rub:9`, `lasso`, `space`, `shape:arrow`, or the number
/// of a pen in the toolbox.
fn tool_named(name: &str) -> Option<Tool> {
    Some(match name.split_once(':') {
        Some(("rub", r)) => Tool::Rub(r.parse().ok().filter(|r| (1..=60).contains(r))?),
        Some(("shape", f)) => Tool::Shape(Form::named(f)?),
        Some(_) => return None,
        None => match name {
            "text" => Tool::Text,
            "eraser" => Tool::Eraser,
            "lasso" => Tool::Lasso,
            "space" => Tool::Space,
            _ => {
                name.parse::<usize>().ok()?;
                Tool::Pen
            }
        },
    })
}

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
                let flipped = g.device_tool().is_some_and(|t| t.tool_type() == gdk::DeviceToolType::Eraser);
                let force = g.axis(gdk::AxisUse::Pressure).unwrap_or(0.5) as f32;
                ui.ink_begin(&ink, flipped, x as f32, y as f32, force);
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
            #[weak(rename_to = ui)]
            self,
            #[weak]
            ink,
            move |_, _, _| ui.ink_finish(&ink)
        ));
        pen.connect_cancel(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            ink,
            move |_, _| ui.ink_finish(&ink)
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
                ui.ink_begin(&ink, false, x as f32, y as f32, 0.5);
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
            #[weak(rename_to = ui)]
            self,
            #[weak]
            ink,
            move |_, _, _| ui.ink_finish(&ink)
        ));
        canvas.add_controller(mouse);
        self.selection_input(canvas, ink);
    }

    /// What a stroke does now. The other end of a pen erases.
    pub(super) fn act_in_hand(&self, flipped: bool) -> Act {
        let tool = match self.tool.get() {
            _ if flipped => self.prefs.get("eraser").and_then(|e| tool_named(&e)).unwrap_or(Tool::Eraser),
            t => t,
        };
        match tool {
            Tool::Eraser => Act::Erase,
            Tool::Rub(r) => Act::Rub(r as f32),
            Tool::Lasso => Act::Lasso,
            Tool::Space => Act::Space,
            Tool::Shape(f) => Act::Shape(self.pen_in_hand(), f),
            Tool::Text | Tool::Pen if self.ruler.get() => Act::Rule(self.pen_in_hand()),
            Tool::Text | Tool::Pen => Act::Draw(self.pen_in_hand()),
        }
    }

    pub(super) fn ink_begin(self: &Rc<Self>, ink: &InkLayer, flipped: bool, x: f32, y: f32, force: f32) {
        let act = self.act_in_hand(flipped);
        if act == Act::Space && self.in_slides() {
            return self.say("Insert space moves the slides. Turn off View › Slides to use it");
        }
        // Selecting changes nothing, so any page allows it.
        let harmless = act == Act::Lasso && !ink.on_selection(x, y);
        if harmless || self.may_ink() {
            ink.set_neat(self.neat.get());
            ink.begin(&act, x, y, force);
        }
    }

    pub(super) fn ink_finish(self: &Rc<Self>, ink: &InkLayer) {
        let gap = ink.gap();
        let moved = ink.finish();
        if let Some((from, to)) = gap.filter(|g| g.0 != g.1) {
            self.shift_blocks(from, to - from, moved);
        }
    }

    /// Text and pictures make room together with the ink. Undone together too.
    fn shift_blocks(self: &Rc<Self>, from: f32, by: f32, with_ink: bool) {
        let below = |i: &Item| i.y >= from;
        if !self.current().is_some_and(|d| d.items.iter().any(below)) {
            return;
        }
        self.restructure(|d| d.items.iter_mut().filter(|i| below(i)).for_each(|i| i.y += by));
        if with_ink {
            self.join_steps();
        }
    }

    fn pen_in_hand(&self) -> Pen {
        let pens = self.pens.borrow();
        pens[self.pen.get().min(pens.len() - 1)].clone()
    }

    /// Take up a tool by the name `tool_named` knows.
    pub(super) fn choose_tool(&self, name: &str) {
        let Some(tool) = tool_named(name) else { return };
        if tool == Tool::Pen {
            let Some(i) = name.parse().ok().filter(|i| *i < self.pens.borrow().len()) else { return };
            self.pen.set(i);
        }
        if matches!(tool, Tool::Eraser | Tool::Rub(_)) {
            self.prefs.set("eraser", name);
        }
        self.tool.set(tool);
        if let Some(a) = self.win.lookup_action("tool").and_downcast::<gio::SimpleAction>() {
            a.set_state(&name.to_variant());
        }
        for (kind, b) in self.kinds.borrow().iter() {
            if name.starts_with(kind) {
                b.add_css_class("held");
            } else {
                b.remove_css_class("held");
            }
        }
        if tool != Tool::Lasso
            && let Some(ink) = self.ink()
        {
            ink.pick_none();
        }
        self.redraw_pens();
        self.apply_tool();
    }

    pub(super) fn ink(&self) -> Option<InkLayer> {
        self.page.borrow().as_ref()?.ink.clone()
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
                c.set_can_target(text && !c.has_css_class("slide"));
            }
            w = c.next_sibling();
        }
    }

    /// Whether the open page takes ink; if not, offer a copy that does.
    pub(super) fn may_ink(self: &Rc<Self>) -> bool {
        if self.page.borrow().is_none() {
            return false;
        }
        if self.can_rewrite() {
            return true;
        }
        if self.past_bar.is_visible() {
            self.say("Restore this page to change it");
            return false;
        }
        self.ask(
            "Work on a copy of this page?",
            "Microsoft gives other apps no way to add handwriting to a page made in OneNote, or to move things on it. \
             OpenNote can make its own copy, with pictures, files and the handwriting it can see. \
             The original stays as it is.",
            "Make a copy",
            |ui| {
                ui.save();
                let Some(id) = ui.page.borrow().as_ref().map(|p| p.id.clone()) else { return };
                let made = ui.store.borrow_mut().copy_page(&id, None, |_| None);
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
