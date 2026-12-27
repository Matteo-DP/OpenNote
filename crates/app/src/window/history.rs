//! Undo and redo, as one timeline for text, formatting, layout and ink.
//!
//! A step back in the text shows an earlier state of the page's blocks, which
//! takes a millisecond or two. Ink is kept apart, so undoing text never takes
//! handwriting along. Typing without a pause is one step.
use super::*;

const PAUSE: Duration = Duration::from_millis(1200);
const LONGEST: Duration = Duration::from_secs(5);
const STEPS: usize = 200;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Snap {
    title: String,
    items: Vec<Item>,
}

enum Step {
    Page(Snap, Place),
    Ink,
    /// The two steps before this one belong together.
    Join,
}

/// Where the cursor was: text box, table cell and offset.
type Place = Option<(String, Option<(String, usize, usize)>, i32)>;

#[derive(Default)]
pub(super) struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The page as it was at the last pause.
    known: (Snap, Place),
    /// Start and last moment of typing.
    typing: Option<(Instant, Instant)>,
    stepping: bool,
}

impl History {
    fn push(&mut self, s: Step) {
        self.undo.push(s);
        self.redo.clear();
        if self.undo.len() > STEPS {
            // Ink keeps its own steps, and may keep one too many.
            self.undo.remove(0);
        }
    }
}

impl Ui {
    fn snap(&self) -> (Snap, Place) {
        let page = self.page.borrow();
        let Some(p) = page.as_ref().filter(|p| p.ink.is_some()) else { return Default::default() };
        let d = p.blocks(false);
        (Snap { title: d.title, items: d.items }, self.place())
    }

    fn place(&self) -> Place {
        let o = self.focus.borrow().clone()?;
        let at = o.buffer().cursor_position();
        let Some(t) = o.table() else { return Some((o.id(), None, at)) };
        let (y, x) = t.find(&o)?;
        let outer = self.outer(&o)?;
        Some((outer.id(), Some((outer.table_unit(&t)?, y, x)), at))
    }

    /// Forget everything; another page is shown.
    pub(super) fn reset_history(&self) {
        *self.history.borrow_mut() = History::default();
        self.pause();
    }

    /// Whatever comes next is a step of its own.
    pub(super) fn checkpoint(&self) {
        self.pause();
        self.history.borrow_mut().typing = None;
    }

    /// Note how the page is now.
    pub(super) fn pause(&self) {
        let s = self.snap();
        self.history.borrow_mut().known = s;
    }

    /// Text, title or a table changed.
    pub(super) fn edited(self: &Rc<Self>) {
        {
            let h = &mut *self.history.borrow_mut();
            if h.stepping {
                return;
            }
            let now = Instant::now();
            match &mut h.typing {
                Some((start, last)) if now - *last < PAUSE && now - *start < LONGEST => *last = now,
                t => {
                    *t = Some((now, now));
                    let (s, at) = h.known.clone();
                    h.push(Step::Page(s, at));
                }
            }
        }
        self.touch();
    }

    /// Handwriting changed; the ink layer remembers how.
    pub(super) fn ink_edited(self: &Rc<Self>) {
        let h = &mut *self.history.borrow_mut();
        if !h.stepping {
            h.push(Step::Ink);
            h.typing = None;
        }
    }

    /// Blocks were rearranged; `before` is how they were.
    pub(super) fn rearranged(&self, before: Doc) {
        let step = Step::Page(Snap { title: before.title, items: before.items }, self.place());
        self.history.borrow_mut().push(step);
        self.checkpoint();
    }

    /// Make one step of the last two.
    pub(super) fn join_steps(&self) {
        self.history.borrow_mut().push(Step::Join);
    }

    pub(super) fn step_history(self: &Rc<Self>, back: bool) {
        self.checkpoint();
        let step = {
            let h = &mut *self.history.borrow_mut();
            if back { h.undo.pop() } else { h.redo.pop() }
        };
        let Some(step) = step else { return };
        if matches!(step, Step::Join) {
            (0..2).for_each(|_| self.step_history(back));
            let h = &mut *self.history.borrow_mut();
            return if back { &mut h.redo } else { &mut h.undo }.push(Step::Join);
        }
        self.history.borrow_mut().stepping = true;
        let other = match step {
            Step::Join => return,
            Step::Ink => {
                let ink = self.page.borrow().as_ref().and_then(|p| p.ink.clone());
                let done = ink.as_ref().is_some_and(|i| if back { i.undo() } else { i.redo() });
                if let Some(y) = ink.and_then(|i| i.changed_at()) {
                    self.show_height(y);
                }
                // Nothing happens in the middle of a stroke.
                let h = &mut *self.history.borrow_mut();
                h.stepping = false;
                let to = if done == back { &mut h.redo } else { &mut h.undo };
                return to.push(Step::Ink);
            }
            Step::Page(s, at) => {
                let (now, here) = self.history.borrow().known.clone();
                if let Some(d) = self.current() {
                    self.replace(Doc { title: s.title, items: s.items, ..d });
                }
                self.go_to(&at);
                self.pause(); // the next edit starts from here
                Step::Page(now, here)
            }
        };
        let h = &mut *self.history.borrow_mut();
        h.stepping = false;
        if back { h.redo.push(other) } else { h.undo.push(other) }
    }

    fn go_to(self: &Rc<Self>, at: &Place) {
        let Some((id, cell, offset)) = at else { return };
        let o = self.page.borrow().as_ref().and_then(|p| p.outlines().find(|o| o.id() == *id).cloned());
        let Some(mut o) = o else { return };
        if let Some((unit, y, x)) = cell
            && let Some(c) = o.table_of(unit).and_then(|t| t.cell(*y, *x))
        {
            o = c;
        }
        self.show_height(self.outer(&o).unwrap_or_else(|| o.clone()).place().1);
        o.buffer().place_cursor(&o.buffer().iter_at_offset(*offset));
        *self.focus.borrow_mut() = Some(o.clone());
        o.view.grab_focus();
    }
}
