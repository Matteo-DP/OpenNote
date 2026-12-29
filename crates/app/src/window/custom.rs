//! What the window shows, how large, and which parts hide by themselves. Every
//! choice applies at once, and is kept on this computer only when it differs
//! from the default.
use super::*;
use crate::sheet::LINES;

/// A number to choose.
pub(super) struct Size {
    pub key: &'static str,
    label: &'static str,
    unit: &'static str,
    min: i32,
    max: i32,
    step: i32,
    pub normal: i32,
}

const fn size(
    key: &'static str,
    label: &'static str,
    unit: &'static str,
    (min, max, step): (i32, i32, i32),
    normal: i32,
) -> Size {
    Size { key, label, unit, min, max, step, normal }
}

#[rustfmt::skip]
pub(super) const SIZES: &[Size] = &[
    size("text", "Text of tools and menus", "pt", (7, 18, 1), 10),
    size("list-text", "Text of the lists", "pt", (7, 20, 1), 10),
    size("icons", "Icons", "px", (14, 40, 2), 20),
    size("tool-space", "Space around tools", "px", (0, 14, 1), 3),
    size("row-space", "Space around list rows", "px", (0, 16, 1), 5),
    size("bar", "Height of the title bar", "px", (28, 64, 2), 32),
    size("pens", "Pens in the toolbox", "%", (80, 200, 10), 100),
    size("lists", "Width of the lists", "px", (crate::drawer::MIN_WIDTH, crate::drawer::MAX_WIDTH, 10), 360),
    size("sections", "Width of the sections", "px", (130, 400, 10), 170),
    size("zoom", "Zoom of the page at the start", "%", (25, 400, 10), 100),
    size("slide", "Length of sliding", "ms", (50, 800, 10), 220),
    size("message", "Messages stay for", "s", (1, 20, 1), 4),
];

/// Several sizes at once. What is not named goes back to normal.
const PRESETS: &[(&str, &[(&str, i32)])] = &[
    ("Small", &[("text", 9), ("list-text", 9), ("icons", 16), ("tool-space", 2), ("row-space", 2), ("bar", 28)]),
    ("Normal", &[]),
    (
        "Large",
        &[
            ("text", 12),
            ("list-text", 12),
            ("icons", 26),
            ("tool-space", 5),
            ("row-space", 8),
            ("bar", 40),
            ("pens", 130),
        ],
    ),
    (
        "Touch",
        &[
            ("text", 12),
            ("list-text", 13),
            ("icons", 28),
            ("tool-space", 9),
            ("row-space", 13),
            ("bar", 48),
            ("pens", 150),
        ],
    ),
];
/// Sizes a preset leaves alone: they are not about how large things look.
const OWN: [&str; 5] = ["lists", "sections", "zoom", "slide", "message"];

/// Name, words, explanation, and the default.
pub(super) const SWITCHES: &[(&str, &str, &str, bool)] = &[
    ("animations", "Animations", "Off: everything appears at once", true),
    (
        "auto-tools",
        "Hide the tools when not in use",
        "They come out over the page while the pointer is at the top of the window",
        false,
    ),
    ("bare-full", "Hide the tools in full page", "Move to the top of the screen to bring them out", false),
    ("auto-lists", "Hide the lists when not in use", "The same as F9", false),
    ("edge", "Bring hidden lists out at the left edge", "Off: only with F9 or a search", true),
    ("auto-scroll", "Hide scroll bars when not in use", "Off: always visible beside what they scroll", true),
];

/// Everything that can be hidden.
#[rustfmt::skip]
pub(super) const PARTS: &[(&str, &[(&str, &str)])] = &[
    ("Title bar", &[
        ("tab:Home", "Home tab"), ("tab:Insert", "Insert tab"), ("tab:Draw", "Draw tab"), ("tab:View", "View tab"),
        ("panel", "Lists button"), ("undo", "Undo"), ("redo", "Redo"), ("full", "Full page"),
        ("window-buttons", "Window buttons"),
    ]),
    ("Lists and page", &[
        ("notebooks", "Notebook switcher"), ("search", "Search box"), ("scope", "Where to search"),
        ("sections", "Sections"), ("pages", "Pages"), ("add-section", "New section"), ("add-page", "New page"),
        ("sort", "Order of the pages"), ("tints", "Section colours"), ("date", "Date under the title"),
        ("scroll-bars", "Scroll bars of the page"), ("page-bar", "Page numbers of a PDF"),
    ]),
    ("Home", &[
        ("font", "Font"), ("size", "Size"), ("bold", "Bold"), ("italic", "Italic"), ("underline", "Underline"),
        ("strike", "Strikethrough"), ("sub", "Subscript"), ("sup", "Superscript"), ("highlight", "Highlight"),
        ("text-colour", "Text colour"), ("clear", "Clear formatting"), ("paint", "Copy the look"),
        ("bullets", "Bulleted list"), ("numbers", "Numbered list"), ("outdent", "Less indent"),
        ("indent", "More indent"), ("align", "Alignment"), ("look", "Paragraph style"), ("todo", "To do"),
        ("tags", "Tags"), ("edit", "Edit"),
    ]),
    ("Insert", &[
        ("page", "Page"), ("table", "Table"), ("edit-table", "Edit table"), ("picture", "Picture"),
        ("file", "File"), ("pdf", "PDF"), ("link", "Link"), ("clock", "Date"), ("symbols", "Symbols"),
        ("record", "Record"), ("video", "Video"),
    ]),
    ("Draw", &[
        ("text", "Text"), ("lasso", "Lasso"), ("eraser", "Eraser"), ("erasers", "More erasers"), ("pens", "Pens"),
        ("shapes", "Shapes"), ("neat", "Neat shapes"), ("ruler", "Straight lines"), ("space", "Insert space"),
        ("selection", "Selection"), ("replay", "Replay"), ("touch", "Draw with touch"),
    ]),
    ("View", &[
        ("zoom", "Zoom"), ("fit", "Fit width"), ("spelling", "Spelling"), ("dark", "Dark page"),
        ("lines", "Lines"), ("paper", "Paper"), ("slides", "Slides"), ("reader", "Reader"),
    ]),
    ("Beside the tools", &[("up", "Arrow that hides the toolbar")]),
];

const TABS: [&str; 4] = ["Home", "Insert", "Draw", "View"];

fn label_of(id: &str) -> Option<&'static str> {
    PARTS.iter().flat_map(|p| p.1).find(|p| p.0 == id).map(|p| p.1)
}

/// Lines between groups of tools, only where there are tools on both sides.
fn tidy(strip: &gtk::Box) {
    let (mut seen, mut line) = (false, None::<gtk::Widget>);
    let mut next = strip.first_child();
    while let Some(w) = next {
        next = w.next_sibling();
        if w.is::<gtk::Popover>() {
            continue;
        }
        if w.is::<gtk::Separator>() {
            w.set_visible(false);
            line = seen.then_some(w);
        } else if w.get_visible() {
            seen = true;
            if let Some(l) = line.take() {
                l.set_visible(true);
            }
        }
    }
}

/// Words and an explanation, with something to choose beside them.
pub(super) fn choice_row(label: &str, detail: &str, w: &impl IsA<gtk::Widget>) -> gtk::Box {
    let words = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).build();
    words.set_valign(gtk::Align::Center);
    words.append(&gtk::Label::builder().label(label).xalign(0.0).build());
    if !detail.is_empty() {
        words.append(&gtk::Label::builder().label(detail).wrap(true).xalign(0.0).css_classes(["snippet"]).build());
    }
    let row = gtk::Box::builder().spacing(12).build();
    row.append(&words);
    row.append(w);
    row
}

/// Whether a menu is open somewhere in `w`.
fn popped(w: &gtk::Widget) -> bool {
    let mut next = w.first_child();
    while let Some(c) = next {
        if (c.is::<gtk::Popover>() && c.is_visible()) || popped(&c) {
            return true;
        }
        next = c.next_sibling();
    }
    false
}

/// Parts of the window that can be adjusted.
pub(super) struct Custom {
    skin: gtk::CssProvider,
    /// What it holds.
    css: RefCell<String>,
    parts: RefCell<Vec<(&'static str, gtk::Widget)>>,
    strips: RefCell<Vec<gtk::Box>>,
    /// The page and lists, with the tools over them when those hide.
    pub deck: gtk::Overlay,
    /// Sections and pages.
    pub columns: gtk::Paned,
    /// Whether the tools float, and go away by themselves.
    pub floating: Cell<bool>,
    /// The tools are about to come out (or go away).
    wait: RefCell<Option<(bool, glib::SourceId)>>,
    dialog: glib::WeakRef<gtk::Window>,
}

impl Custom {
    pub fn new() -> Custom {
        Custom {
            skin: gtk::CssProvider::new(),
            css: RefCell::default(),
            parts: RefCell::default(),
            strips: RefCell::default(),
            deck: gtk::Overlay::new(),
            columns: gtk::Paned::new(gtk::Orientation::Horizontal),
            floating: Cell::new(false),
            wait: RefCell::default(),
            dialog: glib::WeakRef::new(),
        }
    }
}

impl Ui {
    // ---- choices ----

    pub(super) fn size(&self, key: &str) -> i32 {
        let s = SIZES.iter().find(|s| s.key == key).expect("a size in the table");
        let v = self.prefs.get(&format!("ui:{key}")).and_then(|v| v.parse().ok());
        v.unwrap_or(s.normal).clamp(s.min, s.max)
    }

    fn keep_size(&self, key: &str, v: i32) {
        let normal = SIZES.iter().any(|s| s.key == key && s.normal == v);
        self.prefs.set(&format!("ui:{key}"), &if normal { String::new() } else { v.to_string() });
    }

    pub(super) fn set_size(self: &Rc<Self>, key: &str, v: i32) {
        self.keep_size(key, v);
        self.apply_size(key);
    }

    fn apply_size(self: &Rc<Self>, key: &str) {
        let v = self.size(key);
        match key {
            "lists" => self.drawer.set_width(v),
            "sections" => self.custom.columns.set_position(v),
            "pens" => self.show_pens(),
            // Slides are fitted; this is for the pages after them.
            "zoom" if self.in_slides() => self.slides.flat.set(v as f32 / 100.0),
            "zoom" => self.zoom_to(v as f32 / 100.0),
            "slide" => {
                self.drawer.set_slide(v);
                self.ribbon.set_transition_duration(v as u32 * 2 / 3);
            }
            "message" => {} // read when a message shows
            _ => self.restyle(),
        }
    }

    pub(super) fn is_on(&self, key: &str) -> bool {
        let normal = SWITCHES.iter().find(|s| s.0 == key).expect("a switch in the table").3;
        self.prefs.get(&format!("ui:{key}")).map_or(normal, |v| v == "1")
    }

    pub(super) fn switch(self: &Rc<Self>, key: &str, on: bool) {
        let normal = SWITCHES.iter().any(|s| s.0 == key && s.3 == on);
        let v = if normal { "" } else { ["0", "1"][on as usize] };
        self.prefs.set(&format!("ui:{key}"), v);
        self.apply_switch(key);
    }

    fn apply_switch(self: &Rc<Self>, key: &str) {
        let on = self.is_on(key);
        // On means what the desktop is set to, which may still be off.
        let system = |name: &str| {
            let s = self.win.settings();
            if on { s.reset_property(name) } else { s.set_property(name, false) }
        };
        match key {
            "animations" => system("gtk-enable-animations"),
            "auto-scroll" => system("gtk-overlay-scrolling"),
            "auto-tools" | "bare-full" => self.place_ribbon(),
            "edge" => self.drawer.set_edge(on),
            "auto-lists" if self.full.get() => self.docked.set(!on),
            "auto-lists" => self.dock_lists(!on),
            _ => {}
        }
    }

    pub(super) fn is_hidden(&self, id: &str) -> bool {
        self.prefs.is(&format!("hide:{id}"))
    }

    pub(super) fn hide(&self, id: &str, on: bool) {
        self.prefs.set(&format!("hide:{id}"), if on { "1" } else { "" });
        self.dress();
    }

    // ---- the window ----

    /// Name a part of the window, so that it can be hidden.
    pub(super) fn part(&self, id: &'static str, w: &impl IsA<gtk::Widget>) {
        debug_assert!(label_of(id).is_some(), "{id} is not in the table");
        w.set_visible(!self.is_hidden(id));
        self.custom.parts.borrow_mut().push((id, w.clone().upcast()));
    }

    /// Add a tool to a row of tools.
    pub(super) fn put(&self, strip: &gtk::Box, id: &'static str, w: &impl IsA<gtk::Widget>) {
        strip.append(w);
        self.part(id, w);
    }

    /// A row of tools is complete.
    pub(super) fn finish_strip(self: &Rc<Self>, strip: &gtk::Box) {
        tidy(strip);
        self.custom.strips.borrow_mut().push(strip.clone());
        let ask = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        ask.connect_pressed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            strip,
            move |g, _, x, y| {
                g.set_state(gtk::EventSequenceState::Claimed);
                ribbon::menu_at(&strip, &ui.tool_menu(&strip, x, y), x, y);
            }
        ));
        strip.add_controller(ask);
    }

    fn tool_menu(&self, strip: &gtk::Box, x: f64, y: f64) -> gio::Menu {
        let m = gio::Menu::new();
        let mut at = strip.pick(x, y, gtk::PickFlags::INSENSITIVE);
        while let Some(w) = at.filter(|w| w != strip.upcast_ref::<gtk::Widget>()) {
            if let Some((id, _)) = self.custom.parts.borrow().iter().find(|p| p.1 == w) {
                let i = gio::MenuItem::new(Some(&format!("Hide “{}”", label_of(id).unwrap_or(id))), None);
                i.set_action_and_target_value(Some("win.hide"), Some(&id.to_variant()));
                m.append_item(&i);
            }
            at = w.parent();
        }
        m.append(Some("Customise…"), Some("win.customise"));
        m
    }

    /// Show and hide the parts of the window as chosen.
    pub(super) fn dress(&self) {
        for (id, w) in self.custom.parts.borrow().iter() {
            w.set_visible(!self.is_hidden(id));
        }
        self.custom.strips.borrow().iter().for_each(tidy);
        self.show_search();
        self.show_page_bar();
        let open = self.tabs.visible_child_name().unwrap_or_default();
        let mut left = TABS.iter().filter(|t| !self.is_hidden(&format!("tab:{t}")));
        let first = left.clone().next();
        if let Some(t) = first.filter(|_| !left.any(|t| *t == open)) {
            self.tabs.set_visible_child_name(t);
        }
        self.ribbon.set_visible(first.is_some());
        let bars = if self.is_hidden("scroll-bars") { gtk::PolicyType::External } else { gtk::PolicyType::Automatic };
        self.scroll.set_policy(bars, bars);
        if let Some(h) = self.win.titlebar().and_downcast::<gtk::HeaderBar>() {
            h.set_show_title_buttons(!self.is_hidden("window-buttons"));
        }
        self.restyle();
    }

    /// The search box and its results show while they are in use, even when
    /// they are otherwise hidden.
    pub(super) fn show_search(&self) {
        let used = !self.search.text().is_empty();
        let typing = self.search.focus_child().is_some();
        self.search.set_visible(used || typing || !self.is_hidden("search"));
        if let Some(pages) = self.custom.columns.end_child() {
            pages.set_visible(used || !self.is_hidden("pages"));
        }
    }

    /// Sizes and colours, as variables of the style sheet.
    pub(super) fn restyle(&self) {
        let n = |k: &str| self.size(k);
        let mut css = self.colour_css();
        css += &format!(
            ":root {{ --text: {}pt; --list-text: {}pt; --icon: {}px; --tool-space: {}px; --row-space: {}px; --bar: {}px; }}\n",
            n("text"),
            n("list-text"),
            n("icons"),
            n("tool-space"),
            n("row-space"),
            n("bar"),
        );
        if self.is_hidden("tints") {
            css += ".section { border-left-color: transparent; }\n";
        }
        if self.is_hidden("date") {
            css += ".date { opacity: 0; }\n";
        }
        // Styling the window again takes time, also when nothing differs.
        if ["ui:", "hide:"].iter().all(|p| self.prefs.names(p).is_empty()) {
            css.clear();
        }
        if *self.custom.css.borrow() != css {
            self.custom.skin.load_from_string(&css);
            self.custom.css.replace(css);
        }
    }

    // ---- tools that hide by themselves ----

    /// Above the page, or floating over it while in use.
    pub(super) fn place_ribbon(&self) {
        let c = &self.custom;
        let float = self.is_on("auto-tools") || (self.full.get() && self.is_on("bare-full"));
        if c.floating.replace(float) == float {
            return;
        }
        if let Some((_, t)) = c.wait.take() {
            t.remove();
        }
        let Some(all) = c.deck.parent().and_downcast::<gtk::Box>() else { return };
        if float {
            all.remove(&self.ribbon);
            self.ribbon.set_valign(gtk::Align::Start);
            self.ribbon.add_css_class("floating");
            self.ribbon.set_reveal_child(false);
            c.deck.add_overlay(&self.ribbon);
        } else {
            c.deck.remove_overlay(&self.ribbon);
            self.ribbon.set_valign(gtk::Align::Fill);
            self.ribbon.remove_css_class("floating");
            self.ribbon.set_reveal_child(!self.prefs.is("ribbon-hidden"));
            all.prepend(&self.ribbon);
        }
    }

    /// The pointer came near floating tools, or left them.
    pub(super) fn near_tools(self: &Rc<Self>, near: bool) {
        let c = &self.custom;
        if !c.floating.get() || c.wait.borrow().as_ref().is_some_and(|w| w.0 == near) {
            return;
        }
        if let Some((_, t)) = c.wait.take() {
            t.remove();
        }
        if self.ribbon.reveals_child() == near {
            return;
        }
        // Short pauses, so passing by does not make the tools flicker.
        let ms = if near { 120 } else { 400 };
        let tick = glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                let menu = || popped(ui.ribbon.upcast_ref()) || ui.win.titlebar().is_some_and(|t| popped(&t));
                if !near && menu() {
                    return glib::ControlFlow::Continue;
                }
                ui.custom.wait.take();
                // Never over a page that is being written on.
                if !(near && ui.is_writing()) {
                    ui.ribbon.set_reveal_child(near);
                }
                glib::ControlFlow::Break
            }
        );
        *c.wait.borrow_mut() = Some((near, glib::timeout_add_local(Duration::from_millis(ms), tick)));
    }

    /// The pointer is `y` below the top of the page.
    pub(super) fn tools_pointer(self: &Rc<Self>, y: f64, pressed: bool) {
        let out = self.ribbon.reveals_child();
        let reach = if out { self.ribbon.height() as f64 } else { 3.0 };
        self.near_tools(if pressed { out } else { y <= reach });
    }

    pub(super) fn is_writing(&self) -> bool {
        self.page.borrow().as_ref().and_then(|p| p.ink.as_ref()).is_some_and(|i| i.busy())
    }

    // ---- start ----

    /// Actions and saved choices, once the window is built.
    pub(super) fn start_custom(self: &Rc<Self>) {
        gtk::style_context_add_provider_for_display(
            &gdk::Display::default().unwrap(),
            &self.custom.skin,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        let moved = glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |c: &gtk::EventControllerMotion, _: f64, y: f64| {
                let buttons = gdk::ModifierType::BUTTON1_MASK | gdk::ModifierType::BUTTON3_MASK;
                ui.tools_pointer(y, c.current_event_state().intersects(buttons));
            }
        );
        motion.connect_enter(moved.clone());
        motion.connect_motion(moved);
        motion.connect_leave(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_| ui.near_tools(false)
        ));
        self.custom.deck.add_controller(motion);
        // Fingers do not hover: a touch on the page puts the tools away.
        let press = gtk::GestureClick::builder().button(0).propagation_phase(gtk::PropagationPhase::Capture).build();
        press.connect_pressed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_, _, _, _| {
                if ui.custom.floating.get() {
                    ui.ribbon.set_reveal_child(false);
                }
            }
        ));
        self.drawer.add_controller(press);
        if let Some(h) = self.win.titlebar() {
            let motion = gtk::EventControllerMotion::new();
            motion.connect_enter(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |_, _, _| ui.near_tools(true)
            ));
            motion.connect_leave(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |_| ui.near_tools(false)
            ));
            h.add_controller(motion);
        }

        // Once only for new pages.
        if let Some(l) = self.prefs.get("new-lines") {
            self.prefs.set("ui:lines", &l);
            self.prefs.set("new-lines", "");
        }
        self.show_lines();

        let act = |name: &str, f: fn(&Rc<Ui>, &str)| {
            let a = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            a.connect_activate(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |_, v| {
                    f(&ui, v.and_then(|v| v.str()).unwrap_or_default());
                    ui.refill_custom();
                }
            ));
            self.win.add_action(&a);
        };
        act("hide", |u, id| {
            if label_of(id).is_some() {
                u.hide(id, true);
                u.say("Hidden. File › Customise brings it back");
            }
        });
        act("switch", |u, key| {
            if SWITCHES.iter().any(|s| s.0 == key) {
                u.switch(key, !u.is_on(key));
            }
        });
        act("sizes", Ui::use_preset);
        act("scheme", |u, name| u.use_scheme(name));
        let a = gio::SimpleAction::new("customise", None);
        a.connect_activate(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_, _| ui.customise("sizes")
        ));
        self.win.add_action(&a);
        let a = gio::SimpleAction::new("colours", None);
        a.connect_activate(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_, _| ui.customise("colours")
        ));
        self.win.add_action(&a);

        // Only what was changed; the rest is already as it should be.
        let changed = |key: &str| self.prefs.get(&format!("ui:{key}")).is_some();
        SIZES.iter().filter(|s| changed(s.key)).for_each(|s| self.apply_size(s.key));
        SWITCHES.iter().filter(|s| changed(s.0)).for_each(|s| self.apply_switch(s.0));
        self.dress();
        self.show_colours();
    }

    /// Remember widths that were changed with the mouse.
    pub(super) fn keep_widths(&self) {
        self.keep_size("lists", self.drawer.width());
        self.keep_size("sections", self.custom.columns.position());
    }

    pub(super) fn use_preset(self: &Rc<Self>, name: &str) {
        let Some((_, sizes)) = PRESETS.iter().find(|p| p.0 == name) else { return };
        for s in SIZES.iter().filter(|s| !OWN.contains(&s.key)) {
            self.keep_size(s.key, sizes.iter().find(|p| p.0 == s.key).map_or(s.normal, |p| p.1));
        }
        self.restyle();
        self.show_pens();
    }

    /// Everything as it was when OpenNote was new.
    pub(super) fn reset_custom(self: &Rc<Self>) {
        self.prefs.clear("ui:");
        self.prefs.clear("hide:");
        SIZES.iter().for_each(|s| self.apply_size(s.key));
        SWITCHES.iter().for_each(|s| self.apply_switch(s.0));
        self.show_lines();
        self.dress();
        self.show_colours();
    }

    // ---- the dialog ----

    /// Not modal, so that the window can be tried while choosing.
    pub(super) fn customise(self: &Rc<Self>, page: &str) {
        if let Some(w) = self.custom.dialog.upgrade() {
            self.fill_custom(&w, page);
            return w.present();
        }
        self.keep_widths();
        let w = gtk::Window::builder()
            .title("Customise")
            .transient_for(&self.win)
            .destroy_with_parent(true)
            .default_width(520)
            .default_height(620)
            .build();
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            w,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    w.close();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        w.add_controller(keys);
        self.custom.dialog.set(Some(&w));
        self.fill_custom(&w, page);
        w.present();
    }

    /// Show choices that were made elsewhere.
    fn refill_custom(self: &Rc<Self>) {
        let Some(w) = self.custom.dialog.upgrade() else { return };
        let stack = w.child().and_then(|c| c.first_child()).and_then(|c| c.next_sibling()).and_downcast::<gtk::Stack>();
        let page = stack.and_then(|s| s.visible_child_name()).unwrap_or("sizes".into());
        self.fill_custom(&w, &page);
    }

    /// The same, but not while something in it is still being pressed.
    pub(super) fn refill_soon(self: &Rc<Self>) {
        let ui = self.clone();
        glib::idle_add_local_once(move || ui.refill_custom());
    }

    fn fill_custom(self: &Rc<Self>, w: &gtk::Window, page: &str) {
        let stack = gtk::Stack::builder().vexpand(true).build();
        for (name, title, content) in [
            ("sizes", "Sizes", self.sizes_page()),
            ("colours", "Colours", self.colours_page()),
            ("show", "Show and hide", self.parts_page()),
            ("behaviour", "Behaviour", self.switches_page()),
        ] {
            content.set_margin_end(14); // room for the scroll bar
            stack.add_titled(&lists::scrolled(&content), Some(name), title);
        }
        stack.set_visible_child_name(page);
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(14).build();
        col.add_css_class("form");
        col.append(&gtk::StackSwitcher::builder().stack(&stack).halign(gtk::Align::Center).build());
        col.append(&stack);
        let reset = gtk::Button::builder().label("Reset everything").halign(gtk::Align::Start).build();
        reset.connect_clicked(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_| {
                ui.reset_custom();
                ui.refill_soon();
            }
        ));
        col.append(&reset);
        w.set_child(Some(&col));
    }

    fn sizes_page(self: &Rc<Self>) -> gtk::Box {
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(14).build();
        let row = gtk::Box::builder().spacing(6).homogeneous(true).build();
        for (name, _) in PRESETS {
            let b = gtk::Button::with_label(name);
            b.connect_clicked(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |_| {
                    ui.use_preset(name);
                    ui.refill_soon();
                }
            ));
            row.append(&b);
        }
        col.append(&row);
        let grid = gtk::Grid::builder().row_spacing(8).column_spacing(10).build();
        for (y, s) in SIZES.iter().enumerate() {
            let label = gtk::Label::builder().label(s.label).xalign(0.0).hexpand(true).build();
            let spin = gtk::SpinButton::with_range(s.min as f64, s.max as f64, s.step as f64);
            spin.set_value(self.size(s.key) as f64);
            spin.update_property(&[gtk::accessible::Property::Label(s.label)]);
            spin.connect_value_changed(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |b| ui.set_size(s.key, b.value_as_int())
            ));
            grid.attach(&label, 0, y as i32, 1, 1);
            grid.attach(&spin, 1, y as i32, 1, 1);
            let unit = gtk::Label::builder().label(s.unit).xalign(0.0).css_classes(["dim-label"]).build();
            grid.attach(&unit, 2, y as i32, 1, 1);
        }
        col.append(&grid);
        col
    }

    fn parts_page(self: &Rc<Self>) -> gtk::Box {
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).build();
        let hint = "Shortcuts and the command search (F1) keep working for hidden tools. \
                    You can also right-click a tool to hide it.";
        col.append(&gtk::Label::builder().label(hint).wrap(true).xalign(0.0).css_classes(["dim-label"]).build());
        for (title, parts) in PARTS {
            col.append(&gtk::Label::builder().label(*title).xalign(0.0).margin_top(6).css_classes(["heading"]).build());
            let grid = gtk::Grid::builder().row_spacing(2).column_homogeneous(true).build();
            for (n, (id, label)) in parts.iter().enumerate() {
                let b = gtk::CheckButton::builder().label(*label).active(!self.is_hidden(id)).build();
                b.connect_toggled(glib::clone!(
                    #[weak(rename_to = ui)]
                    self,
                    move |b| ui.hide(id, !b.is_active())
                ));
                grid.attach(&b, n as i32 % 2, n as i32 / 2, 1, 1);
            }
            col.append(&grid);
        }
        col
    }

    fn switches_page(self: &Rc<Self>) -> gtk::Box {
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        let label = "Lines on pages";
        let now = self.default_lines();
        let pick = gtk::DropDown::from_strings(&LINES.map(|l| l.1));
        pick.set_selected(LINES.iter().position(|l| l.0 == now).unwrap_or(0) as u32);
        pick.set_valign(gtk::Align::Center);
        pick.update_property(&[gtk::accessible::Property::Label(label)]);
        pick.connect_selected_notify(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |d| ui.set_default_lines(LINES.get(d.selected() as usize).map_or("", |l| l.0))
        ));
        col.append(&choice_row(label, "For every page without lines of its own, in View › Lines", &pick));
        for (key, label, detail, _) in SWITCHES {
            let b = gtk::Switch::builder().active(self.is_on(key)).valign(gtk::Align::Center).build();
            b.update_property(&[gtk::accessible::Property::Label(label)]);
            b.connect_active_notify(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |b| ui.switch(key, b.is_active())
            ));
            col.append(&choice_row(label, detail, &b));
        }
        col
    }

    pub(super) fn close_customise(&self) {
        if let Some(w) = self.custom.dialog.upgrade() {
            w.close();
        }
    }

    /// The row of tools of a tab, for the checks.
    pub(super) fn shown_strip(&self, tab: &str) -> gtk::Widget {
        let view = self.tabs.child_by_name(tab).and_then(|s| s.first_child()).expect("the tab is filled");
        view.first_child().expect("a row of tools")
    }

    /// Names of the parts that were made, for the checks.
    pub(super) fn made_parts(&self) -> HashSet<&'static str> {
        self.custom.parts.borrow().iter().map(|p| p.0).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_make_sense() {
        let ids: Vec<_> = PARTS.iter().flat_map(|p| p.1).map(|p| p.0).collect();
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len(), "every part has its own name");
        let mut keys: Vec<_> = SIZES.iter().map(|s| s.key).collect();
        keys.extend(SWITCHES.iter().map(|s| s.0));
        assert_eq!(keys.iter().collect::<HashSet<_>>().len(), keys.len(), "every choice has its own key");
        for s in SIZES {
            assert!(s.min < s.max && (s.min..=s.max).contains(&s.normal) && s.step > 0, "{}", s.key);
        }
        for (key, v) in PRESETS.iter().flat_map(|p| p.1) {
            let s = SIZES.iter().find(|s| s.key == *key).unwrap_or_else(|| panic!("{key}"));
            assert!((s.min..=s.max).contains(v) && !OWN.contains(key), "{key}");
        }
    }
}
