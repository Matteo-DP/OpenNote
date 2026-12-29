//! Geometry for handwriting: cutting, selecting, moving, shapes, and making
//! a neat shape out of a rough one. Everything is in himetric.
use crate::ink::Stroke;

pub type P = (f32, f32);
type Pt = (i32, i32, u16);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Form {
    Line,
    Arrow,
    DoubleArrow,
    Rectangle,
    Ellipse,
    Triangle,
    Diamond,
    /// Two axes, or three as seen from a corner.
    Axes,
    Axes3,
}

impl Form {
    pub const ALL: [(Form, &str, &str); 9] = [
        (Form::Line, "line", "Line"),
        (Form::Arrow, "arrow", "Arrow"),
        (Form::DoubleArrow, "arrows", "Double arrow"),
        (Form::Rectangle, "rectangle", "Rectangle"),
        (Form::Ellipse, "ellipse", "Ellipse"),
        (Form::Triangle, "triangle", "Triangle"),
        (Form::Diamond, "diamond", "Diamond"),
        (Form::Axes, "axes", "Two axes"),
        (Form::Axes3, "axes3", "Three axes"),
    ];
    pub fn named(name: &str) -> Option<Form> {
        Form::ALL.iter().find(|f| f.1 == name).map(|f| f.0)
    }
}

fn f(p: &Pt) -> P {
    (p.0 as f32, p.1 as f32)
}
fn dist(a: P, b: P) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}
/// Distance from `p` to the line piece `a`–`b`.
fn off(p: P, a: P, b: P) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = dx * dx + dy * dy;
    let t = if l > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l).clamp(0.0, 1.0) } else { 0.0 };
    dist(p, (a.0 + t * dx, a.1 + t * dy))
}

/// Rub out what lies within `r` of the path `a`–`b`. Nothing when the stroke
/// is not touched, otherwise the pieces that are left.
pub fn cut(s: &Stroke, a: P, b: P, r: f32) -> Option<Vec<Stroke>> {
    let reach = r + s.width as f32 / 2.0;
    let (x0, y0, x1, y1) = s.bounds();
    if a.0.max(b.0) < x0 as f32 - reach
        || a.0.min(b.0) > x1 as f32 + reach
        || a.1.max(b.1) < y0 as f32 - reach
        || a.1.min(b.1) > y1 as f32 + reach
    {
        return None;
    }
    let gone = |p: &Pt| off(f(p), a, b) <= reach;
    // Long pieces between points are cut in the middle, so add points there.
    let step = (r / 3.0).max(8.0);
    let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let near = reach + dist(a, b) / 2.0;
    let mut pts: Vec<(Pt, bool)> = vec![];
    for (i, p) in s.pts.iter().enumerate() {
        if let Some(q) = i.checked_sub(1).map(|i| &s.pts[i]) {
            let l = dist(f(p), f(q));
            if l > step && off(mid, f(q), f(p)) <= near {
                let n = (l / step).ceil().min(2000.0) as i32;
                for k in 1..n {
                    let t = k as f32 / n as f32;
                    let at = |a: i32, b: i32| (a as f32 + (b - a) as f32 * t).round() as i32;
                    pts.push(((at(q.0, p.0), at(q.1, p.1), at(q.2 as i32, p.2 as i32) as u16), true));
                }
            }
        }
        pts.push((*p, false));
    }
    if !pts.iter().any(|p| gone(&p.0)) {
        return None;
    }
    let mut out: Vec<Vec<Pt>> = vec![vec![]];
    for (i, (p, added)) in pts.iter().enumerate() {
        if gone(p) {
            if !out.last().unwrap().is_empty() {
                out.push(vec![]);
            }
            continue;
        }
        // Added points matter only at the ends of a piece.
        let edge = [i.wrapping_sub(1), i + 1].iter().any(|n| pts.get(*n).is_some_and(|q| gone(&q.0)));
        if !added || edge {
            out.last_mut().unwrap().push(*p);
        }
    }
    let keep = |v: &Vec<Pt>| !v.is_empty() && (v.len() > 1 || s.pts.len() == 1);
    // The first piece goes on as the same stroke, the others are new.
    let id = |n: usize| if n == 0 || s.id.is_empty() { s.id.clone() } else { crate::doc::fresh_id("") };
    Some(out.into_iter().filter(keep).enumerate().map(|(n, pts)| Stroke { id: id(n), pts, ..s.clone() }).collect())
}

/// Whether most of a stroke lies inside a loop.
pub fn inside(s: &Stroke, ring: &[P]) -> bool {
    let within = |p: P| {
        let mut odd = false;
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
                odd = !odd;
            }
        }
        odd
    };
    ring.len() > 2 && s.pts.iter().filter(|p| within(f(p))).count() * 5 > s.pts.len() * 3
}

/// Left, top, right, bottom of several strokes.
pub fn bounds<'a>(v: impl Iterator<Item = &'a Stroke>) -> Option<(f32, f32, f32, f32)> {
    v.filter(|s| !s.pts.is_empty())
        .map(|s| s.bounds())
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
        .map(|b| (b.0 as f32, b.1 as f32, b.2 as f32, b.3 as f32))
}

/// Scale around `o`, then move by `by`.
pub fn transform(s: &mut Stroke, o: P, scale: P, by: P) {
    for p in &mut s.pts {
        p.0 = (o.0 + (p.0 as f32 - o.0) * scale.0 + by.0).round() as i32;
        p.1 = (o.1 + (p.1 as f32 - o.1) * scale.1 + by.1).round() as i32;
    }
}

/// End of a line from `a`, drawn to level, upright or half way when close.
pub fn snap(a: P, b: P) -> P {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let turn = std::f32::consts::FRAC_PI_4;
    let angle = dy.atan2(dx);
    let near = (angle / turn).round() * turn;
    if (angle - near).abs() > 0.08 {
        return b;
    }
    let l = dx * near.cos() + dy * near.sin();
    (a.0 + l * near.cos(), a.1 + l * near.sin())
}

fn arrow(a: P, b: P) -> Vec<P> {
    let l = dist(a, b);
    let head = (l * 0.25).clamp(120.0, 500.0).min(l);
    let angle = (b.1 - a.1).atan2(b.0 - a.0);
    let wing = |t: f32| (b.0 - head * (angle + t).cos(), b.1 - head * (angle + t).sin());
    vec![a, b, wing(0.45), b, wing(-0.45)]
}

/// Lines of a shape drawn from `a` to `b`. One list of points per stroke.
pub fn form(kind: Form, a: P, b: P) -> Vec<Vec<P>> {
    let (l, t, r, m) = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
    let (cx, cy) = ((l + r) / 2.0, (t + m) / 2.0);
    match kind {
        Form::Line => vec![vec![a, snap(a, b)]],
        Form::Arrow => vec![arrow(a, snap(a, b))],
        Form::DoubleArrow => {
            let b = snap(a, b);
            let mut back = arrow(b, a);
            back.reverse();
            back.extend(arrow(a, b).into_iter().skip(1));
            vec![back]
        }
        Form::Rectangle => vec![vec![(l, t), (r, t), (r, m), (l, m), (l, t)]],
        Form::Triangle => vec![vec![(cx, t), (r, m), (l, m), (cx, t)]],
        Form::Diamond => vec![vec![(cx, t), (r, cy), (cx, m), (l, cy), (cx, t)]],
        Form::Ellipse => vec![ellipse((cx, cy), (r - l) / 2.0, (m - t) / 2.0, 0.0)],
        Form::Axes => vec![arrow((l, m), (l, t)), arrow((l, m), (r, m))],
        Form::Axes3 => {
            let o = (l + (r - l) * 0.35, t + (m - t) * 0.65);
            vec![arrow(o, (o.0, t)), arrow(o, (r, o.1)), arrow(o, (l, m))]
        }
    }
}

fn ellipse(c: P, a: f32, b: f32, turn: f32) -> Vec<P> {
    let n = ((a.abs() + b.abs()) / 60.0).clamp(24.0, 120.0) as usize;
    let (s, k) = turn.sin_cos();
    (0..=n)
        .map(|i| {
            let (y, x) = (i as f32 / n as f32 * std::f32::consts::TAU).sin_cos();
            let (x, y) = (x * a, y * b);
            (c.0 + x * k - y * s, c.1 + x * s + y * k)
        })
        .collect()
}

/// Points for a stroke, with the same pressure all along.
pub fn points(v: &[P]) -> Vec<Pt> {
    v.iter().map(|p| (p.0.round() as i32, p.1.round() as i32, crate::ink::FULL / 2)).collect()
}

/// Corners that matter: points further than `eps` from the line without them.
fn corners(p: &[P], eps: f32) -> Vec<P> {
    let mut keep = vec![false; p.len()];
    let mut todo = vec![(0, p.len() - 1)];
    keep[0] = true;
    keep[p.len() - 1] = true;
    while let Some((i, j)) = todo.pop() {
        let far = (i + 1..j).map(|k| (k, off(p[k], p[i], p[j]))).max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((k, _)) = far.filter(|f| f.1 > eps) {
            keep[k] = true;
            todo.extend([(i, k), (k, j)]);
        }
    }
    p.iter().zip(keep).filter(|k| k.1).map(|k| *k.0).collect()
}

/// The neat shape that a rough stroke was meant to be, if that is clear.
pub fn tidy(s: &Stroke) -> Option<Stroke> {
    let p: Vec<P> = s.pts.iter().map(f).collect();
    let (l, t, r, m) = bounds([s].into_iter())?;
    let size = (r - l).hypot(m - t);
    let length: f32 = p.windows(2).map(|w| dist(w[0], w[1])).sum();
    if p.len() < 6 || size < 300.0 {
        return None; // a letter or a dot
    }
    let (a, b) = (p[0], p[p.len() - 1]);
    let made = |v: Vec<P>| Some(Stroke { pts: points(&v), ..s.clone() });
    if dist(a, b) > 0.92 * length && p.iter().all(|q| off(*q, a, b) < 0.05 * length) {
        return made(vec![a, snap(a, b)]);
    }
    if dist(a, b) > 0.2 * size || length > 4.5 * size {
        return None;
    }
    let (cx, cy, rx, ry) = ((l + r) / 2.0, (t + m) / 2.0, (r - l) / 2.0, (m - t) / 2.0);
    if rx < 0.08 * size || ry < 0.08 * size {
        return None;
    }
    let rough: f32 =
        p.iter().map(|q| (((q.0 - cx) / rx).hypot((q.1 - cy) / ry) - 1.0).abs()).sum::<f32>() / p.len() as f32;
    if rough < 0.085 {
        // Nearly round becomes round.
        let (rx, ry) = if (rx / ry - 1.0).abs() < 0.12 { ((rx + ry) / 2.0, (rx + ry) / 2.0) } else { (rx, ry) };
        return made(ellipse((cx, cy), rx, ry, 0.0));
    }
    // Start at the point furthest from the middle, which is a corner.
    let start = (0..p.len()).max_by(|i, j| dist(p[*i], (cx, cy)).total_cmp(&dist(p[*j], (cx, cy))))?;
    let ring: Vec<P> = p[start..].iter().chain(&p[..=start]).copied().collect();
    let mut c = corners(&ring, 0.09 * size);
    c.pop();
    // Corners close together are one.
    c.dedup_by(|a, b| dist(*a, *b) < 0.12 * size);
    if c.len() > 1 && dist(c[0], c[c.len() - 1]) < 0.12 * size {
        c.pop();
    }
    let level = |a: P, b: P| {
        let t = (b.1 - a.1).atan2(b.0 - a.0).abs() % std::f32::consts::FRAC_PI_2;
        t.min(std::f32::consts::FRAC_PI_2 - t) < 0.22
    };
    match c.len() {
        3 => made(vec![c[0], c[1], c[2], c[0]]),
        4 if (0..4).all(|i| level(c[i], c[(i + 1) % 4])) => {
            // Use the average side, not the furthest bump.
            let side = |mut v: Vec<f32>| {
                v.sort_by(f32::total_cmp);
                ((v[0] + v[1]) / 2.0, (v[2] + v[3]) / 2.0)
            };
            let (l, r) = side(c.iter().map(|p| p.0).collect());
            let (t, m) = side(c.iter().map(|p| p.1).collect());
            made(vec![(l, t), (r, t), (r, m), (l, m), (l, t)])
        }
        4 => made(vec![c[0], c[1], c[2], c[3], c[0]]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(v: &[P]) -> Stroke {
        Stroke {
            id: String::new(),
            pts: points(v),
            width: 50,
            height: 50,
            color: "#000000".into(),
            transparency: 0,
            highlighter: false,
            rect: false,
        }
    }
    /// Along the corners, with a shaky hand.
    fn shaky(c: &[P], wobble: f32) -> Stroke {
        let mut v = vec![];
        for (k, w) in c.windows(2).enumerate() {
            for i in 0..25 {
                let t = i as f32 / 25.0;
                let n = ((i * 7 + k * 13) as f32).sin() * wobble;
                v.push((w[0].0 + (w[1].0 - w[0].0) * t + n, w[0].1 + (w[1].1 - w[0].1) * t - n));
            }
        }
        stroke(&v)
    }

    #[test]
    fn rubbing_cuts_a_stroke_in_two() {
        // Two points only: the cut falls between them.
        let s = stroke(&[(0.0, 0.0), (1000.0, 0.0)]);
        let v = cut(&s, (500.0, -300.0), (500.0, 300.0), 75.0).unwrap();
        assert_eq!(v.len(), 2);
        let (left, right) = (v[0].pts.last().unwrap().0, v[1].pts[0].0);
        assert!((370..=400).contains(&left) && (600..=630).contains(&right), "{left} {right}");
        assert_eq!((v[0].pts.len(), v[1].pts.len()), (2, 2), "no more points than needed");
        assert!(cut(&s, (500.0, 200.0), (500.0, 300.0), 75.0).is_none());
        assert!(cut(&s, (-100.0, 0.0), (1100.0, 0.0), 75.0).unwrap().is_empty());
        let end = cut(&s, (1000.0, 0.0), (1000.0, 0.0), 50.0).unwrap();
        assert_eq!((end.len(), end[0].pts[0].0), (1, 0));
    }

    #[test]
    fn a_loop_takes_what_is_mostly_inside() {
        let ring = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
        assert!(inside(&stroke(&[(10.0, 10.0), (50.0, 50.0), (110.0, 50.0), (90.0, 90.0)]), &ring));
        assert!(!inside(&stroke(&[(90.0, 50.0), (150.0, 50.0), (200.0, 50.0)]), &ring));
        assert!(!inside(&stroke(&[(10.0, 10.0)]), &ring[..2]));
    }

    #[test]
    fn strokes_are_moved_and_scaled() {
        let mut s = stroke(&[(10.0, 10.0), (20.0, 30.0)]);
        transform(&mut s, (10.0, 10.0), (2.0, 0.5), (5.0, 0.0));
        assert_eq!(s.bounds(), (15, 10, 35, 20));
    }

    #[test]
    fn shapes_fill_the_box_they_are_drawn_in() {
        for (kind, name, _) in Form::ALL {
            let v: Vec<_> = form(kind, (2000.0, 1500.0), (100.0, 200.0)).iter().map(|p| stroke(p)).collect();
            let b = bounds(v.iter()).unwrap();
            assert!(
                b.0 >= 99.0 && b.1 >= 199.0 && b.2 <= 2001.0 && b.3 <= 1501.0 || name.starts_with("a"),
                "{name} {b:?}"
            );
            assert!(b.2 - b.0 > 1200.0 && b.3 - b.1 > 800.0, "{name} {b:?}");
            assert_eq!(Form::named(name), Some(kind));
        }
        assert_eq!(snap((0.0, 0.0), (1000.0, 20.0)).1, 0.0);
        assert_eq!(snap((0.0, 0.0), (1000.0, 300.0)), (1000.0, 300.0));
    }

    #[test]
    fn rough_shapes_become_neat() {
        let of = |s: &Stroke| tidy(s).map(|s| s.pts.len());
        assert_eq!(of(&shaky(&[(0.0, 0.0), (2000.0, 30.0)], 12.0)), Some(2));
        let square = [(0.0, 0.0), (2000.0, 40.0), (1960.0, 1500.0), (20.0, 1520.0), (15.0, 30.0)];
        let s = tidy(&shaky(&square, 15.0)).unwrap();
        assert_eq!(s.pts.len(), 5);
        assert!(s.pts.windows(2).all(|w| w[0].0 == w[1].0 || w[0].1 == w[1].1), "{:?}", s.pts);
        assert_eq!(of(&shaky(&[(1000.0, 0.0), (2000.0, 1500.0), (0.0, 1500.0), (990.0, 20.0)], 15.0)), Some(4));
        let round: Vec<P> = ellipse((0.0, 0.0), 1000.0, 940.0, 0.0)
            .iter()
            .map(|p| (p.0 * 1.02, p.1 + (p.0 / 90.0).sin() * 25.0))
            .collect();
        let b = tidy(&stroke(&round)).unwrap().bounds();
        assert!(((b.2 - b.0) - (b.3 - b.1)).abs() < 5, "round: {b:?}");
    }

    #[test]
    fn writing_is_left_alone() {
        let wave: Vec<P> = (0..60).map(|i| (i as f32 * 30.0, (i as f32 / 3.0).sin() * 300.0)).collect();
        assert!(tidy(&stroke(&wave)).is_none());
        assert!(tidy(&stroke(&[(0.0, 0.0), (50.0, 50.0)])).is_none());
        let open = shaky(&[(0.0, 0.0), (0.0, 1500.0), (1000.0, 1500.0)], 5.0);
        assert!(tidy(&open).is_none(), "an L");
    }
}
