//! Text editor checks, run by `--self-test`: they need a display.
use crate::editor::{Hooks, Mark, Outline};
use gtk::{glib, prelude::*};
use quire_core::{doc::*, html, merge};
use std::rc::Rc;

const BODY: &str = r#"<h1 id="h">Head</h1><p id="p1">Some <span style="font-weight:bold;color:red">bold</span> text<br />two</p>
<p id="t" data-tag="to-do">task</p><ul id="u"><li>a<ol><li>b</li></ol></li><li>c</li></ul>
<table id="tb"><tr><td>x</td></tr></table><p id="e"></p><p id="p2">last</p>"#;

fn outline() -> (Doc, Outline) {
    let d = html::parse(&format!("<body><div id=\"d\">{BODY}</div></body>"));
    let o = Outline::new(&d.items[0], &gtk::TextTagTable::new(), Rc::new(Hooks::none()), None);
    (d, o)
}

fn settle() {
    while glib::MainContext::default().iteration(false) {}
}

fn put(o: &Outline, line: i32, col: i32, text: &str) {
    let b = o.buffer();
    b.place_cursor(&b.iter_at_line_offset(line, col).unwrap());
    b.insert_at_cursor(text);
    settle();
}

fn show(o: &Outline) -> Vec<String> {
    o.item()
        .units
        .iter()
        .map(|u| {
            let mut s = String::new();
            html::render(u, &mut s);
            format!("{} {s}", if u.id.starts_with("new:") { "+" } else { &u.id })
        })
        .collect()
}

fn ops(d: &Doc, o: &Outline) -> usize {
    let mut l = d.clone();
    l.items[0] = o.item();
    merge::plan(d, &l, d).len()
}

/// Compare, report, and leave the calling function with `false` on a mismatch.
#[macro_export]
macro_rules! check {
    ($name:expr, $a:expr, $b:expr) => {
        if ($a) != ($b) {
            println!("FAIL {}\n  got  {:?}\n  want {:?}", $name, $a, $b);
            return false;
        }
        println!("ok   {}", $name);
    };
}

pub fn run() -> bool {
    gtk::init().expect("a display is needed");

    let (d, o) = outline();
    check!("loading and reading back is lossless", o.item(), d.items[0]);

    put(&o, 1, 7, "XX");
    check!(
        "typing keeps the surrounding style",
        show(&o)[1],
        "p1 <p>Some <span style=\"font-weight:bold;color:red\">boXXld</span> text<br />two</p>"
    );
    check!("one edit is one update", ops(&d, &o), 1);

    let (_, o) = outline();
    put(&o, 0, 4, "\nnew");
    check!("enter after a heading starts a paragraph", show(&o)[..2].to_vec(), ["h <h1>Head</h1>", "+ <p>new</p>"]);

    let (_, o) = outline();
    put(&o, 0, 0, "\n");
    check!("enter before a heading keeps its id", show(&o)[..2].to_vec(), ["+ <p></p>", "h <h1>Head</h1>"]);

    let (_, o) = outline();
    put(&o, 4, 1, "\nb2");
    check!(
        "enter in a list adds an item",
        show(&o)[3],
        "u <ul><li>a<ol><li>b</li><li>b2</li></ol></li><li>c</li></ul>"
    );

    let (d, o) = outline();
    put(&o, 6, 0, "typed");
    check!(
        "typing at a locked block makes a new line",
        show(&o)[4..6].to_vec(),
        ["+ <p>typed</p>", "tb <table border=\"0\"><tr><td>x</td></tr></table>"]
    );
    check!("locked block survives", o.item().units[5], d.items[0].units[4]);

    let (d, o) = outline();
    put(&o, 9, 0, "tail");
    check!("typing on the spare line appends", show(&o).last().unwrap(), "+ <p>tail</p>");
    check!("append is one update", ops(&d, &o), 1);

    let (_, o) = outline();
    let b = o.buffer();
    b.delete(&mut b.iter_at_line(0).unwrap(), &mut b.iter_at_line(1).unwrap());
    settle();
    check!("deleting a whole line keeps the next one", show(&o)[0].starts_with("p1 "), true);
    b.undo();
    settle();
    check!("undo restores the text", show(&o)[0].contains("Head"), true);

    let (_, o) = outline();
    let b = o.buffer();
    b.select_range(&b.iter_at_line_offset(8, 0).unwrap(), &b.iter_at_line_offset(8, 4).unwrap());
    o.toggle_mark(Mark::Italic);
    check!("italic on a selection", show(&o)[6], "p2 <p><span style=\"font-style:italic\">last</span></p>");
    o.toggle_mark(Mark::Italic);
    check!("and off again", show(&o)[6], "p2 <p>last</p>");
    o.set_kind(Kind::Bullet);
    check!("paragraph to list", show(&o)[6], "+ <ul><li>last</li></ul>");
    o.set_kind(Kind::Bullet);
    o.toggle_todo();
    check!("to-do", show(&o)[6], "+ <p data-tag=\"to-do\">last</p>");

    let (_, o) = outline();
    let b = o.buffer();
    b.place_cursor(&b.end_iter());
    o.set_kind(Kind::Number);
    settle();
    b.insert_at_cursor("one");
    settle();
    check!("list on the spare line", show(&o).last().unwrap(), "+ <ol><li>one</li></ol>");

    let (_, o) = outline();
    let b = o.buffer();
    b.select_range(&b.start_iter(), &b.end_iter());
    b.delete_selection(true, true);
    settle();
    let kept = o.item().units.iter().any(|u| matches!(u.body, Body::Table(_)));
    check!("select all and delete leaves tables", kept, true);
    b.insert_at_cursor("again");
    settle();
    check!("and the outline stays usable", show(&o).iter().any(|s| s.contains("again")), true);
    println!("editor checks passed");
    true
}
