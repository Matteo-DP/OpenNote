//! Character and paragraph formatting. OneNote stores looks as CSS on spans,
//! so that is what the tools change; see `docs/service.md` for what it keeps.
use super::*;

/// A look that can be carried to other text.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Brush {
    pub style: Style,
    pub kind: Kind,
    pub css: String,
}

/// Named paragraph looks besides normal text and headings: CSS and italics.
const LOOKS: [(&str, &str, bool); 4] = [
    ("title", "font-family:Calibri Light;font-size:20pt", false),
    ("quote", "color:#595959", true),
    ("citation", "font-size:9pt;color:#595959", false),
    ("code", "font-family:Consolas;font-size:11pt", false),
];

impl Outline {
    /// Call `f` for each stretch with one style.
    fn stretches(&self, a: &gtk::TextIter, b: &gtk::TextIter, mut f: impl FnMut(&gtk::TextIter, &gtk::TextIter)) {
        let buf = self.buffer();
        let (mut at, end) = (a.offset(), b.offset());
        while at < end {
            let it = buf.iter_at_offset(at);
            let mut next = it;
            if !next.forward_to_tag_toggle(None::<&gtk::TextTag>) {
                next = buf.end_iter();
            }
            let to = next.offset().min(end);
            f(&it, &buf.iter_at_offset(to));
            at = to;
        }
    }

    pub(super) fn restyle_range(&self, a: &gtk::TextIter, b: &gtk::TextIter, f: &impl Fn(&mut Style)) {
        let buf = self.buffer();
        self.stretches(a, b, |a, b| {
            let mut s = style_at(a);
            f(&mut s);
            restyle_text(&buf, a, b, &s);
        });
    }

    /// Change the style of the selection, or of what is typed next.
    pub fn restyle_with(&self, f: impl Fn(&mut Style)) {
        let buf = self.buffer();
        match buf.selection_bounds() {
            Some((a, b)) => self.step(|| self.restyle_range(&a, &b, &f)),
            None => {
                let mut s = self.style_here();
                f(&mut s);
                self.st.typing.replace(Some((buf.cursor_position(), s)));
            }
        }
        self.moved();
    }

    /// Style of the selection's start, or of what would be typed.
    pub fn style_here(&self) -> Style {
        let buf = self.buffer();
        if let Some((a, _)) = buf.selection_bounds() {
            return style_at(&a);
        }
        let mut p = buf.iter_at_mark(&buf.get_insert());
        if let Some((at, s)) = &*self.st.typing.borrow()
            && *at == p.offset()
        {
            return s.clone();
        }
        if !p.starts_line() {
            p.backward_char();
        }
        style_at(&p)
    }

    /// Paragraph with the cursor.
    pub fn line_here(&self) -> Line {
        let (a, _) = self.selected_lines();
        self.st.metas.borrow().get(a).map(|m| m.line.clone()).unwrap_or_default()
    }

    /// Set one CSS property of the text, or take it away.
    pub fn set_css(&self, key: &str, value: Option<&str>) {
        self.restyle_with(|s| s.css = html::with_css(&s.css, key, value));
    }

    pub fn toggle_script(&self, script: i8) {
        let on = self.style_here().script == script;
        self.restyle_with(|s| s.script = if on { 0 } else { script });
    }

    /// Next larger or smaller size.
    pub fn resize_text(&self, up: bool) {
        const SIZES: [f32; 16] =
            [8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0, 48.0, 60.0, 72.0];
        self.restyle_with(|s| {
            let now = size_of(s);
            let next =
                if up { SIZES.iter().find(|n| **n > now + 0.1) } else { SIZES.iter().rev().find(|n| **n < now - 0.1) };
            if let Some(n) = next {
                s.css = html::with_css(&s.css, "font-size", Some(&format!("{n}pt")));
            }
        });
    }

    /// Whole paragraphs of the selection, without the last line break.
    fn paragraphs(&self) -> Option<(gtk::TextIter, gtk::TextIter)> {
        let (a, b) = self.selected_lines();
        let a = self.line_bounds(a)?.0;
        let mut b = self.line_bounds(b)?.0;
        if !b.ends_line() {
            b.forward_to_line_end();
        }
        Some((a, b))
    }

    /// Back to plain text. Links stay. Without a selection, the paragraph.
    pub fn clear_format(&self) {
        let buf = self.buffer();
        let plain = |s: &mut Style| *s = Style { href: std::mem::take(&mut s.href), ..Style::default() };
        let whole = !buf.has_selection();
        let Some((a, b)) = buf.selection_bounds().or_else(|| self.paragraphs()) else { return };
        let (n, m) = self.selected_lines();
        let (a, b) = (a.offset(), b.offset());
        self.step(|| {
            self.restyle_range(&buf.iter_at_offset(a), &buf.iter_at_offset(b), &plain);
            if whole {
                self.change_lines(n, m, |l| {
                    if matches!(l.kind, Kind::Head(_)) {
                        l.kind = Kind::Para;
                    }
                    l.css.clear();
                });
            }
        });
        self.st.typing.take();
        self.moved();
    }

    pub fn align(&self, to: &str) {
        let (a, b) = self.selected_lines();
        // Left is the default, which the service does not store.
        let v = Some(to).filter(|t| *t != "left");
        self.edit_lines(a, b, |l| l.css = html::with_css(&l.css, "text-align", v));
        self.moved();
    }

    /// Deeper or shallower in a list. Outside lists the service has no
    /// indentation, so this returns false.
    pub fn indent(&self, deeper: bool) -> bool {
        let (a, b) = self.selected_lines();
        let list = self.st.metas.borrow().iter().take(b + 1).skip(a).any(|m| m.line.kind.is_list());
        if list {
            self.edit_lines(a, b, |l| {
                if l.kind.is_list() {
                    l.indent = if deeper { (l.indent + 1).min(8) } else { l.indent.saturating_sub(1) };
                }
            });
        }
        list
    }

    /// `normal`, `h1`–`h6`, or one of `LOOKS`.
    pub fn paragraph_style(&self, name: &str) {
        let (n, m) = self.selected_lines();
        let look = LOOKS.iter().find(|l| l.0 == name);
        let kind = name.strip_prefix('h').and_then(|h| h.parse().ok()).map_or(Kind::Para, Kind::Head);
        // Italics that came with the last look go with it.
        let quoted = self.look_here() == "Quote";
        let restyle = |s: &mut Style| {
            s.italic &= !quoted;
            for k in ["font-family", "font-size", "color"] {
                s.css = html::with_css(&s.css, k, None);
            }
            if let Some((_, css, italic)) = look {
                for (k, v) in html::css(css) {
                    s.css = html::with_css(&s.css, k, Some(v));
                }
                s.italic |= italic;
            }
        };
        let buf = self.buffer();
        self.step(|| {
            if let Some((a, b)) = self.paragraphs() {
                self.restyle_range(&a, &b, &restyle);
            }
            self.change_lines(n, m, |l| {
                l.kind = kind;
                l.indent = 0;
            });
        });
        if self.line_bounds(n).is_some_and(|(a, _)| a.ends_line()) {
            // An empty paragraph has no text to carry the look yet.
            let mut s = Style::default();
            restyle(&mut s);
            self.st.typing.replace(Some((buf.cursor_position(), s)));
        }
        self.moved();
    }

    /// Name of the look of the paragraph with the cursor.
    pub fn look_here(&self) -> &'static str {
        let s = self.style_here();
        match self.line_here().kind {
            Kind::Head(n) => ["Heading 1", "Heading 2", "Heading 3", "Heading 4", "Heading 5", "Heading 6"]
                [(n.clamp(1, 6) - 1) as usize],
            _ => match LOOKS.iter().find(|l| !s.css.is_empty() && html::same_css(l.1, &s.css) && s.italic == l.2) {
                Some(("title", ..)) => "Title",
                Some(("quote", ..)) => "Quote",
                Some(("citation", ..)) => "Citation",
                Some(_) => "Code",
                None => "Normal",
            },
        }
    }

    pub fn brush(&self) -> Brush {
        let l = self.line_here();
        Brush { style: Style { href: String::new(), ..self.style_here() }, kind: l.kind, css: l.css }
    }

    /// Give the selection the look of a brush. Whole paragraphs also take over
    /// what kind of paragraph it was.
    pub fn paint(&self, brush: &Brush) {
        let buf = self.buffer();
        let Some((a, b)) = buf.selection_bounds() else { return };
        let whole = a.starts_line() && (b.ends_line() || b.starts_line());
        let (n, m) = self.selected_lines();
        self.step(|| {
            self.restyle_range(&a, &b, &|s| *s = Style { href: s.href.clone(), ..brush.style.clone() });
            if whole && !(brush.kind.is_list() && self.st.parent.is_some()) {
                self.change_lines(n, m, |l| l.kind = brush.kind);
                self.change_lines(n, m, |l| l.css.clone_from(&brush.css));
            }
        });
        self.moved();
    }

    /// Tell the window that the cursor or the style at it changed.
    pub(super) fn moved(&self) {
        (self.st.hooks.get().unwrap().moved)(self);
    }
}

/// Font size of a style in points.
pub fn size_of(s: &Style) -> f32 {
    html::px(&s.css, "font-size").map_or(11.0, |px| (px * 1.5).round() / 2.0)
}
pub fn font_of(s: &Style) -> &str {
    html::css(&s.css).find(|d| d.0 == "font-family").map_or("Calibri", |d| d.1)
}
