//! Colours on dark paper. Notes keep the colours they were written in; only
//! what is drawn on screen changes, so other programs see no difference.
use gtk::gdk::RGBA;
use std::cell::Cell;

thread_local! {
    static LIGHT: Cell<bool> = const { Cell::new(false) };
    /// The dark page and the accent of the colour scheme in use.
    static SCHEME: Cell<(RGBA, RGBA)> =
        const { Cell::new((RGBA::new(0.102, 0.102, 0.102, 1.0), RGBA::new(0.373, 0.753, 0.604, 1.0))) };
}

pub fn is_light() -> bool {
    LIGHT.with(Cell::get)
}
pub fn set_light(on: bool) {
    LIGHT.with(|l| l.set(on));
}

/// Whether that is a change.
pub fn set_scheme(page: RGBA, accent: RGBA) -> bool {
    SCHEME.with(|s| s.replace((page, accent)) != (page, accent))
}
pub fn accent() -> RGBA {
    SCHEME.with(Cell::get).1
}
/// The page itself, behind everything on it.
pub fn page() -> RGBA {
    if is_light() { RGBA::WHITE } else { SCHEME.with(Cell::get).0 }
}
/// Headings have the hue of the accent.
pub fn heading() -> RGBA {
    let (h, s, _) = hsl(&accent());
    ink(&rgb(h, s, 0.24, 1.0))
}

fn hsl(c: &RGBA) -> (f32, f32, f32) {
    let (r, g, b) = (c.red(), c.green(), c.blue());
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((hi + lo) / 2.0, hi - lo);
    if d < 1e-5 {
        return (0.0, 0.0, l);
    }
    let h = if hi == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if hi == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h, d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-5), l)
}

fn rgb(h: f32, s: f32, l: f32, a: f32) -> RGBA {
    let f = |n: f32| {
        let k = (n + h * 2.0) % 12.0;
        l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    RGBA::new(f(0.0), f(8.0), f(4.0), a)
}

/// Text or ink in this colour, as it should look on the page.
pub fn ink(c: &RGBA) -> RGBA {
    if is_light() { *c } else { lighten(c) }
}

/// The same hue, light enough to read on dark paper.
fn lighten(c: &RGBA) -> RGBA {
    let (h, s, l) = hsl(c);
    rgb(h, s, l.max(1.0 - l).max(0.6), c.alpha())
}

/// Text colour to use on a marked background.
pub fn text_on(back: &RGBA) -> RGBA {
    let light = 0.299 * back.red() + 0.587 * back.green() + 0.114 * back.blue() > 0.5;
    if light { RGBA::new(0.1, 0.1, 0.1, 1.0) } else { RGBA::new(0.95, 0.95, 0.95, 1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_ink_becomes_light_and_keeps_its_hue() {
        let c = |s| RGBA::parse(s).unwrap();
        assert!(lighten(&c("#000000")).red() > 0.99);
        assert!(lighten(&c("#ffffff")).red() > 0.99);
        for s in ["#1d3f8c", "#c0392b", "#2f7d5b", "#f2c832", "#7a5136", "#0000ff"] {
            let (a, b) = (hsl(&c(s)), hsl(&lighten(&c(s))));
            assert!((a.0 - b.0).abs() < 0.02 && b.2 >= 0.599, "{s}: {a:?} {b:?}");
            let (h, sat, l) = a;
            let back = rgb(h, sat, l, 1.0);
            assert!((back.red() - c(s).red()).abs() < 0.01 && (back.blue() - c(s).blue()).abs() < 0.01, "{s}");
        }
        assert!(text_on(&c("yellow")).red() < 0.5 && text_on(&c("navy")).red() > 0.5);
    }
}
