//! Saving the open page. While writing goes on this happens on a thread of its
//! own: a page full of handwriting takes a while to store. Leaving the page
//! waits for it, so nothing is lost and nothing is read too early.
use super::*;
use std::sync::{
    Mutex,
    mpsc::{Receiver, channel},
};

/// A save under way.
pub(super) struct Saving {
    id: String,
    doc: Arc<Doc>,
    done: Receiver<opennote_core::Result<bool>>,
}

impl Ui {
    /// The open page was edited; save after a short pause.
    pub(super) fn touch(self: &Rc<Self>) {
        self.touch_after(400);
    }

    pub(super) fn touch_after(self: &Rc<Self>, ms: u64) {
        if let Some(p) = self.page.borrow_mut().as_mut() {
            p.dirty = true;
        }
        if self.timer.borrow().is_none() {
            let id = glib::timeout_add_local_once(
                Duration::from_millis(ms),
                glib::clone!(
                    #[weak(rename_to = ui)]
                    self,
                    move || {
                        ui.timer.take();
                        // Never in the middle of a stroke.
                        if ui.ink().is_some_and(|i| i.busy()) || ui.saving.borrow().is_some() {
                            return ui.touch_after(ms);
                        }
                        ui.pause();
                        ui.check_spelling();
                        ui.save_aside();
                    }
                ),
            );
            *self.timer.borrow_mut() = Some(id);
        }
    }

    /// Save without waiting for it.
    pub(super) fn save_aside(self: &Rc<Self>) {
        let tidy = self.can_rewrite();
        let saver = self.saver.borrow().clone();
        let saver = match saver.map_or_else(|| self.store.borrow().sibling().map(|s| Arc::new(Mutex::new(s))), Ok) {
            Ok(s) => s,
            Err(_) => return self.save(),
        };
        *self.saver.borrow_mut() = Some(saver.clone());
        let (id, prev, doc) = {
            let mut cur = self.page.borrow_mut();
            let Some(p) = cur.as_mut().filter(|p| p.dirty) else { return };
            // Edits from here on belong to the next save.
            p.dirty = false;
            (p.id.clone(), p.prev.clone(), Arc::new(p.doc(tidy)))
        };
        self.keep_version(&id, &prev);
        let (tell, done) = channel();
        *self.saving.borrow_mut() = Some(Saving { id: id.clone(), doc: doc.clone(), done });
        // Started here and not in the future below, which only runs once the
        // interface is idle: `save` may wait for the result before that.
        let work = gio::spawn_blocking(move || {
            let r = match *prev == *doc {
                true => Ok(true),
                false => saver.lock().unwrap_or_else(|e| e.into_inner()).save_local(&id, &prev, &doc),
            };
            let _ = tell.send(r);
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let _ = work.await;
            if let Some(ui) = weak.upgrade() {
                ui.settle(false);
            }
        });
    }

    /// Take in the result of a save, and `wait` for it if need be.
    fn settle(&self, wait: bool) {
        let Some(s) = self.saving.take() else { return };
        let r = match wait {
            true => s.done.recv().unwrap_or(Ok(false)),
            false => match s.done.try_recv() {
                Ok(r) => r,
                // Another save has begun meanwhile.
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    *self.saving.borrow_mut() = Some(s);
                    return;
                }
                Err(_) => Ok(false),
            },
        };
        self.saved(&s.id, s.doc, r);
    }

    fn saved(&self, id: &str, doc: Arc<Doc>, r: opennote_core::Result<bool>) {
        let mut renamed = false;
        // The id may have changed on the way; only one page is ever open.
        if let Some(p) = self.page.borrow_mut().as_mut() {
            match &r {
                Ok(true) => {
                    renamed = p.prev.title != doc.title;
                    p.prev = doc.clone();
                }
                // Being renamed: saved again when that event arrives.
                _ => p.dirty = true,
            }
        }
        match r {
            Ok(true) => {
                if renamed {
                    self.retitle(id, &doc.title);
                }
                self.send(Cmd::Push);
            }
            Ok(false) => {}
            Err(e) => self.status.set_text(&format!("Could not save: {e}")),
        }
    }

    /// Whether edits are not in the store yet.
    pub(super) fn unsaved(&self) -> bool {
        self.saving.borrow().is_some() || self.page.borrow().as_ref().is_some_and(|p| p.dirty)
    }

    /// Save now. When this returns, the store has everything.
    pub(super) fn save(&self) {
        self.settle(true);
        let tidy = self.can_rewrite();
        let (id, prev, doc) = {
            let mut cur = self.page.borrow_mut();
            let Some(p) = cur.as_mut().filter(|p| p.dirty) else { return };
            let doc = p.doc(tidy);
            p.dirty = false;
            if doc == *p.prev {
                return;
            }
            (p.id.clone(), p.prev.clone(), Arc::new(doc))
        };
        self.keep_version(&id, &prev);
        let r = self.store.borrow_mut().save_local(&id, &prev, &doc);
        self.saved(&id, doc, r);
    }
}
