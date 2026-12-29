//! Handwriting: the stroke model, InkML in both directions, and merging.
use crate::html::{Node, escape, parse_tree};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt::Write};

/// Page pixels (96 per inch) per ink unit (himetric, 0.01 mm).
pub const PX: f32 = 96.0 / 2540.0;
pub const FULL: u16 = 32767;
/// Separates page HTML from InkML where both are stored as one string.
pub const MARK: &str = "\n<!--opennote:inkml-->\n";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    /// Names the stroke while it is moved or recoloured. Only notebooks of our
    /// own need it; the service does not keep it, so it can be empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// x, y in himetric from the page's top left; pressure 0..=32767.
    pub pts: Vec<(i32, i32, u16)>,
    pub width: u32,
    pub height: u32,
    pub color: String,
    /// 0 opaque … 256 invisible.
    pub transparency: u16,
    pub highlighter: bool,
    pub rect: bool,
}

impl Stroke {
    /// Same stroke, allowing for rounding by the service.
    pub fn alike(&self, o: &Stroke) -> bool {
        let near = |a: Option<&(i32, i32, u16)>, b: Option<&(i32, i32, u16)>| match (a, b) {
            (Some(a), Some(b)) => a.0.abs_diff(b.0) <= 30 && a.1.abs_diff(b.1) <= 30,
            (None, None) => true,
            _ => false,
        };
        near(self.pts.first(), o.pts.first())
            && near(self.pts.last(), o.pts.last())
            && self.color.eq_ignore_ascii_case(&o.color)
            && {
                let (a, b) = (self.bounds(), o.bounds());
                [(a.0, b.0), (a.1, b.1), (a.2, b.2), (a.3, b.3)].iter().all(|(a, b)| a.abs_diff(*b) <= 40)
            }
    }
    /// Left, top, right, bottom in himetric, without pen width.
    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        self.pts.iter().fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |b, p| {
            (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))
        })
    }
    /// Whether a point (himetric) lies within `r` of the stroke.
    pub fn hit(&self, x: f32, y: f32, r: f32) -> bool {
        let r = r + self.width as f32 / 2.0;
        let b = self.bounds();
        if x < b.0 as f32 - r || y < b.1 as f32 - r || x > b.2 as f32 + r || y > b.3 as f32 + r {
            return false;
        }
        let d2 = |a: &(i32, i32, u16), b: &(i32, i32, u16)| {
            let (ax, ay, dx, dy) = (a.0 as f32, a.1 as f32, (b.0 - a.0) as f32, (b.1 - a.1) as f32);
            let len = dx * dx + dy * dy;
            let t = if len > 0.0 { (((x - ax) * dx + (y - ay) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
            (ax + t * dx - x).powi(2) + (ay + t * dy - y).powi(2)
        };
        self.pts.first().is_some_and(|p| d2(p, p) <= r * r) || self.pts.windows(2).any(|w| d2(&w[0], &w[1]) <= r * r)
    }
}

/// The same stroke without the points that do not matter: those within `off`
/// of the line between their neighbours, and `force` of its pressure.
pub fn thin(s: &Stroke, off: f32, force: f32) -> Stroke {
    let p = &s.pts;
    if p.len() < 3 {
        return s.clone();
    }
    let mut keep = vec![false; p.len()];
    (keep[0], keep[p.len() - 1]) = (true, true);
    let mut todo = vec![(0, p.len() - 1)];
    while let Some((a, b)) = todo.pop() {
        let (dx, dy) = ((p[b].0 - p[a].0) as f32, (p[b].1 - p[a].1) as f32);
        let (len, rise) = (dx * dx + dy * dy, p[b].2 as f32 - p[a].2 as f32);
        let (mut worst, mut at) = (1.0, a);
        for i in a + 1..b {
            let (x, y) = ((p[i].0 - p[a].0) as f32, (p[i].1 - p[a].1) as f32);
            let t = if len > 0.0 { ((x * dx + y * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
            let far = (x - t * dx).hypot(y - t * dy) / off;
            let wrong = far.max((p[i].2 as f32 - p[a].2 as f32 - t * rise).abs() / force);
            if wrong > worst {
                (worst, at) = (wrong, i);
            }
        }
        if at > a {
            keep[at] = true;
            todo.extend([(a, at), (at, b)]);
        }
    }
    let pts = p.iter().zip(keep).filter(|k| k.1).map(|k| *k.0).collect();
    Stroke { pts, ..s.clone() }
}

/// For sending: 0.02 mm and 2% of the pressure, which nobody can see. It
/// takes less than half the room.
pub fn light(s: &Stroke) -> Stroke {
    thin(s, 2.0, 650.0)
}

/// Indices in `a` that have no counterpart in `b`, matching one to one.
fn unmatched(a: &[Stroke], b: &[Stroke]) -> Vec<usize> {
    let mut used = vec![false; b.len()];
    let mut hint = 0;
    let mut out = vec![];
    for (i, s) in a.iter().enumerate() {
        // Strokes keep their order, so the match is nearly always next.
        match (hint..b.len()).chain(0..hint).find(|j| !used[*j] && s.alike(&b[*j])) {
            Some(j) => {
                used[j] = true;
                hint = j + 1;
            }
            None => out.push(i),
        }
    }
    out
}

pub fn same(a: &[Stroke], b: &[Stroke]) -> bool {
    a.len() == b.len() && unmatched(a, b).is_empty()
}

/// Every stroke of `want` is present in `have`.
pub fn covers(have: &[Stroke], want: &[Stroke]) -> bool {
    unmatched(want, have).is_empty()
}

/// Apply the `prev` → `local` changes on top of `fresh`.
pub fn merge(prev: &[Stroke], local: &[Stroke], fresh: &[Stroke]) -> Vec<Stroke> {
    let pick = |v: &[Stroke], i: Vec<usize>| i.into_iter().map(|i| v[i].clone()).collect::<Vec<_>>();
    let gone = pick(prev, unmatched(prev, local));
    let mut out = pick(fresh, unmatched(fresh, &gone));
    out.extend(pick(local, unmatched(local, prev)));
    out
}

fn name(n: &Node) -> &str {
    n.tag.rsplit(':').next().unwrap_or("")
}

#[derive(Clone)]
struct Format {
    /// Role of each channel: x, y, f or something ignored.
    channels: Vec<char>,
    scale: f64,
    fmax: f64,
}

#[derive(Default)]
struct Defs {
    formats: HashMap<String, Format>,
    brushes: HashMap<String, Stroke>,
}

fn walk<'a>(n: &'a Node, f: &mut dyn FnMut(&'a Node)) {
    f(n);
    n.kids.iter().for_each(|k| walk(k, f));
}

fn id(n: &Node) -> String {
    [n.attr("xml:id"), n.attr("id")].into_iter().find(|s| !s.is_empty()).unwrap_or("").into()
}

fn format(n: &Node) -> Format {
    let mut f = Format { channels: vec![], scale: 1.0, fmax: FULL as f64 };
    walk(n, &mut |c| {
        if name(c) == "channel" {
            let ch = c.attr("name").to_ascii_lowercase().chars().next().unwrap_or('?');
            if ch == 'x' {
                f.scale = match c.attr("units") {
                    "cm" => 1000.0,
                    "mm" => 100.0,
                    "in" => 2540.0,
                    _ => 1.0,
                };
            }
            if ch == 'f' {
                f.fmax = c.attr("max").parse().ok().filter(|m| *m > 0.0).unwrap_or(FULL as f64);
            }
            f.channels.push(ch);
        }
    });
    if f.channels.is_empty() {
        f.channels = vec!['x', 'y', 'f'];
    }
    f
}

fn brush(n: &Node) -> Stroke {
    let mut b = Stroke {
        id: String::new(),
        pts: vec![],
        width: 53,
        height: 53,
        color: "#000000".into(),
        transparency: 0,
        highlighter: false,
        rect: false,
    };
    walk(n, &mut |p| {
        let v = p.attr("value");
        let size = || {
            let k = match p.attr("units") {
                "cm" => 1000.0,
                "mm" => 100.0,
                _ => 1.0,
            };
            v.parse::<f64>().ok().map(|s| (s * k).round().clamp(1.0, 5000.0) as u32)
        };
        match p.attr("name") {
            "width" => b.width = size().unwrap_or(b.width),
            "height" => b.height = size().unwrap_or(b.height),
            "color" if v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|c| c.is_ascii_hexdigit()) => {
                b.color = v.into()
            }
            "transparency" => b.transparency = v.parse::<u16>().unwrap_or(0).min(256),
            "tip" => b.rect = v == "rectangle",
            "rasterOp" => b.highlighter = v == "maskPen",
            _ => {}
        }
    });
    b
}

/// Read InkML. The flag is true when some stroke could not be understood.
pub fn parse(xml: &str) -> (Vec<Stroke>, bool) {
    let (root, _) = parse_tree(xml);
    let mut d = Defs::default();
    walk(&root, &mut |n| match name(n) {
        "context" => drop(d.formats.insert(id(n), format(n))),
        "brush" => drop(d.brushes.insert(id(n), brush(n))),
        _ => {}
    });
    let (mut out, mut lossy) = (vec![], false);
    traces(&root, ("", ""), &d, &mut out, &mut lossy);
    (out, lossy)
}

fn traces<'a>(n: &'a Node, inherited: (&'a str, &'a str), d: &Defs, out: &mut Vec<Stroke>, lossy: &mut bool) {
    let or = |a: &'a str, b: &'a str| if a.is_empty() { b } else { a.trim_start_matches('#') };
    let refs = (or(n.attr("contextref"), inherited.0), or(n.attr("brushref"), inherited.1));
    if name(n) != "trace" {
        n.kids.iter().for_each(|k| traces(k, refs, d, out, lossy));
        return;
    }
    let plain = Format { channels: vec!['x', 'y', 'f'], scale: 1.0, fmax: FULL as f64 };
    let f = d.formats.get(refs.0).unwrap_or(&plain);
    let text: String = n.kids.iter().map(|k| k.text.as_str()).collect();
    let pts: Option<Vec<_>> = text
        .split(',')
        .filter(|p| !p.trim().is_empty())
        .map(|p| {
            let (mut x, mut y, mut force) = (None, None, FULL);
            for (v, ch) in p.split_whitespace().zip(&f.channels) {
                let v = v.parse::<f64>().ok().filter(|v| v.is_finite())?;
                match ch {
                    'x' => x = Some((v * f.scale).round() as i32),
                    'y' => y = Some((v * f.scale).round() as i32),
                    'f' => force = (v / f.fmax * FULL as f64).clamp(0.0, FULL as f64) as u16,
                    _ => {}
                }
            }
            Some((x?, y?, force))
        })
        .collect();
    match pts.filter(|p| !p.is_empty() && p.iter().all(|p| p.0.abs() < 10_000_000 && p.1.abs() < 10_000_000)) {
        Some(pts) => {
            let b = d.brushes.get(refs.1).cloned().unwrap_or_else(|| brush(&Node::default()));
            out.push(Stroke { pts, ..b });
        }
        None => *lossy = true,
    }
}

/// Write InkML in the form the service documents for new pages.
pub fn render(strokes: &[Stroke]) -> String {
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="utf-8"?><inkml:ink xmlns:emma="http://www.w3.org/2003/04/emma" xmlns:msink="http://schemas.microsoft.com/ink/2010/main" xmlns:inkml="http://www.w3.org/2003/InkML"><inkml:definitions><inkml:context xml:id="ctxCoordinatesWithPressure"><inkml:inkSource xml:id="inkSrcCoordinatesWithPressure"><inkml:traceFormat><inkml:channel name="X" type="integer" max="32767" units="himetric"/><inkml:channel name="Y" type="integer" max="32767" units="himetric"/><inkml:channel name="F" type="integer" max="32767" units="dev"/></inkml:traceFormat><inkml:channelProperties><inkml:channelProperty channel="X" name="resolution" value="1" units="1/himetric"/><inkml:channelProperty channel="Y" name="resolution" value="1" units="1/himetric"/><inkml:channelProperty channel="F" name="resolution" value="1" units="1/dev"/></inkml:channelProperties></inkml:inkSource></inkml:context>"#,
    );
    let mut brushes: Vec<Stroke> = vec![];
    let mut traces = String::new();
    for (i, k) in strokes.iter().enumerate() {
        let style = Stroke { pts: vec![], ..k.clone() };
        let b = brushes.iter().position(|b| *b == style).unwrap_or_else(|| {
            brushes.push(style);
            brushes.len() - 1
        });
        let _ = write!(
            traces,
            r##"<inkml:trace xml:id="st{i}" contextRef="#ctxCoordinatesWithPressure" brushRef="#br{b}">"##
        );
        for (j, p) in k.pts.iter().enumerate() {
            let _ = write!(traces, "{}{} {} {}", if j > 0 { ", " } else { "" }, p.0, p.1, p.2);
        }
        traces.push_str("</inkml:trace>");
    }
    for (i, b) in brushes.iter().enumerate() {
        let _ = write!(s, r#"<inkml:brush xml:id="br{i}">"#);
        let mut prop = |n: &str, v: &str, unit: &str| {
            let _ = write!(s, r#"<inkml:brushProperty name="{n}" value=""#);
            escape(v, &mut s);
            let _ = write!(s, "\"{unit}/>");
        };
        prop("width", &b.width.to_string(), r#" units="himetric""#);
        prop("height", &b.height.to_string(), r#" units="himetric""#);
        prop("color", &b.color, "");
        prop("transparency", &b.transparency.to_string(), "");
        prop("tip", if b.rect { "rectangle" } else { "ellipse" }, "");
        prop("rasterOp", if b.highlighter { "maskPen" } else { "copyPen" }, "");
        prop("ignorePressure", "false", "");
        prop("antiAliased", "true", "");
        prop("fitToCurve", "false", "");
        s.push_str("</inkml:brush>");
    }
    s.push_str("</inkml:definitions><inkml:traceGroup>");
    s.push_str(&traces);
    s.push_str("</inkml:traceGroup></inkml:ink>");
    s
}

/// Join the parts of a page download into one string for `html::parse`.
pub fn join_parts(content_type: &str, body: String) -> String {
    let boundary = content_type
        .split(';')
        .find_map(|p| p.trim().strip_prefix("boundary="))
        .map(|b| b.trim_matches('"'))
        .filter(|b| !b.is_empty() && content_type.trim_start().to_ascii_lowercase().starts_with("multipart/"));
    let Some(b) = boundary else { return body };
    let (mut html, mut ink) = (String::new(), String::new());
    for part in body.split(&format!("--{b}")).skip(1) {
        let Some((head, data)) = part.split_once("\r\n\r\n").or_else(|| part.split_once("\n\n")) else { continue };
        if head.to_ascii_lowercase().contains("inkml") || (!data.contains("<html") && data.contains("ink")) {
            ink.push_str(data.trim());
        } else {
            html.push_str(data.trim());
        }
    }
    if !ink.is_empty() {
        html.push_str(MARK);
        html.push_str(&ink);
    }
    html
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn stroke(x: i32, y: i32) -> Stroke {
        Stroke {
            id: String::new(),
            pts: vec![(x, y, 9000), (x + 300, y + 200, 20000), (x + 500, y, FULL)],
            width: 70,
            height: 70,
            color: "#1D3F8C".into(),
            transparency: 0,
            highlighter: false,
            rect: false,
        }
    }

    #[test]
    fn thin_strokes_look_the_same() {
        let mut s = stroke(1000, 1000);
        s.pts = (0..400)
            .map(|i| {
                let t = i as f32 / 40.0;
                ((t * 300.0) as i32, (t.sin() * 500.0) as i32, (16000.0 + 9000.0 * (t * 0.7).cos()) as u16)
            })
            .collect();
        let v = light(&s);
        assert!(v.pts.len() * 3 < s.pts.len() && v.pts.len() > 20, "{}", v.pts.len());
        assert!(v.alike(&s) && v.pts.first() == s.pts.first() && v.pts.last() == s.pts.last());
        // Every point that was left out lies on the new line, but for a hair.
        let line = Stroke { width: 0, ..v.clone() };
        assert!(s.pts.iter().all(|p| line.hit(p.0 as f32, p.1 as f32, 2.1)));
        // A change of pressure on a straight line is kept.
        s.pts = vec![(0, 0, 100), (50, 0, 20000), (100, 0, 100)];
        assert_eq!(light(&s), s);
        s.pts = vec![(5, 5, 9); 3];
        assert_eq!(light(&s).pts.len(), 2);
        assert_eq!(light(&stroke(1, 1)).pts.last(), stroke(1, 1).pts.last());
    }

    #[test]
    fn inkml_round_trips() {
        let mut h = stroke(100, 40000);
        (h.highlighter, h.rect, h.transparency, h.height) = (true, true, 128, 300);
        let v = vec![stroke(1, 2), h, stroke(-50, 7)];
        assert_eq!(parse(&render(&v)), (v, false));
    }

    #[test]
    fn reads_other_units_orders_and_defaults() {
        let x = r##"<ink><definitions><context xml:id="c"><traceFormat><channel name="Y" units="cm"/><channel name="X" units="cm"/>
            <channel name="F" max="1023"/></traceFormat></context></definitions>
            <traceGroup contextRef="#c"><trace>1.5 2 1023,1 1 0</trace><trace>'1 2</trace></traceGroup></ink>"##;
        let (v, lossy) = parse(x);
        assert_eq!(v[0].pts, [(2000, 1500, FULL), (1000, 1000, 0)]);
        assert!(lossy && v.len() == 1);
        assert!(parse("<ink><trace>").0.is_empty());
    }

    #[test]
    fn merges_both_sides() {
        let s = |i: i32| stroke(i * 1000, 0);
        // Local erased 1 and drew 9; the server gained 5 and rounded 2.
        let mut two = s(2);
        two.pts[0].0 += 3;
        let m = merge(&[s(1), s(2)], &[s(2), s(9)], &[s(1), two.clone(), s(5)]);
        assert_eq!(m, [two, s(5), s(9)]);
        // Identical strokes are counted, not collapsed.
        assert!(!covers(&[s(1)], &[s(1), s(1)]));
    }

    #[test]
    fn multipart_is_split() {
        let body = "--b1\r\nContent-Type: text/html\r\n\r\n<html><body></body></html>\r\n--b1\r\nContent-Type: application/inkml+xml\r\n\r\n<x/>\r\n--b1--";
        assert_eq!(
            join_parts("multipart/mixed; boundary=\"b1\"", body.into()),
            format!("<html><body></body></html>{MARK}<x/>")
        );
        assert_eq!(join_parts("text/html", "a".into()), "a");
    }

    #[test]
    fn hit_testing() {
        assert!(stroke(0, 0).hit(150.0, 100.0, 10.0));
        assert!(!stroke(0, 0).hit(150.0, 300.0, 10.0));
    }
}
