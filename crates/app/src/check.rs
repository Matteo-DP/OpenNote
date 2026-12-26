//! `--ink-check`: find out what the live service does with handwriting.
//! Works only on a page it creates itself.
use crate::window;
use quire_core::{
    Error, Result,
    graph::{Client, Priority},
    html,
    ink::{self, Stroke},
    store::NodeKind,
};
use std::time::Duration;

/// A small green and yellow chequerboard.
const PICTURE: &[u8] = include_bytes!("../assets/check.png");

fn stroke(x: i32, y: i32) -> Stroke {
    let pts =
        (0..60).map(|i| (x + i * 60, y + ((i as f32 / 6.0).sin() * 400.0) as i32, 4000 + i as u16 * 450)).collect();
    Stroke { pts, width: 70, height: 70, color: "#1D3F8C".into(), transparency: 0, highlighter: false, rect: false }
}

fn read(c: &Client, id: &str, want: usize) -> Result<Vec<Stroke>> {
    let mut got = vec![];
    for _ in 0..8 {
        std::thread::sleep(Duration::from_secs(3));
        match c.content(Priority::Interactive, id) {
            Ok(h) => got = html::parse(&h).ink,
            Err(Error::Http(404, _)) => continue,
            Err(e) => return Err(e),
        }
        if got.len() >= want {
            break;
        }
    }
    Ok(got)
}

pub fn run() -> Result<()> {
    let id = window::client_id().ok_or(Error::Other("start Quire and connect your account first".into()))?;
    let c = Client::new(&id, &window::tenant(), window::data_dir());
    let nodes = c.nodes(Priority::Interactive)?;
    let sec = nodes.iter().find(|n| n.kind == NodeKind::Section).ok_or(Error::Other("no section found".into()))?;
    println!("Creating the page \"Quire ink check\" in section \"{}\"", sec.name);
    let sent = [stroke(2000, 5000), stroke(2000, 7000), stroke(2000, 40000)];
    let page = "<html><head><title>Quire ink check</title></head><body><p>typed</p><img src=\"name:part0\" width=\"64\" height=\"64\" /></body></html>";
    let (id, _) = match c.create(&sec.id, page, &sent, &[PICTURE.to_vec()]) {
        Ok(p) => p,
        Err(e) => {
            println!("1. create a page with ink:   NO  ({e})");
            return Ok(());
        }
    };
    println!("1. create a page with ink:   accepted");
    let got = read(&c, &id, sent.len())?;
    println!("2. read the ink back:        {} of {} strokes", got.len(), sent.len());
    println!("3. unchanged after the trip: {}", if ink::covers(&got, &sent) { "yes" } else { "NO" });
    for (s, g) in sent.iter().zip(&got) {
        println!("     sent {:?} {:?}\n     got  {:?} {:?}", s.bounds(), s.pts[0], g.bounds(), g.pts.first());
    }
    match c.try_patch_ink(&id, &[stroke(2000, 9000)]) {
        Err(e) => println!("4. add ink to that page:     NO  ({e})"),
        Ok(()) => {
            let n = read(&c, &id, got.len() + 1)?.len();
            println!(
                "4. add ink to that page:     {}",
                if n > got.len() { "YES" } else { "accepted, but no ink appeared" }
            );
        }
    }
    let picture = html::parse(&c.content(Priority::Interactive, &id)?).attachments().first().map(|u| c.resource(u));
    println!(
        "5. picture with the ink:     {}",
        match picture {
            None => "NO, it is missing".into(),
            Some(Err(e)) => format!("present, but cannot be read ({e})"),
            Some(Ok(d)) if d == PICTURE => "yes, unchanged".into(),
            Some(Ok(d)) => format!("yes, converted by the service ({} bytes)", d.len()),
        }
    );
    println!(
        "\nOpen the page in OneNote: there should be wavy lines about 5, 7 and 40 cm from the top,\nand a green and yellow chequerboard. Then delete it there."
    );
    Ok(())
}
