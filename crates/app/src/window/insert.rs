//! The Insert tab: things that go into the page.
use super::*;
use crate::table::TableView;

/// Shading for cells and marking for text, chosen for white paper as OneNote
/// stores them. Dark paper shows them toned down.
pub(super) const SHADES: [(&str, &str); 7] = [
    ("Yellow", "#ffe699"),
    ("Orange", "#f8cbad"),
    ("Red", "#ffc7ce"),
    ("Purple", "#d9c7ec"),
    ("Blue", "#bdd7ee"),
    ("Green", "#c6e0b4"),
    ("Grey", "#d9d9d9"),
];

pub(super) fn table_menu() -> gio::Menu {
    let m = ribbon::sections(&[
        &[
            ("Insert row above", "win.table::row-above"),
            ("Insert row below", "win.table::row-below"),
            ("Insert column left", "win.table::column-left"),
            ("Insert column right", "win.table::column-right"),
        ],
        &[
            ("Delete row", "win.table::delete-row"),
            ("Delete column", "win.table::delete-column"),
            ("Delete table", "win.table::delete"),
        ],
    ]);
    let look = gio::Menu::new();
    let shades = gio::Menu::new();
    shades.append(Some("None"), Some("win.table::shade-"));
    for (name, c) in SHADES {
        shades.append(Some(name), Some(&format!("win.table::shade-{c}")));
    }
    look.append_submenu(Some("Cell shading"), &shades);
    look.append(Some("Show or hide borders"), Some("win.table::borders"));
    m.append_section(None, &look);
    m
}

impl Ui {
    /// The button that offers table sizes.
    pub(super) fn table_button(self: &Rc<Self>) -> gtk::MenuButton {
        let grid = gtk::Grid::builder().row_spacing(2).column_spacing(2).build();
        let size = gtk::Label::new(Some("Choose a size"));
        let pop = gtk::Popover::new();
        let cells: Rc<Vec<gtk::Button>> = Rc::new(
            (0..48)
                .map(|n| {
                    let b = gtk::Button::builder().css_classes(["size"]).tooltip_text(format!(
                        "{} × {}",
                        n / 8 + 1,
                        n % 8 + 1
                    ));
                    b.build()
                })
                .collect(),
        );
        for (n, b) in cells.iter().enumerate() {
            let (rows, cols) = (n / 8 + 1, n % 8 + 1);
            grid.attach(b, n as i32 % 8, n as i32 / 8, 1, 1);
            let over = gtk::EventControllerMotion::new();
            let all = Rc::downgrade(&cells);
            over.connect_enter(glib::clone!(
                #[weak]
                size,
                move |_, _, _| {
                    size.set_text(&format!("{rows} × {cols} table"));
                    for (k, b) in all.upgrade().iter().flat_map(|a| a.iter()).enumerate() {
                        if k / 8 < rows && k % 8 < cols {
                            b.add_css_class("on");
                        } else {
                            b.remove_css_class("on");
                        }
                    }
                }
            ));
            b.add_controller(over);
            b.connect_clicked(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                #[weak]
                pop,
                move |_| {
                    pop.popdown();
                    ui.insert_table(&format!("{rows}x{cols}"));
                }
            ));
        }
        let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
        col.append(&size);
        col.append(&grid);
        pop.set_child(Some(&col));
        // The buttons live as long as the popover.
        pop.connect_destroy(move |_| _ = &cells);
        gtk::MenuButton::builder()
            .child(&ribbon::labelled("table", "Table"))
            .popover(&pop)
            .tooltip_text("Insert a table")
            .valign(gtk::Align::Center)
            .always_show_arrow(true)
            .css_classes(["flat", "tool"])
            .build()
    }

    /// Insert a table; `size` is rows x columns, as in `3x4`.
    pub(super) fn insert_table(self: &Rc<Self>, size: &str) {
        let n = |s: &str| s.parse().unwrap_or(2).clamp(1, 50);
        let (r, c) = size.split_once('x').map_or((2, 2), |(r, c)| (n(r), n(c)));
        self.insert_block(Body::Table(Table::blank(r, c)));
        // Go on in the first cell.
        let focus = self.focus.borrow().clone();
        let cell = focus.and_then(|o| o.table_at_cursor()?.cell(0, 0));
        if let Some(cell) = cell {
            *self.focus.borrow_mut() = Some(cell.clone());
            cell.view.grab_focus();
        }
    }

    /// The table the cursor is in, with the row and column.
    pub(super) fn table_here(&self) -> Option<(TableView, (usize, usize))> {
        let cell = self.focus.borrow().clone()?;
        let t = cell.table()?;
        let at = t.find(&cell)?;
        Some((t, at))
    }

    pub(super) fn table_action(self: &Rc<Self>, what: &str) {
        let Some((t, (y, x))) = self.table_here() else {
            return self.say("Click in a table first");
        };
        let kept = match what {
            "row-above" => {
                t.insert_row(y);
                true
            }
            "row-below" => {
                t.insert_row(y + 1);
                true
            }
            "column-left" => {
                t.insert_column(y, x);
                true
            }
            "column-right" => {
                t.insert_column(y, x + 1);
                true
            }
            "delete-row" => t.delete_row(y),
            "delete-column" => t.delete_column(y, x),
            "borders" => {
                t.toggle_border((y, x));
                true
            }
            "delete" => false,
            _ => {
                let c = what.strip_prefix("shade-").unwrap_or_default();
                t.shade((y, x), Some(c).filter(|c| !c.is_empty()));
                true
            }
        };
        if kept {
            return;
        }
        let cell = self.focus.borrow().clone();
        let Some(o) = cell.and_then(|c| self.outer(&c)) else { return };
        if let Some(id) = o.table_unit(&t) {
            self.edit_unit(&id, |_| false);
        }
        self.focus_box(&o.id());
    }

    /// Keep a picture here and put it at the cursor.
    pub(super) fn insert_picture(self: &Rc<Self>, data: &[u8], name: &str) {
        let Ok(t) = gdk::Texture::from_bytes(&glib::Bytes::from(data)) else {
            return self.say("This is not a picture that can be shown");
        };
        let src = match self.store.borrow().keep_file(data) {
            Ok(s) => s,
            Err(e) => return self.say(&format!("Could not keep the picture: {e}")),
        };
        // As wide as the text at most.
        let (w, h) = (t.width() as f32, t.height() as f32);
        let scale = (600.0 / w).min(1.0);
        self.textures.borrow_mut().insert(src.clone(), t);
        self.insert_block(Body::Opaque(View::Image {
            src,
            w: (w * scale).round(),
            h: (h * scale).round(),
            alt: name.into(),
        }));
    }
}
