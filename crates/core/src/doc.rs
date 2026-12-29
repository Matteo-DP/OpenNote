//! The page model. A page holds positioned items; an outline holds units.
//!
//! A *unit* is the smallest thing the service lets us replace: a paragraph, a
//! heading, or a whole list. Anything we cannot represent exactly becomes
//! `Body::Opaque`, which is displayed but never edited or written back.
use crate::{
    html,
    ink::{self, Stroke},
};
use serde::{Deserialize, Serialize};

/// Prefix of the address of a file kept by `Store::keep_file`.
pub const LOCAL_FILE: &str = "opennote:";

/// An id that no other computer comes up with, after `start`.
pub fn fresh_id(start: &str) -> String {
    let mut b = [0u8; 10];
    getrandom::fill(&mut b).expect("the system has random numbers");
    b.iter().fold(start.to_string(), |s, b| s + &format!("{b:02x}"))
}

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
    Table(Table),
}

/// A table that can be edited. Tables with merged cells, lists or pictures
/// inside are shown as `View::Table` instead.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Table {
    /// Raw CSS, preserved as is.
    pub css: String,
    pub border: bool,
    pub data_id: String,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub css: String,
    /// Never empty.
    pub lines: Vec<Line>,
}

impl Cell {
    pub fn blank() -> Cell {
        Cell { css: String::new(), lines: vec![Line::default()] }
    }
}

impl Table {
    pub fn blank(rows: usize, cols: usize) -> Table {
        Table { border: true, rows: vec![vec![Cell::blank(); cols]; rows], ..Default::default() }
    }
    fn same(&self, o: &Table) -> bool {
        self.css == o.css
            && self.border == o.border
            && self.rows.len() == o.rows.len()
            && self.rows.iter().zip(&o.rows).all(|(a, b)| {
                a.len() == b.len()
                    && a.iter().zip(b).all(|(a, b)| {
                        a.css == b.css
                            && a.lines.len() == b.lines.len()
                            && a.lines.iter().zip(&b.lines).all(|(a, b)| a.same(b))
                    })
            })
    }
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
    /// An online video, by the address of its page.
    Video {
        url: String,
        w: f32,
        h: f32,
    },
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
    fn same(&self, o: &Line) -> bool {
        self.kind == o.kind
            && self.indent == o.indent
            && self.tag == o.tag
            && html::same_css(&self.css, &o.css)
            && self.runs.len() == o.runs.len()
            && self.runs.iter().zip(&o.runs).all(|(a, b)| a.style.same(&b.style) && same_text(&a.text, &b.text))
    }
}

impl Style {
    fn same(&self, o: &Style) -> bool {
        self == o || (html::same_css(&self.css, &o.css) && *self == Style { css: self.css.clone(), ..o.clone() })
    }
}

/// Runs of spaces travel as no-break spaces, so treat the two as equal.
fn same_text(a: &str, b: &str) -> bool {
    let n = |c: char| if c == '\u{a0}' { ' ' } else { c };
    a.chars().map(n).eq(b.chars().map(n))
}

impl View {
    /// Looks the same. Addresses and descriptions are left out: the service
    /// changes them with every version of a page.
    pub fn same(&self, o: &View) -> bool {
        match (self, o) {
            (View::Image { w, h, .. }, View::Image { w: w2, h: h2, .. }) => {
                (w - w2).abs() <= 2.0 && (h - h2).abs() <= 2.0
            }
            (View::File { name, .. }, View::File { name: n2, .. }) => name == n2,
            _ => self == o,
        }
    }
}

impl Unit {
    pub fn lines(&self) -> &[Line] {
        match &self.body {
            Body::Text(l) => std::slice::from_ref(l),
            Body::List(l) => l,
            Body::Opaque(_) | Body::Table(_) => &[],
        }
    }
    pub fn is_opaque(&self) -> bool {
        matches!(self.body, Body::Opaque(_))
    }
    pub fn is_blank(&self) -> bool {
        matches!(self.body, Body::Text(_) | Body::List(_)) && self.lines().iter().all(|l| l.text().trim().is_empty())
    }
    /// Same content, ignoring ids.
    pub fn same(&self, o: &Unit) -> bool {
        match (&self.body, &o.body) {
            (Body::Opaque(a), Body::Opaque(b)) => a.same(b),
            (Body::Text(a), Body::Text(b)) => a.same(b),
            (Body::List(a), Body::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b)),
            (Body::Table(a), Body::Table(b)) => a.same(b),
            _ => false,
        }
    }
    /// A picture, file or video that was added here and is not on the server.
    pub fn is_added(&self) -> bool {
        self.id.starts_with("new:")
            && match &self.body {
                Body::Opaque(View::Image { src: a, .. } | View::File { url: a, .. }) => a.starts_with(LOCAL_FILE),
                Body::Opaque(View::Video { .. }) => true,
                _ => false,
            }
    }
    pub fn plain(&self, out: &mut String) {
        match &self.body {
            Body::Opaque(View::Text(t)) => out.push_str(t),
            Body::Opaque(View::Image { alt, .. }) => out.push_str(alt),
            Body::Opaque(View::File { name, .. }) => out.push_str(name),
            Body::Opaque(View::Video { url, .. }) => out.push_str(url),
            Body::Table(t) => {
                for l in t.rows.iter().flatten().flat_map(|c| &c.lines) {
                    l.runs.iter().for_each(|r| out.push_str(&r.text));
                    out.push(' ');
                }
            }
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
    pub fn is_picture(&self, address: &str) -> bool {
        self.units().any(|u| matches!(&u.body, Body::Opaque(View::Image { src, .. }) if src == address))
    }
    /// Give attachments another address where `f` has one.
    pub fn map_attachments(&mut self, f: impl Fn(&str) -> Option<String>) {
        for u in self.items.iter_mut().flat_map(|i| &mut i.units) {
            if let Body::Opaque(View::Image { src: a, .. } | View::File { url: a, .. }) = &mut u.body
                && let Some(b) = f(a)
            {
                *a = b;
            }
        }
    }
    /// Pairs of (address here, address there) for resources that are certainly
    /// the same in another version: same kind, size and place.
    pub fn matching_attachments<'a>(&'a self, o: &'a Doc) -> Vec<(&'a str, &'a str)> {
        let list = |d: &'a Doc| {
            d.items
                .iter()
                .flat_map(|i| i.units.iter().map(move |u| (i, u)))
                .filter_map(|(i, u)| match &u.body {
                    Body::Opaque(v @ (View::Image { src: a, .. } | View::File { url: a, .. })) => {
                        Some((i, v, a.as_str()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let (a, b) = (list(self), list(o));
        if a.len() != b.len() {
            return vec![];
        }
        let near = |a: &Item, b: &Item| (a.x - b.x).abs() <= 2.0 && (a.y - b.y).abs() <= 2.0;
        a.iter()
            .enumerate()
            .filter_map(|(k, x)| {
                // By place, and by order where several are in one text box.
                let nth = a[..k].iter().filter(|o| near(o.0, x.0)).count();
                let y = b.iter().filter(|o| near(x.0, o.0)).nth(nth)?;
                x.1.same(y.1).then_some((x.2, y.2))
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
            .filter(|u| !matches!(u.body, Body::Opaque(View::Image { .. } | View::File { .. } | View::Video { .. })))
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
    fn equal_styles_join_into_one_run() {
        let mut l = Line::default();
        l.push("a", Style::default());
        l.push("b", Style::default());
        l.push("", Style { bold: true, ..Default::default() });
        l.push("c", Style { bold: true, ..Default::default() });
        assert_eq!((l.runs.len(), l.text().as_str()), (2, "abc"));
    }

    #[test]
    fn attachments_match_only_when_certain() {
        let pic = |src: &str, y: f32, w: f32| Item {
            y,
            units: vec![Unit {
                id: String::new(),
                body: Body::Opaque(View::Image { src: src.into(), w, h: 10.0, alt: String::new() }),
            }],
            ..Default::default()
        };
        let doc = |v: Vec<Item>| Doc { items: v, ..Default::default() };
        let a = doc(vec![pic("1", 0.0, 50.0), pic("2", 90.0, 50.0)]);
        assert_eq!(
            a.matching_attachments(&doc(vec![pic("x", 1.0, 50.0), pic("y", 90.0, 51.0)])),
            [("1", "x"), ("2", "y")]
        );
        assert_eq!(
            a.matching_attachments(&doc(vec![pic("y", 90.0, 50.0), pic("x", 0.0, 50.0)])),
            [("1", "x"), ("2", "y")],
            "in another order"
        );
        let moved = doc(vec![pic("x", 0.0, 50.0), pic("y", 80.0, 50.0)]);
        assert_eq!(a.matching_attachments(&moved), [("1", "x")], "one was moved");
        assert_eq!(a.matching_attachments(&doc(vec![pic("x", 0.0, 50.0)])), [], "one is missing");
        assert!(a.same(&doc(vec![pic("x", 0.0, 50.0), pic("y", 90.0, 50.0)])), "new addresses are not a change");
    }
}
