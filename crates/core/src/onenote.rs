//! Import notebooks and sections from OneNote's own files.
//!
//! `.onepkg` is a whole notebook in one file, `.onetoc2` the index in the
//! folder of a notebook, and `.one` a single section. `onenote_parser` reads
//! them; this file turns the result into pages. Everything is read before the
//! store changes, so a file that cannot be read leaves nothing behind.
use crate::{
    Error, Result,
    doc::*,
    ink::{FULL, PX, Stroke},
    picture,
    store::{NewPage, Node, NodeKind, Store, is_own, local_id},
    tags::TAGS,
};
use onenote_parser::{
    Parser,
    contents::{Content, EmbeddedFile, EmbeddedObject, Image, Ink, NoteTag, OutlineElement, OutlineItem, RichText},
    page::{Page, PageContent},
    property::{
        common::ColorRef,
        note_tag::NoteTagShape,
        rich_text::{ParagraphAlignment, ParagraphStyling},
    },
    section::{Section, SectionEntry},
};
use std::{
    io::Read,
    path::{Path, PathBuf},
};
use typed_path::{PathType, TypedPath};

/// Positions in the files are in half inches.
const HALF_INCH: f32 = 48.0;
/// The largest file that can be sent along with a page.
const FILE_LIMIT: u64 = 3_800_000;
/// What a line of text takes, to place handwriting between paragraphs.
const LINE: f32 = 20.0;
/// Marks a numbered list in the format of its numbers.
const NUMBERED: char = '\u{fffd}';
/// The value for a highlighter in the way a stroke covers others.
const MASK_PEN: u8 = 9;

#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    /// The notebook or section that was made.
    pub node: Node,
    pub sections: usize,
    pub pages: usize,
    pub strokes: usize,
    /// Pictures and attached files.
    pub files: usize,
    /// What could not be taken over, for the user to read.
    pub notes: Vec<String>,
}

/// Whether this looks like a file that `import` reads.
pub fn is_onenote(file: &Path) -> bool {
    let name = file.file_name().map_or(String::new(), |n| n.to_string_lossy().to_lowercase());
    [".one", ".onepkg"].iter().any(|e| name.ends_with(e)) || is_index(file)
}

/// The index can be called just `.onetoc2`, which is no extension to `Path`.
fn is_index(file: &Path) -> bool {
    file.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().ends_with(".onetoc2"))
}

/// Characters that the service refuses in names.
pub const BAD_IN_NAMES: &str = "?*\\/:<>|&#'%~\"";
pub const LONGEST_NAME: usize = 50;

/// A name that the service accepts and that is not in use yet.
pub fn good_name(name: &str, taken: &[String]) -> String {
    let clean: String =
        name.chars().map(|c| if c.is_control() || BAD_IN_NAMES.contains(c) { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let base = if clean.is_empty() { "Imported".to_string() } else { clean };
    let cut = |n: usize| base.chars().take(n).collect::<String>().trim_end().to_string();
    let used = |n: &str| taken.iter().any(|t| t.to_lowercase() == n.to_lowercase());
    let plain = cut(LONGEST_NAME);
    if !used(&plain) {
        return plain;
    }
    (2..).map(|n| format!("{} ({n})", cut(LONGEST_NAME - 8))).find(|n| !used(n)).unwrap_or(plain)
}

/// Import a file. A single section goes into the notebook or group `into`, or
/// into a notebook of its own when that does not exist. If `into` starts with
/// `OWN`, a new notebook is one of our own.
pub fn import(store: &mut Store, into: &str, file: &Path) -> Result<Imported> {
    let file = std::path::absolute(file)?;
    let mut start = [0u8; 4];
    let n = std::fs::File::open(&file)?.read(&mut start)?;
    let stem = |p: &Path| p.file_stem().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    let parser = Parser::new();
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(file.as_os_str());
    let path = TypedPath::new(bytes, PathType::Unix);
    let index = is_index(&file);
    let bad = |e: onenote_parser::errors::Error| Error::Other(format!("this OneNote file cannot be read: {e}"));

    let mut b = Builder { store, nodes: vec![], pages: vec![], notes: vec![] };
    if &start[..n] == b"PK\x03\x04" {
        return Err(Error::Other("unpack this archive first, then import the .onetoc2 file in it".into()));
    } else if &start[..n] == b"MSCF" || index {
        let (book, name) = if index {
            // Named after its folder; the index has the same name everywhere.
            (parser.parse_notebook(path), file.parent().and_then(Path::file_name).map(PathBuf::from))
        } else {
            (parser.parse_package(path), Some(PathBuf::from(stem(&file))))
        };
        let book = book.map_err(bad)?;
        // The parser leaves out sections it cannot read, and says so here.
        b.notes.extend(book.report().warnings().iter().map(|w| w.message().to_string()));
        let id = b.node(NodeKind::Notebook, "", &name.unwrap_or_default().to_string_lossy())?;
        b.entries(&id, book.entries())?;
    } else {
        let section = parser.parse_section(path).map_err(bad)?;
        let known = b.store.nodes()?.iter().any(|n| n.id == into && n.kind != NodeKind::Section);
        let name = Some(section.display_name()).filter(|n| !n.trim().is_empty()).map_or(stem(&file), String::from);
        let parent = if known { into.to_string() } else { b.node(NodeKind::Notebook, "", &name)? };
        b.section(&parent, &section, &name)?;
    }
    let Builder { nodes, pages, mut notes, .. } = b;
    let sections = nodes.iter().filter(|n| n.kind == NodeKind::Section).count();
    if sections == 0 {
        let why = notes.first().map_or(String::new(), |n| format!(": {n}"));
        return Err(Error::Other(format!("no sections could be read from this notebook{why}")));
    }
    notes.dedup();
    let strokes = pages.iter().map(|p| p.doc.ink.len()).sum();
    let files = pages.iter().map(|p| p.doc.attachments().len()).sum();
    let mut node = nodes[0].clone();
    if is_own(into) {
        let ids = store.add_own_tree(&nodes, &pages)?;
        node.id.clone_from(&ids[&node.id]);
    } else {
        store.add_tree(&nodes, &pages)?;
    }
    Ok(Imported { node, sections, pages: pages.len(), strokes, files, notes })
}

struct Builder<'a> {
    store: &'a Store,
    nodes: Vec<Node>,
    pages: Vec<NewPage>,
    notes: Vec<String>,
}

impl Builder<'_> {
    fn node(&mut self, kind: NodeKind, parent: &str, name: &str) -> Result<String> {
        let here = self.store.nodes()?;
        let taken: Vec<_> =
            here.iter().chain(&self.nodes).filter(|n| n.parent == parent).map(|n| n.name.clone()).collect();
        let id = local_id()?;
        let name = good_name(name, &taken);
        self.nodes.push(Node { id: id.clone(), kind, parent: parent.into(), name, modified: String::new() });
        Ok(id)
    }

    fn entries(&mut self, parent: &str, entries: &[SectionEntry]) -> Result<()> {
        for e in entries {
            match e {
                SectionEntry::Section(s) => self.section(parent, s, s.display_name())?,
                SectionEntry::SectionGroup(g) => {
                    let id = self.node(NodeKind::Group, parent, g.display_name())?;
                    self.entries(&id, g.entries())?;
                }
            }
        }
        Ok(())
    }

    fn section(&mut self, parent: &str, s: &Section, name: &str) -> Result<()> {
        let id = self.node(NodeKind::Section, parent, name)?;
        for p in s.page_series().iter().flat_map(|s| s.pages()) {
            let mut w = Writer { store: self.store, doc: Doc::default(), notes: vec![], count: 0 };
            w.page(p)?;
            let title = if w.doc.title.is_empty() { "a page without a title" } else { &w.doc.title };
            self.notes.extend(w.notes.iter().map(|n| format!("{title}: {n}")));
            let t = p.created_time();
            let created = format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
                t.year(),
                t.month() as u8,
                t.day(),
                t.hour(),
                t.minute(),
                t.second()
            );
            let level = p.level().saturating_sub(1).clamp(0, 2) as u8;
            self.pages.push(NewPage { section: id.clone(), doc: w.doc, created, level });
        }
        Ok(())
    }
}

/// Writes one page.
struct Writer<'a> {
    store: &'a Store,
    doc: Doc,
    notes: Vec<String>,
    count: usize,
}

/// A text box being filled. Handwriting between paragraphs has a fixed place
/// on our pages, so the box is cut there and goes on below it.
struct Flow {
    x: f32,
    w: f32,
    /// Where the units collected so far begin, and about where they end.
    top: f32,
    y: f32,
    units: Vec<Unit>,
}

/// Text without what only OneNote understands. Line breaks become the
/// character that `html` writes as a break.
fn clean(c: char) -> Option<char> {
    match c {
        '\u{b}' | '\n' | '\r' | '\u{2028}' | '\u{2029}' => Some('\u{2028}'),
        '\t' => Some('\t'),
        '\u{fffc}' | '\u{fdd0}'..='\u{fdef}' => None,
        c if c.is_control() => None,
        c => Some(c),
    }
}

fn flat(s: &str) -> String {
    s.chars().filter_map(clean).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn rgb(c: Option<ColorRef>) -> Option<String> {
    match c {
        Some(ColorRef::Manual { r, g, b }) => Some(format!("#{r:02x}{g:02x}{b:02x}")),
        _ => None,
    }
}

/// The CSS properties of a style, in the order the service writes them.
fn look(s: &ParagraphStyling) -> [(&'static str, Option<String>); 4] {
    let font =
        s.font().map(|f| f.chars().filter(|c| !c.is_control() && !";:\"'<>&{}".contains(*c)).collect::<String>());
    [
        ("font-family", font.filter(|f| !f.trim().is_empty())),
        ("font-size", s.font_size().filter(|n| *n > 0).map(|n| format!("{}pt", n as f32 / 2.0))),
        ("color", rgb(s.font_color())),
        ("background-color", rgb(s.highlight())),
    ]
}

fn css<'a>(v: impl IntoIterator<Item = &'a (&'static str, Option<String>)>) -> String {
    v.into_iter().filter_map(|(k, v)| Some(format!("{k}:{}", v.as_ref()?))).collect::<Vec<_>>().join(";")
}

/// The text of a paragraph with its formatting, without list and tags.
fn line(t: &RichText) -> Line {
    let base = t.paragraph_style();
    let mut whole = look(base);
    for (d, plain) in whole.iter_mut().zip(["Calibri", "11pt"]) {
        d.1.take_if(|v| v == plain);
    }
    let mut l = Line { css: css(&whole), ..Default::default() };
    let align = match t.paragraph_alignment() {
        ParagraphAlignment::Center => "center",
        ParagraphAlignment::Right => "right",
        _ => "",
    };
    if !align.is_empty() {
        l.css = crate::html::with_css(&l.css, "text-align", Some(align));
    }
    if let Some(n @ 1..=6) = base.style_id().and_then(|s| s.strip_prefix('h')).and_then(|n| n.parse().ok()) {
        l.kind = Kind::Head(n);
    }
    let base_look = look(base);
    let styles: Vec<(Style, bool)> = t
        .text_run_formatting()
        .iter()
        .map(|s| {
            let own: Vec<_> = look(s).into_iter().zip(&base_look).filter(|(a, b)| a != *b).map(|p| p.0).collect();
            let style = Style {
                bold: s.bold() || base.bold(),
                italic: s.italic() || base.italic(),
                underline: s.underline() || base.underline(),
                strike: s.strikethrough() || base.strikethrough(),
                script: s.superscript() as i8 - s.subscript() as i8,
                css: css(&own),
                href: String::new(),
            };
            (style, s.hidden())
        })
        .collect();
    let (links, ends) = (t.hyperlinks(), t.text_run_indices());
    let plain = Style { bold: base.bold(), italic: base.italic(), underline: base.underline(), ..Default::default() };
    // Places are counted in UTF-16.
    let (mut at, mut run) = (0u32, 0);
    let mut buf = [0u8; 4];
    for c in t.text().chars() {
        while ends.get(run).is_some_and(|e| at >= *e) {
            run += 1;
        }
        let (style, hidden) = styles.get(run).map_or((&plain, false), |s| (&s.0, s.1));
        if let Some(c) = clean(c).filter(|_| !hidden) {
            let href = links.iter().find(|l| (l.start()..l.end()).contains(&at)).map_or("", |l| l.target());
            match l.runs.last_mut() {
                Some(r) if r.style.href == href && Style { href: String::new(), ..r.style.clone() } == *style => {
                    r.text.push(c)
                }
                _ => l.push(c.encode_utf8(&mut buf), Style { href: href.into(), ..style.clone() }),
            }
        }
        at += c.len_utf16() as u32;
    }
    l
}

/// The service knows a fixed set of tags. Those with a name are found by it;
/// other languages have only the shape in common.
fn tag_id(label: &str, shape: NoteTagShape) -> Option<&'static str> {
    use NoteTagShape::*;
    let key = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    if let Some(t) = TAGS.iter().find(|t| key(t.name) == key(label)) {
        return Some(t.id);
    }
    Some(match shape {
        GreenCheckBox | YellowCheckBox | BlueCheckBox => "to-do",
        YellowStar => "important",
        QuestionMark => "question",
        HighPriority => "critical",
        LightBulb => "idea",
        Home => "address",
        _ => return None,
    })
}

fn add_tags(l: &mut Line, tags: &[NoteTag]) {
    for t in tags {
        let Some(d) = t.definition() else { continue };
        match tag_id(d.label(), d.shape()) {
            Some(id) => l.set_tag(id, Some(t.item_status().completed())),
            // A tag of the user's own: at least keep what it said.
            None if !flat(d.label()).is_empty() => {
                l.runs.insert(0, Run { text: format!("[{}] ", flat(d.label())), style: Style::default() })
            }
            None => {}
        }
    }
}

fn tall(l: &Line, w: f32) -> f32 {
    let size = crate::html::px(&l.css, "font-size").unwrap_or(LINE * 0.75);
    let across = (w / (size * 0.5)).max(1.0);
    let rows: f32 = l.text().split('\u{2028}').map(|t| (t.chars().count() as f32 / across).ceil().max(1.0)).sum();
    rows * size * (LINE / 14.67)
}

/// Left, top, right and bottom of all strokes, in ink units.
fn bounds(v: &[Stroke]) -> Option<(i32, i32, i32, i32)> {
    v.iter().map(Stroke::bounds).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
}

/// Strokes with their place: (x, y) in ink units, plus that of each group.
fn strokes(i: &Ink, (x, y): (f32, f32), out: &mut Vec<Stroke>) {
    let at = |o: Option<f32>| o.unwrap_or(0.0) * HALF_INCH / PX;
    let (x, y) = (x + at(i.offset_horizontal()), y + at(i.offset_vertical()));
    for s in i.ink_strokes() {
        let (path, force) = (s.absolute_path(), s.pressure());
        // Without pressure, or with none that was measured, the pen is even.
        let measured = force.len() == path.len() && force.iter().any(|f| *f > 0);
        let pts: Vec<_> = path
            .iter()
            .enumerate()
            .map(|(n, p)| {
                let f = if measured { force[n].clamp(0, FULL as i64) as u16 } else { FULL };
                ((x + p.x()).round() as i32, (y + p.y()).round() as i32, f)
            })
            .collect();
        // Far outside any page: damaged.
        if pts.is_empty() || pts.iter().any(|p| p.0.unsigned_abs() > 9_999_999 || p.1.unsigned_abs() > 9_999_999) {
            continue;
        }
        let [r, g, b, _] = s.color().unwrap_or(0).to_le_bytes();
        let size = |v: f32| v.round().clamp(1.0, 5000.0) as u32;
        out.push(Stroke {
            id: String::new(),
            pts,
            width: size(s.width()),
            height: size(s.height()),
            color: format!("#{r:02X}{g:02X}{b:02X}"),
            transparency: s.transparency().unwrap_or(0) as u16,
            highlighter: s.raster_operation() == Some(MASK_PEN),
            rect: s.pen_tip() == Some(1),
        });
    }
    i.child_groups().iter().for_each(|c| strokes(c, (x, y), out));
}

/// Handwriting that OneNote arranged like text: words after each other, with
/// spaces and line breaks. The first word starts at (0, 0).
fn written(objects: &[EmbeddedObject], width: f32) -> Vec<Stroke> {
    let (mut out, mut x, mut top) = (vec![], 0.0f32, 0.0f32);
    let mut row: Vec<(f32, f32, Vec<Stroke>)> = vec![]; // left, height, word
    let gap = 100.0;
    let mut finish = |row: &mut Vec<(f32, f32, Vec<Stroke>)>, top: &mut f32| {
        let high = row.iter().map(|w| w.1).fold(0.0, f32::max);
        for (left, h, word) in row.drain(..) {
            // Words stand on the same line.
            let by = (left.round() as i32, (*top + high - h).round() as i32);
            out.extend(word.into_iter().map(|mut s| {
                s.pts.iter_mut().for_each(|p| (p.0, p.1) = (p.0 + by.0, p.1 + by.1));
                s
            }));
        }
        *top += if high > 0.0 { high + gap } else { LINE / PX };
    };
    for o in objects {
        match o {
            EmbeddedObject::Ink(c) => {
                let mut word = vec![];
                strokes(c.ink(), (0.0, 0.0), &mut word);
                let Some(b) = bounds(&word) else { continue };
                word.iter_mut().flat_map(|s| &mut s.pts).for_each(|p| (p.0, p.1) = (p.0 - b.0, p.1 - b.1));
                let (w, h) = ((b.2 - b.0) as f32, (b.3 - b.1) as f32);
                if x > 0.0 && x + w > width {
                    finish(&mut row, &mut top);
                    x = 0.0;
                }
                row.push((x, h, word));
                x += w;
            }
            EmbeddedObject::InkSpace(s) => x += s.width().max(0.0) * HALF_INCH / PX,
            EmbeddedObject::InkLineBreak => {
                finish(&mut row, &mut top);
                x = 0.0;
            }
        }
    }
    finish(&mut row, &mut top);
    out
}

impl Writer<'_> {
    fn id(&mut self) -> String {
        self.count += 1;
        format!("new:{}", self.count)
    }

    fn unit(&mut self, body: Body) -> Unit {
        Unit { id: self.id(), body }
    }

    fn page(&mut self, p: &Page) -> Result<()> {
        self.doc.title = flat(p.title_text().unwrap_or_default());
        // A title can be written by hand. Its words are the title already.
        if let Some(t) = p.title() {
            let at = (t.offset_horizontal() * HALF_INCH + 48.0, t.offset_vertical() * HALF_INCH + 24.0);
            for o in t.contents() {
                let mut f = Flow { x: at.0, w: 624.0, top: at.1, y: at.1, units: vec![] };
                self.outline(o.items(), None, &mut f)?;
            }
            self.doc.items.clear();
        }
        for c in p.contents() {
            match c {
                PageContent::Outline(o) => {
                    let (x, y) = place(o.offset_horizontal(), o.offset_vertical());
                    let w = o.layout_max_width().map_or(624.0, |w| (w * HALF_INCH).clamp(48.0, 4000.0));
                    let mut f = Flow { x, w, top: y, y, units: vec![] };
                    self.outline(o.items(), None, &mut f)?;
                    self.close(&mut f);
                }
                PageContent::Image(i) => {
                    let at = place(i.offset_horizontal(), i.offset_vertical());
                    for b in self.image(i)? {
                        self.loose(at, b);
                    }
                }
                PageContent::EmbeddedFile(f) => {
                    let at = place(f.offset_horizontal(), f.offset_vertical());
                    let b = self.file(f)?;
                    self.loose(at, b);
                }
                PageContent::Ink(i) => strokes(i, (0.0, 0.0), &mut self.doc.ink),
                PageContent::Unknown => self.notes.push("a part of an unknown kind was left out".into()),
            }
        }
        if !self.doc.items.iter().any(|i| i.outline) {
            // Somewhere to type.
            let mut b = Doc::blank("").items;
            b.iter_mut().for_each(|i| i.y = 90.0);
            self.doc.items.splice(0..0, b);
        }
        Ok(())
    }

    /// Something that stands on the page by itself.
    fn loose(&mut self, (x, y): (f32, f32), body: Body) {
        // Only pictures and files can stand outside a text box.
        let outline = !matches!(body, Body::Opaque(View::Image { .. } | View::File { .. } | View::Video { .. }));
        let w = match &body {
            Body::Opaque(View::Image { w, .. }) => *w,
            _ => 320.0,
        };
        let u = self.unit(body);
        self.doc.items.push(Item { id: u.id.clone(), x, y, w, outline, units: vec![u] });
    }

    /// End a text box. One without any content is left out.
    fn close(&mut self, f: &mut Flow) {
        let units = std::mem::take(&mut f.units);
        if units.iter().any(|u| !u.is_blank()) {
            let id = self.id();
            self.doc.items.push(Item { id, x: f.x, y: f.top, w: f.w, outline: true, units });
        }
        f.top = f.y;
    }

    fn add(&mut self, f: &mut Flow, body: Body) {
        f.y += match &body {
            Body::Text(l) => tall(l, f.w),
            Body::Opaque(View::Image { h, .. } | View::Video { h, .. }) => *h,
            Body::Table(t) => t
                .rows
                .iter()
                .map(|r| {
                    let w = f.w / r.len().max(1) as f32;
                    r.iter().map(|c| c.lines.iter().map(|l| tall(l, w)).sum()).fold(LINE, f32::max) + 4.0
                })
                .sum(),
            _ => LINE,
        };
        let u = self.unit(body);
        f.units.push(u);
    }

    /// `list` is the depth of the list that these belong to.
    fn outline(&mut self, items: &[OutlineItem], list: Option<u8>, f: &mut Flow) -> Result<()> {
        for i in items {
            match i {
                OutlineItem::Group(g) => self.outline(g.outlines(), list, f)?,
                OutlineItem::Element(e) => {
                    let marks = e.list_contents().first();
                    let numbered = marks.is_some_and(|m| m.list_format().contains(&NUMBERED));
                    let kind = if numbered { Kind::Number } else { Kind::Bullet };
                    let depth = marks.map(|_| list.map_or(0, |d| (d + 1).min(18)));
                    let mut bullet = depth.map(|d| (kind, d));
                    for c in e.contents() {
                        self.content(c, bullet.take(), list.is_some(), f)?;
                    }
                    self.outline(e.children(), depth.or(list), f)?;
                }
            }
        }
        Ok(())
    }

    fn content(&mut self, c: &Content, bullet: Option<(Kind, u8)>, in_list: bool, f: &mut Flow) -> Result<()> {
        match c {
            Content::RichText(t) if !t.embedded_objects().is_empty() => {
                self.ink_here(f, written(t.embedded_objects(), f.w / PX));
            }
            Content::RichText(t) => {
                let mut l = line(t);
                add_tags(&mut l, t.note_tags());
                let last = f.units.last_mut().and_then(|u| match &mut u.body {
                    Body::List(v) => Some(v),
                    _ => None,
                });
                match (bullet, last) {
                    (Some((kind, depth)), last) => {
                        (l.kind, l.indent) = (kind, depth);
                        f.y += tall(&l, f.w);
                        match last {
                            // A list can only go one level deeper at a time.
                            Some(v) => {
                                l.indent = depth.min(v.last().map_or(0, |p| p.indent + 1));
                                v.push(l);
                            }
                            None => {
                                l.indent = 0;
                                let u = self.unit(Body::List(vec![l]));
                                f.units.push(u);
                            }
                        }
                    }
                    // More text under a list item. As a paragraph it would end
                    // the list, and the numbers would start again.
                    (None, Some(v)) if in_list && l.tag.is_empty() && l.kind == Kind::Para => {
                        f.y += tall(&l, f.w);
                        if let Some(p) = v.last_mut().filter(|_| !l.text().trim().is_empty()) {
                            p.push("\u{2028}", Style::default());
                            l.runs.into_iter().for_each(|r| p.push(&r.text, r.style));
                        }
                    }
                    _ => self.add(f, Body::Text(l)),
                }
            }
            Content::Image(i) => {
                for b in self.image(i)? {
                    self.add(f, b);
                }
            }
            Content::EmbeddedFile(e) => {
                let b = self.file(e)?;
                self.add(f, b);
            }
            Content::Ink(i) => {
                let mut v = vec![];
                strokes(i, (0.0, 0.0), &mut v);
                if let Some(b) = bounds(&v) {
                    v.iter_mut().flat_map(|s| &mut s.pts).for_each(|p| (p.0, p.1) = (p.0 - b.0, p.1 - b.1));
                }
                self.ink_here(f, v);
            }
            Content::Table(t) => {
                let mut rest = vec![];
                let mut table = Table { border: t.borders_visible(), ..Default::default() };
                for r in t.contents() {
                    let mut row = vec![];
                    for c in r.contents() {
                        let mut lines = vec![];
                        cell(c.contents(), 0, &mut lines, &mut rest);
                        if lines.is_empty() {
                            lines.push(Line::default());
                        }
                        let css = c
                            .background_color()
                            .filter(|c| c.alpha() > 0)
                            .map(|c| format!("background-color:#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()));
                        row.push(Cell { css: css.unwrap_or_default(), lines });
                    }
                    table.rows.push(row);
                }
                let wide = table.rows.iter().map(Vec::len).max().unwrap_or(0);
                if wide > 0 {
                    table.rows.iter_mut().for_each(|r| r.resize(wide, Cell::blank()));
                    add_tags(&mut table.rows[0][0].lines[0], t.note_tags());
                    self.add(f, Body::Table(table));
                }
                // Tables hold only text here. The rest follows below.
                for c in rest {
                    self.content(c, None, false, f)?;
                }
            }
            Content::Unknown => self.notes.push("a part of an unknown kind was left out".into()),
        }
        Ok(())
    }

    /// Put handwriting where the text is now, and go on below it.
    fn ink_here(&mut self, f: &mut Flow, mut v: Vec<Stroke>) {
        let Some(b) = bounds(&v) else { return };
        self.close(f);
        let by = ((f.x / PX) as i32, (f.y / PX) as i32);
        v.iter_mut().flat_map(|s| &mut s.pts).for_each(|p| (p.0, p.1) = (p.0 + by.0, p.1 + by.1));
        self.doc.ink.extend(v);
        f.y += b.3 as f32 * PX + 8.0;
        f.top = f.y;
    }

    fn image(&mut self, i: &Image) -> Result<Vec<Body>> {
        // Online videos are pictures with an address.
        if let Some(e) = i.embeds().iter().find(|e| e.source_url().starts_with("http")) {
            return Ok(vec![Body::Opaque(View::Video { url: e.source_url().into(), w: 480.0, h: 270.0 })]);
        }
        let mut data = vec![];
        if let Some(mut r) = i.read() {
            r.read_to_end(&mut data)?;
        }
        let mut fit = picture::fit(data.clone());
        // Some kinds come with a copy that browsers can show.
        if let Some(p) = i.web_picture().filter(|_| fit.is_none()) {
            let mut other = vec![];
            p.read().read_to_end(&mut other)?;
            fit = picture::fit(other);
        }
        let Some(fit) = fit else {
            if data.is_empty() {
                self.notes.push("a picture is missing from the file".into());
                return Ok(vec![]);
            }
            let ext = flat(i.extension().unwrap_or_default());
            let name = i.image_filename().map_or(format!("picture.{}", ext.trim_start_matches('.')), String::from);
            let size = data.len() as u64;
            self.notes.push(format!("{} is of a kind that cannot be shown, and became a file", flat(&name)));
            return Ok(vec![self.keep(&name, &data, size)?]);
        };
        let px = image::ImageReader::new(std::io::Cursor::new(&fit))
            .with_guessed_format()?
            .into_dimensions()
            .map_or((320.0, 240.0), |d| (d.0.max(1) as f32, d.1.max(1) as f32));
        let size = |w: Option<f32>, h: Option<f32>| {
            let ok = |v: Option<f32>| v.map(|v| v * HALF_INCH).filter(|v| (1.0..20_000.0).contains(v));
            match (ok(w), ok(h)) {
                (Some(w), Some(h)) => Some((w, h)),
                (Some(w), None) => Some((w, w * px.1 / px.0)),
                (None, Some(h)) => Some((h * px.0 / px.1, h)),
                _ => None,
            }
        };
        let (w, h) = size(i.picture_width(), i.picture_height())
            .or_else(|| size(i.layout_max_width(), i.layout_max_height()))
            .unwrap_or(px);
        // Text that OneNote recognised makes the picture searchable.
        let alt = [i.alt_text(), i.text()].into_iter().flatten().map(flat).find(|t| !t.is_empty()).unwrap_or_default();
        let src = self.store.keep_file(&fit)?;
        let alt = alt.chars().take(3000).collect();
        Ok(vec![Body::Opaque(View::Image { src, w: w.round(), h: h.round(), alt })])
    }

    fn file(&mut self, f: &EmbeddedFile) -> Result<Body> {
        let mut data = vec![];
        if f.size() <= FILE_LIMIT {
            f.read().read_to_end(&mut data)?;
        }
        self.keep(f.filename(), &data, f.size())
    }

    /// A file on the page, or a line that says why it is not there: with it,
    /// the page could never be sent.
    fn keep(&mut self, name: &str, data: &[u8], size: u64) -> Result<Body> {
        let name = flat(name.rsplit(['/', '\\']).next().unwrap_or_default());
        let name = if name.is_empty() { "file".to_string() } else { name };
        let why = match size {
            0 => "is missing from the file",
            n if n > FILE_LIMIT => "is larger than OneNote accepts from other apps (about 4 MB)",
            _ => {
                let url = self.store.keep_file(data)?;
                return Ok(Body::Opaque(View::File { name, url, mime: String::new() }));
            }
        };
        self.notes.push(format!("{name} {why}, and was left out"));
        let mut l = Line::default();
        l.push(&format!("[{name} {why}]"), Style { italic: true, ..Default::default() });
        Ok(Body::Text(l))
    }
}

fn place(x: Option<f32>, y: Option<f32>) -> (f32, f32) {
    let at = |v: Option<f32>, or: f32| v.filter(|v| v.is_finite()).map_or(or, |v| (v * HALF_INCH).max(0.0));
    (at(x, 48.0), at(y, 120.0))
}

/// The text of a table cell. What is not text goes to `rest`.
fn cell<'a>(v: &'a [OutlineElement], depth: usize, lines: &mut Vec<Line>, rest: &mut Vec<&'a Content>) {
    v.iter().for_each(|e| cell_part(e, depth, lines, rest));
}

fn cell_part<'a>(e: &'a OutlineElement, depth: usize, lines: &mut Vec<Line>, rest: &mut Vec<&'a Content>) {
    let mut mark = !e.list_contents().is_empty();
    for c in e.contents() {
        match c {
            Content::RichText(t) if t.embedded_objects().is_empty() => {
                let mut l = line(t);
                add_tags(&mut l, t.note_tags());
                if std::mem::take(&mut mark) {
                    // Lists inside tables cannot be edited here.
                    let text = format!("{}• ", "\u{a0}\u{a0}".repeat(depth));
                    l.runs.insert(0, Run { text, style: Style::default() });
                }
                lines.push(l);
            }
            c => rest.push(c),
        }
    }
    fn below<'a>(v: &'a [OutlineItem], depth: usize, lines: &mut Vec<Line>, rest: &mut Vec<&'a Content>) {
        for i in v {
            match i {
                OutlineItem::Group(g) => below(g.outlines(), depth, lines, rest),
                OutlineItem::Element(e) => cell_part(e, depth, lines, rest),
            }
        }
    }
    below(e.children(), depth + 1, lines, rest);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!("opennote-one-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (Store::open(&dir.join("notes.db")).unwrap(), dir)
    }
    fn sample() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/sample.one")
    }

    #[test]
    fn names_fit_the_service() {
        assert_eq!(good_name(" A/B: what?\n", &[]), "A B what");
        assert_eq!(good_name("***", &[]), "Imported");
        assert_eq!(good_name("Notes", &["notes".into(), "Notes (2)".into()]), "Notes (3)");
        let long = good_name(&"é".repeat(80), &["é".repeat(50)]);
        assert!(long.ends_with(" (2)") && long.chars().count() <= LONGEST_NAME);
    }

    #[test]
    fn onenote_files_are_known_by_their_name() {
        for f in ["a.one", "B.ONEPKG", "Open Notebook.onetoc2", "x/.onetoc2"] {
            assert!(is_onenote(Path::new(f)), "{f}");
        }
        assert!(!is_onenote(Path::new("one")) && !is_onenote(Path::new("one.pdf")));
        assert!(is_index(Path::new("x/.onetoc2")) && !is_index(Path::new("a.one")));
    }

    #[test]
    fn a_section_keeps_text_pictures_and_handwriting() {
        let (mut s, dir) = store("sample");
        let i = import(&mut s, "", &sample()).unwrap();
        assert_eq!((i.sections, i.pages, i.notes.len(), i.node.kind), (1, 2, 0, NodeKind::Notebook));
        let section = s.nodes().unwrap().into_iter().find(|n| n.parent == i.node.id).unwrap();
        let docs: Vec<Doc> = s.pages(&section.id).unwrap().iter().map(|p| s.page(&p.id).unwrap().unwrap()).collect();
        let html = crate::html::render_page(&docs[0]);
        for part in [
            "<title>Test Page</title>",
            "<h1 style=\"font-size:16pt;color:#1e4e79\">ABCDEF</h1>",
            "data-tag=\"to-do\"",
            "data-tag=\"to-do:completed\"",
            "<span style=\"font-weight:bold\">Lorem</span> ipsum <span style=\"font-style:italic\">dolor</span>",
            "<sub>sed</sub> diam <sup>nonumy</sup>",
            "<a href=\"https://example.com\">magna</a>",
            "text-align:center",
            "<ol><li",
            "<table border=\"0\">",
            "<td style=\"background-color:#e7e6e6\">",
            "width=\"800\" height=\"451\"",
        ] {
            assert!(html.contains(part), "{part}\n{html}");
        }
        let file = s.local_file(docs[0].attachments()[0]).unwrap();
        assert!(std::fs::metadata(file).unwrap().len() > 1000);
        let ink: Vec<_> = docs.iter().flat_map(|d| &d.ink).collect();
        assert_eq!(ink.len(), 62);
        let force: Vec<_> = ink.iter().flat_map(|s| &s.pts).map(|p| p.2).collect();
        assert!(force.iter().all(|f| *f <= FULL) && force.iter().any(|f| *f != force[0]), "pressure is kept");
        assert_eq!(ink[1].bounds(), (2088, 40933, 2156, 42016));
        // What was written can be found.
        assert_eq!(s.search("sadipscing", "", 9).unwrap().len(), 1);

        // Again, now into this notebook, beside the section of the same name.
        let again = import(&mut s, &i.node.id, &sample()).unwrap();
        assert_eq!((again.node.kind, &again.node.parent), (NodeKind::Section, &i.node.id));
        assert_eq!(again.node.name, format!("{} (2)", section.name));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_file_leaves_nothing_behind() {
        let (mut s, dir) = store("damaged");
        let good = std::fs::read(sample()).unwrap();
        let file = dir.join("bad.one");
        for (n, bytes) in [&b""[..], b"PK\x03\x04zip", b"MSCF", &good[..good.len() / 2], b"text"].iter().enumerate() {
            std::fs::write(&file, bytes).unwrap();
            assert!(import(&mut s, "", &file).is_err(), "{n}");
        }
        assert!(import(&mut s, "", &dir.join("none.one")).is_err());
        assert!(s.nodes().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
