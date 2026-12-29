//! Core timings: `cargo run --release -p opennote-core --example bench -- 5000`
use opennote_core::{
    demo,
    doc::{Doc, fresh_id},
    html,
    ink::Stroke,
    merge,
    records::Record,
    store::{NodeKind, Store},
};
use std::{hint::black_box, time::Instant};

fn time(name: &str, n: usize, mut f: impl FnMut(usize)) {
    let mut t: Vec<u128> = (0..n)
        .map(|i| {
            let s = Instant::now();
            f(i);
            s.elapsed().as_nanos()
        })
        .collect();
    t.sort();
    println!("{name:<34} median {:>9.1} µs   p99 {:>9.1} µs", t[n / 2] as f64 / 1e3, t[n * 99 / 100] as f64 / 1e3);
}

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(5000);
    let dir = std::env::temp_dir().join(format!("opennote-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Store::open(&dir.join("db")).unwrap();
    let t = Instant::now();
    demo::bulk(&mut s, n).unwrap();
    println!("{n} pages imported in {:.1?}", t.elapsed());
    time("list section", 50, |_| {
        black_box(s.pages("s").unwrap());
    });
    time("open page", 2000, |i| {
        black_box(s.page(&format!("p{}", i * 37 % n)).unwrap());
    });
    for q in ["lantern", "gra", "ferry 12", "copper marsh sig"] {
        time(&format!("search {q:?}"), 50, |_| {
            black_box(s.search(q, "", 50).unwrap());
        });
    }
    let d = s.page("p1").unwrap().unwrap();
    time("save edit", 200, |i| {
        let id = format!("p{}", i % n);
        let prev = s.page(&id).unwrap().unwrap();
        let mut e = prev.clone();
        e.title.push('!');
        s.save_local(&id, &prev, &e).unwrap();
    });
    // Twelve slides, each with 500 strokes.
    let id = s.create_page("s", "Slides").unwrap();
    let mut full = s.page(&id).unwrap().unwrap();
    full.ink = (0..84).flat_map(|k| demo::scribble(12, k)).take(6000).collect();
    let points: usize = full.ink.iter().map(|s| s.pts.len()).sum();
    println!("a page with {} strokes, {points} points", full.ink.len());
    s.save_local(&id, &Doc::blank("Slides"), &full).unwrap();
    time("  open", 20, |_| {
        black_box(s.page(&id).unwrap());
    });
    time("  copy", 20, |_| {
        black_box(full.clone());
    });
    time("  save one more stroke", 20, |i| {
        let prev = full.clone();
        full.ink.push(prev.ink[i].clone());
        s.save_local(&id, &prev, &full).unwrap();
    });
    let mut e = d.clone();
    e.items[0].units.remove(3);
    time("plan update", 1000, |_| {
        black_box(merge::plan(&d, &e, &d));
    });
    let h = html::render_page(&d);
    time("parse page", 1000, |_| {
        black_box(html::parse(&h));
    });

    // The same page in a notebook of our own.
    let book = s.add_own_node(NodeKind::Notebook, "", "Own").unwrap().id;
    let sec = s.add_own_node(NodeKind::Section, &book, "Own").unwrap().id;
    let own = s.create_page(&sec, "Slides").unwrap();
    let mut full = s.page(&own).unwrap().unwrap();
    let blank = full.clone();
    full.ink = (0..84).flat_map(|k| demo::scribble(12, k)).take(5000).collect();
    full.ink.iter_mut().for_each(|s| s.id = fresh_id(""));
    println!("a page of our own with {} strokes", full.ink.len());
    let t = Instant::now();
    s.save_local(&own, &blank, &full).unwrap();
    println!("  first save {:.1?}", t.elapsed());
    while let v @ [_, ..] = &s.outgoing(5000, 1 << 30).unwrap()[..] {
        let v: Vec<_> = v.iter().map(|c| Record { rev: 1, ..c.0.clone() }).collect();
        s.received(&v, None).unwrap();
    }
    time("  open", 20, |_| {
        black_box(s.page(&own).unwrap());
    });
    let (mut most, mut bytes, mut times) = (0, 0, vec![]);
    time("  save one more stroke", 100, |i| {
        let prev = full.clone();
        full.ink.push(Stroke { id: fresh_id(""), ..prev.ink[i].clone() });
        let t = Instant::now();
        s.save_local(&own, &prev, &full).unwrap();
        times.push(t.elapsed());
        let out = s.outgoing(5000, 1 << 30).unwrap();
        most = most.max(out.len());
        bytes = bytes.max(out.iter().map(|c| c.0.value.len()).sum());
        let v: Vec<_> = out.into_iter().map(|c| Record { rev: 9, ..c.0 }).collect();
        s.received(&v, None).unwrap();
    });
    times.sort();
    println!("  of that, saving: median {:.1?}, worst {:.1?}", times[50], times[99]);
    println!("  each sends {most} record of at most {bytes} bytes");
    let _ = std::fs::remove_dir_all(dir);
}
