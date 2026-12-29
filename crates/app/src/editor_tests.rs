//! Text editor checks, run by `--self-test`: they need a display.
use crate::editor::{
    Hooks, Mark, Outline,
    format::{font_of, size_of},
};
use gtk::{glib, prelude::*};
use opennote_core::{doc::*, html, merge};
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
    o.cycle_tag("to-do");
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

    // Formatting tools
    let (_, o) = outline();
    let b = o.buffer();
    let pick = |line: i32, from: i32, to: i32| {
        b.select_range(&b.iter_at_line_offset(line, from).unwrap(), &b.iter_at_line_offset(line, to).unwrap())
    };
    let last = || show(&o)[6].clone();
    pick(8, 0, 4);
    o.set_css("font-size", Some("14pt"));
    o.set_css("color", Some("#c00000"));
    o.toggle_script(1);
    let span = "p2 <p><sup><span style=\"font-size:14pt;color:#c00000\">last</span></sup></p>";
    check!("size, colour and superscript", last(), span);
    o.resize_text(true);
    check!("a larger size", (size_of(&o.style_here()), o.style_here().script), (16.0, 1));
    let brush = o.brush();
    o.clear_format();
    check!("clear removes all of it", last(), "p2 <p>last</p>");
    o.paint(&brush);
    check!("the painter puts it back", o.style_here(), brush.style);
    b.place_cursor(&b.iter_at_line(8).unwrap());
    o.align("center");
    check!("centred", last().contains("text-align:center"), true);
    o.align("left");
    o.clear_format();
    check!("clear without a selection takes the paragraph", last(), "p2 <p>last</p>");
    for (name, shown, has) in [("h4", "Heading 4", "<h4>"), ("quote", "Quote", "italic"), ("code", "Code", "Consolas")]
    {
        o.paragraph_style(name);
        check!("a named look", (o.look_here(), last().contains(has)), (shown, true));
    }
    o.paragraph_style("normal");
    check!("indenting plain text is refused", o.indent(true), false);
    let (_, o) = outline();
    put(&o, 9, 0, "x");
    o.buffer().place_cursor(&o.buffer().iter_at_line_offset(9, 1).unwrap());
    o.set_css("font-family", Some("Arial"));
    o.toggle_mark(Mark::Bold);
    o.buffer().insert_at_cursor("yz");
    let l = o.item().units.last().unwrap().lines()[0].clone();
    check!(
        "a look chosen before typing",
        (l.runs[1].text.as_str(), l.runs[1].style.bold, font_of(&l.runs[1].style)),
        ("yz", true, "Arial")
    );

    let (_, o) = outline();
    o.buffer().place_cursor(&o.buffer().iter_at_line(8).unwrap());
    o.cycle_tag("important");
    o.cycle_tag("call-back");
    o.cycle_tag("call-back");
    check!("two tags on a line", show(&o)[6].contains("data-tag=\"call-back:completed,important\""), true);
    check!(
        "both can be pointed at",
        (o.tag_at(8, 5).unwrap().0.id, o.tag_at(8, 30).unwrap().0.id),
        ("call-back", "important")
    );
    o.buffer().insert(&mut o.buffer().iter_at_line_offset(8, 4).unwrap(), "\nmore");
    settle();
    check!("the next line gets an open box only", show(&o)[7], "+ <p data-tag=\"call-back\">more</p>");
    o.buffer().place_cursor(&o.buffer().iter_at_line(8).unwrap());
    o.remove_tags();
    let (_, other) = outline();
    other.buffer().place_cursor(&other.buffer().end_iter());
    other.cycle_tag("question");
    other.cycle_tag("to-do");
    check!("tags on the spare line", show(&other).last().unwrap().contains("to-do,question"), true);
    check!("tags are removed", show(&o)[6].contains("data-tag"), false);

    // Finding, moving and pasting
    let (d, o) = outline();
    let hits = o.find("hEAD");
    check!("text is found whatever its case", !hits.is_empty(), true);
    o.mark("x:found", &hits);
    check!("marks are not part of the page", ops(&d, &o), 0);
    let n = o.find("last").len();
    o.replace(&o.find("last"), "LAST!");
    check!("replacing", (n, o.find("last!").len(), show(&o)[6].contains("LAST!")), (1, 1, true));
    let (_, o) = outline();
    let b = o.buffer();
    b.place_cursor(&b.iter_at_line(1).unwrap());
    let plain = |v: Vec<String>| v.iter().map(|s| s.split_once(' ').unwrap().1.to_string()).collect::<Vec<_>>();
    let was = plain(show(&o));
    check!("a paragraph moves up", o.move_lines(true), true);
    check!("the lines changed places", (show(&o)[0].contains("Some"), show(&o)[1].contains("Head")), (true, true));
    check!("and the cursor went along", b.iter_at_mark(&b.get_insert()).line(), 0);
    check!("not past the top", o.move_lines(true), false);
    o.move_lines(false);
    check!("and back", plain(show(&o)), was);
    b.place_cursor(&b.iter_at_line(0).unwrap());
    o.select_more();
    let one = b.selection_bounds().map(|(a, b)| (a.line(), b.line()));
    o.select_more();
    let all = b.selection_bounds().map(|(a, z)| (a.offset(), z == b.end_iter()));
    check!("select paragraph, then all", (one, all, o.select_more()), (Some((0, 0)), Some((0, true)), false));
    let units = o.selected_units();
    let lines: Vec<Line> = units.iter().flat_map(|u| u.lines().to_vec()).collect();
    let copy = Outline::new(
        &Item {
            outline: true,
            units: vec![Unit { id: "x".into(), body: Body::Text(Line::default()) }],
            ..Item::default()
        },
        &gtk::TextTagTable::new(),
        Rc::new(Hooks::none()),
        None,
    );
    copy.buffer().place_cursor(&copy.buffer().start_iter());
    copy.paste_lines(&lines);
    settle();
    let text = |o: &Outline| {
        o.item()
            .units
            .iter()
            .flat_map(|u| u.lines().to_vec())
            .map(|l| (l.kind, l.indent, l.tag, l.runs))
            .collect::<Vec<_>>()
    };
    check!("copy and paste keep everything", text(&copy), text(&o));
    copy.buffer().place_cursor(&copy.buffer().iter_at_offset(2));
    let mut l = Line::default();
    l.push("[x]", Style { bold: true, ..Style::default() });
    copy.paste_lines(&[l]);
    check!("a few words go into the sentence", text(&copy)[0].3.iter().any(|r| r.text == "[x]" && r.style.bold), true);
    println!("editor checks passed");
    true
}
