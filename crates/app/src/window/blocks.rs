//! The blocks on the page: text boxes, and pictures or files beside them.
//! Changes to their arrangement edit the page model and show it again, which
//! takes a millisecond or two.
use super::*;

/// Room above a text box for the bar to drag it by.
pub(super) const BAR: f64 = 9.0;

pub(super) enum Part {
    Text(Outline),
    /// A picture or file at a fixed place.
    Fixed(Item),
}

pub(super) fn new_id() -> String {
    thread_local!(static N: Cell<u64> = Cell::new(glib::real_time() as u64));
    N.with(|n| {
        n.set(n.get() + 1);
        format!("new:b{:x}", n.get())
    })
}

pub(super) fn text_unit(l: Line) -> Unit {
    Unit { id: new_id(), body: Body::Text(l) }
}

impl Open {
    pub fn outlines(&self) -> impl Iterator<Item = &Outline> {
        self.parts.iter().filter_map(|p| match p {
            Part::Text(o) => Some(o),
            _ => None,
        })
    }

    /// The page as it is on screen. `tidy` leaves out text boxes that were
    /// emptied, which is only right where blocks can be removed.
    pub fn doc(&self, tidy: bool) -> Doc {
        let mut d = self.blocks(tidy);
        d.ink = self.ink.as_ref().map_or_else(|| self.prev.ink.clone(), |i| i.strokes());
        d
    }

    /// The same without the handwriting, which can be a lot to copy.
    pub fn blocks(&self, tidy: bool) -> Doc {
        let title = self.title.text().into();
        let mut d = Doc { title, items: vec![], ink: vec![], has_hidden: self.prev.has_hidden };
        for p in &self.parts {
            d.items.push(match p {
                Part::Text(o) => o.item(),
                Part::Fixed(i) => i.clone(),
            });
        }
        let blank = |i: &Item| i.outline && i.units.iter().all(Unit::is_blank);
        let boxes = d.items.iter().filter(|i| i.outline).count();
        let mut left = boxes;
        d.items.retain(|i| {
            // Keep one text box, so there is always somewhere to type.
            let drop = left > 1 && blank(i) && (tidy || i.id.starts_with("new:"));
            left -= (drop && i.outline) as usize;
            !drop
        });
        d
    }
}

impl Ui {
    /// Whether this page can be written anew, which moving blocks needs.
    pub(super) fn can_rewrite(&self) -> bool {
        let Some(id) = self.page.borrow().as_ref().map(|p| p.id.clone()) else { return false };
        !id.starts_with(opennote_core::store::PAST)
            && (self.opts.demo || self.opts.bulk > 0 || self.store.borrow().can_ink(&id).unwrap_or(false))
    }

    pub(super) fn current(&self) -> Option<Doc> {
        self.page.borrow().as_ref().filter(|p| p.ink.is_some()).map(|p| p.doc(false))
    }

    /// Change the page model and show the result.
    pub(super) fn restructure(self: &Rc<Self>, f: impl FnOnce(&mut Doc)) {
        let Some(before) = self.current() else { return };
        let mut d = before.clone();
        f(&mut d);
        if d == before {
            return;
        }
        self.replace(d);
        self.rearranged(before);
    }

    /// Show another state of the open page, and save it.
    pub(super) fn replace(self: &Rc<Self>, d: Doc) {
        let Some((id, prev, ink)) = self.page.borrow().as_ref().map(|p| (p.id.clone(), p.prev.clone(), p.ink.clone()))
        else {
            return;
        };
        let at = (self.scroll.hadjustment().value(), self.scroll.vadjustment().value());
        self.show(&id, d);
        if let Some(p) = self.page.borrow_mut().as_mut() {
            p.prev = prev;
            if let (Some(new), Some(old)) = (&p.ink, &ink) {
                new.take_history(old);
            }
        }
        self.scroll.hadjustment().set_value(at.0);
        self.scroll.vadjustment().set_value(at.1);
        self.touch();
    }

    /// Put a block in the text at the cursor, or on the page by itself.
    pub(super) fn insert_block(self: &Rc<Self>, body: Body) {
        let unit = Unit { id: new_id(), body };
        if let Some((x, y)) = self.slide_spot() {
            if !self.may_ink() {
                return;
            }
            // Nothing here has the cursor, so it gets a box of its own.
            let (id, new) = (new_id(), unit.id.clone());
            let units = vec![unit, text_unit(Line::default())];
            let item = Item { id: id.clone(), x, y, w: 620.0, outline: true, units };
            self.restructure(|d| d.items.push(item));
            self.focus_box(&id);
            let focus = self.focus.borrow().clone();
            focus.inspect(|o| o.go_to(&new));
            return;
        }
        let focus = self.focus.borrow().clone();
        // In a table, the block goes after the table.
        let o = focus.map(|o| self.outer(&o).unwrap_or(o));
        let Some((o, (n, blank))) = o.map(|o| (o.clone(), o.cursor_unit())) else { return };
        let id = o.id();
        let new = unit.id.clone();
        self.restructure(|d| {
            let Some(i) = d.items.iter_mut().find(|i| i.id == id) else { return };
            let at = (n + !blank as usize).min(i.units.len());
            i.units.insert(at, unit);
            // Somewhere to go on typing.
            if at + 1 == i.units.len() {
                i.units.push(text_unit(Line::default()));
            }
        });
        self.focus_box(&id);
        let focus = self.focus.borrow().clone();
        focus.inspect(|o| o.go_to(&new));
    }

    /// Move the selected paragraphs, also past pictures and tables.
    pub(super) fn move_paragraph(self: &Rc<Self>, up: bool) {
        let Some(o) = self.focus.borrow().clone() else { return };
        if o.move_lines(up) || o.table().is_some() {
            return;
        }
        let (n, id) = (o.cursor_unit().0, o.id());
        let unit = o.item().units.get(n).map(|u| u.id.clone());
        self.restructure(|d| {
            let Some(i) = d.items.iter_mut().find(|i| i.id == id) else { return };
            let to = if up { n.checked_sub(1) } else { Some(n + 1).filter(|t| *t < i.units.len()) };
            if let Some(to) = to.filter(|_| n < i.units.len()) {
                i.units.swap(n, to);
            }
        });
        self.focus_box(&id);
        let now = self.focus.borrow().clone();
        if let (Some(o), Some(u)) = (now, unit) {
            o.go_to(&u);
        }
    }

    /// The text box around a table cell.
    pub(super) fn outer(&self, cell: &Outline) -> Option<Outline> {
        let t = cell.table()?;
        self.page.borrow().as_ref()?.outlines().find(|o| o.has_table(&t)).cloned()
    }

    pub(super) fn focus_box(&self, id: &str) {
        let o = self.page.borrow().as_ref().and_then(|p| p.outlines().find(|o| o.id() == id).cloned());
        if let Some(o) = o {
            *self.focus.borrow_mut() = Some(o.clone());
            o.view.grab_focus();
        }
    }

    /// Change or remove one picture, file, video or table, wherever it is.
    pub(super) fn edit_unit(self: &Rc<Self>, id: &str, f: impl FnOnce(&mut Unit) -> bool) {
        // Tables inside text can be replaced in any page; the rest cannot.
        let table = self.current().is_some_and(|d| d.units().any(|u| u.id == id && matches!(u.body, Body::Table(_))));
        let added = self.current().is_some_and(|d| d.units().any(|u| u.id == id && u.is_added()));
        if !table && !added && !self.may_ink() {
            return;
        }
        let mut f = Some(f);
        self.restructure(|d| {
            for i in &mut d.items {
                let Some(n) = i.units.iter().position(|u| u.id == id) else { continue };
                if f.take().is_some_and(|f| !f(&mut i.units[n])) {
                    i.units.remove(n);
                }
                break;
            }
            d.items.retain(|i| i.outline || !i.units.is_empty());
        });
    }

    /// A new text box where the paper was clicked.
    pub(super) fn new_box(self: &Rc<Self>, x: f64, y: f64) {
        let id = new_id();
        // Level with the click, and wide enough to write in.
        let item = Item {
            id: id.clone(),
            x: x.max(0.0) as f32,
            y: (y - 10.0).max(90.0) as f32,
            w: 420.0,
            outline: true,
            units: vec![text_unit(Line::default())],
        };
        if let Some(mut d) = self.current() {
            d.items.push(item);
            // An empty box is no change yet, so there is nothing to undo.
            self.replace(d);
            self.pause();
        }
        self.focus_box(&id);
        let o = self.focus.borrow().clone();
        o.inspect(|o| self.begin_style(o));
    }

    /// Wrap a text box so it can be moved by its bar and widened at its edge.
    pub(super) fn text_frame(self: &Rc<Self>, canvas: &gtk::Fixed, o: &Outline) {
        let frame = gtk::Grid::builder().css_classes(["block"]).build();
        let bar = gtk::Box::builder().css_classes(["bar"]).height_request(BAR as i32).build();
        bar.set_cursor_from_name(Some("grab"));
        bar.set_tooltip_text(Some("Drag to move, click to select the text"));
        let edge = gtk::Box::builder().css_classes(["edge"]).width_request(6).build();
        edge.set_cursor_from_name(Some("ew-resize"));
        frame.attach(&bar, 0, 0, 1, 1);
        frame.attach(&o.view, 0, 1, 1, 1);
        frame.attach(&edge, 1, 1, 1, 1);
        let (x, y, _) = o.place();
        canvas.put(&frame, x as f64, y as f64 - BAR);
        self.drag(
            &bar,
            canvas,
            {
                let (o, frame) = (o.downgrade(), frame.downgrade());
                move |canvas, from, to, _| {
                    let (Some(o), Some(frame)) = (o.upgrade(), frame.upgrade()) else { return };
                    let (x, y) = ((from.0 + to.0).max(0.0), (from.1 + to.1).max(0.0));
                    let (_, _, w) = o.place();
                    o.set_place(x as f32, y as f32, w);
                    canvas.move_(&frame, x, y - BAR);
                }
            },
            {
                let o = o.downgrade();
                move || o.upgrade().map_or((0.0, 0.0), |o| (o.place().0 as f64, o.place().1 as f64))
            },
        );
        let click = gtk::GestureClick::new();
        let weak = o.downgrade();
        click.connect_released(move |_, _, _, _| {
            if let Some(o) = weak.upgrade() {
                o.view.grab_focus();
                let b = o.buffer();
                b.select_range(&b.start_iter(), &b.end_iter());
            }
        });
        bar.add_controller(click);
        self.drag(
            &edge,
            canvas,
            {
                let o = o.downgrade();
                move |_, from, to, _| {
                    let Some(o) = o.upgrade() else { return };
                    let (x, y, _) = o.place();
                    let w = (from.0 + to.0).clamp(80.0, 4000.0);
                    o.set_place(x, y, w as f32);
                    o.view.set_width_request(w as i32);
                }
            },
            {
                let o = o.downgrade();
                move || (o.upgrade().map_or(0.0, |o| o.place().2 as f64), 0.0)
            },
        );
    }

    /// A picture or file beside the text. It is dragged directly.
    pub(super) fn fixed_frame(self: &Rc<Self>, canvas: &gtk::Fixed, item: &Item, w: &gtk::Widget) {
        canvas.put(w, item.x as f64, item.y as f64);
        let id = item.id.clone();
        let place = {
            let (ui, id) = (Rc::downgrade(self), id.clone());
            move || {
                let ui = ui.upgrade();
                let page = ui.as_ref().map(|u| u.page.borrow());
                let item = page.as_ref().and_then(|p| p.as_ref()?.fixed(&id).map(|i| (i.x as f64, i.y as f64)));
                item.unwrap_or_default()
            }
        };
        let weak = (Rc::downgrade(self), w.downgrade());
        self.drag(
            w,
            canvas,
            move |canvas, from, to, _| {
                let (Some(ui), Some(w)) = (weak.0.upgrade(), weak.1.upgrade()) else { return };
                let (x, y) = ((from.0 + to.0).max(0.0), (from.1 + to.1).max(0.0));
                if let Some(i) = ui.page.borrow_mut().as_mut().and_then(|p| p.fixed_mut(&id)) {
                    (i.x, i.y) = (x as f32, y as f32);
                }
                canvas.move_(&w, x, y);
            },
            place,
        );
    }

    /// Drag something on the page. `apply` gets the place it had, the distance
    /// moved in page pixels, and whether this is the end.
    pub(super) fn drag(
        self: &Rc<Self>,
        handle: &impl IsA<gtk::Widget>,
        canvas: &gtk::Fixed,
        apply: impl Fn(&gtk::Fixed, (f64, f64), (f64, f64), bool) + 'static,
        place: impl Fn() -> (f64, f64) + 'static,
    ) {
        type Start = Option<((f64, f64), (f64, f64), Doc)>;
        let g = gtk::GestureDrag::new();
        let start: Rc<RefCell<Start>> = Rc::default();
        // The handle moves along, so measure on the page.
        let point = |g: &gtk::GestureDrag, canvas: &gtk::Fixed| {
            let (x, y) = g.point(None)?;
            let p = g.widget()?.compute_point(canvas, &gtk::graphene::Point::new(x as f32, y as f32))?;
            Some((p.x() as f64, p.y() as f64))
        };
        g.connect_drag_begin(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            canvas,
            #[strong]
            start,
            move |g, _, _| {
                if let (Some(p), Some(d)) = (point(g, &canvas), ui.current()) {
                    *start.borrow_mut() = Some((p, place(), d));
                }
            }
        ));
        let apply = Rc::new(apply);
        g.connect_drag_update(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            canvas,
            #[strong]
            start,
            #[strong]
            apply,
            move |g, dx, dy| {
                if dx.hypot(dy) < 3.0 && g.state_moved().is_none() {
                    return;
                }
                if !ui.can_rewrite() {
                    if start.take().is_some() {
                        g.set_state(gtk::EventSequenceState::Denied);
                        ui.may_ink();
                    }
                    return;
                }
                if let (Some((from, place, _)), Some(p)) = (&*start.borrow(), point(g, &canvas)) {
                    g.set_state(gtk::EventSequenceState::Claimed);
                    apply(&canvas, *place, (p.0 - from.0, p.1 - from.1), false);
                }
            }
        ));
        g.connect_drag_end(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            canvas,
            move |g, _, _| {
                let Some((from, place, before)) = start.take() else { return };
                if let Some(p) = point(g, &canvas) {
                    let by = (p.0 - from.0, p.1 - from.1);
                    if by.0.hypot(by.1) >= 3.0 {
                        apply(&canvas, place, by, true);
                    }
                }
                ui.moved(before);
            }
        ));
        handle.add_controller(g);
    }

    /// Something was dragged: make it undoable, and save.
    pub(super) fn moved(self: &Rc<Self>, before: Doc) {
        if self.current().is_none_or(|d| d == before) {
            return;
        }
        self.rearranged(before);
        self.touch();
        self.place_pictures();
    }

    /// Tell the ink layer where the pictures are, once layout has settled.
    pub(super) fn place_pictures(self: &Rc<Self>) {
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move || {
                let ink = ui.page.borrow().as_ref().and_then(|p| p.ink.clone());
                if let Some((ink, c)) = ink.and_then(|i| i.parent().map(|c| (i, c))) {
                    let mut pics = page::picture_areas(&c);
                    // Known without waiting for layout.
                    let slides = ui.slides.all.borrow();
                    pics.extend(slides.iter().map(|s| s.area).map(|a| gtk::graphene::Rect::new(a.0, a.1, a.2, a.3)));
                    // Text on a slide needs the colours of light paper.
                    for o in ui.page.borrow().iter().flat_map(|p| p.outlines()) {
                        let (x, y, _) = o.place();
                        let at = gtk::graphene::Point::new(x + 4.0, y + 8.0);
                        if pics.iter().any(|r| r.contains_point(&at)) {
                            o.view.add_css_class("on-picture");
                        } else {
                            o.view.remove_css_class("on-picture");
                        }
                    }
                    ink.set_pictures(pics);
                }
            }
        ));
    }
}

/// Whether a drag has already been taken over from the click it began as.
trait Moved {
    fn state_moved(&self) -> Option<()>;
}
impl Moved for gtk::GestureDrag {
    fn state_moved(&self) -> Option<()> {
        let s = self.last_updated_sequence();
        let state = s.map(|s| self.sequence_state(&s));
        (state == Some(gtk::EventSequenceState::Claimed)).then_some(())
    }
}

impl Open {
    fn fixed(&self, id: &str) -> Option<&Item> {
        self.parts.iter().find_map(|p| match p {
            Part::Fixed(i) if i.id == id => Some(i),
            _ => None,
        })
    }
    fn fixed_mut(&mut self, id: &str) -> Option<&mut Item> {
        self.parts.iter_mut().find_map(|p| match p {
            Part::Fixed(i) if i.id == id => Some(i),
            _ => None,
        })
    }
}
