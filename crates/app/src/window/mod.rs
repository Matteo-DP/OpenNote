//! The main window. `Ui` owns the widgets and the state; its methods are
//! spread over the submodules by subject.
mod backups;
mod blocks;
mod build;
mod clipboard;
mod colours;
mod commands;
mod custom;
mod dialogs;
mod find;
mod format;
mod history;
mod import;
mod insert;
mod links;
mod lists;
mod look;
mod media;
mod near;
mod notes;
mod overview;
mod own;
mod page;
mod paths;
mod pen;
mod pens;
mod picture;
mod print;
mod reader;
mod replaced;
mod ribbon;
mod saving;
mod select;
mod slides;
mod spelling;
pub mod tests;
mod view;

use crate::{
    Options,
    drawer::{Drawer, Lists},
    editor::{Hooks, Mark, Outline, format::Brush},
    ink::{InkLayer, Pen},
    paper,
    prefs::Prefs,
    zoom::Zoom,
};
use blocks::Part;
use gtk::{gdk, gio, glib, prelude::*};
use opennote_core::{
    demo,
    doc::*,
    draw::Form,
    graph::Client,
    store::{Hit, Node, NodeKind, Store, is_own},
    sync::{self, Cmd, Engine, Event},
};
pub use paths::{client_id, data_dir, tenant};
use paths::{env_dir, private_dir};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone)]
struct TreeRow {
    node: Node,
    depth: i32,
    open: bool,
    /// Style of the colour beside a section.
    tint: String,
    /// It has only replaced pages.
    replaced: bool,
}

#[derive(Clone)]
struct PageRow {
    id: String,
    title: String,
    snippet: String,
    level: u8,
    /// Where it is kept, in a list that mixes the two.
    place: Option<own::Home>,
    /// When it goes, if a newer version took its place.
    until: Option<i64>,
}

/// What the mouse does on the page. A pen always writes.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Tool {
    Text,
    Pen,
    /// Whole strokes.
    Eraser,
    /// Parts of strokes, within this many pixels.
    Rub(u8),
    Lasso,
    Space,
    Shape(Form),
}

/// Words to look for, and the notebook or section to look in.
type Query = (String, String);

struct Open {
    id: String,
    /// What the store and this editor last agreed on.
    prev: Arc<Doc>,
    title: gtk::Text,
    parts: Vec<Part>,
    ink: Option<InkLayer>,
    dirty: bool,
}

pub struct Ui {
    opts: Rc<Options>,
    win: gtk::ApplicationWindow,
    store: RefCell<Store>,
    engine: RefCell<Option<Engine>>,
    /// Keeps our own notebooks the same as on the server.
    own: RefCell<Option<opennote_core::own_sync::OwnEngine>>,
    /// The server said that something is wrong.
    own_trouble: Cell<bool>,
    dir: PathBuf,
    config: PathBuf,
    cache: PathBuf,
    events: async_channel::Sender<Event>,
    find: std::sync::mpsc::Sender<Query>,
    tree: gio::ListStore,
    tree_sel: gtk::SingleSelection,
    pages: gio::ListStore,
    pages_sel: gtk::SingleSelection,
    collapsed: RefCell<HashSet<String>>,
    /// The notebook whose sections are listed.
    notebook: RefCell<String>,
    books: gtk::MenuButton,
    book_name: gtk::Label,
    /// Says where the open notebook is kept.
    book_place: gtk::Box,
    section: RefCell<String>,
    listed: RefCell<HashMap<String, Instant>>,
    search: gtk::SearchEntry,
    scroll: gtk::ScrolledWindow,
    /// Holds the page, at the chosen zoom.
    desk: Zoom,
    notice: gtk::Label,
    /// Shown above a deleted page or an old version.
    past_bar: gtk::Box,
    past_text: gtk::Label,
    templates: gio::Menu,
    /// The page whose versions are listed.
    versions_of: RefCell<String>,
    /// When versions of pages were kept last.
    kept: RefCell<HashMap<String, Instant>>,
    status: gtk::Label,
    page: RefCell<Option<Open>>,
    focus: RefCell<Option<Outline>>,
    tool: Cell<Tool>,
    /// Whether fingers draw too, instead of moving the page.
    touch_draws: Cell<bool>,
    pens: RefCell<Vec<Pen>>,
    /// The pen in use, or used last.
    pen: Cell<usize>,
    pens_box: gtk::Box,
    /// Buttons that open the erasers and the shapes.
    kinds: RefCell<Vec<(&'static str, gtk::MenuButton)>>,
    ruler: Cell<bool>,
    neat: Cell<bool>,
    tabs: gtk::Stack,
    ribbon: gtk::Revealer,
    prefs: Prefs,
    custom: custom::Custom,
    /// Until the message in the corner goes away.
    fade: Rc<RefCell<Option<glib::SourceId>>>,
    drawer: Drawer,
    /// Whether the lists were docked before full page view.
    docked: Cell<bool>,
    full: Cell<bool>,
    history: RefCell<history::History>,
    shown: format::Shown,
    /// The toolbar is about to follow the cursor.
    format_due: Cell<bool>,
    finder: find::FindBar,
    spelling: spelling::Spelling,
    /// Look being copied by the format painter.
    brush: RefCell<Option<Brush>>,
    /// Pictures of the open page, ready to draw.
    textures: RefCell<HashMap<String, gdk::Texture>>,
    /// The pictures on the open page.
    pics: RefCell<Vec<near::Pic>>,
    slides: slides::Slides,
    overview: gtk::ScrolledWindow,
    thumbs: RefCell<overview::Overview>,
    /// Decoded pictures that are not needed now, longest first.
    spare: RefCell<Vec<String>>,
    /// Pictures being decoded.
    waiting: RefCell<HashSet<String>>,
    /// Printing needs them all.
    all_pics: Cell<bool>,
    near_due: Cell<bool>,
    /// Pictures that are being downloaded, most urgent first.
    asked: RefCell<Vec<String>>,
    /// More to download, for printing and the like.
    also: RefCell<Vec<String>>,
    saving: RefCell<Option<saving::Saving>>,
    /// The store as used by the thread that saves.
    saver: RefCell<Option<Arc<std::sync::Mutex<Store>>>>,
    /// What to do with files after their download.
    wanted: RefCell<HashMap<String, Vec<media::Then>>>,
    /// The picture or file that was right-clicked.
    pointed: RefCell<String>,
    backups: backups::Backups,
    player: RefCell<Option<(std::process::Child, gtk::Button)>>,
    recording: RefCell<Option<media::Recording>>,
    timer: RefCell<Option<glib::SourceId>>,
    /// Set while the lists change under program control.
    quiet: Cell<bool>,
}

/// Open the main window. Sample data and `--bulk` use a store of their own.
pub fn open(app: &gtk::Application, opts: Rc<Options>) -> opennote_core::Result<Rc<Ui>> {
    let demo = opts.demo || opts.bulk > 0;
    let tmp = std::env::temp_dir().join(format!("opennote-demo-{}", std::process::id()));
    let (dir, config, cache) = if demo {
        (tmp.clone(), tmp.clone(), tmp.join("cache"))
    } else {
        (data_dir(), env_dir("XDG_CONFIG_HOME", ".config"), env_dir("XDG_CACHE_HOME", ".cache").join("resources"))
    };
    for d in [&dir, &config, &cache] {
        private_dir(d)?;
    }
    // A backup to put back, before anything opens the notes.
    if !demo && let Err(e) = opennote_core::backup::finish(&dir, &config) {
        eprintln!("opennote: the backup was not restored: {e}");
        if !dir.join("notes.db").exists() {
            return Err(e); // it goes on at the next start; do not begin with empty notes
        }
    }
    let mut store = Store::open(&dir.join("notes.db"))?;
    if opts.bulk > 0 {
        demo::bulk(&mut store, opts.bulk)?;
    } else if demo {
        demo::seed(&mut store)?;
    }
    // Files that no page needs. Now, because no step to undo needs them yet.
    let sweeper = store.sibling()?;
    std::thread::spawn(move || {
        if let Err(e) = sweeper.sweep_files(Duration::from_secs(3600)) {
            eprintln!("opennote: unused files were not removed: {e}");
        }
    });

    let css = gtk::CssProvider::new();
    css.load_from_string(include_str!("../style.css"));
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().unwrap(),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let (events, rx) = async_channel::unbounded::<Event>();
    let (hits_tx, hits_rx) = async_channel::unbounded::<(Query, Vec<Hit>)>();
    let (find, find_rx) = std::sync::mpsc::channel::<Query>();
    let finder = store.sibling()?;
    std::thread::spawn(move || {
        while let Ok(mut q) = find_rx.recv() {
            while let Ok(newer) = find_rx.try_recv() {
                q = newer;
            }
            let hits = finder.search(&q.0, &q.1, 200).unwrap_or_default();
            if hits_tx.send_blocking((q, hits)).is_err() {
                return;
            }
        }
    });

    let single =
        |s: &gio::ListStore| gtk::SingleSelection::builder().model(s).autoselect(false).can_unselect(true).build();
    let (tree, pages) = (gio::ListStore::new::<glib::BoxedAnyObject>(), gio::ListStore::new::<glib::BoxedAnyObject>());
    let prefs = Prefs::open(config.join("preferences"));
    paper::set_light(prefs.is("light-paper"));
    if let Some(s) = gtk::Settings::default() {
        s.set_gtk_interface_color_scheme(gtk::InterfaceColorScheme::Dark);
    }
    let book_name = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
    let book_place = own::sign();
    let book_title = gtk::Box::builder().spacing(6).build();
    book_title.append(&book_name);
    book_title.append(&book_place);
    let ui = Rc::new(Ui {
        win: gtk::ApplicationWindow::builder()
            .application(app)
            .title("OpenNote")
            .default_width(1240)
            .default_height(800)
            .build(),
        store: RefCell::new(store),
        engine: RefCell::default(),
        own: RefCell::default(),
        own_trouble: Cell::new(false),
        dir,
        cache,
        events,
        find,
        tree_sel: single(&tree),
        tree,
        pages_sel: single(&pages),
        pages,
        collapsed: RefCell::default(),
        notebook: RefCell::default(),
        books: gtk::MenuButton::builder()
            .child(&book_title)
            .always_show_arrow(true)
            .tooltip_text("Switch notebook")
            .css_classes(["books", "flat"])
            .build(),
        book_name,
        book_place,
        section: RefCell::default(),
        listed: RefCell::default(),
        search: gtk::SearchEntry::builder().placeholder_text("Search all notes").build(),
        scroll: gtk::ScrolledWindow::builder().hexpand(true).vexpand(true).css_classes(["canvas"]).build(),
        desk: Zoom::new(),
        notice: gtk::Label::builder().visible(false).wrap(true).xalign(0.0).css_classes(["notice"]).build(),
        past_bar: gtk::Box::builder().visible(false).spacing(12).css_classes(["notice"]).build(),
        past_text: gtk::Label::builder().wrap(true).xalign(0.0).build(),
        templates: gio::Menu::new(),
        versions_of: RefCell::default(),
        kept: RefCell::default(),
        status: gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["status"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::End)
            .can_target(false)
            .visible(false)
            .build(),
        page: RefCell::default(),
        focus: RefCell::default(),
        tool: Cell::new(Tool::Text),
        kinds: RefCell::default(),
        ruler: Cell::new(false),
        neat: Cell::new(false),
        touch_draws: Cell::new(false),
        pens: RefCell::new(pens::read_pens(&std::fs::read_to_string(config.join("pens")).unwrap_or_default())),
        pen: Cell::new(0),
        config,
        pens_box: gtk::Box::new(gtk::Orientation::Horizontal, 0),
        tabs: gtk::Stack::new(),
        ribbon: gtk::Revealer::builder().transition_duration(150).build(),
        prefs,
        custom: custom::Custom::new(),
        fade: Rc::default(),
        drawer: Drawer::new(),
        docked: Cell::new(true),
        full: Cell::new(false),
        history: RefCell::default(),
        shown: format::Shown::new(),
        format_due: Cell::default(),
        brush: RefCell::default(),
        finder: find::FindBar::new(),
        spelling: Default::default(),
        textures: RefCell::default(),
        pics: RefCell::default(),
        slides: slides::Slides::new(),
        overview: gtk::ScrolledWindow::builder().css_classes(["overview"]).visible(false).build(),
        thumbs: RefCell::default(),
        spare: RefCell::default(),
        waiting: RefCell::default(),
        all_pics: Cell::new(false),
        near_due: Cell::new(false),
        asked: RefCell::default(),
        also: RefCell::default(),
        saving: RefCell::default(),
        saver: RefCell::default(),
        wanted: RefCell::default(),
        pointed: RefCell::default(),
        backups: Default::default(),
        player: RefCell::default(),
        recording: RefCell::default(),
        timer: RefCell::default(),
        quiet: Cell::new(false),
        opts,
    });
    ui.build(app);
    ui.zoom_input();
    if let Some(t) = &ui.opts.tab {
        ui.tabs.set_visible_child_name(t);
    }
    ui.load_tree();
    if !ui.reopen() {
        ui.first_section();
    }

    glib::spawn_future_local(glib::clone!(
        #[weak]
        ui,
        async move {
            while let Ok(e) = rx.recv().await {
                ui.event(e);
            }
        }
    ));
    glib::spawn_future_local(glib::clone!(
        #[weak]
        ui,
        async move {
            while let Ok((q, hits)) = hits_rx.recv().await {
                if ui.query() == q {
                    ui.show_hits(hits);
                }
            }
        }
    ));

    ui.show_format_now();
    if demo {
        ui.status.set_text("Sample notebook. Nothing is sent anywhere");
    } else if let Some(id) = client_id() {
        ui.start_engine(&id);
    } else {
        ui.no_account();
    }
    if !demo {
        ui.start_own();
        ui.start_backups();
        ui.tell_restored();
    }

    if ui.prefs.get("dictionary").is_some() {
        ui.start_spelling();
    }

    ui.win.connect_close_request(glib::clone!(
        #[strong]
        ui,
        move |_| {
            ui.leave_sound();
            ui.save();
            ui.remember_place();
            if ui.opts.demo || ui.opts.bulk > 0 {
                let _ = std::fs::remove_dir_all(&ui.dir);
            }
            glib::Propagation::Proceed
        }
    ));
    // Leaving full screen another way, such as through the window manager.
    ui.win.connect_fullscreened_notify(glib::clone!(
        #[weak]
        ui,
        move |w| {
            if !w.is_fullscreen() && ui.full.get() {
                ui.toggle_full_page();
            }
        }
    ));
    if ui.opts.timing || ui.opts.screenshot.is_some() {
        ui.measure();
    }
    ui.win.present();
    Ok(ui)
}

impl Ui {
    fn start_engine(&self, client_id: &str) {
        let tx = self.events.clone();
        let notify = Arc::new(move |e| drop(tx.send_blocking(e)));
        let client = Client::new(client_id, &tenant(), self.dir.clone());
        match Engine::start(client, &self.store.borrow(), self.cache.clone(), notify) {
            Ok(e) => {
                *self.engine.borrow_mut() = Some(e);
                self.apply_replaced();
            }
            Err(e) => self.status.set_text(&e.to_string()),
        }
    }

    /// There may still be notebooks of our own.
    fn no_account(&self) {
        if self.store.borrow().nodes().is_ok_and(|n| n.is_empty()) {
            self.welcome("Make a notebook from the menu above the sections, or connect a Microsoft account to see those in OneNote.");
        }
    }

    fn send(&self, c: Cmd) {
        let ours = |a: &String| a.starts_with(LOCAL_FILE);
        // Files of our own pages come from our own server.
        let c = match (c, &*self.own.borrow()) {
            (Cmd::Resource(a), own) if ours(&a) => return own.iter().for_each(|o| o.file(a.clone())),
            (Cmd::Pictures(v), own) => {
                let (here, there): (Vec<_>, Vec<_>) = v.into_iter().partition(ours);
                own.iter().for_each(|o| o.pictures(here.clone()));
                Cmd::Pictures(there)
            }
            (Cmd::Open(id) | Cmd::Section(id), _) if is_own(&id) => return,
            (c @ (Cmd::Push | Cmd::Refresh), Some(own)) => {
                own.push();
                c
            }
            (c, _) => c,
        };
        if let Some(e) = &*self.engine.borrow() {
            e.send(c);
        }
    }

    fn event(self: &Rc<Self>, e: Event) {
        match e {
            Event::Tree => {
                self.load_tree();
                self.leave_what_is_gone();
                if self.section.borrow().is_empty() {
                    self.first_section();
                }
            }
            Event::Pages(s) => {
                if *self.section.borrow() == s && self.search.text().is_empty() {
                    self.load_pages();
                }
            }
            Event::Page(id) => {
                self.slides.ahead.borrow_mut().retain(|a| a.0 != id);
                let open = self.open_id().as_ref() == Some(&id);
                if open && (self.unsaved() || self.ink().is_some_and(|i| i.busy())) {
                    // Do not swap the page out from under the pen.
                    glib::timeout_add_local_once(
                        Duration::from_millis(if is_own(&id) { 80 } else { 700 }),
                        glib::clone!(
                            #[weak(rename_to = ui)]
                            self,
                            move || ui.event(Event::Page(id))
                        ),
                    );
                    return;
                }
                if open {
                    self.reload();
                }
                let title = self.store.borrow().title(&id);
                if let Ok(Some(t)) = title {
                    self.retitle(&id, &t);
                }
            }
            Event::Made(n) => self.made(&n),
            Event::Moved(old, new) => self.node_moved(&old, &new),
            Event::Renamed(old, new) => {
                self.slides.ahead.borrow_mut().retain(|a| a.0 != old);
                self.carry_look(&old, &new);
                if self.prefs.get("note:last").as_ref() == Some(&old) {
                    self.prefs.set("note:last", &new);
                }
                if let Some(p) = self.page.borrow_mut().as_mut().filter(|p| p.id == old) {
                    p.id = new;
                }
                self.save();
                if self.search.text().is_empty() {
                    self.load_pages();
                }
            }
            Event::Resource { url, path } => self.resource_ready(&url, path),
            Event::Status(s) => self.status.set_text(&s),
            Event::Server(s) => self.server_says(&s),
            Event::Copied(i) => self.copied(&i),
            Event::SignedOut => {
                self.status.set_text("Signed out. Connect your account from the menu");
            }
            Event::Browse(url) => {
                gtk::UriLauncher::new(&url).launch(Some(&self.win), gio::Cancellable::NONE, |_| {});
                self.status.set_text("Finish signing in from your browser");
            }
        }
    }

    /// Report startup time, and take the screenshot if asked.
    fn measure(self: &Rc<Self>) {
        let frames = Cell::new(0usize);
        self.win.add_tick_callback(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move |w, _| {
                frames.set(frames.get() + 1);
                if frames.get() == 2 && ui.opts.timing {
                    println!("first frame after {:.1?}", ui.opts.started.elapsed());
                }
                // One action per frame, once the window is up.
                if let Some(a) = frames.get().checked_sub(5).and_then(|n| ui.opts.actions.get(n))
                    && let Ok((name, target)) = gio::Action::parse_detailed_name(a)
                {
                    gio::prelude::ActionGroupExt::activate_action(&ui.win, &name, target.as_ref());
                }
                if frames.get() < 30 + ui.opts.actions.len() {
                    w.queue_draw();
                    return glib::ControlFlow::Continue;
                }
                if let Some(path) = &ui.opts.screenshot {
                    // A dialog, if one is open, or else this window.
                    let all =
                        gtk::Window::list_toplevels().into_iter().filter_map(|t| t.downcast::<gtk::Window>().ok());
                    let top = all.filter(|t| t.is_mapped() && t != &ui.win).last();
                    let w = top.as_ref().map_or(w.upcast_ref::<gtk::Widget>(), |t| t.upcast_ref());
                    let p = gtk::WidgetPaintable::new(Some(w));
                    let s = gtk::Snapshot::new();
                    p.snapshot(&s, w.width() as f64, w.height() as f64);
                    if let (Some(n), Some(r)) = (s.to_node(), w.native().and_then(|n| n.renderer())) {
                        let _ = r.render_texture(n, None).save_to_png(path);
                    }
                    ui.win.close();
                }
                glib::ControlFlow::Break
            }
        ));
    }
}
