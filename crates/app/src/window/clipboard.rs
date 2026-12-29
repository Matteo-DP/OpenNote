//! Cut, copy and paste with formatting. Text goes out as HTML and as plain
//! text, so it arrives well in other programs too.
use super::*;
use opennote_core::{html, paste};

pub(super) fn to_html(units: &[Unit]) -> String {
    let mut s = String::from("<meta charset=\"utf-8\">");
    units.iter().for_each(|u| html::render(u, &mut s));
    s
}

/// Ways to put text on the clipboard: with and without formatting.
fn provider(units: &[Unit], plain: &str) -> gdk::ContentProvider {
    let html = to_html(units);
    gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_bytes("text/html", &glib::Bytes::from(html.as_bytes())),
        gdk::ContentProvider::for_value(&plain.to_value()),
    ])
}

impl Ui {
    /// Take over the clipboard signals of a text view.
    pub(super) fn clipboard_for(self: &Rc<Self>, o: &Outline) {
        let weak = o.downgrade();
        for cut in [false, true] {
            let weak = weak.clone();
            let name = if cut { "cut-clipboard" } else { "copy-clipboard" };
            o.view.connect_local(name, false, move |v| {
                let view = v[0].get::<gtk::TextView>().ok()?;
                let o = weak.upgrade()?;
                let units = o.selected_units();
                let (a, b) = o.buffer().selection_bounds()?;
                if !units.is_empty() {
                    let plain = o.buffer().text(&a, &b, false).replace('\u{2028}', "\n");
                    let _ = view.clipboard().set_content(Some(&provider(&units, &plain)));
                    if cut {
                        o.delete_selected();
                    }
                }
                view.stop_signal_emission_by_name(name);
                None
            });
        }
        let ui = Rc::downgrade(self);
        o.view.connect_paste_clipboard(move |view| {
            view.stop_signal_emission_by_name("paste-clipboard");
            if let (Some(ui), Some(o)) = (ui.upgrade(), weak.upgrade()) {
                ui.paste_into(&o, false);
            }
        });
    }

    /// Paste into the text with the cursor.
    pub(super) fn paste(self: &Rc<Self>, plain: bool) {
        if self.win.clipboard().formats().contain_mime_type(select::INK) {
            return self.paste_ink();
        }
        let o = self.focus.borrow().clone();
        if let Some(o) = o {
            self.paste_into(&o, plain);
        }
    }

    fn paste_into(self: &Rc<Self>, o: &Outline, plain: bool) {
        let clip = o.view.clipboard();
        let kinds = clip.formats();
        if kinds.contain_mime_type(select::INK) {
            return self.paste_ink();
        }
        let ui = self.clone();
        let o = o.clone();
        glib::spawn_future_local(async move {
            if !plain && kinds.contain_mime_type("text/html") {
                let read = clip.read_future(&["text/html"], glib::Priority::DEFAULT).await;
                if let Ok((stream, _)) = read
                    && let Some(b) = read_all(&stream).await
                {
                    let units = paste::units(&decode(&b));
                    if !units.is_empty() {
                        return ui.paste_units(&o, units);
                    }
                }
            }
            if !kinds.contains_type(glib::Type::STRING)
                && let Ok(Some(t)) = clip.read_texture_future().await
            {
                return ui.add_picture(t.save_to_png_bytes().to_vec(), "Picture");
            }
            if let Ok(Some(t)) = clip.read_text_future().await {
                let line = |t: &str| {
                    let mut l = Line::default();
                    l.push(t, Style::default());
                    l
                };
                o.paste_lines(&t.trim_end_matches(['\n', '\r']).lines().map(line).collect::<Vec<_>>());
            }
        });
    }

    /// Text goes in at the cursor, tables as blocks of their own.
    pub(super) fn paste_units(self: &Rc<Self>, o: &Outline, units: Vec<Unit>) {
        let mut lines = vec![];
        let mut o = o.clone();
        for u in units {
            match u.body {
                Body::Table(t) if o.table().is_none() => {
                    o.paste_lines(&std::mem::take(&mut lines));
                    *self.focus.borrow_mut() = Some(o.clone());
                    self.insert_block(Body::Table(t));
                    let now = self.focus.borrow().clone();
                    if let Some(now) = now {
                        now.after_block();
                        o = now;
                    }
                }
                // A table in a table: one line for each cell.
                Body::Table(t) => lines.extend(t.rows.into_iter().flatten().flat_map(|c| c.lines)),
                _ => lines.extend(u.lines().iter().cloned()),
            }
        }
        o.paste_lines(&lines);
    }
}

pub(super) async fn read_all(s: &gio::InputStream) -> Option<Vec<u8>> {
    let mut all = vec![];
    // Enough for any text; not enough to fill the memory.
    while all.len() < 16 << 20 {
        let b = s.read_bytes_future(1 << 16, glib::Priority::DEFAULT).await.ok()?;
        if b.is_empty() {
            return Some(all);
        }
        all.extend_from_slice(&b);
    }
    None
}

/// Some programs use UTF-16 for HTML.
fn decode(b: &[u8]) -> String {
    match b {
        [0xff, 0xfe, r @ ..] => {
            String::from_utf16_lossy(&r.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())
        }
        _ => String::from_utf8_lossy(b).trim_end_matches('\0').into(),
    }
}
