//! Pages that are too large for one upload are cut into several.
use crate::{doc::*, ink::PX};

/// Number of a block, or of a stroke.
type What = Result<usize, usize>;

/// Where the first block of a following page goes.
const TOP: f32 = 120.0;

fn bottom(i: &Item) -> f32 {
    let tall: f32 = i
        .units
        .iter()
        .map(|u| match &u.body {
            Body::Opaque(View::Image { h, .. }) => *h,
            _ => 20.0,
        })
        .sum();
    i.y + tall
}

/// Bytes and pictures.
type Load = (usize, usize);

/// Pictures that the service takes on one page.
pub const PICTURES: usize = 150;

/// Cut a page between its blocks, so that no part weighs more than `limit` or
/// has more than `PICTURES`. `weigh` gives the size of an attachment in bytes.
/// Pictures weigh nothing, because they can follow later. Handwriting stays
/// with what it was written on. Returns the page itself when it fits, or when
/// one block alone is too heavy to help.
pub fn split(d: &Doc, limit: usize, weigh: impl Fn(&str) -> usize) -> Vec<Doc> {
    // About what a stroke takes as text.
    let ink = |s: &crate::ink::Stroke| 130 + crate::ink::light(s).pts.len() * 20;
    let pictures = |i: &Item| i.units.iter().filter(|u| matches!(u.body, Body::Opaque(View::Image { .. }))).count();
    let block = |i: &Item| {
        let own = Doc { items: vec![i.clone()], ..Default::default() };
        let files = own.units().filter_map(|u| match &u.body {
            Body::Opaque(View::File { url, .. }) => Some(weigh(url)),
            _ => None,
        });
        files.sum::<usize>() + own.words().iter().map(|w| w.len() * 3 + 1).sum::<usize>() + 300
    };
    let total = d.items.iter().map(block).sum::<usize>() + d.ink.iter().map(ink).sum::<usize>();
    let shown = d.items.iter().map(pictures).sum::<usize>();
    if (total <= limit && shown <= PICTURES) || d.items.len() + d.ink.len() < 2 {
        return vec![d.clone()];
    }
    // What lies side by side stays together: cut only where nothing crosses.
    // (top, bottom, (weight, pictures), block or stroke)
    let mut parts: Vec<(f32, f32, Load, What)> = d
        .items
        .iter()
        .enumerate()
        .map(|(n, i)| (i.y, bottom(i), (block(i), pictures(i)), Ok(n)))
        .chain(d.ink.iter().enumerate().map(|(n, s)| {
            let b = s.bounds();
            (b.1 as f32 * PX, b.3 as f32 * PX, (ink(s), 0), Err(n))
        }))
        .collect();
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut bands: Vec<(f32, f32, Load, Vec<What>)> = vec![];
    for (top, low, weight, what) in parts {
        match bands.last_mut().filter(|b| top < b.1 - 1.0) {
            Some(b) => {
                b.1 = b.1.max(low);
                b.2 = (b.2.0 + weight.0, b.2.1 + weight.1);
                b.3.push(what);
            }
            None => bands.push((top, low, weight, vec![what])),
        }
    }
    let mut pages: Vec<(f32, Load, Vec<What>)> = vec![];
    for (top, _, weight, what) in bands {
        match pages.last_mut().filter(|p| p.1.0 + weight.0 <= limit && p.1.1 + weight.1 <= PICTURES) {
            Some(p) => {
                p.1 = (p.1.0 + weight.0, p.1.1 + weight.1);
                p.2.extend(what);
            }
            None => pages.push((top, weight, what)),
        }
    }
    let n = pages.len();
    pages
        .into_iter()
        .enumerate()
        .map(|(k, (top, _, what))| {
            let up = if k == 0 { 0.0 } else { top - TOP };
            let mut p = Doc { items: vec![], ink: vec![], ..d.clone() };
            if n > 1 {
                p.title = format!("{} ({} of {n})", d.title, k + 1).trim().into();
            }
            // In the order they had, which is also the order of drawing.
            let (mut items, mut strokes): (Vec<_>, Vec<_>) =
                (what.iter().filter_map(|w| w.ok()).collect(), what.iter().filter_map(|w| w.err()).collect());
            items.sort();
            strokes.sort();
            for i in items {
                let mut i = d.items[i].clone();
                i.y -= up;
                p.items.push(i);
            }
            for s in strokes {
                let mut s = d.ink[s].clone();
                crate::draw::transform(&mut s, (0.0, 0.0), (1.0, 1.0), (0.0, -up / PX));
                p.ink.push(s);
            }
            if !p.items.iter().any(|i| i.outline) {
                let mut b = Doc::blank("").items;
                b.iter_mut().for_each(|i| i.y = 90.0);
                p.items.splice(0..0, b);
            }
            p
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ink::tests::stroke;

    fn slides(n: usize) -> Doc {
        let mut d = Doc::blank("Lecture");
        for k in 0..n {
            let y = 200.0 + k as f32 * 520.0;
            let body = Body::Opaque(View::Image { src: format!("s{k}"), w: 800.0, h: 500.0, alt: String::new() });
            d.items.push(Item {
                id: format!("i{k}"),
                x: 48.0,
                y,
                w: 800.0,
                outline: false,
                units: vec![Unit { id: format!("u{k}"), body }],
            });
            d.ink.push(stroke(3000, ((y + 100.0) / PX) as i32));
        }
        d
    }

    #[test]
    fn a_page_is_cut_only_when_the_service_cannot_hold_it() {
        let d = slides(150);
        assert_eq!(split(&d, 10_000_000, |_| 1_000_000), std::slice::from_ref(&d), "pictures follow later");
        let v = split(&slides(200), 10_000_000, |_| 0);
        assert_eq!(v.iter().map(|p| p.attachments().len()).collect::<Vec<_>>(), [150, 50]);
        assert_eq!(v[1].title, "Lecture (2 of 2)");
        for p in &v {
            assert_eq!(p.ink.len(), p.attachments().len());
            for (s, i) in p.ink.iter().zip(p.items.iter().filter(|i| !i.outline)) {
                let y = s.bounds().1 as f32 * PX;
                assert!((y - i.y - 100.0).abs() < 1.0, "ink stays on its slide: {y} {}", i.y);
            }
            assert!(p.items.iter().any(|i| i.outline), "somewhere to type");
        }
        assert_eq!(v[1].items.iter().find(|i| !i.outline).unwrap().y, TOP);
        // Room for about three slides with their writing.
        assert_eq!(split(&slides(7), 1700, |_| 0).len(), 3);
    }

    #[test]
    fn writing_across_two_slides_keeps_them_together() {
        let mut d = slides(2);
        d.ink[0].pts.push((3000, (900.0 / PX) as i32, 1));
        assert_eq!(split(&d, 700, |_| 0).len(), 2, "the empty text box, then both slides");
    }
}
