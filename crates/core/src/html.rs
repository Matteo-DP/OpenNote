//! OneNote page HTML to `Doc` and back.
//!
//! The parser is a small tolerant tokenizer. Whatever it does not recognise
//! inside a block makes that block opaque, so edits can never drop content.
use crate::{doc::*, ink};
use std::fmt::Write;

#[derive(Default, Debug)]
pub(crate) struct Node {
    pub tag: String, // empty for text
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub kids: Vec<Node>,
    /// Contained an entity we could not decode.
    pub lossy: bool,
}

impl Node {
    pub fn attr(&self, k: &str) -> &str {
        self.attrs.iter().find(|a| a.0 == k).map_or("", |a| &a.1)
    }
    fn any_lossy(&self) -> bool {
        self.lossy || self.kids.iter().any(Node::any_lossy)
    }
    fn find(&self, tag: &str) -> Option<&Node> {
        self.kids.iter().find_map(|k| if k.tag == tag { Some(k) } else { k.find(tag) })
    }
    fn plain(&self, out: &mut String) {
        if self.tag.is_empty() {
            collapse(&self.text, out);
        } else if self.tag == "br" {
            out.push('\n');
        }
        for k in &self.kids {
            k.plain(out);
            if matches!(k.tag.as_str(), "p" | "li" | "div" | "tr") && !out.ends_with('\n') {
                out.push('\n');
            }
        }
    }
}

const VOID: [&str; 9] = ["br", "img", "meta", "link", "hr", "input", "col", "wbr", "source"];
const MAX_DEPTH: usize = 128;

fn decode(s: &str) -> (String, bool) {
    let Some(first) = s.find('&') else { return (s.into(), false) };
    let mut out = String::with_capacity(s.len());
    let mut lossy = false;
    out.push_str(&s[..first]);
    let mut rest = &s[first..];
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let ch = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            n => {
                let n = n.strip_prefix('#')?;
                match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => n.parse().ok(),
                }
                .and_then(char::from_u32)
            }
        });
        match (ch, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                lossy |= end.is_some();
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    (out, lossy)
}

pub(crate) fn parse_tree(src: &str) -> (Node, bool) {
    let mut stack = vec![Node::default()];
    let mut hidden = false;
    let mut i = 0;
    let close = |stack: &mut Vec<Node>| {
        if stack.len() > 1 {
            let n = stack.pop().unwrap();
            stack.last_mut().unwrap().kids.push(n);
        }
    };
    while i < src.len() {
        let rest = &src[i..];
        if !rest.starts_with('<') {
            let end = rest.find('<').unwrap_or(rest.len());
            let (text, lossy) = decode(&rest[..end]);
            stack.last_mut().unwrap().kids.push(Node { text, lossy, ..Default::default() });
            i += end;
        } else if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(rest.len(), |e| e + 3);
            hidden |= rest[..end].to_ascii_lowercase().contains("not supported");
            i += end;
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            i += rest.find('>').map_or(rest.len(), |e| e + 1);
        } else if let Some(r) = rest.strip_prefix("</") {
            let end = r.find('>').unwrap_or(r.len());
            let name = r[..end].trim().to_ascii_lowercase();
            if let Some(at) = stack.iter().rposition(|n| n.tag == name && !name.is_empty()) {
                while stack.len() > at {
                    close(&mut stack);
                }
            }
            i += (end + 3).min(rest.len());
        } else {
            let (node, used, selfclose) = open_tag(rest);
            i += used;
            if node.tag.is_empty() {
                stack.last_mut().unwrap().kids.push(node); // a stray '<'
            } else if selfclose || VOID.contains(&node.tag.as_str()) || stack.len() >= MAX_DEPTH {
                stack.last_mut().unwrap().kids.push(node);
            } else {
                stack.push(node);
            }
        }
    }
    while stack.len() > 1 {
        close(&mut stack);
    }
    (stack.pop().unwrap(), hidden)
}

fn open_tag(s: &str) -> (Node, usize, bool) {
    let b = s.as_bytes();
    let mut i = 1;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b':' || b[i] == b'-') {
        i += 1;
    }
    if i == 1 {
        return (Node { text: "<".into(), ..Default::default() }, 1, false);
    }
    let mut n = Node { tag: s[1..i].to_ascii_lowercase(), ..Default::default() };
    let mut selfclose = false;
    while i < b.len() && b[i] != b'>' {
        if b[i].is_ascii_whitespace() || b[i] == b'/' {
            selfclose = b[i] == b'/';
            i += 1;
            continue;
        }
        selfclose = false;
        let start = i;
        while i < b.len() && !matches!(b[i], b'=' | b'>' | b'/') && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = s[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = "";
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let st = i + 1;
                let len = b[st..].iter().position(|c| *c == q).unwrap_or(b.len() - st);
                val = &s[st..st + len];
                i = (st + len + 1).min(b.len());
            } else {
                let st = i;
                while i < b.len() && b[i] != b'>' && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                val = &s[st..i];
            }
        }
        n.attrs.push((key, decode(val).0));
    }
    (n, (i + 1).min(s.len()), selfclose)
}

/// HTML whitespace collapsing; no-break spaces survive.
fn collapse(s: &str, out: &mut String) {
    for c in s.chars() {
        if matches!(c, ' ' | '\n' | '\r' | '\t') {
            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
}

pub fn css(style: &str) -> impl Iterator<Item = (&str, &str)> {
    style.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim(), v.trim()))
}

pub fn px(style: &str, key: &str) -> Option<f32> {
    let v = css(style).find(|d| d.0 == key)?.1;
    match v.strip_suffix("pt") {
        Some(pt) => pt.trim().parse::<f32>().ok().map(|n| n * 96.0 / 72.0),
        None => v.trim_end_matches("px").trim().parse().ok(),
    }
    .filter(|n: &f32| n.is_finite())
}

/// Order in which the service writes properties of text.
const ORDER: [&str; 4] = ["font-family", "font-size", "color", "background-color"];

/// Set one CSS property, or remove it.
pub fn with_css(style: &str, key: &str, value: Option<&str>) -> String {
    let mut v: Vec<(&str, &str)> = css(style).filter(|d| d.0 != key).collect();
    v.extend(value.map(|n| (key, n)));
    v.sort_by_key(|d| ORDER.iter().position(|o| *o == d.0).unwrap_or(ORDER.len()));
    v.iter().map(|(k, v)| format!("{k}:{v}")).collect::<Vec<_>>().join(";")
}

/// Same look, however it is written: the service reorders properties and
/// replaces some colours by their names.
pub fn same_css(a: &str, b: &str) -> bool {
    const NAMES: [(&str, &str); 16] = [
        ("#000000", "black"),
        ("#ffffff", "white"),
        ("#ff0000", "red"),
        ("#00ff00", "lime"),
        ("#0000ff", "blue"),
        ("#ffff00", "yellow"),
        ("#00ffff", "aqua"),
        ("#00ffff", "cyan"),
        ("#ff00ff", "fuchsia"),
        ("#ff00ff", "magenta"),
        ("#808080", "gray"),
        ("#c0c0c0", "silver"),
        ("#800000", "maroon"),
        ("#008000", "green"),
        ("#000080", "navy"),
        ("#800080", "purple"),
    ];
    let list = |s: &str| {
        let plain = |v: &str| {
            let v = v.to_lowercase().replace(['"', '\''], "");
            NAMES.iter().find(|n| n.1 == v).map_or(v, |n| n.0.into())
        };
        let mut l: Vec<_> = css(s).map(|(k, v)| (k.to_lowercase(), plain(v))).collect();
        l.sort();
        l
    };
    a == b || list(a) == list(b)
}

fn inline(n: &Node, st: &Style, line: &mut Line) -> bool {
    if n.tag.is_empty() {
        let mut s = String::new();
        // Seed with the previous character so spaces collapse across runs.
        let prev = line.runs.last().and_then(|r| r.text.chars().last());
        s.push(prev.unwrap_or(' '));
        let seed = s.len();
        collapse(&n.text, &mut s);
        line.push(&s[seed..], st.clone());
        return true;
    }
    let mut st = st.clone();
    match n.tag.as_str() {
        "br" => {
            line.push("\u{2028}", st);
            return true;
        }
        "b" | "strong" => st.bold = true,
        "i" | "em" => st.italic = true,
        "u" => st.underline = true,
        "s" | "del" | "strike" => st.strike = true,
        "sup" => st.script = 1,
        "sub" => st.script = -1,
        "a" => st.href = n.attr("href").into(),
        "span" => {}
        _ => return false,
    }
    for (k, v) in &n.attrs {
        match k.as_str() {
            "id" | "href" | "lang" => {}
            "data-tag" if line.tag.is_empty() => line.tag = v.clone(),
            "style" => {
                for (k, v) in css(v) {
                    match (k, v) {
                        ("font-weight", "bold") => st.bold = true,
                        ("font-style", "italic") => st.italic = true,
                        ("text-decoration", v) if v.split(' ').all(|d| d == "underline" || d == "line-through") => {
                            st.underline |= v.contains("underline");
                            st.strike |= v.contains("line-through");
                        }
                        _ => {
                            if !st.css.is_empty() {
                                st.css.push(';');
                            }
                            let _ = write!(st.css, "{k}:{v}");
                        }
                    }
                }
            }
            _ => return false,
        }
    }
    n.kids.iter().all(|k| inline(k, &st, line))
}

fn trim_line(l: &mut Line) {
    if let Some(r) = l.runs.last_mut() {
        r.text.truncate(r.text.trim_end_matches(' ').len());
        if r.text.is_empty() {
            l.runs.pop();
        }
    }
}

fn block_attrs(n: &Node, line: &mut Line) -> bool {
    n.attrs.iter().all(|(k, v)| {
        match k.as_str() {
            "id" | "lang" => {}
            "data-id" => line.data_id = v.clone(),
            "data-tag" => line.tag = v.clone(),
            "style" => line.css = v.clone(),
            _ => return false,
        }
        true
    })
}

fn text_block(n: &Node) -> Option<Line> {
    let mut l = Line {
        kind: match n.tag.as_bytes() {
            [b'h', d @ b'1'..=b'6'] => Kind::Head(d - b'0'),
            _ => Kind::Para,
        },
        ..Default::default()
    };
    (block_attrs(n, &mut l) && n.kids.iter().all(|k| inline(k, &Style::default(), &mut l))).then_some(())?;
    trim_line(&mut l);
    Some(l)
}

fn list(n: &Node, depth: u8, out: &mut Vec<Line>) -> bool {
    // An unusual attribute (such as `start`) would be lost on rewrite.
    if depth > 20 || n.attrs.iter().any(|a| !matches!(a.0.as_str(), "id" | "data-id")) {
        return false;
    }
    let kind = if n.tag == "ol" { Kind::Number } else { Kind::Bullet };
    for li in &n.kids {
        match li.tag.as_str() {
            "" if li.text.trim().is_empty() => {}
            "ol" | "ul" => {
                if !list(li, depth + 1, out) {
                    return false;
                }
            }
            "li" => {
                let mut l = Line { kind, indent: depth, ..Default::default() };
                if !block_attrs(li, &mut l) {
                    return false;
                }
                let at = out.len();
                out.push(Line::default());
                let mut paras = 0;
                for k in &li.kids {
                    let nested = out.len() > at + 1;
                    let ok = match k.tag.as_str() {
                        "ol" | "ul" => list(k, depth + 1, out),
                        "" if k.text.trim().is_empty() && (l.runs.is_empty() || nested) => true,
                        "p" => {
                            paras += 1;
                            // Only a lone, unstyled paragraph can be flattened.
                            paras == 1
                                && !nested
                                && l.runs.is_empty()
                                && k.attrs.iter().all(|a| match a.0.as_str() {
                                    "data-tag" if l.tag.is_empty() => {
                                        l.tag = a.1.clone();
                                        true
                                    }
                                    "id" | "lang" => true,
                                    _ => false,
                                })
                                && k.kids.iter().all(|k| inline(k, &Style::default(), &mut l))
                        }
                        _ => paras == 0 && !nested && inline(k, &Style::default(), &mut l),
                    };
                    if !ok {
                        return false;
                    }
                }
                trim_line(&mut l);
                out[at] = l;
            }
            _ => return false,
        }
    }
    true
}

/// A table we can write back exactly, or nothing.
fn table(n: &Node) -> Option<Table> {
    let mut t = Table::default();
    for (k, v) in &n.attrs {
        match k.as_str() {
            "id" | "lang" => {}
            "data-id" => t.data_id.clone_from(v),
            "style" => t.css.clone_from(v),
            "border" => t.border = v != "0",
            _ => return None,
        }
    }
    fn rows(n: &Node, t: &mut Table) -> Option<()> {
        for k in &n.kids {
            match k.tag.as_str() {
                "" if k.text.trim().is_empty() => {}
                "tbody" if k.attrs.is_empty() => rows(k, t)?,
                "tr" if k.attrs.iter().all(|a| a.0 == "id") => {
                    let tds = k.kids.iter().filter(|c| !(c.tag.is_empty() && c.text.trim().is_empty()));
                    t.rows.push(tds.map(cell).collect::<Option<Vec<_>>>()?);
                }
                _ => return None,
            }
        }
        Some(())
    }
    rows(n, &mut t)?;
    (!t.rows.is_empty() && t.rows.iter().all(|r| !r.is_empty())).then_some(t)
}

fn cell(n: &Node) -> Option<Cell> {
    if n.tag != "td" || n.attrs.iter().any(|a| !matches!(a.0.as_str(), "id" | "style" | "lang")) {
        return None;
    }
    let block = |k: &&Node| matches!(k.tag.as_str(), "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
    let lines = if n.kids.iter().any(|k| block(&k)) {
        let kids = n.kids.iter().filter(|k| !(k.tag.is_empty() && k.text.trim().is_empty()));
        kids.map(|k| if block(&k) { text_block(k) } else { None }).collect::<Option<Vec<_>>>()?
    } else {
        let mut l = Line::default();
        n.kids.iter().all(|k| inline(k, &Style::default(), &mut l)).then_some(())?;
        trim_line(&mut l);
        vec![l]
    };
    Some(Cell { css: n.attr("style").into(), lines })
}

fn view(n: &Node) -> View {
    let num = |k: &str| n.attr(k).parse().ok().or_else(|| px(n.attr("style"), k)).unwrap_or(0.0);
    match n.tag.as_str() {
        "img" => View::Image {
            src: [n.attr("src"), n.attr("data-fullres-src")].into_iter().find(|s| !s.is_empty()).unwrap_or("").into(),
            w: num("width"),
            h: num("height"),
            alt: n.attr("alt").into(),
        },
        "object" => View::File {
            name: n.attr("data-attachment").into(),
            url: n.attr("data").into(),
            mime: n.attr("type").into(),
        },
        "iframe" => View::Video { url: n.attr("data-original-src").into(), w: num("width"), h: num("height") },
        "table" => {
            fn rows(n: &Node, out: &mut Vec<Vec<String>>) {
                for k in &n.kids {
                    if k.tag == "tr" {
                        out.push(
                            k.kids
                                .iter()
                                .filter(|c| c.tag == "td" || c.tag == "th")
                                .map(|c| {
                                    let mut s = String::new();
                                    c.plain(&mut s);
                                    s.trim().to_string()
                                })
                                .collect(),
                        );
                    } else {
                        rows(k, out);
                    }
                }
            }
            let mut r = vec![];
            rows(n, &mut r);
            View::Table(r)
        }
        _ => {
            let mut s = String::new();
            n.plain(&mut s);
            View::Text(s.trim().to_string())
        }
    }
}

pub(crate) fn units(n: &Node, out: &mut Vec<Unit>) {
    for k in &n.kids {
        if k.tag.is_empty() && k.text.trim().is_empty() {
            continue;
        }
        if k.tag == "div" {
            units(k, out);
            continue;
        }
        let id = k.attr("id").to_string();
        let editable = !id.is_empty() && !k.any_lossy();
        let body = match k.tag.as_str() {
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if editable => text_block(k).map(Body::Text),
            "ol" | "ul" if editable => {
                let mut l = vec![];
                (list(k, 0, &mut l) && !l.is_empty()).then_some(Body::List(l))
            }
            "table" if editable => table(k).map(Body::Table),
            _ => None,
        };
        // Paragraphs that merely wrap an image should still show the image.
        let body = body.unwrap_or_else(|| {
            let mut s = String::new();
            k.plain(&mut s);
            match k.find("img") {
                Some(img) if s.trim().is_empty() => Body::Opaque(view(img)),
                _ => Body::Opaque(view(k)),
            }
        });
        out.push(Unit { id, body });
    }
}

pub fn parse(src: &str) -> Doc {
    let (src, inkml) = src.split_once(ink::MARK).unwrap_or((src, ""));
    let (root, unsupported) = parse_tree(src);
    let (strokes, lossy) = ink::parse(inkml);
    let has_hidden = lossy || (unsupported && strokes.is_empty());
    let mut title = String::new();
    if let Some(t) = root.find("title") {
        t.plain(&mut title);
        // Stands for each piece of handwriting in the title, which is in the ink.
        title.retain(|c| c != '\u{fffc}');
    }
    let mut doc = Doc { title: title.trim().into(), items: vec![], has_hidden, ink: strokes };
    for n in root.find("body").map_or(&[][..], |b| &b.kids) {
        if n.tag.is_empty() && n.text.trim().is_empty() {
            continue;
        }
        let st = n.attr("style");
        let mut item = Item {
            id: n.attr("id").into(),
            x: px(st, "left").unwrap_or(48.0),
            y: px(st, "top").unwrap_or(120.0),
            w: px(st, "width").unwrap_or(624.0),
            outline: n.tag == "div",
            units: vec![],
        };
        if item.outline {
            units(n, &mut item.units);
            // A slide that was sent after its page is alone in a box.
            if let [Unit { id, body: Body::Opaque(View::Image { w, h, .. }) }] = item.units.as_slice()
                && *w >= 400.0
                && *h >= 100.0
            {
                (item.outline, item.id) = (false, id.clone());
            }
        } else {
            item.units.push(Unit { id: item.id.clone(), body: Body::Opaque(view(n)) });
        }
        doc.items.push(item);
    }
    doc
}

pub fn escape(s: &str, out: &mut String) {
    let mut space = true; // a leading space would be collapsed too
    for c in s.chars() {
        let was = std::mem::replace(&mut space, c == ' ');
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\u{2028}' | '\n' => out.push_str("<br />"),
            '\t' => out.push_str("&#160;&#160;&#160;&#160;"),
            '\u{a0}' => out.push_str("&#160;"),
            ' ' if was => {
                out.push_str("&#160;");
                space = false;
            }
            c => out.push(c),
        }
    }
}

fn attr(out: &mut String, k: &str, v: &str) {
    if !v.is_empty() {
        let _ = write!(out, " {k}=\"{}\"", v.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;"));
    }
}

fn render_runs(l: &Line, out: &mut String) {
    let last = l.runs.len().wrapping_sub(1);
    for (i, r) in l.runs.iter().enumerate() {
        let s = &r.style;
        let mut css = String::new();
        let mut add = |d: &str| {
            if !css.is_empty() {
                css.push(';');
            }
            css.push_str(d);
        };
        if s.bold {
            add("font-weight:bold");
        }
        if s.italic {
            add("font-style:italic");
        }
        match (s.underline, s.strike) {
            (true, true) => add("text-decoration:underline line-through"),
            (true, false) => add("text-decoration:underline"),
            (false, true) => add("text-decoration:line-through"),
            _ => {}
        }
        if !s.css.is_empty() {
            add(&s.css);
        }
        if !s.href.is_empty() {
            out.push_str("<a");
            attr(out, "href", &s.href);
            out.push('>');
        }
        let script = [("", ""), ("<sup>", "</sup>"), ("<sub>", "</sub>")][s.script.rem_euclid(3) as usize];
        out.push_str(script.0);
        if !css.is_empty() {
            out.push_str("<span");
            attr(out, "style", &css);
            out.push('>');
        }
        // Trailing spaces are significant only when made non-breaking.
        let body = r.text.trim_end_matches(' ');
        if i == last && body.len() < r.text.len() {
            escape(body, out);
            (body.len()..r.text.len()).for_each(|_| out.push_str("&#160;"));
        } else if i > 0 && r.text.starts_with(' ') && !l.runs[i - 1].text.ends_with(' ') {
            out.push(' ');
            escape(&r.text[1..], out);
        } else {
            escape(&r.text, out);
        }
        if !css.is_empty() {
            out.push_str("</span>");
        }
        out.push_str(script.1);
        if !s.href.is_empty() {
            out.push_str("</a>");
        }
    }
}

fn open_block(tag: &str, l: &Line, out: &mut String) {
    out.push('<');
    out.push_str(tag);
    attr(out, "data-id", &l.data_id);
    attr(out, "data-tag", &l.tag);
    attr(out, "style", &l.css);
    out.push('>');
}

fn render_list(ls: &[Line], i: &mut usize, out: &mut String) {
    let (kind, level) = (ls[*i].kind, ls[*i].indent);
    let tag = if kind == Kind::Number { "ol" } else { "ul" };
    let _ = write!(out, "<{tag}>");
    while *i < ls.len() && ls[*i].indent == level && ls[*i].kind == kind {
        open_block("li", &ls[*i], out);
        render_runs(&ls[*i], out);
        *i += 1;
        while *i < ls.len() && ls[*i].indent > level {
            render_list(ls, i, out);
        }
        out.push_str("</li>");
    }
    let _ = write!(out, "</{tag}>");
}

/// Name of the request part that holds a file kept on this computer.
pub fn part_name(address: &str) -> String {
    format!("f{}", address.trim_start_matches(LOCAL_FILE))
}

/// Input HTML for a unit. Opaque units are rendered only when they are new.
pub fn render(u: &Unit, out: &mut String) {
    match &u.body {
        Body::Opaque(v) if u.is_added() => match v {
            View::Image { src: a, .. } | View::File { url: a, .. } => embed(v, "", &mut || part_name(a), out),
            _ => embed(v, "", &mut String::new, out),
        },
        Body::Opaque(_) => {}
        Body::Table(t) => {
            out.push_str("<table");
            attr(out, "data-id", &t.data_id);
            attr(out, "border", if t.border { "1" } else { "0" });
            attr(out, "style", &t.css);
            out.push('>');
            for r in &t.rows {
                out.push_str("<tr>");
                for c in r {
                    out.push_str("<td");
                    attr(out, "style", &c.css);
                    out.push('>');
                    match &c.lines[..] {
                        [l] if l.kind == Kind::Para && [&l.tag, &l.css, &l.data_id].iter().all(|a| a.is_empty()) => {
                            render_runs(l, out)
                        }
                        ls => ls.iter().for_each(|l| render_line(l, out)),
                    }
                    out.push_str("</td>");
                }
                out.push_str("</tr>");
            }
            out.push_str("</table>");
        }
        Body::List(ls) => {
            let mut i = 0;
            while i < ls.len() {
                render_list(ls, &mut i, out);
            }
        }
        Body::Text(l) => render_line(l, out),
    }
}

fn render_line(l: &Line, out: &mut String) {
    let tag = match l.kind {
        Kind::Head(n) => ["h1", "h2", "h3", "h4", "h5", "h6"][(n.clamp(1, 6) - 1) as usize],
        _ => "p",
    };
    open_block(tag, l, out);
    render_runs(l, out);
    let _ = write!(out, "</{tag}>");
}

/// Input HTML for a picture, file, video or table. `part` names the request
/// part with the data.
fn embed(v: &View, style: &str, part: &mut dyn FnMut() -> String, out: &mut String) {
    let mut next = || format!("name:{}", part());
    match v {
        View::Image { w, h, alt, .. } => {
            out.push_str("<img");
            attr(out, "src", &next());
            attr(out, "alt", alt);
            for (k, n) in [("width", w), ("height", h)] {
                if *n > 0.0 {
                    attr(out, k, &n.to_string());
                }
            }
            attr(out, "style", style);
            out.push_str(" />");
        }
        View::File { name, mime, .. } => {
            out.push_str("<object");
            attr(out, "data-attachment", name);
            attr(out, "data", &next());
            attr(out, "type", if mime.is_empty() { "application/octet-stream" } else { mime });
            attr(out, "style", style);
            out.push_str("></object>");
        }
        View::Table(rows) => {
            out.push_str("<table border=\"1\">");
            for r in rows {
                out.push_str("<tr>");
                for c in r {
                    out.push_str("<td>");
                    escape(c, out);
                    out.push_str("</td>");
                }
                out.push_str("</tr>");
            }
            out.push_str("</table>");
        }
        View::Video { url, w, h } => {
            out.push_str("<iframe");
            attr(out, "data-original-src", url);
            for (k, n) in [("width", w), ("height", h)] {
                if *n > 0.0 {
                    attr(out, k, &n.to_string());
                }
            }
            attr(out, "style", style);
            out.push_str("></iframe>");
        }
        View::Text(_) => {}
    }
}

/// A complete document, used when creating a page. Data goes in the parts
/// `part0`, `part1`…, in the order of `Doc::attachments`.
pub fn render_page(d: &Doc) -> String {
    render_page_from(d, "", &|_| false)
}

/// Text that holds the place of a picture that is sent later. `n` is its
/// place in `Doc::attachments`.
const LATER: (&str, &str) = ("Picture ", " is on its way from OpenNote");

/// Pictures that a page still waits for: paragraph, and number.
pub fn waiting_pictures(d: &Doc) -> Vec<(String, usize)> {
    let number = |t: &str| t.trim().strip_prefix(LATER.0)?.strip_suffix(LATER.1)?.parse::<usize>().ok()?.checked_sub(1);
    d.units()
        .filter_map(|u| match &u.body {
            Body::Text(l) => Some((u.id.clone(), number(&l.text())?)),
            _ => None,
        })
        .collect()
}

/// A picture on its own, with its data in the part `name`.
pub fn render_picture(v: &View, name: &str) -> String {
    let mut s = String::new();
    embed(v, "", &mut || name.to_string(), &mut s);
    s
}

/// The same, with the time at which the page was first made, if known.
/// Pictures for which `later` is true, by their place in `Doc::attachments`,
/// are left out: the service takes only so much at once. They have no part.
pub fn render_page_from(d: &Doc, created: &str, later: &dyn Fn(usize) -> bool) -> String {
    let mut s = String::from("<!DOCTYPE html><html><head><title>");
    escape(&d.title, &mut s);
    s.push_str("</title>");
    if !created.is_empty() {
        s.push_str("<meta name=\"created\"");
        attr(&mut s, "content", created);
        s.push_str(" />");
    }
    s.push_str("</head><body data-absolute-enabled=\"true\">");
    let mut count = 0;
    let mut part = || {
        count += 1;
        format!("part{}", count - 1)
    };
    let mut nth = 0;
    let mut wait = |v: &View| {
        nth += matches!(v, View::Image { .. } | View::File { .. }) as usize;
        (matches!(v, View::Image { .. }) && later(nth - 1)).then(|| format!("<p>{}{nth}{}</p>", LATER.0, LATER.1))
    };
    for i in &d.items {
        let place = format!("position:absolute;left:{}px;top:{}px", i.x, i.y);
        if i.outline {
            let _ = write!(s, r#"<div style="{place};width:{}px">"#, i.w);
        }
        for u in &i.units {
            match &u.body {
                Body::Opaque(v) if let Some(text) = wait(v) => {
                    // Only what is in a box can be changed afterwards.
                    match i.outline {
                        true => s.push_str(&text),
                        false => _ = write!(s, r#"<div style="{place};width:{}px">{text}</div>"#, i.w),
                    }
                }
                Body::Opaque(v) => embed(v, if i.outline { "" } else { &place }, &mut part, &mut s),
                _ => render(u, &mut s),
            }
        }
        if i.outline {
            s.push_str("</div>");
        }
    }
    s.push_str("</body></html>");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r##"<html lang="en-US"><head><title>A &amp; B</title></head>
<body data-absolute-enabled="true" style="font-family:Calibri;font-size:11pt">
<div id="div:1" data-id="_default" style="position:absolute;left:48px;top:120px;width:624px">
  <h1 id="h1:1" style="font-size:16pt;color:#1e4e79">Head <span style="font-style:italic">One</span> text</h1>
  <p id="p:1">Some <span style="font-weight:bold;color:red">bold</span> text &#160;x<br />next &lt;tag&gt;</p>
  <p id="p:2" data-tag="to-do:completed,important">done</p>
  <ul id="ul:1"><li id="li:1">one<ol id="ol:2"><li id="li:2"><span style="color:blue">sub</span></li></ol></li><li id="li:3">two</li></ul>
  <table id="table:1"><tr><td>a</td><td><p>b</p></td></tr></table>
  <p id="p:3">odd <video src="x"></video></p>
  <p id="p:4">caf&eacute;</p>
  <ol id="ol:9" start="4"><li>four</li></ol>
  <a href="https://example.org">bare</a>
</div>
<!-- InkNode is not supported -->
<img id="img:1" style="position:absolute;left:10px;top:20px" width="300" height="200" src="https://graph.microsoft.com/v1.0/r/$value" />
</body></html>"##;

    #[test]
    fn parses_structure() {
        let d = parse(PAGE);
        assert_eq!(d.title, "A & B");
        assert!(d.has_hidden);
        assert_eq!(d.items.len(), 2);
        let u = &d.items[0].units;
        assert_eq!(u[0].lines()[0].text(), "Head One text");
        assert_eq!(u[1].lines()[0].text(), "Some bold text \u{a0}x\u{2028}next <tag>");
        assert_eq!(u[2].lines()[0].todo(), Some(true));
        let l = u[3].lines();
        assert_eq!((l.len(), l[1].indent, l[1].kind), (3, 1, Kind::Number));
        let Body::Table(t) = &u[4].body else { panic!("{:?}", u[4]) };
        assert_eq!(t.rows[0].iter().map(|c| c.lines[0].text()).collect::<Vec<_>>(), ["a", "b"]);
        // Unknown elements, entities and attributes lock the block.
        assert!(u[5..].iter().all(Unit::is_opaque), "{:?}", &u[5..]);
        assert!(!d.items[1].outline);
    }

    #[test]
    fn handwriting_in_a_title_is_not_text() {
        let title = |t: &str| parse(&format!("<head><title>{t}</title></head><body></body>")).title;
        assert_eq!(title("\u{fffc}\u{fffc}\u{fffc}"), "");
        assert_eq!(title("\u{fffc} Lecture &#xfffc;3"), "Lecture 3");
    }

    #[test]
    fn round_trips() {
        for u in parse(PAGE).units().filter(|u| !u.is_opaque()) {
            let mut h = String::new();
            render(u, &mut h);
            let name = h[1..].find([' ', '>']).unwrap() + 1;
            h.insert_str(name, " id=\"x\"");
            let d = parse(&format!("<body><div>{h}</div></body>"));
            assert!(d.items[0].units[0].same(u), "{h}\n{u:#?}\n{:#?}", d.items[0].units[0]);
        }
    }

    #[test]
    fn whitespace_survives() {
        let mut l = Line::default();
        l.push("  a   b", Style::default());
        l.push(" c  ", Style { bold: true, ..Default::default() });
        let u = Unit { id: "x".into(), body: Body::Text(l) };
        let mut h = String::new();
        render(&u, &mut h);
        let d = parse(&format!("<body><div>{}</div></body>", h.replacen("<p", "<p id=\"x\"", 1)));
        assert!(d.items[0].units[0].same(&u), "{h}");
    }

    #[test]
    fn a_new_page_keeps_pictures_files_and_tables_in_place() {
        let src = r#"<head><title>T</title></head><body><div id="d" style="left:50px;top:130px;width:300px"><p id="p">a</p>
            <img id="i" src="http://x/1" width="30" height="20" alt="a &amp; b" />
            <table id="t"><tr><td>1</td><td>2<br />3</td></tr></table></div>
            <object id="o" style="position:absolute;left:5px;top:6px" data="http://x/2" data-attachment="n.pdf" type="application/pdf" /></body>"#;
        let d = parse(src);
        assert_eq!(d.attachments(), ["http://x/1", "http://x/2"]);
        assert!(d.portable());
        let new = parse(&render_page(&d).replace("name:part0", "http://x/1").replace("name:part1", "http://x/2"));
        // Without server ids the paragraph itself reads back as locked text.
        let kept = |u: &&Unit| {
            (u.is_opaque() || matches!(u.body, Body::Table(_))) && !matches!(u.body, Body::Opaque(View::Text(_)))
        };
        let (a, b): (Vec<_>, Vec<_>) = (new.units().filter(kept).collect(), d.units().filter(kept).collect());
        assert_eq!((a.len(), b.len()), (3, 3));
        for (a, b) in a.iter().zip(&b) {
            // A table without server id is shown, not edited, until it is synced.
            assert!(a.same(b) || matches!(b.body, Body::Table(_)), "{a:?} {b:?}");
        }
        assert_eq!((new.items[1].x, new.items[1].y, new.items[1].outline), (5.0, 6.0, false));
        assert!(!parse("<body><div><video></video></div></body>").portable());
    }

    #[test]
    fn css_is_changed_and_compared_by_property() {
        let s = with_css("color:red; font-size:11pt", "font-family", Some("Arial"));
        assert_eq!(s, "font-family:Arial;font-size:11pt;color:red");
        assert_eq!(with_css(&s, "color", None), "font-family:Arial;font-size:11pt");
        assert!(same_css(&s, "color:#FF0000;font-family:'Arial';font-size:11pt"));
        assert!(!same_css(&s, "font-family:Arial;font-size:12pt;color:red"));
    }

    #[test]
    fn tables_and_videos_round_trip() {
        let src = r#"<body><div id="d"><table id="t" border="1" style="border-collapse:collapse"><tr><td style="background-color:#eee"><b>a</b> &amp; b</td><td><p>x</p><p data-tag="to-do">y</p></td></tr><tr><td></td><td>z<br />w</td></tr></table>
            <iframe data-original-src="https://v/1" width="340" height="280"></iframe></div></body>"#;
        let d = parse(src);
        let units = &d.items[0].units;
        let Body::Table(t) = &units[0].body else { panic!("{units:?}") };
        assert_eq!((t.rows.len(), t.rows[0][1].lines.len(), t.border), (2, 2, true));
        assert!(t.rows[0][0].lines[0].runs[0].style.bold);
        assert_eq!(units[1].body, Body::Opaque(View::Video { url: "https://v/1".into(), w: 340.0, h: 280.0 }));
        assert!(d.portable());
        let mut s = String::new();
        render(&units[0], &mut s);
        let again = parse(&format!("<body><div>{}</div></body>", s.replacen("<table", "<table id=\"t\"", 1)));
        assert!(again.items[0].units[0].same(&units[0]), "{s}");
        assert_eq!(parse(&render_page(&d)).words(), d.words());
    }

    #[test]
    fn unusual_tables_are_shown_but_not_edited() {
        for t in
            ["<td colspan=\"2\">x</td>", "<th>x</th>", "<td><ul><li>x</li></ul></td>", "<td><img src=\"u\" /></td>"]
        {
            let d = parse(&format!("<body><div><table id=\"t\"><tr>{t}</tr></table></div></body>"));
            assert!(d.items[0].units[0].is_opaque(), "{t}");
        }
    }

    #[test]
    fn hostile_input_does_not_panic() {
        let deep = "<div>".repeat(50_000);
        for s in ["", "<", "<p", "</", "<p a='", "&#xffffffff;", "<body><div><p id=é>&é;</p>", "</p></p><!--", &deep]
        {
            parse(s);
        }
    }
}
