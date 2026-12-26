//! Pages as files for other programs: a web page, or plain text.
use crate::{doc::*, html, ink};
use base64::Engine;
use std::fmt::Write;

fn mime(b: &[u8]) -> &'static str {
    match b {
        [0x89, b'P', ..] => "image/png",
        [0xff, 0xd8, ..] => "image/jpeg",
        [b'G', b'I', b'F', ..] => "image/gif",
        [b'%', b'P', b'D', b'F', ..] => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Handwriting as a drawing over the page.
fn svg(strokes: &[ink::Stroke]) -> String {
    let Some(b) = crate::draw::bounds(strokes.iter()) else { return String::new() };
    let px = |v: i32| v as f32 * ink::PX;
    let mut s = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{:.0}\" height=\"{:.0}\" \
         style=\"position:absolute;left:0;top:0;pointer-events:none;overflow:visible\" fill=\"none\" \
         stroke-linecap=\"round\" stroke-linejoin=\"round\">",
        b.2 * ink::PX + 20.0,
        b.3 * ink::PX + 20.0
    );
    for k in strokes.iter().filter(|k| !k.pts.is_empty()) {
        let mut d = String::new();
        for (i, p) in k.pts.iter().enumerate() {
            let _ = write!(d, "{}{:.1} {:.1}", if i == 0 { 'M' } else { 'L' }, px(p.0), px(p.1));
        }
        if k.pts.len() == 1 {
            d.push_str("h0.01"); // a dot
        }
        let mut color = String::new();
        html::escape(&k.color, &mut color);
        let seen = (1.0 - k.transparency.min(256) as f32 / 256.0).min(if k.highlighter { 0.45 } else { 1.0 });
        let _ = write!(
            s,
            "<path d=\"{d}\" stroke=\"{color}\" stroke-width=\"{:.2}\" stroke-opacity=\"{seen:.2}\"/>",
            k.width as f32 * ink::PX
        );
    }
    s + "</svg>"
}

/// One file with everything in it. `read` gives the content of an attachment.
pub fn to_html(d: &Doc, read: impl Fn(&str) -> Option<Vec<u8>>) -> String {
    let mut s = html::render_page(d);
    // Later parts first, so that part1 does not match part12.
    for (n, a) in d.attachments().into_iter().enumerate().rev() {
        let data = read(a).unwrap_or_default();
        let url = format!("data:{};base64,{}", mime(&data), base64::engine::general_purpose::STANDARD.encode(&data));
        s = s.replace(&format!("\"name:part{n}\""), &format!("\"{url}\""));
    }
    let look = "<meta charset=\"utf-8\"><style>body{font:11pt Calibri,Carlito,sans-serif;position:relative}\
                table{border-collapse:collapse}td{padding:3px 7px}\
                body>h1.title{position:absolute;left:48px;top:20px;font-weight:300}</style></head>";
    let mut title = String::from("<h1 class=\"title\">");
    html::escape(&d.title, &mut title);
    title.push_str("</h1>");
    let body = "<body data-absolute-enabled=\"true\">";
    s = s.replacen("</head>", look, 1).replacen(body, &format!("<body>{title}"), 1);
    let drawing = svg(&d.ink);
    match s.rfind("</body>") {
        Some(i) if !drawing.is_empty() => s.insert_str(i, &drawing),
        _ => {}
    }
    s
}

/// Text with simple signs for lists and tasks, and tabs between cells.
pub fn to_text(d: &Doc) -> String {
    let mut s = format!("{}\n\n", d.title);
    let line = |l: &Line, count: &mut Vec<usize>, s: &mut String| {
        let depth = l.indent as usize;
        let mark = match l.kind {
            Kind::Bullet => "- ".into(),
            Kind::Number => {
                count.resize(depth + 1, 0);
                count[depth] += 1;
                format!("{}. ", count[depth])
            }
            _ => String::new(),
        };
        if l.kind != Kind::Number {
            count.truncate(depth);
        }
        let task = l.todo().map_or("", |done| if done { "[x] " } else { "[ ] " });
        let _ = writeln!(s, "{}{mark}{task}{}", "  ".repeat(depth), l.text().replace('\u{2028}', "\n"));
    };
    for i in &d.items {
        let mut count = vec![];
        for u in &i.units {
            match &u.body {
                Body::Table(t) => {
                    for r in &t.rows {
                        let cells: Vec<_> =
                            r.iter().map(|c| c.lines.iter().map(Line::text).collect::<Vec<_>>().join(" ")).collect();
                        let _ = writeln!(s, "{}", cells.join("\t"));
                    }
                }
                Body::Opaque(_) => {
                    let mut t = String::new();
                    u.plain(&mut t);
                    if !t.is_empty() {
                        let _ = writeln!(s, "[{}]", t.trim());
                    }
                }
                _ => u.lines().iter().for_each(|l| line(l, &mut count, &mut s)),
            }
        }
        if i.outline {
            s.push('\n');
        }
    }
    s.trim_end().to_string() + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_becomes_one_web_page_and_plain_text() {
        let mut d = html::parse(
            r#"<html><head><title>A &amp; B</title></head><body><div id="d" style="position:absolute;left:48px;top:120px;width:300px">
            <p id="p" data-tag="to-do">task</p><ol id="o"><li id="l1">one</li><li id="l2">two</li></ol>
            <img id="i" src="http://x/1" width="30" height="20" alt="hut" />
            <table id="t"><tr><td id="c1">a</td><td id="c2">b</td></tr></table></div></body></html>"#,
        );
        d.ink = vec![ink::tests::stroke(100, 100)];
        let h = to_html(&d, |a| (a == "http://x/1").then(|| vec![0x89, b'P', 1]));
        assert!(h.contains("src=\"data:image/png;base64,iVAB\"") && !h.contains("name:part"), "{h}");
        assert!(h.contains("A &amp; B</h1>") && h.contains("<svg") && h.contains("<path d=\"M"));
        assert_eq!(to_text(&d), "A & B\n\n[ ] task\n1. one\n2. two\n[hut]\na\tb\n");
    }
}
