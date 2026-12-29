//! The Home tab: formatting tools that show the style at the cursor.
use super::*;
use crate::editor::format::{font_of, size_of};
use opennote_core::tags::{TAGS, Tag};
use ribbon::{button, choice, drop_down, menu};

const COLOURS: [(&str, &str); 24] = [
    ("Black", "#000000"),
    ("Dark grey", "#595959"),
    ("Grey", "#7f7f7f"),
    ("Light grey", "#a6a6a6"),
    ("Dark red", "#c00000"),
    ("Red", "#e81224"),
    ("Orange", "#ed7d31"),
    ("Gold", "#ffc000"),
    ("Dark green", "#1e6b3a"),
    ("Green", "#00b050"),
    ("Light green", "#92d050"),
    ("Teal", "#008575"),
    ("Navy", "#002060"),
    ("Blue", "#0070c0"),
    ("Light blue", "#00b0f0"),
    ("Steel", "#44546a"),
    ("Purple", "#7030a0"),
    ("Violet", "#5b2d90"),
    ("Pink", "#d60093"),
    ("Rose", "#e97faf"),
    ("Brown", "#833c0b"),
    ("Tan", "#bf8f00"),
    ("Olive", "#548235"),
    ("Slate", "#2f5496"),
];
const MARKS: [(&str, &str); 8] = [
    ("Bright yellow", "#ffff00"),
    ("Bright green", "#00ff00"),
    ("Turquoise", "#00ffff"),
    ("Pink", "#ff99cc"),
    ("Yellow", "#ffe699"),
    ("Orange", "#f8cbad"),
    ("Blue", "#bdd7ee"),
    ("Green", "#c6e0b4"),
];
const SIZES: [&str; 18] =
    ["8", "9", "10", "10.5", "11", "12", "14", "16", "18", "20", "22", "24", "28", "32", "36", "48", "60", "72"];

/// Parts of the toolbar that follow the cursor.
pub(super) struct Shown {
    font: gtk::Label,
    size: gtk::Label,
    pub look: gtk::Label,
}

impl Shown {
    pub fn new() -> Shown {
        let l = |text: &str, chars: i32| {
            gtk::Label::builder()
                .label(text)
                .xalign(0.0)
                .width_chars(chars)
                .max_width_chars(chars)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build()
        };
        Shown { font: l("Calibri", 11), size: l("11", 3), look: l("Normal", 8) }
    }

    pub fn texts(&self) -> [String; 3] {
        [&self.font, &self.size, &self.look].map(|l| l.text().to_string())
    }
}

/// A grid of colours. The first entry takes the colour away.
fn colours(list: &[(&str, &str)], none: &str, action: &str) -> gtk::Popover {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let pop = gtk::Popover::builder().child(&col).build();
    let add = |b: &gtk::Button, c: &str| {
        b.set_action_name(Some(action));
        b.set_action_target_value(Some(&c.to_variant()));
        b.connect_clicked(glib::clone!(
            #[weak]
            pop,
            move |_| pop.popdown()
        ));
    };
    let clear = gtk::Button::builder().label(none).css_classes(["flat", "tool"]).build();
    add(&clear, "");
    col.append(&clear);
    let grid = gtk::Grid::builder().row_spacing(4).column_spacing(4).build();
    for (n, (name, c)) in list.iter().enumerate() {
        let dot = gtk::DrawingArea::builder().width_request(20).height_request(20).build();
        let rgba = gdk::RGBA::parse(*c).unwrap_or(gdk::RGBA::BLACK);
        dot.set_draw_func(move |_, cr, w, h| {
            cr.set_source_rgb(rgba.red() as f64, rgba.green() as f64, rgba.blue() as f64);
            cr.arc(w as f64 / 2.0, h as f64 / 2.0, 9.0, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        });
        let b = gtk::Button::builder().child(&dot).tooltip_text(*name).css_classes(["flat", "swatch"]).build();
        b.update_property(&[gtk::accessible::Property::Label(name)]);
        add(&b, c);
        grid.attach(&b, n as i32 % 8, n as i32 / 8, 1, 1);
    }
    col.append(&grid);
    pop
}

fn arrow(pop: &gtk::Popover, tip: &str) -> gtk::MenuButton {
    gtk::MenuButton::builder()
        .popover(pop)
        .tooltip_text(tip)
        .valign(gtk::Align::Center)
        .css_classes(["flat", "tool", "arrow"])
        .build()
}

fn tag_menu() -> gio::Menu {
    let m = gio::Menu::new();
    let put = |to: &gio::Menu, t: &Tag| {
        let sign = if t.sign.is_empty() { "☐" } else { t.sign };
        to.append(Some(&format!("{sign}  {}", t.name)), Some(&format!("win.tag::{}", t.id)));
    };
    let (first, more) = (gio::Menu::new(), gio::Menu::new());
    TAGS[..9].iter().for_each(|t| put(&first, t));
    TAGS[9..].iter().for_each(|t| put(&more, t));
    first.append_submenu(Some("More tags"), &more);
    m.append_section(None, &first);
    m.append_section(None, &menu(&[("Remove tags", "win.untag"), ("Find tagged notes", "win.find-tags")]));
    m
}

impl Ui {
    pub(super) fn home_tab(self: &Rc<Self>) -> gtk::Box {
        let s = ribbon::strip();
        let line = || s.append(&ribbon::divider());
        let font = gtk::MenuButton::builder()
            .child(&self.shown.font)
            .popover(&self.font_list())
            .tooltip_text("Font")
            .valign(gtk::Align::Center)
            .always_show_arrow(true)
            .css_classes(["flat", "tool"])
            .build();
        self.put(&s, "font", &font);
        let sizes: Vec<_> = SIZES.iter().map(|n| (*n, format!("win.size::{n}"))).collect();
        let sizes = menu(&sizes.iter().map(|(n, a)| (*n, a.as_str())).collect::<Vec<_>>());
        self.put(&s, "size", &drop_down(&self.shown.size, "Size", &sizes));
        line();
        for (name, tip, act) in [
            ("bold", "Bold (Ctrl+B)", "win.bold"),
            ("italic", "Italic (Ctrl+I)", "win.italic"),
            ("underline", "Underline (Ctrl+U)", "win.underline"),
            ("strike", "Strikethrough (Ctrl+Shift+X)", "win.strike"),
            ("sub", "Subscript (Ctrl+=)", "win.sub"),
            ("sup", "Superscript (Ctrl+Shift+=)", "win.sup"),
        ] {
            self.put(&s, name, &choice(name, tip, act, None));
        }
        line();
        self.put(&s, "highlight", &button("highlight", "Highlight in the last colour (Ctrl+Shift+H)", "win.mark"));
        self.put(&s, "highlight", &arrow(&colours(&MARKS, "No highlight", "win.mark-colour"), "Highlight colour"));
        self.put(&s, "text-colour", &button("text-colour", "Text in the last colour", "win.recolour"));
        self.put(&s, "text-colour", &arrow(&colours(&COLOURS, "Automatic", "win.text-colour"), "Text colour"));
        self.put(&s, "clear", &button("clear", "Clear formatting (Ctrl+Space)", "win.clear"));
        self.put(&s, "paint", &choice("paint", "Copy the look: click here, then select text", "win.painter", None));
        line();
        self.put(&s, "bullets", &choice("bullets", "Bulleted list (Ctrl+.)", "win.bullet", None));
        self.put(&s, "numbers", &choice("numbers", "Numbered list (Ctrl+/)", "win.number", None));
        self.put(&s, "outdent", &button("outdent", "Less indent in a list (Alt+Shift+Left)", "win.outdent"));
        self.put(&s, "indent", &button("indent", "More indent in a list (Alt+Shift+Right)", "win.indent"));
        for (name, tip) in [("left", "Align left (Ctrl+L)"), ("centre", "Centre"), ("right", "Align right (Ctrl+R)")] {
            let to = if name == "centre" { "center" } else { name };
            self.put(&s, "align", &choice(name, tip, "win.align", Some(to)));
        }
        line();
        let looks = ribbon::sections(&[
            &[("Normal text", "win.look::normal")],
            &[
                ("Heading 1", "win.look::h1"),
                ("Heading 2", "win.look::h2"),
                ("Heading 3", "win.look::h3"),
                ("Heading 4", "win.look::h4"),
                ("Heading 5", "win.look::h5"),
                ("Heading 6", "win.look::h6"),
            ],
            &[
                ("Title", "win.look::title"),
                ("Quote", "win.look::quote"),
                ("Citation", "win.look::citation"),
                ("Code", "win.look::code"),
            ],
        ]);
        self.put(&s, "look", &drop_down(&self.shown.look, "Style of the paragraph", &looks));
        line();
        self.put(&s, "todo", &ribbon::worded("todo", "To do", "To-do (Ctrl+1)", "win.tag::to-do"));
        let edit = ribbon::sections(&[
            &[
                ("Cut", "win.cut"),
                ("Copy", "win.copy"),
                ("Paste", "win.paste"),
                ("Paste as plain text", "win.paste-plain"),
            ],
            &[("Find on this page…", "win.find-page"), ("Replace…", "win.replace")],
            &[("Move paragraph up", "win.line-up"), ("Move paragraph down", "win.line-down")],
            &[("Word count", "win.words")],
        ]);
        self.put(
            &s,
            "tags",
            &drop_down(&ribbon::labelled("tag", "Tags"), "Tag these lines, or find tagged ones", &tag_menu()),
        );
        line();
        self.put(&s, "edit", &drop_down(&gtk::Label::new(Some("Edit")), "Clipboard, finding and counting", &edit));
        s
    }

    /// Fonts on this computer, listed when first opened.
    fn font_list(self: &Rc<Self>) -> gtk::Popover {
        let list = gtk::StringList::new(&[]);
        let find = gtk::SearchEntry::builder().placeholder_text("Find a font").build();
        let filter = gtk::StringFilter::builder()
            .expression(gtk::PropertyExpression::new(
                gtk::StringObject::static_type(),
                None::<gtk::Expression>,
                "string",
            ))
            .match_mode(gtk::StringFilterMatchMode::Substring)
            .ignore_case(true)
            .build();
        find.bind_property("text", &filter, "search").build();
        let names = gtk::FilterListModel::new(Some(list.clone()), Some(filter));
        let sel = gtk::NoSelection::new(Some(names.clone()));
        let rows = gtk::SignalListItemFactory::new();
        rows.connect_setup(|_, i| {
            let l = gtk::Label::builder().xalign(0.0).build();
            i.downcast_ref::<gtk::ListItem>().unwrap().set_child(Some(&l));
        });
        rows.connect_bind(|_, i| {
            let i = i.downcast_ref::<gtk::ListItem>().unwrap();
            let (Some(s), Some(l)) =
                (i.item().and_downcast::<gtk::StringObject>(), i.child().and_downcast::<gtk::Label>())
            else {
                return;
            };
            l.set_text(&s.string());
            let a = gtk::pango::AttrList::new();
            a.insert(gtk::pango::AttrString::new_family(&s.string()));
            l.set_attributes(Some(&a));
        });
        let view = gtk::ListView::builder().model(&sel).factory(&rows).single_click_activate(true).build();
        let scroll = gtk::ScrolledWindow::builder().child(&view).height_request(320).width_request(230).build();
        let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
        col.append(&find);
        col.append(&scroll);
        let pop = gtk::Popover::builder().child(&col).css_classes(["fonts"]).build();
        pop.add_css_class("background");
        view.connect_activate(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            pop,
            move |_, n| {
                if let Some(s) = names.item(n).and_downcast::<gtk::StringObject>() {
                    ui.format(|o| o.set_css("font-family", Some(&s.string())));
                }
                pop.popdown();
            }
        ));
        pop.connect_show(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            find,
            move |_| {
                find.set_text("");
                if list.n_items() > 0 {
                    return;
                }
                // OneNote's usual fonts first; others show when they are here.
                let mut all: Vec<_> = ui.win.pango_context().list_families().iter().map(|f| f.name()).collect();
                all.sort_by_key(|n| n.to_lowercase());
                for n in [
                    "Calibri",
                    "Calibri Light",
                    "Arial",
                    "Cambria",
                    "Consolas",
                    "Courier New",
                    "Georgia",
                    "Times New Roman",
                    "Verdana",
                ] {
                    list.append(n);
                }
                all.iter().for_each(|n| list.append(n));
            }
        ));
        pop
    }

    /// Do something with the text that has the cursor, and go on typing.
    pub(super) fn format(self: &Rc<Self>, f: impl Fn(&Outline)) {
        let o = self.focus.borrow().clone();
        if let Some(o) = o {
            f(&o);
            o.view.grab_focus();
        }
    }

    /// Show the style at the cursor in the toolbar, once things are quiet.
    pub(super) fn show_format(self: &Rc<Self>) {
        if self.format_due.replace(true) {
            return;
        }
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move || ui.show_format_now()
        ));
    }

    pub(super) fn show_format_now(&self) {
        self.format_due.set(false);
        // Without a page: how text on a new one starts.
        let o = self.focus.borrow().clone().filter(|o| o.view.root().is_some());
        let (s, l) = o.as_ref().map_or_else(Default::default, |o| (o.style_here(), o.line_here()));
        let set = |name: &str, v: glib::Variant| {
            if let Some(a) = self.win.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                a.set_state(&v);
            }
        };
        for (name, on) in [
            ("bold", s.bold),
            ("italic", s.italic),
            ("underline", s.underline),
            ("strike", s.strike),
            ("sub", s.script < 0),
            ("sup", s.script > 0),
            ("bullet", l.kind == Kind::Bullet),
            ("number", l.kind == Kind::Number),
        ] {
            set(name, on.to_variant());
        }
        let align = opennote_core::html::css(&l.css).find(|d| d.0 == "text-align").map_or("left", |d| d.1);
        set("align", align.to_variant());
        let chosen = |key: &str| if o.is_none() { self.prefs.get(key) } else { None };
        self.shown.font.set_text(&chosen("font").unwrap_or_else(|| font_of(&s).into()));
        self.shown.size.set_text(&chosen("font-size").unwrap_or_else(|| size_of(&s).to_string()));
        self.shown.look.set_text(o.map_or("Normal", |o| o.look_here()));
    }

    /// Take the look at the cursor along, or put the brush away.
    pub(super) fn toggle_painter(&self) {
        let b = match self.brush.take() {
            Some(_) => None,
            None => self.focus.borrow().as_ref().map(|o| o.brush()),
        };
        *self.brush.borrow_mut() = b;
        self.show_painter();
    }
    fn show_painter(&self) {
        if let Some(a) = self.win.lookup_action("painter").and_downcast::<gio::SimpleAction>() {
            a.set_state(&self.brush.borrow().is_some().to_variant());
        }
    }
    /// Text was selected with the mouse: paint it, if the brush is out.
    pub(super) fn use_painter(&self) {
        let Some(o) = self.focus.borrow().clone().filter(|o| o.buffer().has_selection()) else { return };
        let Some(b) = self.brush.take() else { return };
        o.paint(&b);
        self.show_painter();
    }

    /// Actions of the Home tab. `keys` sets the shortcuts of an action.
    pub(super) fn format_actions(self: &Rc<Self>, keys: impl Fn(&str, &[&str])) {
        type Do = fn(&Rc<Ui>);
        let on: [(&str, &[&str], Do); 9] = [
            ("bold", &["<Ctrl>b"], |u| u.format(|o| o.toggle_mark(Mark::Bold))),
            ("italic", &["<Ctrl>i"], |u| u.format(|o| o.toggle_mark(Mark::Italic))),
            ("underline", &["<Ctrl>u"], |u| u.format(|o| o.toggle_mark(Mark::Underline))),
            ("strike", &["<Ctrl><Shift>x"], |u| u.format(|o| o.toggle_mark(Mark::Strike))),
            ("sub", &["<Ctrl><Alt>equal"], |u| u.format(|o| o.toggle_script(-1))),
            ("sup", &["<Ctrl><Alt><Shift>plus", "<Ctrl><Alt><Shift>equal"], |u| u.format(|o| o.toggle_script(1))),
            ("bullet", &["<Ctrl>period"], |u| u.format(|o| o.set_kind(Kind::Bullet))),
            ("number", &["<Ctrl>slash"], |u| u.format(|o| o.set_kind(Kind::Number))),
            ("painter", &["<Ctrl><Shift>c"], |u| u.toggle_painter()),
        ];
        for (name, k, f) in on {
            let a = gio::SimpleAction::new_stateful(name, None, &false.to_variant());
            a.connect_activate(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |_, _| f(&ui)
            ));
            self.win.add_action(&a);
            keys(&format!("win.{name}"), k);
        }
        type With = fn(&Rc<Ui>, &str);
        let with: [(&str, With); 7] = [
            ("tag", |u, v| u.format(|o| o.cycle_tag(v))),
            ("size", |u, v| u.format(|o| o.set_css("font-size", Some(&format!("{v}pt"))))),
            ("font", |u, v| u.format(|o| o.set_css("font-family", Some(v)))),
            ("look", |u, v| u.format(|o| o.paragraph_style(v))),
            ("align", |u, v| u.format(|o| o.align(v))),
            ("mark-colour", |u, v| u.colour("background-color", v)),
            ("text-colour", |u, v| u.colour("color", v)),
        ];
        for (name, f) in with {
            let s = Some(glib::VariantTy::STRING);
            let a = match name {
                "align" => gio::SimpleAction::new_stateful(name, s, &"left".to_variant()),
                _ => gio::SimpleAction::new(name, s),
            };
            a.connect_activate(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |_, v| f(&ui, v.and_then(|v| v.str()).unwrap_or_default())
            ));
            self.win.add_action(&a);
        }
        for (a, k) in [
            ("win.align::left", "<Ctrl>l"),
            ("win.align::right", "<Ctrl>r"),
            ("win.look::normal", "<Ctrl><Shift>n"),
            ("win.look::h1", "<Ctrl><Alt>1"),
            ("win.look::h2", "<Ctrl><Alt>2"),
            ("win.look::h3", "<Ctrl><Alt>3"),
            ("win.look::h4", "<Ctrl><Alt>4"),
            ("win.look::h5", "<Ctrl><Alt>5"),
            ("win.look::h6", "<Ctrl><Alt>6"),
        ] {
            keys(a, &[k]);
        }
        for (n, t) in TAGS[..9].iter().enumerate() {
            keys(&format!("win.tag::{}", t.id), &[&format!("<Ctrl>{}", n + 1)]);
        }
    }

    fn colour(self: &Rc<Self>, key: &str, v: &str) {
        self.format(|o| o.set_css(key, Some(v).filter(|v| !v.is_empty())));
        if !v.is_empty() {
            self.prefs.set(key, v);
        }
    }
    pub(super) fn last_colour(self: &Rc<Self>, key: &str, first: &str) {
        let c = self.prefs.get(key).unwrap_or_else(|| first.into());
        self.colour(key, &c);
    }
    pub(super) fn indent(self: &Rc<Self>, deeper: bool) {
        let o = self.focus.borrow().clone();
        if o.is_some_and(|o| !o.indent(deeper)) {
            self.say("OneNote keeps indentation only in lists");
        }
    }
}
