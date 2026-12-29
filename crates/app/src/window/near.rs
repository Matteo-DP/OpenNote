//! Only what is in view, or about to be, is downloaded, decoded and drawn. A page can hold
//! many large pictures and thousands of strokes.
use super::*;

const SPARE: usize = 6;

/// A picture on the page.
pub(super) struct Pic {
    pub src: String,
    pub widget: glib::WeakRef<gtk::Picture>,
    /// Top and bottom in page pixels. Unknown inside text, where pictures are
    /// always loaded.
    pub at: Option<(f32, f32)>,
}

impl Ui {
    /// The part of the page to have ready, from top to bottom.
    pub(super) fn near(&self) -> (f32, f32) {
        if self.all_pics.get() {
            return (f32::MIN, f32::MAX);
        }
        if let Some(near) = self.slides_near() {
            return near;
        }
        let (a, z) = (self.scroll.vadjustment(), self.desk.level());
        // Before the first layout there is no size yet.
        let size = a.page_size().max(900.0) as f32 / z;
        let top = a.value() as f32 / z;
        // More below than above: that is where people go.
        (top - size, top + size * 2.5)
    }

    /// Load what came near, once the current work is done.
    pub(super) fn near_soon(self: &Rc<Self>) {
        if !self.near_due.replace(true) {
            glib::idle_add_local_once(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move || {
                    ui.near_due.set(false);
                    ui.load_near();
                }
            ));
        }
    }

    pub(super) fn load_near(self: &Rc<Self>) {
        let (top, end) = self.near();
        if let Some(ink) = self.ink() {
            ink.look_at(top, end);
        }
        let mut wanted = HashSet::new();
        for p in self.pics.borrow().iter() {
            let Some(w) = p.widget.upgrade() else { continue };
            if !p.at.is_none_or(|(a, b)| b >= top && a <= end) {
                w.set_paintable(None::<&gdk::Paintable>);
                continue;
            }
            wanted.insert(p.src.clone());
            if w.paintable().is_none()
                && let Some(t) = self.textures.borrow().get(&p.src)
            {
                w.set_paintable(Some(t));
            }
        }
        let mut missing: Vec<String> = {
            let ready = self.textures.borrow();
            wanted.iter().filter(|s| !ready.contains_key(*s)).cloned().collect()
        };
        // The neighbouring page of a long document is about to need these.
        for src in self.slides.ahead_pics.borrow().iter().filter(|s| wanted.insert(s.to_string())) {
            if !self.textures.borrow().contains_key(src) {
                missing.push(src.clone());
            }
        }
        self.drop_far(&wanted);
        let mut far = self.slides_to_fetch();
        for src in missing {
            match self.file_here(&src) {
                Some(path) => self.decode(src, path),
                None => far.push(src),
            }
        }
        far.extend(self.also.borrow().iter().cloned());
        self.download(far);
    }

    /// Download pictures that are not here, the first ones first, instead of
    /// what was asked for before. `resource_ready` tells of each.
    fn download(&self, mut want: Vec<String>) {
        let mut seen = HashSet::new();
        want.retain(|s| own::from_afar(s) && seen.insert(s.clone()) && self.file_here(s).is_none());
        if *self.asked.borrow() != want {
            *self.asked.borrow_mut() = want.clone();
            self.send(Cmd::Pictures(want));
        }
    }

    /// How many pictures of the open page still have to be downloaded, or
    /// pictures and `files`.
    pub(super) fn not_here(&self, files: bool) -> usize {
        let Some(d) = self.current() else { return 0 };
        let far = |a: &&str| own::from_afar(a) && (files || d.is_picture(a)) && self.file_here(a).is_none();
        d.attachments().into_iter().filter(far).count()
    }

    /// Download the pictures of the open page, and its `files` if wanted.
    /// Returns how many did not come.
    pub(super) async fn fetch_all(self: &Rc<Self>, files: bool) -> usize {
        let Some(id) = self.open_id() else { return 0 };
        let Some(d) = self.current() else { return 0 };
        let all = d.attachments().into_iter().filter(|a| files || d.is_picture(a)).map(String::from).collect();
        let missing = |ui: &Ui, v: Vec<String>| -> Vec<String> {
            v.into_iter().filter(|a| own::from_afar(a) && ui.file_here(a).is_none()).collect()
        };
        let mut left = missing(self, all);
        let (all, mut since) = (left.len(), Instant::now());
        let online = || self.engine.borrow().is_some() || self.own.borrow().is_some();
        while !left.is_empty() && online() && self.open_id().as_ref() == Some(&id) {
            // Nothing for this long means that it will not come.
            if since.elapsed() > Duration::from_secs(30) {
                break;
            }
            self.say(&format!("Downloading pictures: {} of {all}", all - left.len()));
            *self.also.borrow_mut() = left.clone();
            self.load_near();
            glib::timeout_future(Duration::from_millis(200)).await;
            let now = missing(self, left.clone());
            if now.len() < left.len() {
                since = Instant::now();
            }
            left = now;
        }
        self.also.borrow_mut().clear();
        self.near_soon();
        left.len()
    }

    /// Forget pictures that are far away, except the last few: people go back,
    /// and undo.
    fn drop_far(&self, wanted: &HashSet<String>) {
        let mut ready = self.textures.borrow_mut();
        let mut spare = self.spare.borrow_mut();
        spare.retain(|s| !wanted.contains(s) && ready.contains_key(s));
        let new: Vec<String> = ready.keys().filter(|s| !wanted.contains(*s) && !spare.contains(s)).cloned().collect();
        spare.extend(new);
        while spare.len() > SPARE {
            ready.remove(&spare.remove(0));
        }
    }

    /// Read a picture away from the interface thread.
    fn decode(self: &Rc<Self>, src: String, path: PathBuf) {
        if !self.waiting.borrow_mut().insert(src.clone()) {
            return; // on its way; one that cannot be read stays here
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let t = gio::spawn_blocking(move || gdk::Texture::from_filename(path)).await;
            let (Ok(Ok(t)), Some(ui)) = (t, weak.upgrade()) else { return };
            ui.waiting.borrow_mut().remove(&src);
            ui.textures.borrow_mut().insert(src, t);
            ui.load_near();
        });
    }

    /// Whether every picture that should be visible is.
    pub(super) fn pictures_ready(&self) -> bool {
        let (top, end) = self.near();
        self.pics.borrow().iter().all(|p| {
            let near = p.at.is_none_or(|(a, b)| b >= top && a <= end);
            !near || p.widget.upgrade().is_none_or(|w| w.paintable().is_some())
        })
    }
}
