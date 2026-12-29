//! Core timings: `cargo run --release -p opennote-core --example bench -- 5000`
use opennote_core::{demo, doc::Doc, html, merge, store::Store};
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
    let _ = std::fs::remove_dir_all(dir);
}
