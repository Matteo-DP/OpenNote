//! A table inside a text box. Every cell is a small text editor of its own, so
//! all text tools work in cells too.
use crate::editor::{Hooks, Outline};
use gtk::{glib, prelude::*};
use quire_core::{
    doc::*,
    html::{self, css},
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

pub struct Inner {
    grid: gtk::Grid,
    /// Everything but the text, which lives in the cells.
    table: RefCell<Table>,
    cells: RefCell<Vec<Vec<Outline>>>,
    tags: gtk::TextTagTable,
    hooks: Rc<Hooks>,
}

#[derive(Clone)]
pub struct TableView(Rc<Inner>);

pub type WeakTable = Weak<Inner>;

/// Replace one CSS property, or remove it.
pub fn with_css(style: &str, key: &str, value: Option<&str>) -> String {
    let mut v: Vec<String> = css(style).filter(|d| d.0 != key).map(|(k, v)| format!("{k}:{v}")).collect();
    v.extend(value.map(|n| format!("{key}:{n}")));
    v.join(";")
}

impl TableView {
    pub fn new(t: &Table, tags: &gtk::TextTagTable, hooks: Rc<Hooks>) -> TableView {
        let grid = gtk::Grid::builder().css_classes(["ntable"]).build();
        let v = TableView(Rc::new(Inner {
            grid,
            table: RefCell::default(),
            cells: RefCell::default(),
            tags: tags.clone(),
            hooks,
        }));
        v.set(t.clone());
        v
    }
    pub fn upgrade(w: &WeakTable) -> Option<TableView> {
        w.upgrade().map(TableView)
    }
    pub fn widget(&self) -> gtk::Widget {
        self.0.grid.clone().upcast()
    }

    fn set(&self, t: Table) {
        let i = &self.0;
        while let Some(c) = i.grid.first_child() {
            i.grid.remove(&c);
        }
        if t.border {
            i.grid.remove_css_class("plain");
        } else {
            i.grid.add_css_class("plain");
        }
        let mut cells = vec![];
        for (y, r) in t.rows.iter().enumerate() {
            let mut row = vec![];
            for (x, c) in r.iter().enumerate() {
                let unit = |l: &Line| Unit { id: String::new(), body: Body::Text(l.clone()) };
                let item = Item { outline: true, units: c.lines.iter().map(unit).collect(), ..Item::default() };
                let o = Outline::new(&item, &i.tags, i.hooks.clone(), Some(Rc::downgrade(i)));
                let frame = gtk::Box::builder().css_classes(["cell"]).build();
                o.view.set_hexpand(true);
                frame.append(&o.view);
                shade(&frame, &c.css);
                i.grid.attach(&frame, x as i32, y as i32, 1, 1);
                row.push(o);
            }
            cells.push(row);
        }
        *i.cells.borrow_mut() = cells;
        *i.table.borrow_mut() = t;
    }

    pub fn get(&self) -> Table {
        let mut t = self.0.table.borrow().clone();
        for (r, os) in t.rows.iter_mut().zip(&*self.0.cells.borrow()) {
            for (c, o) in r.iter_mut().zip(os) {
                c.lines = o.item().units.iter().flat_map(|u| u.lines().to_vec()).collect();
                if c.lines.is_empty() {
                    c.lines.push(Line::default());
                }
            }
        }
        t
    }

    /// Row and column of a cell.
    pub fn find(&self, o: &Outline) -> Option<(usize, usize)> {
        let cells = self.0.cells.borrow();
        cells.iter().enumerate().find_map(|(y, r)| r.iter().position(|c| c.view == o.view).map(|x| (y, x)))
    }

    pub fn cell(&self, y: usize, x: usize) -> Option<Outline> {
        self.0.cells.borrow().get(y)?.get(x).cloned()
    }

    fn change(&self, at: (usize, usize), f: impl FnOnce(&mut Table)) {
        (self.0.hooks.reshaped)(false);
        let mut t = self.get();
        f(&mut t);
        self.set(t);
        let rows = self.0.cells.borrow().len();
        let y = at.0.min(rows.saturating_sub(1));
        if let Some(o) = self.cell(y, at.1).or_else(|| self.cell(y, 0)) {
            (self.0.hooks.focused)(&o);
            // The new cell is not on screen until the next layout.
            glib::idle_add_local_once(move || {
                o.view.grab_focus();
            });
        }
        (self.0.hooks.changed)();
        (self.0.hooks.reshaped)(true);
    }

    pub fn insert_row(&self, y: usize) {
        self.change((y, 0), |t| {
            let like = t.rows.get(y.saturating_sub(1)).or(t.rows.last()).map_or(1, Vec::len);
            t.rows.insert(y.min(t.rows.len()), vec![Cell::blank(); like]);
        });
    }
    pub fn insert_column(&self, y: usize, x: usize) {
        self.change((y, x), |t| t.rows.iter_mut().for_each(|r| r.insert(x.min(r.len()), Cell::blank())));
    }
    /// Returns false when nothing would be left.
    pub fn delete_row(&self, y: usize) -> bool {
        if self.0.cells.borrow().len() < 2 {
            return false;
        }
        self.change((y, 0), |t| drop(t.rows.remove(y)));
        true
    }
    pub fn delete_column(&self, y: usize, x: usize) -> bool {
        if self.0.cells.borrow().iter().any(|r| r.len() < 2) {
            return false;
        }
        self.change((y, x.saturating_sub(1)), |t| {
            for r in t.rows.iter_mut().filter(|r| x < r.len()) {
                r.remove(x);
            }
        });
        true
    }
    pub fn shade(&self, (y, x): (usize, usize), colour: Option<&str>) {
        self.change((y, x), |t| {
            if let Some(c) = t.rows.get_mut(y).and_then(|r| r.get_mut(x)) {
                c.css = with_css(&c.css, "background-color", colour);
            }
        });
    }
    pub fn toggle_border(&self, at: (usize, usize)) {
        self.change(at, |t| t.border = !t.border);
    }

    /// Tab: the next cell, adding a row after the last one.
    pub fn step(&self, from: &Outline, back: bool) {
        let Some((y, x)) = self.find(from) else { return };
        let next = if back {
            let before = y.checked_sub(1).and_then(|y| self.0.cells.borrow().get(y).map(|r| (y, r.len() - 1)));
            x.checked_sub(1).map(|x| (y, x)).or(before)
        } else if self.cell(y, x + 1).is_some() {
            Some((y, x + 1))
        } else {
            Some((y + 1, 0))
        };
        match next.map(|(y, x)| (y, self.cell(y, x))) {
            Some((_, Some(o))) => {
                o.view.grab_focus();
            }
            Some((y, None)) => self.insert_row(y),
            None => {}
        }
    }
}

fn shade(frame: &gtk::Box, style: &str) {
    let colour = css(style).find(|d| matches!(d.0, "background-color" | "background")).map(|d| d.1);
    let Some(c) = colour.and_then(|c| gtk::gdk::RGBA::parse(c).ok()) else { return };
    // Shading chosen for white paper is toned down on dark paper.
    let c = if crate::paper::is_light() { c } else { c.with_alpha(0.28) };
    let p = gtk::CssProvider::new();
    p.load_from_string(&format!(".cell {{ background: {c}; }}"));
    #[allow(deprecated)] // the only way to colour one widget
    frame.style_context().add_provider(&p, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
}

/// Checks run by `--self-test`.
pub fn run() -> bool {
    use crate::check;
    let d = html::parse(
        "<body><div id=\"d\"><table id=\"t\" border=\"1\"><tr><td><b>a</b></td><td>b</td></tr><tr><td>c</td><td style=\"color:red\"><p>d</p><p>e</p></td></tr></table></div></body>",
    );
    let Body::Table(t) = d.items[0].units[0].body.clone() else { return false };
    let hits = Rc::new(std::cell::Cell::new(0));
    let h = hits.clone();
    let hooks = Rc::new(Hooks { changed: Box::new(move || h.set(h.get() + 1)), ..Hooks::none() });
    let v = TableView::new(&t, &gtk::TextTagTable::new(), hooks);
    check!("a table reads back unchanged", v.get(), t);
    v.cell(0, 1).unwrap().buffer().insert_at_cursor("!");
    let words = |v: &TableView| {
        let cell = |c: &Cell| c.lines.iter().map(Line::text).collect::<Vec<_>>().join("/");
        v.get().rows.iter().map(|r| r.iter().map(cell).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>()
    };
    check!(
        "typing in a cell changes the table",
        (words(&v), hits.get() > 0),
        (vec!["a b!".to_string(), "c d/e".to_string()], true)
    );
    v.insert_row(1);
    v.insert_column(0, 1);
    check!("rows and columns are added", words(&v), ["a  b!", "  ", "c  d/e"]);
    check!(
        "rows and columns are removed",
        (v.delete_row(1), v.delete_column(0, 1), words(&v)),
        (true, true, vec!["a b!".to_string(), "c d/e".to_string()])
    );
    v.shade((1, 1), Some("#ffe08a"));
    check!("shading keeps other styles", v.get().rows[1][1].css, "color:red;background-color:#ffe08a");
    v.shade((1, 1), None);
    v.toggle_border((0, 0));
    check!(
        "shading and borders go away",
        (v.get().rows[1][1].css.clone(), v.get().border),
        ("color:red".to_string(), false)
    );
    v.step(&v.cell(1, 1).unwrap(), false);
    check!("Tab in the last cell adds a row", v.get().rows.len(), 3);
    check!("formatting survives all that", v.get().rows[0][0].lines[0].runs[0].style.bold, true);
    let one = TableView::new(&Table::blank(1, 1), &gtk::TextTagTable::new(), Rc::new(Hooks::none()));
    check!("the last cell cannot be removed", (one.delete_row(0), one.delete_column(0, 0)), (false, false));

    // On screen, the text box grows with the table.
    let item = Item {
        w: 400.0,
        outline: true,
        units: vec![Unit { id: "t".into(), body: Body::Table(Table::blank(5, 2)) }],
        ..Item::default()
    };
    let o = Outline::new(&item, &gtk::TextTagTable::new(), Rc::new(Hooks::none()), None);
    let fixed = gtk::Fixed::new();
    fixed.put(&o.view, 0.0, 0.0);
    let win = gtk::Window::builder().child(&fixed).default_width(500).default_height(500).build();
    win.present();
    let grid = o.table_at(0).unwrap().widget();
    let need = || grid.measure(gtk::Orientation::Vertical, grid.width().max(1)).1;
    let start = std::time::Instant::now();
    while (o.view.height() < need() || need() < 50) && start.elapsed().as_secs() < 5 {
        glib::MainContext::default().iteration(false);
        win.measure(gtk::Orientation::Horizontal, -1);
        win.allocate(500, 500, -1, None);
    }
    check!("a table shows all its rows", o.view.height() >= need() && need() > 50, true);
    win.close();
    println!("table checks passed");
    true
}
