//! What can be done with handwriting selected by the lasso.
use super::*;
use quire_core::{draw, ink as ml, ink::Stroke};

/// Quire's own kind of clipboard content: strokes as InkML.
pub(super) const INK: &str = "application/x-quire-ink";

pub(super) fn menu() -> gio::Menu {
    let m = ribbon::sections(&[
        &[
            ("Cut", "win.ink::cut"),
            ("Copy", "win.ink::copy"),
            ("Paste", "win.ink::paste"),
            ("Duplicate", "win.ink::duplicate"),
            ("Delete", "win.ink::delete"),
        ],
        &[("Select all handwriting", "win.ink::all")],
        &[("Make shapes neat", "win.ink::neat")],
    ]);
    let look = gio::Menu::new();
    let colours = gio::Menu::new();
    pens::COLORS.iter().for_each(|(n, c)| colours.append(Some(n), Some(&format!("win.ink::color:{c}"))));
    look.append_submenu(Some("Colour"), &colours);
    look.append(Some("Thicker"), Some("win.ink::thicker"));
    look.append(Some("Thinner"), Some("win.ink::thinner"));
    look.append(Some("Larger"), Some("win.ink::larger"));
    look.append(Some("Smaller"), Some("win.ink::smaller"));
    m.append_section(None, &look);
    m
}

impl Ui {
    pub(super) fn ink_action(self: &Rc<Self>, what: &str) {
        let Some(ink) = self.ink() else { return };
        match what {
            "all" => {
                self.choose_tool("lasso");
                return ink.pick_all();
            }
            "none" => return ink.pick_none(),
            "replay" => return ink.play(),
            "paste" => return self.paste(false),
            _ => {}
        }
        if ink.picked().is_empty() {
            self.choose_tool("lasso");
            return self.say("Draw a loop around some handwriting first");
        }
        if what == "copy" {
            return self.copy_ink(&ink);
        }
        if !self.may_ink() {
            return;
        }
        let wide = |by: f32| {
            move |s: Stroke| {
                let w = |w: u32| ((w as f32 * by).round() as u32).clamp(10, 2000);
                Some(Stroke { width: w(s.width), height: w(s.height), ..s })
            }
        };
        let scale = |by: f32| {
            let o = draw::bounds(ink.picked().iter()).map_or((0.0, 0.0), |b| (b.0, b.1));
            move |mut s: Stroke| {
                draw::transform(&mut s, o, (by, by), (0.0, 0.0));
                Some(s)
            }
        };
        match what {
            "cut" => {
                self.copy_ink(&ink);
                ink.edit_picked(|_| None);
            }
            "delete" => ink.edit_picked(|_| None),
            "duplicate" => {
                let at = ink.selection().map_or((0.0, 0.0), |r| (r.x() + 30.0, r.y() + 30.0));
                ink.insert(ink.picked(), at.0, at.1);
            }
            "neat" => ink.edit_picked(|s| Some(draw::tidy(&s).unwrap_or(s))),
            "thicker" => ink.edit_picked(wide(1.5)),
            "thinner" => ink.edit_picked(wide(1.0 / 1.5)),
            "larger" => ink.edit_picked(scale(1.25)),
            "smaller" => ink.edit_picked(scale(0.8)),
            _ => {
                if let Some(c) = what.strip_prefix("color:") {
                    ink.edit_picked(|s| Some(Stroke { color: c.into(), ..s }));
                }
            }
        }
    }

    /// As strokes for Quire, and as a picture for other programs.
    fn copy_ink(&self, ink: &InkLayer) {
        let v = ink.picked();
        let mut kinds =
            vec![gdk::ContentProvider::for_bytes(INK, &glib::Bytes::from_owned(ml::render(&v).into_bytes()))];
        let sharp = InkLayer::draw(&v).map(|n| {
            let twice = gtk::gsk::Transform::new().scale(2.0, 2.0);
            gtk::gsk::TransformNode::new(&n, Some(&twice)).upcast()
        });
        if let (Some(n), Some(r)) = (sharp, self.win.renderer()) {
            // A picture of a whole long page would not fit in memory.
            let b: gtk::graphene::Rect = gtk::gsk::RenderNode::bounds(&n);
            if b.width().max(b.height()) < 8000.0 {
                kinds.push(gdk::ContentProvider::for_value(&r.render_texture(&n, Some(&b)).to_value()));
            }
        }
        let _ = self.win.clipboard().set_content(Some(&gdk::ContentProvider::new_union(&kinds)));
    }

    pub(super) fn paste_ink(self: &Rc<Self>) {
        if !self.may_ink() {
            return;
        }
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let Ok((s, _)) = ui.win.clipboard().read_future(&[INK], glib::Priority::DEFAULT).await else { return };
            let Some(b) = clipboard::read_all(&s).await else { return };
            let v = ml::parse(&String::from_utf8_lossy(&b)).0;
            // The page may have changed meanwhile.
            let Some(ink) = ui.ink().filter(|_| ui.may_ink()) else { return };
            let (w, h) = (ui.scroll.width() as f32, ui.scroll.height() as f32);
            let at = ui.scroll.compute_point(&ink, &gtk::graphene::Point::new(w * 0.25, h * 0.25));
            let (x, y) = at.map_or((80.0, 120.0), |p| (p.x().max(0.0), p.y().max(0.0)));
            ui.choose_tool("lasso");
            ink.insert(v, x, y);
        });
    }

    /// Right click and pointer shapes, while the lasso is in hand.
    pub(super) fn selection_input(self: &Rc<Self>, canvas: &gtk::Fixed, ink: &InkLayer) {
        let hover = gtk::EventControllerMotion::new();
        hover.connect_motion(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            ink,
            #[weak]
            canvas,
            move |_, x, y| {
                if ui.tool.get() == Tool::Lasso && !ink.busy() {
                    let (x, y) = (x as f32, y as f32);
                    canvas.set_cursor_from_name(Some(match () {
                        _ if ink.on_corner(x, y) => "nwse-resize",
                        _ if ink.on_selection(x, y) => "move",
                        _ => "crosshair",
                    }));
                }
            }
        ));
        canvas.add_controller(hover);
        let ask = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        ask.connect_pressed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            canvas,
            move |g, _, x, y| {
                if ui.tool.get() != Tool::Lasso {
                    return;
                }
                g.set_state(gtk::EventSequenceState::Claimed);
                let pop = gtk::PopoverMenu::from_model(Some(&menu()));
                pop.set_parent(&canvas);
                pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                // The chosen action still needs its place in the window.
                pop.connect_closed(|p| {
                    let p = p.clone();
                    glib::idle_add_local_once(move || p.unparent());
                });
                pop.popup();
            }
        ));
        canvas.add_controller(ask);
    }

    /// The usual keys work on the selection while the lasso is in hand.
    pub(super) fn selection_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                let elsewhere = gtk::prelude::GtkWindowExt::focus(&ui.win).is_some_and(|w| !w.is_ancestor(&ui.scroll));
                if ui.tool.get() != Tool::Lasso || elsewhere {
                    return glib::Propagation::Proceed;
                }
                let what = match (key.to_lower(), state.contains(gdk::ModifierType::CONTROL_MASK)) {
                    (gdk::Key::Delete | gdk::Key::BackSpace, _) => "delete",
                    (gdk::Key::Escape, _) => "none",
                    (gdk::Key::a, true) => "all",
                    (gdk::Key::c, true) => "copy",
                    (gdk::Key::x, true) => "cut",
                    (gdk::Key::v, true) => "paste",
                    _ => return glib::Propagation::Proceed,
                };
                ui.ink_action(what);
                glib::Propagation::Stop
            }
        ));
        self.win.add_controller(keys);
    }

    /// Shapes to draw, in a small grid.
    pub(super) fn shapes_button(&self) -> gtk::MenuButton {
        let grid = gtk::Grid::builder().column_spacing(2).row_spacing(2).build();
        let pop = gtk::Popover::builder().child(&grid).build();
        for (i, (_, name, label)) in Form::ALL.iter().enumerate() {
            let b = ribbon::choice(name, label, "win.tool", Some(&format!("shape:{name}")));
            b.connect_clicked(glib::clone!(
                #[weak]
                pop,
                move |_| pop.popdown()
            ));
            grid.attach(&b, i as i32 % 3, i as i32 / 3, 1, 1);
        }
        let b =
            ribbon::drop_down(&crate::icons::icon("shapes"), "Shapes, drawn with the pen in hand", &gio::Menu::new());
        b.set_popover(Some(&pop));
        b
    }
}
