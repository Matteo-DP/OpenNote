//! Links in the text.
use super::*;

impl Outline {
    pub fn link_at(&self, offset: i32) -> String {
        style_at(&self.buffer().iter_at_offset(offset)).href
    }

    /// The selection, or the whole link at the cursor: place, text, address.
    pub fn link_here(&self) -> ((i32, i32), String, String) {
        let b = self.buffer();
        let (mut x, mut y) = b.selection_bounds().unwrap_or_else(|| {
            let c = b.iter_at_mark(&b.get_insert());
            (c, c)
        });
        let href = |it: &gtk::TextIter| style_at(it).href;
        let mut url = href(&x);
        if x == y {
            let mut before = x;
            if url.is_empty() && before.backward_char() {
                url = href(&before); // just behind a link
            }
            if !url.is_empty() {
                while {
                    let mut p = x;
                    p.backward_char() && href(&p) == url
                } {
                    x.backward_char();
                }
                while !y.is_end() && href(&y) == url {
                    y.forward_char();
                }
            }
        }
        ((x.offset(), y.offset()), b.text(&x, &y, false).into(), url)
    }

    /// Give a place a text and an address; an empty address removes the link.
    pub fn set_link(&self, at: (i32, i32), text: &str, url: &str) {
        let b = self.buffer();
        let (x, y) = (b.iter_at_offset(at.0), b.iter_at_offset(at.1));
        self.step(|| {
            if b.text(&x, &y, false) == text {
                return self.restyle_range(&x, &y, &|s| s.href = url.into());
            }
            let s = Style { href: url.into(), ..style_at(&x) };
            b.delete(&mut b.iter_at_offset(at.0), &mut b.iter_at_offset(at.1));
            self.st.typing.replace(Some((at.0, s)));
            b.insert(&mut b.iter_at_offset(at.0), text);
        });
    }

    /// Type something at the cursor, in place of the selection.
    pub fn type_text(&self, text: &str) {
        self.step(|| {
            self.delete_selected();
            self.buffer().insert_at_cursor(text);
        });
        self.view.grab_focus();
    }
}
