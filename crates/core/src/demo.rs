//! Sample content for trying the app without an account, and for benchmarks.
use crate::{
    Result,
    ink::{self, Stroke},
    store::{Node, NodeKind, PageMeta, Store},
};

fn node(id: &str, kind: NodeKind, parent: &str, name: &str) -> Node {
    Node { id: id.into(), kind, parent: parent.into(), name: name.into(), modified: "1".into() }
}

const WELCOME: &str = r##"<html><head><title>Field station handover</title></head><body data-absolute-enabled="true">
<div id="div:1" style="position:absolute;left:48px;top:120px;width:560px">
<p id="p:1">Notes for whoever takes over the <span style="font-weight:bold">north hut</span>. Everything here can be edited.</p>
<h2 id="h2:1" style="font-size:14pt;color:#2e75b5">Before the weekend</h2>
<p id="p:2" data-tag="to-do:completed">Swap the weather mast battery</p>
<p id="p:3" data-tag="to-do">Copy the logger data to <span style="font-style:italic">both</span> drives</p>
<p id="p:4" data-tag="to-do">Order <span style="background-color:yellow">two</span> spare anemometer cups</p>
<h2 id="h2:2" style="font-size:14pt;color:#2e75b5">Opening up</h2>
<ol id="ol:1"><li id="li:1">Check the stove pipe for nests</li><li id="li:2">Turn on the water<ul><li id="li:3">main valve is behind the stairs</li><li id="li:4">a quarter turn is <span style="text-decoration:underline">enough</span></li></ul></li><li id="li:5">Log the arrival time</li></ol>
<p id="p:5">Reading taken at 06:00, in H<sub>2</sub>O equivalent:</p>
<table id="table:1"><tr><td>Site</td><td>Depth</td><td>Trend</td></tr><tr><td>Ridge</td><td>41 cm</td><td>rising</td></tr><tr><td>Lower bog</td><td>12 cm</td><td>steady</td></tr></table>
</div>
<div id="div:2" style="position:absolute;left:660px;top:150px;width:260px">
<p id="p:6"><span style="font-weight:bold">Radio</span></p>
<p id="p:7">Channel 4, on the hour. The spare handset is in the green box.</p>
</div></body></html>"##;

pub fn seed(s: &mut Store) -> Result<()> {
    use NodeKind::*;
    s.set_nodes(&[
        node("n1", Notebook, "", "Field work"),
        node("s1", Section, "n1", "North hut"),
        node("s2", Section, "n1", "Instruments"),
        node("g1", Group, "n1", "Archive"),
        node("s3", Section, "g1", "Last season"),
        node("n2", Notebook, "", "Home"),
        node("s4", Section, "n2", "Garden"),
    ])?;
    let page = |id: &str, title: &str, level| PageMeta {
        id: id.into(),
        title: title.into(),
        level,
        modified: "1".into(),
        ..Default::default()
    };
    let set = |s: &mut Store, sec: &str, v: &[(&str, &str, u8, &str)]| -> Result<()> {
        s.set_pages(sec, "1", &v.iter().map(|p| page(p.0, p.1, p.2)).collect::<Vec<_>>())?;
        for (id, title, _, body) in v {
            let html = if body.starts_with("<html") {
                body.to_string()
            } else {
                format!(
                    "<html><head><title>{title}</title></head><body><div id=\"div:1\"><p id=\"p:1\">{body}</p></div></body></html>"
                )
            };
            s.set_base(id, &html, "1")?;
        }
        Ok(())
    };
    set(
        s,
        "s1",
        &[
            ("p1", "Field station handover", 0, WELCOME),
            ("p2", "Keys and codes", 1, "The spare key hangs in the wood store."),
            ("p3", "Snow log", 0, "First snow on the ridge, 3 cm by evening."),
        ],
    )?;
    s.set_base("p3", &format!("{SNOW}{}{}", ink::MARK, ink::render(&scribble(12, 0))), "1")?;
    // How it was on the day before, as if it had been replaced.
    let old = format!("{SNOW}{}{}", ink::MARK, ink::render(&scribble(5, 0)));
    s.keep_in_place("p3", "old3", "1", Some(&old))?;
    set(s, "s2", &[("p4", "Anemometer calibration", 0, "Offset 0.2 m/s after the bearing change.")])?;
    set(s, "s3", &[("p5", "Closing checklist", 0, "Drain the pipes and shut the flue.")])?;
    set(s, "s4", &[("p6", "Seed order", 0, "Broad beans, leeks, and one packet of borage.")])
}

const SNOW: &str = "<html><head><title>Snow log</title></head><body><div id=\"div:1\"><p id=\"p:1\">First snow on the ridge.</p></div></body></html>";

/// Invented pen strokes: rows of loops, plus a highlighter bar.
pub fn scribble(rows: i32, seed: i32) -> Vec<Stroke> {
    let mut v = vec![];
    for row in 0..rows {
        for word in 0..6 {
            let n = 60 + (row * 7 + word * 13 + seed) % 50;
            let pts = (0..n)
                .map(|i| {
                    let t = i as f32 * 0.45;
                    let x = 1500.0 + word as f32 * 2300.0 + i as f32 * 16.0 + t.sin() * 90.0;
                    let y = 5200.0 + row as f32 * 900.0 + t.cos() * (150.0 + 90.0 * (t * 0.31 + word as f32).sin());
                    (x as i32, y as i32, (16000.0 + 12000.0 * (t * 0.7).sin()) as u16)
                })
                .collect();
            v.push(Stroke {
                id: String::new(),
                pts,
                width: 60,
                height: 60,
                color: "#1d3f8c".into(),
                transparency: 0,
                highlighter: false,
                rect: false,
            });
        }
    }
    let pts = (0..40).map(|i| (1500 + i * 100, 7000, 16000)).collect();
    v.push(Stroke {
        id: String::new(),
        pts,
        width: 420,
        height: 420,
        color: "#f2c832".into(),
        transparency: 128,
        highlighter: true,
        rect: false,
    });
    v
}

/// `n` pages of plausible size in one section.
pub fn bulk(s: &mut Store, n: usize) -> Result<()> {
    const W: [&str; 16] = [
        "ridge", "valve", "logger", "snow", "battery", "marsh", "signal", "copper", "lantern", "survey", "granite",
        "ferry", "orchard", "pivot", "cedar", "tunnel",
    ];
    s.set_nodes(&[node("n", NodeKind::Notebook, "", "Bulk"), node("s", NodeKind::Section, "n", "Bulk")])?;
    let metas: Vec<_> = (0..n)
        .map(|i| PageMeta {
            id: format!("p{i}"),
            title: format!("{} {i}", W[i % 16]),
            level: 0,
            modified: "1".into(),
            ..Default::default()
        })
        .collect();
    s.set_pages("s", "1", &metas)?;
    for (i, m) in metas.iter().enumerate() {
        let mut h = format!("<html><head><title>{}</title></head><body><div id=\"d\">", m.title);
        for p in 0..30 {
            h.push_str(&format!("<p id=\"p:{p}\">"));
            for w in 0..20 {
                h.push_str(W[(i * 7 + p * 3 + w * w + i / 16) % 16]);
                h.push(' ');
            }
            h.push_str("</p>");
        }
        s.set_base(&m.id, &(h + "</div></body></html>"), "1")?;
    }
    Ok(())
}

/// A minimal PDF with one line of text per page.
pub fn pdf(pages: usize) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = vec![];
    let mut obj = |out: &mut Vec<u8>, body: String| {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", at.len()).bytes());
    };
    let kids: String = (0..pages).map(|i| format!("{} 0 R ", 4 + i * 2)).collect();
    obj(&mut out, "<</Type/Catalog/Pages 2 0 R>>".into());
    obj(&mut out, format!("<</Type/Pages/Count {pages}/Kids[{kids}]>>"));
    obj(&mut out, "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".into());
    for i in 0..pages {
        let text = format!("BT /F 40 Tf 60 200 Td (Glacier slide {}) Tj ET", i + 1);
        obj(
            &mut out,
            format!(
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 640 360]/Resources<</Font<</F 3 0 R>>>>/Contents {} 0 R>>",
                5 + i * 2
            ),
        );
        obj(&mut out, format!("<</Length {}>>stream\n{text}\nendstream", text.len()));
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).bytes());
    at.iter().for_each(|a| out.extend(format!("{a:010} 00000 n \n").bytes()));
    out.extend(format!("trailer<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF", at.len() + 1).bytes());
    out
}
