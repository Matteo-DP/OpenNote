//! Pages that hold a document: slides below each other, as `pdf.rs` makes
//! them and as a printout from OneNote looks.
//!
//! Nothing is stored for this. The page is an ordinary page to every other
//! client; what is written on a slide is simply at that place of the page.
use crate::{doc::*, ink::PX};

/// Left, top, width and height in page pixels.
pub type Area = (f32, f32, f32, f32);

#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    pub area: Area,
    /// Address of the picture.
    pub src: String,
    /// The text on the slide, as far as known.
    pub text: String,
}

/// The slides of a page from top to bottom, or nothing if it is no document.
pub fn slides(d: &Doc) -> Vec<Slide> {
    let mut v: Vec<Slide> = d
        .items
        .iter()
        .filter(|i| !i.outline)
        .filter_map(|i| match i.units.as_slice() {
            [Unit { body: Body::Opaque(View::Image { src, w, h, alt }), .. }] if *w >= 400.0 && *h >= 100.0 => {
                Some(Slide { area: (i.x, i.y, *w, *h), src: src.clone(), text: alt.clone() })
            }
            _ => None,
        })
        .collect();
    v.sort_by(|a, b| a.area.1.total_cmp(&b.area.1));
    let Some(first) = v.first().map(|s| s.area) else { return vec![] };
    // In one column, without overlap. Other pictures are notes on a slide.
    let mut end = f32::MIN;
    v.retain(|s| {
        let (x, y, w, h) = s.area;
        let next = (x - first.0).abs() < 8.0 && (w - first.2).abs() < first.2 * 0.5 && y >= end - 2.0;
        if next {
            end = y + h;
        }
        next
    });
    // One picture alone is a photo, unless it is where an import puts it.
    let imported = (first.0 - 48.0).abs() < 3.0 && (first.2 - 800.0).abs() < 3.0 && (first.1 - 120.0).abs() < 3.0;
    if v.len() < 2 && !imported { vec![] } else { v }
}

/// What to show for one slide: the slide, and notes beside it. Other slides
/// are never in it.
pub fn frame(d: &Doc, all: &[Slide], n: usize) -> Area {
    let ink = d.ink.iter().filter(|s| !s.pts.is_empty()).map(|s| s.bounds());
    frame_with(d, ink, all, n)
}

/// The same with the bounds of the handwriting, for who knows them already.
pub fn frame_with(d: &Doc, ink: impl IntoIterator<Item = (i32, i32, i32, i32)>, all: &[Slide], n: usize) -> Area {
    let (x, y, w, h) = all[n].area;
    // Notes belong to the nearest slide, so split the gaps in half.
    let from = n.checked_sub(1).map_or(y, |k| (all[k].area.1 + all[k].area.3 + y) / 2.0);
    let to = all.get(n + 1).map_or(f32::MAX, |s| (y + h + s.area.1) / 2.0);
    let (mut left, mut right, mut low) = (x, x + w, y + h);
    let mut take = |l: f32, t: f32, r: f32, b: f32| {
        let middle = (t + b) / 2.0;
        if middle >= from && middle < to {
            left = left.min(l - 8.0);
            right = right.max(r + 8.0);
            low = low.max(b + 8.0);
        }
    };
    for b in ink {
        take(b.0 as f32 * PX, b.1 as f32 * PX, b.2 as f32 * PX, b.3 as f32 * PX);
    }
    for i in d.items.iter().filter(|i| i.outline && !i.units.iter().all(Unit::is_blank)) {
        // Its first line decides where it belongs.
        take(i.x, i.y, i.x + i.w, i.y + 24.0);
    }
    for i in d.items.iter().filter(|i| i.outline && i.y >= from && i.y < to && !i.units.iter().all(Unit::is_blank)) {
        // The real height is not known here.
        let lines: usize = i.units.iter().map(|u| u.lines().len().max(1)).sum();
        low = low.max(i.y + 24.0 * lines as f32 + 8.0);
    }
    let (left, low) = (left.max(0.0), low.min(to.max(y + h)));
    (left, y, right - left, low - y)
}

/// A page of a long document, with the numbers of its slides.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: String,
    pub first: usize,
    pub last: usize,
}

/// `Lecture, 13–24` holds slides 13 to 24.
fn numbers(title: &str) -> Option<(&str, usize, usize)> {
    let (name, n) = title.rsplit_once(", ")?;
    let (a, b) = n.split_once(['–', '-']).unwrap_or((n, n));
    let (a, b) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (0 < a && a <= b && b < 100_000).then_some((name, a, b))
}

/// `Lecture (2 of 3)` is a page that was too large to send.
fn piece(title: &str) -> Option<(&str, usize)> {
    let (name, n) = title.strip_suffix(')')?.rsplit_once(" (")?;
    let (k, n) = n.split_once(" of ")?;
    let (k, n): (usize, usize) = (k.parse().ok()?, n.parse().ok()?);
    (0 < k && k <= n).then_some((name, k))
}

/// The pages of the document that `id` belongs to, in order. `pages` are the
/// ids and titles in its section. `count` tells how many slides a page has;
/// it is only asked where titles do not say so.
pub fn parts(pages: &[(String, String)], id: &str, count: impl Fn(&str) -> usize) -> Vec<Part> {
    let Some(at) = pages.iter().position(|p| p.0 == id) else {
        return vec![Part { id: id.into(), first: 1, last: count(id) }];
    };
    if let Some((name, first, last)) = numbers(&pages[at].1) {
        // Follow the numbers both ways. The same PDF can be there twice, so
        // look on the right side first, and then for the nearest.
        let near = |fits: &dyn Fn(usize, usize) -> bool, from: usize, back: bool| {
            pages
                .iter()
                .enumerate()
                .filter_map(|(k, p)| numbers(&p.1).filter(|n| n.0 == name && fits(n.1, n.2)).map(|n| (k, n)))
                .min_by_key(|(k, _)| ((*k < from) != back, k.abs_diff(from)))
        };
        let mut v = std::collections::VecDeque::from([(at, first, last)]);
        while let Some((k, (_, a, b))) = near(&|_, b| b + 1 == v[0].1, v[0].0, true) {
            v.push_front((k, a, b));
        }
        while let Some((k, (_, a, b))) = near(&|a, _| a == v[v.len() - 1].2 + 1, v[v.len() - 1].0, false) {
            v.push_back((k, a, b));
        }
        return v.into_iter().map(|(k, first, last)| Part { id: pages[k].0.clone(), first, last }).collect();
    }
    let mut ids = vec![id];
    if let Some((name, k)) = piece(&pages[at].1) {
        let find = |k: usize| pages.iter().find(|p| piece(&p.1) == Some((name, k))).map(|p| p.0.as_str());
        ids = (1..k).rev().map_while(find).collect();
        ids.reverse();
        ids.push(id);
        ids.extend((k + 1..).map_while(find));
    }
    let mut next = 1;
    ids.into_iter()
        .map(|id| {
            let first = next;
            next += count(id);
            Part { id: id.into(), first, last: next - 1 }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ink::tests::stroke;

    fn page(places: &[Area]) -> Doc {
        let mut d = Doc::blank("Lecture");
        (d.items[0].x, d.items[0].w) = (872.0, 320.0);
        for (k, (x, y, w, h)) in places.iter().enumerate() {
            let body = Body::Opaque(View::Image { src: format!("s{k}"), w: *w, h: *h, alt: format!("text {k}") });
            let units = vec![Unit { id: format!("u{k}"), body }];
            d.items.push(Item { id: format!("i{k}"), x: *x, y: *y, w: *w, outline: false, units });
        }
        d
    }

    #[test]
    fn documents_are_told_from_pages_with_pictures() {
        let two = page(&[(48.0, 594.0, 800.0, 450.0), (48.0, 120.0, 800.0, 450.0)]);
        let s = slides(&two);
        assert_eq!(s.iter().map(|s| &*s.src).collect::<Vec<_>>(), ["s1", "s0"], "from top to bottom");
        assert_eq!(slides(&page(&[(48.0, 120.0, 800.0, 1100.0)])).len(), 1, "a PDF of one page");
        assert!(slides(&page(&[(200.0, 300.0, 640.0, 480.0)])).is_empty(), "a photo");
        assert!(slides(&page(&[(48.0, 120.0, 90.0, 90.0), (48.0, 300.0, 90.0, 90.0)])).is_empty(), "small ones");
        assert!(slides(&Doc::blank("x")).is_empty());
        // A picture pasted on a slide is not a slide.
        let pasted = page(&[(48.0, 120.0, 800.0, 450.0), (48.0, 594.0, 800.0, 450.0), (300.0, 200.0, 420.0, 200.0)]);
        assert_eq!(slides(&pasted).len(), 2);
    }

    #[test]
    fn a_slide_is_shown_with_the_notes_beside_it() {
        let mut d = page(&[(48.0, 120.0, 800.0, 450.0), (48.0, 594.0, 800.0, 450.0)]);
        let s = slides(&d);
        assert_eq!(frame(&d, &s, 0), (48.0, 120.0, 800.0, 450.0), "an empty text box takes no room");
        let runs = vec![Run { text: "a note".into(), ..Default::default() }];
        d.items[0].units = vec![Unit { id: "p".into(), body: Body::Text(Line { runs, ..Default::default() }) }];
        d.items[0].y = 130.0;
        d.ink = vec![stroke((1000.0 / PX) as i32, (700.0 / PX) as i32)];
        let (a, b) = (frame(&d, &s, 0), frame(&d, &s, 1));
        assert_eq!((a.0, a.1, a.2), (48.0, 120.0, 872.0 + 320.0 + 8.0 - 48.0));
        assert!(b.2 > 950.0 && b.1 == 594.0, "{b:?}");
        assert!(a.1 + a.3 <= 594.0, "the next slide stays out");
    }

    #[test]
    fn a_long_document_is_found_again_from_any_of_its_pages() {
        let p = |v: &[&str]| -> Vec<(String, String)> {
            v.iter().enumerate().map(|(k, t)| (k.to_string(), t.to_string())).collect()
        };
        let ids = |v: Vec<Part>| v.into_iter().map(|p| (p.id, p.first, p.last)).collect::<Vec<_>>();
        let all = p(&["A, 13–24", "B, 1–12", "A, 1–12", "A, 25", "A", "A, 27"]);
        let want = vec![("2".to_string(), 1, 12), ("0".into(), 13, 24), ("3".into(), 25, 25)];
        for id in ["0", "2", "3"] {
            assert_eq!(ids(parts(&all, id, |_| 0)), want);
        }
        // The same PDF twice: each copy keeps to itself.
        let twice = p(&["A, 1–2", "A, 3–4", "A, 1–2", "A, 3–4"]);
        assert_eq!(ids(parts(&twice, "2", |_| 0))[1].0, "3");
        assert_eq!(ids(parts(&twice, "1", |_| 0))[0].0, "0");
        let cut = p(&["L (2 of 2)", "L (1 of 2)", "M (2 of 2)"]);
        assert_eq!(ids(parts(&cut, "0", |_| 3)), [("1".to_string(), 1, 3), ("0".into(), 4, 6)]);
        assert_eq!(ids(parts(&cut, "9", |_| 5)), [("9".to_string(), 1, 5)]);
        assert_eq!(ids(parts(&all, "4", |_| 5)), [("4".to_string(), 1, 5)]);
    }
}
