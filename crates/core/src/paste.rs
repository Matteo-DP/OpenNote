//! HTML from the clipboard. Pages elsewhere use far more of HTML than notes
//! can hold, so this keeps what fits and drops the rest, but never the words.
use crate::{
    doc::*,
    html::{self, Node},
};

/// Properties worth keeping from other programs.
const LOOKS: [&str; 7] =
    ["font-weight", "font-style", "text-decoration", "font-family", "font-size", "color", "background-color"];

fn is_block(tag: &str) -> bool {
    matches!(tag, "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "table" | "div")
}

fn clean_css(css: &str) -> String {
    let mut out: Vec<String> = vec![];
    for (k, v) in html::css(css) {
        let v = v.trim_end_matches("!important").trim();
        let v = match k {
            "font-weight" if matches!(v, "bold" | "600" | "700" | "800" | "900") => "bold",
            "font-weight" => continue,
            "font-style" if v != "italic" => continue,
            "text-decoration" if !v.split(' ').all(|d| matches!(d, "underline" | "line-through")) => continue,
            "font-size" if !(v.ends_with("pt") || v.ends_with("px")) => continue,
            "color" | "background-color" if v == "transparent" || v == "inherit" || v.contains('(') => continue,
            // The first font is the one that was meant.
            "font-family" => v.split(',').next().unwrap_or(v).trim_matches(['"', '\'', ' ']),
            _ => v,
        };
        if LOOKS.contains(&k) && !v.is_empty() && v != "inherit" {
            out.push(format!("{k}:{v}"));
        }
    }
    out.join(";")
}

/// Reduce a node to what `html::units` reads. Returns what takes its place.
fn clean(mut n: Node, next: &mut u32) -> Vec<Node> {
    n.lossy = false; // odd characters are fine in new text
    if n.tag.is_empty() {
        return vec![n];
    }
    let tag = match n.tag.as_str() {
        "script" | "style" | "head" | "meta" | "link" | "title" | "template" | "svg" | "button" | "input"
        | "select" | "iframe" | "object" | "video" | "audio" | "img" | "hr" => return vec![],
        "strong" | "b" => "b",
        "em" | "i" | "cite" => "i",
        "strike" | "del" | "s" => "s",
        t @ ("u" | "sup" | "sub" | "a" | "br" | "li" | "tr" | "td" | "tbody") => t,
        "th" => "td",
        "thead" | "tfoot" => "tbody",
        t if is_block(t) => t,
        "section" | "article" | "main" | "header" | "footer" | "aside" | "nav" | "blockquote" | "body" | "html"
        | "figure" | "figcaption" | "form" | "fieldset" | "address" | "dl" | "dt" | "dd" | "pre" => "div",
        _ => "span",
    }
    .to_string();
    let style = clean_css(n.attr("style"));
    let href = Some(n.attr("href").to_string())
        .filter(|h| tag == "a" && ["https://", "http://", "mailto:", "onenote:"].iter().any(|p| h.starts_with(p)));
    let note = Some(n.attr("data-tag").to_string()).filter(|t| !t.is_empty());
    *next += 1;
    let mut attrs = vec![("id".to_string(), format!("new:p{next}"))];
    if !style.is_empty() && !matches!(tag.as_str(), "ul" | "ol" | "table" | "tr" | "tbody" | "div" | "br") {
        attrs.push(("style".into(), style));
    }
    attrs.extend(href.map(|h| ("href".into(), h)));
    attrs.extend(note.map(|t| ("data-tag".into(), t)));
    let kids: Vec<Node> = std::mem::take(&mut n.kids).into_iter().flat_map(|k| clean(k, next)).collect();
    let nested = kids.iter().any(|k| is_block(&k.tag));
    n.kids = match tag.as_str() {
        "tr" => kids.into_iter().filter(|k| k.tag == "td").collect(),
        "ul" | "ol" => kids.into_iter().filter(|k| matches!(k.tag.as_str(), "li" | "ul" | "ol")).collect(),
        "td" => wrap(flat(kids), next, false),
        // A list entry holds one paragraph and lists below it.
        "li" => {
            let (lists, words): (Vec<_>, Vec<_>) =
                kids.into_iter().partition(|k| matches!(k.tag.as_str(), "ul" | "ol"));
            let mut v = vec![];
            for w in flat(words) {
                if is_block(&w.tag) {
                    if !v.is_empty() {
                        v.push(Node { tag: "br".into(), ..Node::default() });
                    }
                    v.extend(w.kids);
                } else {
                    v.push(w);
                }
            }
            v.extend(lists);
            v
        }
        "div" => wrap(kids, next, true),
        // Blocks inside a paragraph or a span take their place.
        _ if nested => return wrap(kids, next, true),
        _ => kids,
    };
    if tag == "a" && !attrs.iter().any(|a| a.0 == "href") {
        n.tag = "span".into();
    } else {
        n.tag = tag;
    }
    n.attrs = attrs;
    vec![n]
}

/// Take apart containers.
fn flat(v: Vec<Node>) -> Vec<Node> {
    v.into_iter().flat_map(|n| if n.tag == "div" { flat(n.kids) } else { vec![n] }).collect()
}

/// Put loose text in paragraphs. `always` also when there are no blocks.
fn wrap(kids: Vec<Node>, next: &mut u32, always: bool) -> Vec<Node> {
    if !always && !kids.iter().any(|k| is_block(&k.tag)) {
        return kids;
    }
    let mut out: Vec<Node> = vec![];
    let mut open = false;
    for k in kids {
        if is_block(&k.tag) {
            open = false;
            out.push(k);
        } else if !open && k.tag.is_empty() && k.text.trim().is_empty() {
            // White space between blocks.
        } else {
            if !open {
                *next += 1;
                out.push(Node {
                    tag: "p".into(),
                    attrs: vec![("id".into(), format!("new:p{next}"))],
                    ..Node::default()
                });
                open = true;
            }
            out.last_mut().unwrap().kids.push(k);
        }
    }
    out
}

/// Units for HTML from another program.
pub fn units(src: &str) -> Vec<Unit> {
    let mut next = 0;
    let root = html::parse_tree(src).0.kids.into_iter().flat_map(|k| clean(k, &mut next)).collect();
    let mut found = vec![];
    for n in wrap(root, &mut next, true) {
        html::units(&Node { tag: "div".into(), kids: vec![n], ..Node::default() }, &mut found);
    }
    let mut out = vec![];
    for u in found {
        match u.body {
            Body::Opaque(View::Text(t)) => {
                for l in t.lines().filter(|l| !l.trim().is_empty()) {
                    let mut line = Line::default();
                    line.push(l, Style::default());
                    out.push(Unit { id: String::new(), body: Body::Text(line) });
                }
            }
            Body::Opaque(View::Table(rows)) => {
                // Merged cells and the like: keep the words in a plain table.
                let wide = rows.iter().map(Vec::len).max().unwrap_or(0);
                if wide > 0 {
                    let mut t = Table::blank(rows.len(), wide);
                    for (y, x, s) in
                        rows.iter().enumerate().flat_map(|(y, r)| r.iter().enumerate().map(move |(x, s)| (y, x, s)))
                    {
                        t.rows[y][x].lines[0].push(&s.replace('\n', "\u{2028}"), Style::default());
                    }
                    out.push(Unit { id: String::new(), body: Body::Table(t) });
                }
            }
            Body::Opaque(_) => {}
            body => out.push(Unit { id: String::new(), body }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(src: &str) -> Vec<String> {
        units(src)
            .iter()
            .map(|u| {
                let mut s = String::new();
                html::render(u, &mut s);
                s
            })
            .collect()
    }

    #[test]
    fn our_own_html_comes_back() {
        let src = "<p data-tag=\"to-do\">a <span style=\"font-weight:bold\">b</span></p><ul><li>x<ol><li>y</li></ol></li></ul><h2>t</h2>";
        assert_eq!(show(src).concat(), src);
    }

    #[test]
    fn web_pages_are_reduced_to_notes() {
        let src = r#"<html><head><style>p{}</style></head><body class="x"><article><div>Loose <strong class="y">text</strong> here<p style="margin:0;color:rgb(1,2,3);font-size:12px">Para</p></div>
            <ul class="l"><li><p>One</p></li><li><div>Two</div><div>more</div></li></ul><script>evil()</script><a href="javascript:x">no link</a> <a href="https://e.org/">link</a></article></body></html>"#;
        assert_eq!(
            show(src),
            [
                "<p>Loose <span style=\"font-weight:bold\">text</span> here</p>",
                "<p style=\"font-size:12px\">Para</p>",
                "<ul><li>One</li><li>Two<br />more</li></ul>",
                "<p>no link <a href=\"https://e.org/\">link</a></p>",
            ]
        );
    }

    #[test]
    fn tables_keep_their_cells() {
        let u = units(
            "<table class=x><thead><tr><th>A</th><th>B</th></tr></thead><tbody><tr><td colspan=2>wide</td></tr></tbody></table>",
        );
        let Body::Table(t) = &u[0].body else { panic!("{u:?}") };
        assert_eq!(t.rows.iter().map(|r| r[0].lines[0].text()).collect::<Vec<_>>(), ["A", "wide"]);
    }

    #[test]
    fn hostile_input_does_no_harm() {
        for s in ["", "<", "<p", "&&&", "<table><td>", "<li>x", "<div><div><p><ul>", "\u{0}<b>\u{fffd}"] {
            units(s);
        }
        units(&"<div>".repeat(5000));
    }
}
