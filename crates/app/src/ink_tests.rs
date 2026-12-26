//! Handwriting layer checks, run by `--self-test`.
use crate::{
    check,
    ink::{InkLayer, Pen},
};
use gtk::{prelude::*, subclass::prelude::*};
use std::rc::Rc;

pub fn run() -> bool {
    let hits = Rc::new(std::cell::Cell::new(0));
    let h = hits.clone();
    let ink = InkLayer::new(vec![], Rc::new(move || h.set(h.get() + 1)));
    let pen = |highlighter| Pen { color: "#1d3f8c".into(), width: 50, highlighter };
    let line = |highlighter, y: f32| {
        ink.begin(Some(&pen(highlighter)), 100.0, y, 0.2);
        (1..50).for_each(|i| ink.extend(100.0 + i as f32 * 4.0, y, 0.2 + i as f32 / 100.0));
        ink.finish()
    };
    line(false, 100.0);
    line(true, 200.0);
    check!("pen strokes are recorded", ink.strokes().len(), 2);
    check!("pressure varies along the stroke", ink.strokes()[0].pts[0].2 < ink.strokes()[0].pts[49].2, true);
    check!("strokes survive InkML", quire_core::ink::parse(&quire_core::ink::render(&ink.strokes())).0, ink.strokes());
    ink.begin(None, 150.0, 50.0, 0.5);
    ink.extend(150.0, 150.0, 0.5); // one fast swipe across the first line
    check!("eraser removes what it crosses", (ink.finish(), ink.strokes().len()), (true, 1));
    check!("undo brings it back", (ink.undo(), ink.strokes().len()), (true, 2));
    check!("redo erases it again", (ink.redo(), ink.strokes().len(), ink.redo()), (true, 1, false));
    ink.undo();
    line(false, 300.0);
    check!("new writing ends redo", (ink.redo(), ink.strokes().len()), (false, 3));
    check!("every change is reported", hits.get(), 7);
    let many = quire_core::demo::scribble(500, 1);
    let (n, points) = (many.len(), many.iter().map(|s| s.pts.len()).sum::<usize>());
    let big = InkLayer::new(many, Rc::new(|| {}));
    let frame = || {
        let t = std::time::Instant::now();
        let s = gtk::Snapshot::new();
        big.imp().snapshot(&s);
        let node = s.to_node();
        (t.elapsed(), node.is_some())
    };
    println!(
        "     {n} strokes, {points} points: first frame prepared in {:.1?}, later ones in {:.1?}",
        frame().0,
        frame().0
    );
    println!("handwriting checks passed");
    true
}
