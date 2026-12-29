//! All slides of a document as small pictures, with what is written on them.
use super::*;
use opennote_core::{
    deck::{self, Part, Slide},
    ink::PX,
};

const WIDTH: f32 = 210.0;

/// What the overview knows while it is open.
#[derive(Default)]
pub(super) struct Overview {
    parts: Vec<Part>,
    pages: HashMap<String, Rc<(Doc, Vec<Slide>)>>,
    ready: HashMap<usize, gdk::Paintable>,
    /// Places that wait for their page to be read.
    waiting: Vec<(usize, glib::WeakRef<gtk::Picture>)>,
}

/// A small version of a slide, read away from the interface thread.
fn small(path: PathBuf) -> Option<gdk::Texture> {
    // Twice as large as shown, for sharp screens.
    let p = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, WIDTH as i32 * 2, -1, true).ok()?;
    let format = if p.has_alpha() { gdk::MemoryFormat::R8g8b8a8 } else { gdk::MemoryFormat::R8g8b8 };
    Some(gdk::MemoryTexture::new(p.width(), p.height(), format, &p.read_pixel_bytes(), p.rowstride() as usize).into())
}

/// The slide with its writing.
fn compose(t: &gdk::Texture, d: &Doc, s: &Slide) -> Option<gdk::Paintable> {
    let (x, y, w, h) = s.area;
    let z = WIDTH / w;
    let size = gtk::graphene::Rect::new(0.0, 0.0, WIDTH, h * z);
    let snap = gtk::Snapshot::new();
    snap.push_clip(&size);
    snap.append_texture(t, &size);
    let on: Vec<_> = d
        .ink
        .iter()
        .filter(|k| {
            let b = k.bounds();
            b.3 as f32 * PX > y && (b.1 as f32 * PX) < y + h
        })
        .cloned()
        .collect();
    if let Some(n) = InkLayer::draw(&on) {
        snap.scale(z, z);
        snap.translate(&gtk::graphene::Point::new(-x, -y));
        snap.append_node(&n);
    }
    snap.pop();
    snap.to_paintable(Some(&gtk::graphene::Size::new(WIDTH, h * z)))
}

impl Ui {
    pub(super) fn toggle_overview(self: &Rc<Self>) {
        if self.overview.is_visible() {
            return self.close_overview();
        }
        let parts = self.parts();
        let total = parts.last().map_or(0, |p| p.last);
        let here = self.slide_number();
        *self.thumbs.borrow_mut() = Overview { parts: parts.clone(), ..Default::default() };
        let list = gtk::StringList::new(&[]);
        (1..=total).for_each(|n| list.append(&n.to_string()));
        let make = gtk::SignalListItemFactory::new();
        make.connect_setup(|_, i| {
            let Some(i) = i.downcast_ref::<gtk::ListItem>() else { return };
            let p = gtk::Picture::builder()
                .width_request(WIDTH as i32)
                .height_request(120)
                .css_classes(["thumb"])
                .halign(gtk::Align::Center)
                .build();
            let c = gtk::Box::new(gtk::Orientation::Vertical, 4);
            c.append(&p);
            c.append(&gtk::Label::new(None));
            i.set_child(Some(&c));
        });
        make.connect_bind(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_, i| {
                let Some(i) = i.downcast_ref::<gtk::ListItem>() else { return };
                let n = i.position() as usize + 1;
                let Some(c) = i.child() else { return };
                let (Some(p), Some(l)) =
                    (c.first_child().and_downcast::<gtk::Picture>(), c.last_child().and_downcast::<gtk::Label>())
                else {
                    return;
                };
                l.set_text(&n.to_string());
                if n == here {
                    c.add_css_class("here");
                } else {
                    c.remove_css_class("here");
                }
                // Places are reused while scrolling; this says whose turn it is.
                p.set_widget_name(&n.to_string());
                p.set_paintable(None::<&gdk::Paintable>);
                ui.thumb(n, &p);
            }
        ));
        let sel = gtk::SingleSelection::builder().model(&list).autoselect(false).can_unselect(true).build();
        let grid = gtk::GridView::builder()
            .model(&sel)
            .factory(&make)
            .single_click_activate(true)
            .min_columns(1)
            .max_columns(12)
            .build();
        grid.connect_activate(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_, at| {
                ui.close_overview();
                ui.go_to_slide(at as usize + 1);
            }
        ));
        self.overview.set_child(Some(&grid));
        self.overview.set_visible(true);
        grid.grab_focus();
        glib::idle_add_local_once(glib::clone!(
            #[weak]
            grid,
            move || grid.scroll_to(here as u32 - 1, gtk::ListScrollFlags::FOCUS, None)
        ));
        self.read_parts(parts, here);
    }

    pub(super) fn close_overview(&self) {
        if self.overview.is_visible() {
            self.overview.set_visible(false);
            self.overview.set_child(None::<&gtk::Widget>);
            self.thumbs.take();
            self.scroll.grab_focus();
        }
    }

    /// Read the pages of the document, those near `here` first.
    fn read_parts(self: &Rc<Self>, mut parts: Vec<Part>, here: usize) {
        parts.sort_by_key(|p| if p.first <= here && here <= p.last { 0 } else { p.first.abs_diff(here) });
        self.save();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            for p in parts {
                let Some(store) = weak.upgrade().and_then(|u| u.store.borrow().sibling().ok()) else { return };
                let id = p.id.clone();
                let d = gio::spawn_blocking(move || store.page(&id)).await;
                let Some(ui) = weak.upgrade().filter(|u| u.overview.is_visible()) else { return };
                let Ok(Ok(Some(d))) = d else { continue };
                let all = deck::slides(&d);
                ui.thumbs.borrow_mut().pages.insert(p.id, Rc::new((d, all)));
                let waiting = std::mem::take(&mut ui.thumbs.borrow_mut().waiting);
                for (n, pic) in waiting {
                    if let Some(pic) = pic.upgrade() {
                        ui.thumb(n, &pic);
                    }
                }
            }
        });
    }

    fn thumb(self: &Rc<Self>, n: usize, pic: &gtk::Picture) {
        let mine = pic.widget_name() == n.to_string();
        if !mine {
            return;
        }
        let (page, first) = {
            let t = &mut *self.thumbs.borrow_mut();
            if let Some(p) = t.ready.get(&n) {
                return pic.set_paintable(Some(p));
            }
            let Some(part) = t.parts.iter().find(|p| p.first <= n && n <= p.last) else { return };
            match t.pages.get(&part.id) {
                Some(p) => (p.clone(), part.first),
                None => return t.waiting.push((n, pic.downgrade())),
            }
        };
        let Some(s) = page.1.get(n - first) else { return };
        let src = s.src.clone();
        pic.set_height_request((WIDTH * s.area.3 / s.area.2) as i32);
        let draw = {
            let (pic, page) = (pic.downgrade(), page.clone());
            move |ui: &Rc<Ui>, path: &std::path::Path| {
                let (path, weak) = (path.to_path_buf(), Rc::downgrade(ui));
                glib::spawn_future_local(async move {
                    let t = gio::spawn_blocking(move || small(path)).await;
                    let (Ok(Some(t)), Some(ui)) = (t, weak.upgrade()) else { return };
                    let Some(p) = compose(&t, &page.0, &page.1[n - first]) else { return };
                    if ui.overview.is_visible() {
                        ui.thumbs.borrow_mut().ready.insert(n, p.clone());
                    }
                    if let Some(pic) = pic.upgrade().filter(|p| p.widget_name() == n.to_string()) {
                        pic.set_paintable(Some(&p));
                    }
                });
            }
        };
        match self.file_here(&src) {
            Some(p) => draw(self, &p),
            None => self.with_file(&src, draw),
        }
    }

    /// How many small pictures are there; used by the checks.
    pub(super) fn thumbs_ready(&self) -> usize {
        self.thumbs.borrow().ready.len()
    }
}
