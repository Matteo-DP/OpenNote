//! Links, dates and symbols: small things typed at the cursor.
use super::*;

const SYMBOLS: [&str; 72] = [
    "α", "β", "γ", "δ", "ε", "θ", "λ", "μ", "π", "ρ", "σ", "τ", "φ", "ψ", "ω", "Γ", "Δ", "Θ", "Λ", "Σ", "Φ", "Ψ", "Ω",
    "∂", "∇", "∑", "∏", "∫", "√", "∞", "±", "×", "÷", "·", "≈", "≠", "≤", "≥", "≡", "∝", "∈", "∉", "⊂", "∪", "∩", "∅",
    "∀", "∃", "¬", "∧", "∨", "←", "→", "↑", "↓", "↔", "⇒", "⇔", "°", "½", "¼", "²", "³", "€", "£", "§", "©", "™", "•",
    "…", "–", "✓",
];

/// An address as people type it, made complete. Empty if it cannot be one.
pub(super) fn complete(url: &str) -> String {
    let url = url.trim();
    if url.is_empty() || url.contains(char::is_whitespace) {
        return String::new();
    }
    match url.split_once(':') {
        Some(("http" | "https" | "mailto" | "onenote", _)) => url.into(),
        // Not `javascript:` and the like; a port number is fine.
        Some((_, r)) if !r.starts_with(|c: char| c.is_ascii_digit()) => String::new(),
        _ if url.contains('@') && !url.contains('/') => format!("mailto:{url}"),
        _ if url.contains('.') => format!("https://{url}"),
        _ => String::new(),
    }
}

impl Ui {
    pub(super) fn link_dialog(self: &Rc<Self>) {
        let Some(o) = self.focus.borrow().clone() else { return };
        let (at, text, url) = o.link_here();
        let title = if url.is_empty() { "Insert link" } else { "Edit link" };
        self.form(title, &[("Text to show", &text), ("Address, or the title of a page", &url)], "OK", move |ui, v| {
            ui.put_link(&o, at, &v[0], &v[1])
        });
    }

    /// Returns false when the address makes no sense.
    pub(super) fn put_link(self: &Rc<Self>, o: &Outline, at: (i32, i32), text: &str, url: &str) -> bool {
        let mut full = complete(url);
        if full.is_empty() {
            // Perhaps the title of a page.
            let page = self.store.borrow().page_by_title(url.trim()).ok().flatten();
            let Some(id) = page else { return false };
            full = self.store.borrow().links(&id).unwrap_or_default().0;
            if full.is_empty() {
                self.say(match is_own(&id) {
                    true => "Only pages in OneNote have an address to link to",
                    false => "That page gets an address after it was sent to OneNote. Try again later",
                });
                return false;
            }
        }
        o.set_link(at, if text.is_empty() { url.trim() } else { text }, &full);
        o.view.grab_focus();
        true
    }

    pub(super) fn link_action(self: &Rc<Self>, what: &str) {
        let Some(o) = self.focus.borrow().clone() else { return };
        let (at, text, url) = o.link_here();
        match what {
            "remove" => o.set_link(at, &text, ""),
            "copy" => self.win.clipboard().set_text(&url),
            "open" => self.open_link(&url),
            _ => {}
        }
    }

    pub(super) fn link_menu() -> gio::Menu {
        ribbon::menu(&[
            ("Open link", "win.link-do::open"),
            ("Edit link…", "win.link"),
            ("Copy address", "win.link-do::copy"),
            ("Remove link", "win.link-do::remove"),
        ])
    }

    /// Follow a link from the text.
    pub(super) fn open_link(self: &Rc<Self>, url: &str) {
        if url.starts_with("mailto:") {
            gtk::UriLauncher::new(url).launch(Some(&self.win), gio::Cancellable::NONE, |_| {});
            return;
        }
        // A page that is here opens here.
        let here = self.store.borrow().page_by_link(url).ok().flatten();
        if let Some(id) = here {
            self.search.set_text("");
            self.go_to_page(&id);
        } else {
            self.browse(url);
        }
    }

    pub(super) fn insert_date(self: &Rc<Self>, what: &str) {
        let shape = match what {
            "date" => "%x",
            "time" => "%H:%M",
            _ => "%x %H:%M",
        };
        let now = glib::DateTime::now_local().and_then(|t| t.format(shape));
        if let Ok(t) = now {
            self.format(|o| o.type_text(&t));
        }
    }

    pub(super) fn symbols_button(self: &Rc<Self>) -> gtk::MenuButton {
        let grid = gtk::Grid::new();
        let pop = gtk::Popover::new();
        for (i, s) in SYMBOLS.iter().enumerate() {
            let b = gtk::Button::builder().label(*s).css_classes(["flat", "symbol"]).build();
            b.set_detailed_action_name(&format!("win.symbol::{s}"));
            grid.attach(&b, i as i32 % 12, i as i32 / 12, 1, 1);
        }
        let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
        col.append(&grid);
        let emoji = gtk::Button::builder().label("Emoji…").css_classes(["flat"]).build();
        emoji.connect_clicked(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            pop,
            move |_| {
                pop.popdown();
                ui.format(|o| {
                    o.view.grab_focus();
                    o.view.emit_by_name::<()>("insert-emoji", &[]);
                });
            }
        ));
        col.append(&emoji);
        pop.set_child(Some(&col));
        let b = ribbon::drop_down(&ribbon::labelled("symbol", "Symbol"), "Symbols and emoji", &gio::Menu::new());
        b.set_popover(Some(&pop));
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_completed() {
        let t = [
            ("example.org/a", "https://example.org/a"),
            ("example.org:8080", "https://example.org:8080"),
            ("http://x", "http://x"),
            ("me@example.org", "mailto:me@example.org"),
            ("javascript:alert(1)", ""),
            ("file:///etc/passwd", ""),
            ("two words.org", ""),
            ("word", ""),
        ];
        for (a, b) in t {
            assert_eq!(complete(a), b, "{a}");
        }
        assert_eq!(SYMBOLS.iter().collect::<HashSet<_>>().len(), SYMBOLS.len());
    }
}
