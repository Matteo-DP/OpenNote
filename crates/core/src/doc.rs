//! The page model. A page holds positioned items; an outline holds units.
//!
//! A *unit* is the smallest thing the service lets us replace: a paragraph, a
//! heading, or a whole list. Anything we cannot represent exactly becomes
//! `Body::Opaque`, which is displayed but never edited or written back.
use crate::ink::{self, Stroke};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub title: String,
    pub items: Vec<Item>,
    /// The service reported content (usually ink) that it left out of the HTML.
    pub has_hidden: bool,
    #[serde(default)]
    pub ink: Vec<Stroke>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// True for text outlines, false for a free-standing image or file.
    pub outline: bool,
    pub units: Vec<Unit>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    /// Server id, or `new:…` for units the server has not seen yet.
    pub id: String,
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Body {
    Text(Line),
    List(Vec<Line>),
    Opaque(View),
}

/// How to display a unit that we do not edit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum View {
    Image {
        src: String,
        w: f32,
        h: f32,
        alt: String,
    },
    File {
        name: String,
        url: String,
        #[serde(default)]
        mime: String,
    },
    Table(Vec<Vec<String>>),
    Text(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Para,
    Head(u8),
    Bullet,
    Number,
}

impl Kind {
    pub fn is_list(self) -> bool {
        matches!(self, Kind::Bullet | Kind::Number)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub kind: Kind,
    pub indent: u8,
    /// Raw `data-tag`, e.g. `to-do` or `to-do:completed,important`.
    pub tag: String,
    /// Raw block-level CSS, preserved as is.
    pub css: String,
    pub data_id: String,
    pub runs: Vec<Run>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// 1 superscript, -1 subscript.
    pub script: i8,
    /// Remaining inline CSS (colour, font…), preserved as is.
    pub css: String,
    pub href: String,
}

impl Line {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
    /// Append text, joining it to the previous run when the style matches.
    pub fn push(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        match self.runs.last_mut() {
            Some(r) if r.style == style => r.text.push_str(text),
            _ => self.runs.push(Run { text: text.into(), style }),
        }
    }
    /// `Some(done)` when the line carries a to-do tag.
    pub fn todo(&self) -> Option<bool> {
        self.tag.split(',').find_map(|t| match t.trim() {
            "to-do" => Some(false),
            "to-do:completed" => Some(true),
            _ => None,
        })
    }
    pub fn set_todo(&mut self, state: Option<bool>) {
        let mut tags: Vec<&str> = self
            .tag
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty() && !matches!(*t, "to-do" | "to-do:completed"))
            .collect();
        match state {
            Some(true) => tags.insert(0, "to-do:completed"),
            Some(false) => tags.insert(0, "to-do"),
            None => {}
        }
        self.tag = tags.join(",");
    }
    fn same(&self, o: &Line) -> bool {
        self.kind == o.kind
            && self.indent == o.indent
            && self.tag == o.tag
            && self.css == o.css
            && self.runs.len() == o.runs.len()
            && self.runs.iter().zip(&o.runs).all(|(a, b)| a.style == b.style && same_text(&a.text, &b.text))
    }
}

/// Runs of spaces travel as no-break spaces, so treat the two as equal.
fn same_text(a: &str, b: &str) -> bool {
    let n = |c: char| if c == '\u{a0}' { ' ' } else { c };
    a.chars().map(n).eq(b.chars().map(n))
}

impl Unit {
    pub fn lines(&self) -> &[Line] {
        match &self.body {
            Body::Text(l) => std::slice::from_ref(l),
            Body::List(l) => l,
            Body::Opaque(_) => &[],
        }
    }
    pub fn is_opaque(&self) -> bool {
        matches!(self.body, Body::Opaque(_))
    }
    pub fn is_blank(&self) -> bool {
        !self.is_opaque() && self.lines().iter().all(|l| l.text().trim().is_empty())
    }
    /// Same content, ignoring ids.
    pub fn same(&self, o: &Unit) -> bool {
        match (&self.body, &o.body) {
            (Body::Opaque(a), Body::Opaque(b)) => a == b,
            (Body::Text(a), Body::Text(b)) => a.same(b),
            (Body::List(a), Body::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b)),
            _ => false,
        }
    }
    pub fn plain(&self, out: &mut String) {
        match &self.body {
            Body::Opaque(View::Text(t)) => out.push_str(t),
            Body::Opaque(View::Image { alt, .. }) => out.push_str(alt),
            Body::Opaque(View::File { name, .. }) => out.push_str(name),
            Body::Opaque(View::Table(rows)) => {
                for c in rows.iter().flatten() {
                    out.push_str(c);
                    out.push(' ');
                }
            }
            _ => {
                for l in self.lines() {
                    for r in &l.runs {
                        out.push_str(&r.text);
                    }
                    out.push('\n');
                }
            }
        }
        out.push('\n');
    }
}

impl Doc {
    pub fn blank(title: &str) -> Doc {
        Doc {
            title: title.into(),
            items: vec![Item {
                id: "new:outline".into(),
                x: 48.0,
                y: 120.0,
                w: 624.0,
                outline: true,
                units: vec![Unit { id: "new:first".into(), body: Body::Text(Line::default()) }],
            }],
            has_hidden: false,
            ink: vec![],
        }
    }
    pub fn units(&self) -> impl Iterator<Item = &Unit> {
        self.items.iter().flat_map(|i| &i.units)
    }
    /// Resources a new version of this page must carry along, in page order.
    pub fn attachments(&self) -> Vec<&str> {
        self.units()
            .filter_map(|u| match &u.body {
                Body::Opaque(View::Image { src, .. }) => Some(src.as_str()),
                Body::Opaque(View::File { url, .. }) => Some(url.as_str()),
                _ => None,
            })
            .collect()
    }
    /// Whether a new page can hold everything on this one.
    pub fn portable(&self) -> bool {
        self.units().all(|u| !matches!(u.body, Body::Opaque(View::Text(_))))
            && self.attachments().iter().all(|a| !a.is_empty())
    }
    /// The words on the page, without picture descriptions and file names,
    /// which the service may change.
    pub fn words(&self) -> Vec<String> {
        let mut s = String::new();
        self.units()
            .filter(|u| !matches!(u.body, Body::Opaque(View::Image { .. } | View::File { .. })))
            .for_each(|u| u.plain(&mut s));
        s.split_whitespace().map(String::from).collect()
    }
    pub fn plain(&self) -> String {
        let mut s = String::new();
        self.units().for_each(|u| u.plain(&mut s));
        s
    }
    pub fn same(&self, o: &Doc) -> bool {
        ink::same(&self.ink, &o.ink) && self.same_text(o)
    }
    /// Same apart from handwriting.
    pub fn same_text(&self, o: &Doc) -> bool {
        self.title == o.title
            && self.items.len() == o.items.len()
            && self.items.iter().zip(&o.items).all(|(a, b)| {
                (a.x, a.y, a.w) == (b.x, b.y, b.w)
                    && a.units.len() == b.units.len()
                    && a.units.iter().zip(&b.units).all(|(a, b)| a.same(b))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todo_state_keeps_other_tags() {
        let mut l = Line { tag: "important,to-do".into(), ..Default::default() };
        assert_eq!(l.todo(), Some(false));
        l.set_todo(Some(true));
        assert_eq!((l.todo(), l.tag.as_str()), (Some(true), "to-do:completed,important"));
        l.set_todo(None);
        assert_eq!(l.tag, "important");
    }

    #[test]
    fn equal_styles_join_into_one_run() {
        let mut l = Line::default();
        l.push("a", Style::default());
        l.push("b", Style::default());
        l.push("", Style { bold: true, ..Default::default() });
        l.push("c", Style { bold: true, ..Default::default() });
        assert_eq!((l.runs.len(), l.text().as_str()), (2, "abc"));
    }
}
