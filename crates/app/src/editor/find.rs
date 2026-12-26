//! Finding, marking and replacing text in an outline, and moving paragraphs.
use super::*;

pub type Range = (i32, i32);

impl Outline {
    /// Where `needle` is, ignoring case. Offsets are in characters.
    pub fn find(&self, needle: &str) -> Vec<Range> {
        // One character stays one, whatever its lower case looks like.
        let lower = |s: &str| s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect::<Vec<_>>();
        let n = lower(needle);
        if n.is_empty() {
            return vec![];
        }
        let text = lower(&self.all_text());
        let (mut v, mut at) = (vec![], 0);
        while at + n.len() <= text.len() {
            if text[at..at + n.len()] == n[..] {
                v.push((at as i32, (at + n.len()) as i32));
                at += n.len();
            } else {
                at += 1;
            }
        }
        v
    }

    /// All text; a picture or table counts as one character.
    pub fn all_text(&self) -> String {
        let b = self.buffer();
        b.slice(&b.start_iter(), &b.end_iter(), true).into()
    }

    /// Mark text on screen only. Replaces earlier marks of this kind.
    pub fn mark(&self, kind: &str, ranges: &[Range]) {
        let b = self.buffer();
        if ranges.is_empty() && b.tag_table().lookup(kind).is_none() {
            return;
        }
        let t = tag(&b, kind);
        b.remove_tag(&t, &b.start_iter(), &b.end_iter());
        for (x, y) in ranges {
            b.apply_tag(&t, &b.iter_at_offset(*x), &b.iter_at_offset(*y));
        }
    }

    /// Replace text, keeping the look it had.
    pub fn replace(&self, ranges: &[Range], with: &str) {
        let b = self.buffer();
        // From the end, so earlier offsets stay right.
        self.step(|| {
            for (x, y) in ranges.iter().rev() {
                let s = style_at(&b.iter_at_offset(*x));
                b.delete(&mut b.iter_at_offset(*x), &mut b.iter_at_offset(*y));
                self.st.typing.replace(Some((*x, s)));
                b.insert(&mut b.iter_at_offset(*x), with);
            }
        });
    }

    /// Position of some text in window coordinates of the view.
    pub fn place_of(&self, offset: i32) -> gdk::Rectangle {
        self.view.iter_location(&self.buffer().iter_at_offset(offset))
    }

    /// This outline and the cells of its tables, in order.
    pub fn with_cells(&self) -> Vec<Outline> {
        let mut v = vec![self.clone()];
        v.extend(self.st.metas.borrow().iter().filter_map(|m| m.table.as_ref()).flat_map(|t| t.cells()));
        v
    }

    /// Cut away what is selected, as one step. Tables and pictures stay.
    pub fn delete_selected(&self) {
        self.step(|| {
            self.buffer().delete_selection(true, true);
        });
    }

    /// Put the cursor on the line after a block, such as a table.
    pub fn after_block(&self) {
        let b = self.buffer();
        let n = b.iter_at_mark(&b.get_insert()).line();
        if let Some(it) = b.iter_at_line(n + 1) {
            b.place_cursor(&it);
        }
    }

    /// One line with its text.
    pub fn read_line(&self, n: usize) -> Option<Line> {
        let m = self.st.metas.borrow().get(n).filter(|m| m.opaque.is_none()).map(|m| m.line.clone())?;
        let (a, _) = self.line_bounds(n)?;
        let mut e = a;
        if !e.ends_line() {
            e.forward_to_line_end();
        }
        Some(self.read_runs(m, a, &e))
    }

    /// Put a line before line `n`.
    pub fn put_line(&self, n: usize, l: &Line) {
        let b = self.buffer();
        let count = self.st.metas.borrow().len();
        if n >= count {
            // Only in cells, which have no spare line.
            b.insert(&mut b.end_iter(), "\n");
        }
        let n = n.min(count);
        let Some((a, _)) = self.line_bounds(n) else { return };
        let start = a.offset();
        let text = l.text().replace(['\n', '\r', '\u{2029}'], "\u{2028}");
        b.insert(&mut b.iter_at_offset(start), &if n >= count { text } else { format!("{text}\n") });
        let mut at = start;
        for r in &l.runs {
            let end = at + r.text.chars().count() as i32;
            restyle_text(&b, &b.iter_at_offset(at), &b.iter_at_offset(end), &r.style);
            at = end;
        }
        if let Some(m) = self.st.metas.borrow_mut().get_mut(n) {
            let mut line = Line { runs: vec![], data_id: String::new(), ..l.clone() };
            if self.st.parent.is_some() && line.kind.is_list() {
                line.kind = Kind::Para;
                line.indent = 0;
            }
            *m = Meta { line, unit: new_id(), ..Meta::default() };
        }
        self.restyle(n, n + 1);
    }

    /// Move the selected paragraphs up or down. False when something that is
    /// not text, or nothing, is in the way.
    pub fn move_lines(&self, up: bool) -> bool {
        let (a, b) = self.selected_lines();
        // The spare line stays last.
        let last = self.st.metas.borrow().len() - self.st.parent.is_none() as usize;
        if (up && a == 0) || (!up && b + 1 >= last) || self.st.parent.is_some() {
            return false;
        }
        let from = if up { a - 1 } else { b + 1 };
        let Some(l) = self.read_line(from) else { return false };
        let buf = self.buffer();
        self.step(|| {
            let (mut x, mut y) = self.line_bounds(from).unwrap();
            buf.delete(&mut x, &mut y);
            self.put_line(if up { b } else { a }, &l);
        });
        true
    }

    /// Ctrl+A: first the paragraph, then all of the text. False when that is
    /// selected already.
    pub fn select_more(&self) -> bool {
        let b = self.buffer();
        let (x, y) = b.selection_bounds().unwrap_or_else(|| {
            let i = b.iter_at_mark(&b.get_insert());
            (i, i)
        });
        let (first, last) = self.selected_lines();
        let (Some((p, _)), Some((mut q, _))) = (self.line_bounds(first), self.line_bounds(last)) else { return false };
        if !q.ends_line() {
            q.forward_to_line_end();
        }
        if p < q && (x > p || y < q) {
            b.select_range(&p, &q);
            return true;
        }
        let (s, e) = b.bounds();
        if x == s && y == e {
            return false;
        }
        b.select_range(&s, &e);
        true
    }

    /// The selection as units, for the clipboard.
    pub fn selected_units(&self) -> Vec<Unit> {
        let Some((a, b)) = self.buffer().selection_bounds() else { return vec![] };
        let mut out: Vec<Unit> = vec![];
        for n in a.line()..=b.line() {
            let Some((s, _)) = self.line_bounds(n as usize) else { break };
            let mut e = s;
            if !e.ends_line() {
                e.forward_to_line_end();
            }
            let (s, e) = (s.max(a), e.min(b));
            let metas = self.st.metas.borrow();
            let Some(m) = metas.get(n as usize) else { break };
            if let Some(t) = &m.table {
                out.push(Unit { id: String::new(), body: Body::Table(t.get()) });
                continue;
            }
            // The last line only counts when some of it is selected.
            if m.opaque.is_some() || (n == b.line() && n > a.line() && s == e) {
                continue;
            }
            let l = self.read_runs(m.line.clone(), s, &e);
            match (l.kind.is_list(), out.last_mut()) {
                (true, Some(Unit { body: Body::List(ls), .. })) if l.indent > 0 || ls[0].kind == l.kind => ls.push(l),
                (true, _) => out.push(Unit { id: String::new(), body: Body::List(vec![Line { indent: 0, ..l }]) }),
                _ => out.push(Unit { id: String::new(), body: Body::Text(l) }),
            }
        }
        out
    }

    /// Insert lines at the cursor, replacing the selection.
    pub fn paste_lines(&self, lines: &[Line]) {
        let b = self.buffer();
        let Some((first, rest)) = lines.split_first() else { return };
        self.step(|| {
            b.delete_selection(true, true);
            let it = b.iter_at_mark(&b.get_insert());
            let n = it.line() as usize;
            let plain = first.kind == Kind::Para && first.tag.is_empty();
            if rest.is_empty() && plain {
                // Part of a sentence goes into the sentence.
                let mut at = it.offset();
                b.insert(&mut b.iter_at_offset(at), &first.text());
                for r in &first.runs {
                    let end = at + r.text.chars().count() as i32;
                    restyle_text(&b, &b.iter_at_offset(at), &b.iter_at_offset(end), &r.style);
                    at = end;
                }
                return b.place_cursor(&b.iter_at_offset(at));
            }
            let empty = it.starts_line() && it.ends_line();
            let at = if it.starts_line() {
                n
            } else {
                if !it.ends_line() {
                    b.insert(&mut b.iter_at_offset(it.offset()), "\n");
                }
                n + 1
            };
            for (k, l) in lines.iter().enumerate() {
                self.put_line(at + k, l);
            }
            let end = at + lines.len();
            // The empty line this went into is not needed any more.
            let spare = end + 1 >= self.st.metas.borrow().len() + self.st.parent.is_some() as usize;
            if empty
                && !spare
                && let Some((mut x, mut y)) = self.line_bounds(end)
            {
                if x == y {
                    x.backward_char();
                }
                b.delete(&mut x, &mut y);
            }
            if let Some((mut e, _)) = self.line_bounds(end - 1) {
                if !e.ends_line() {
                    e.forward_to_line_end();
                }
                b.place_cursor(&e);
            }
        });
    }
}
