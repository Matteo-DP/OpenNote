//! Handwriting layer checks, run by `--self-test`.
use crate::{
    check,
    ink::{Act, InkLayer, Pen},
};
use gtk::{prelude::*, subclass::prelude::*};
use opennote_core::{draw::Form, ink::Stroke};
use std::rc::Rc;

pub fn run() -> bool {
    let hits = Rc::new(std::cell::Cell::new(0));
    let h = hits.clone();
    let ink = InkLayer::new(vec![], Rc::new(move || h.set(h.get() + 1)));
    let pen = |highlighter| Pen { color: "#1d3f8c".into(), width: 50, highlighter };
    let line = |highlighter, y: f32| {
        ink.begin(&Act::Draw(pen(highlighter)), 100.0, y, 0.2);
        (1..50).for_each(|i| ink.extend(100.0 + i as f32 * 4.0, y, 0.2 + i as f32 / 100.0));
        ink.finish()
    };
    line(false, 100.0);
    line(true, 200.0);
    check!("pen strokes are recorded", ink.strokes().len(), 2);
    check!("pressure varies along the stroke", ink.strokes()[0].pts[0].2 < ink.strokes()[0].pts[49].2, true);
    let ids: std::collections::HashSet<_> = ink.strokes().into_iter().map(|s| s.id).collect();
    check!("each stroke has a name", (ids.len(), ids.contains("")), (2, false));
    let unnamed: Vec<_> = ink.strokes().into_iter().map(|s| Stroke { id: String::new(), ..s }).collect();
    check!("strokes survive InkML", opennote_core::ink::parse(&opennote_core::ink::render(&ink.strokes())).0, unnamed);
    ink.begin(&Act::Erase, 150.0, 50.0, 0.5);
    ink.extend(150.0, 150.0, 0.5); // one fast swipe across the first line
    check!("eraser removes what it crosses", (ink.finish(), ink.strokes().len()), (true, 1));
    check!("undo brings it back", (ink.undo(), ink.strokes().len()), (true, 2));
    check!("redo erases it again", (ink.redo(), ink.strokes().len(), ink.redo()), (true, 1, false));
    ink.undo();
    line(false, 300.0);
    check!("new writing ends redo", (ink.redo(), ink.strokes().len()), (false, 3));
    check!("every change is reported", hits.get(), 7);
    let go = |act: Act, from: (f32, f32), to: (f32, f32)| {
        ink.begin(&act, from.0, from.1, 0.5);
        ink.extend(to.0, to.1, 0.5);
        ink.finish()
    };
    let n = || ink.strokes().len();
    check!("rubbing cuts a line in two", (go(Act::Rub(9.0), (200.0, 80.0), (200.0, 120.0)), n()), (true, 4));
    ink.undo();
    check!(
        "a shape is one stroke",
        (go(Act::Shape(pen(false), Form::Rectangle), (400.0, 100.0), (500.0, 160.0)), n()),
        (true, 4)
    );
    check!(
        "a tap makes no shape",
        (go(Act::Shape(pen(false), Form::Line), (400.0, 90.0), (401.0, 90.0)), n()),
        (false, 4)
    );
    go(Act::Rule(pen(false)), (400.0, 200.0), (500.0, 203.0));
    let last = ink.strokes().pop().unwrap();
    check!("the ruler draws level lines", (last.pts.len(), last.pts[0].1 == last.pts[1].1), (2, true));
    ink.undo();
    // Around the rectangle
    let around = || {
        ink.begin(&Act::Lasso, 380.0, 80.0, 0.5);
        [(520.0, 80.0), (520.0, 180.0), (380.0, 180.0)].iter().for_each(|p| ink.extend(p.0, p.1, 0.5));
        ink.finish()
    };
    check!("a loop selects and changes nothing", (around(), ink.picked().len()), (false, 1));
    let place = || ink.selection().map(|r| (r.x().round(), r.y().round(), r.width().round())).unwrap();
    let was = place();
    check!("dragging moves the selection", go(Act::Lasso, (450.0, 130.0), (470.0, 160.0)), true);
    check!("by that much", place(), (was.0 + 20.0, was.1 + 30.0, was.2));
    let r = ink.selection().unwrap();
    let corner = (r.x() + r.width(), r.y() + r.height());
    go(Act::Lasso, corner, (corner.0 + r.width(), corner.1));
    check!("its corner makes it larger", (place().0, place().2 > was.2 * 1.85), (was.0 + 20.0, true));
    ink.edit_picked(|s| Some(Stroke { color: "#c0392b".into(), ..s }));
    check!(
        "it can be recoloured",
        (ink.picked()[0].color.as_str(), ink.strokes()[0].color.as_str()),
        ("#c0392b", "#1d3f8c")
    );
    let copy = ink.picked();
    ink.edit_picked(|_| None);
    check!("and deleted", (n(), ink.selection().is_none()), (3, true));
    ink.insert(copy, 50.0, 400.0);
    check!("and pasted, selected", (n(), ink.picked().len(), place().0), (4, 1, 44.0));
    (0..5).for_each(|_| {
        ink.undo();
    });
    check!("each is a step to undo", (n(), ink.strokes()[3].color.as_str()), (4, "#1d3f8c"));
    ink.undo();
    go(Act::Lasso, (150.0, 100.0), (150.0, 100.0));
    check!("a tap selects one stroke", ink.picked(), vec![ink.strokes()[0].clone()]);
    let tops =
        || ink.strokes().iter().map(|s| (s.bounds().1 as f32 * opennote_core::ink::PX).round()).collect::<Vec<_>>();
    let was = tops();
    go(Act::Space, (10.0, 150.0), (10.0, 250.0));
    check!(
        "space moves what is below",
        tops(),
        was.iter().map(|y| if *y > 150.0 { y + 100.0 } else { *y }).collect::<Vec<_>>()
    );
    ink.undo();
    ink.set_neat(true);
    ink.begin(&Act::Draw(pen(false)), 600.0, 300.0, 0.5);
    (1..=60).for_each(|i| {
        let (y, x) = (i as f32 / 60.0 * std::f32::consts::TAU).sin_cos();
        ink.extend(540.0 + x * (60.0 + (i % 3) as f32), 300.0 + y * 58.0, 0.5);
    });
    ink.finish();
    ink.set_neat(false);
    let b = ink.strokes().pop().unwrap().bounds();
    check!("a rough circle becomes exact", ((b.2 - b.0) - (b.3 - b.1)).abs() < 6, true);
    ink.play();
    check!("a replay starts", ink.playing(), true);
    line(false, 500.0);
    check!("and stops when writing", ink.playing(), false);
    let many = opennote_core::demo::scribble(500, 1);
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
