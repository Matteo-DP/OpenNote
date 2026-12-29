//! `--ink-check` and `--pdf-check`: find out what the live service does with
//! handwriting, and with pages that are sent in steps. They work only on pages
//! they create themselves.
use crate::window;
use opennote_core::{
    Error, Result, deck, demo,
    graph::{Client, Priority},
    html,
    ink::{self, Stroke},
    pdf as import,
    store::{NodeKind, Store},
    sync::Worker,
};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

/// A small green and yellow chequerboard.
const PICTURE: &[u8] = include_bytes!("../assets/check.png");

fn stroke(x: i32, y: i32) -> Stroke {
    let pts =
        (0..60).map(|i| (x + i * 60, y + ((i as f32 / 6.0).sin() * 400.0) as i32, 4000 + i as u16 * 450)).collect();
    Stroke {
        id: String::new(),
        pts,
        width: 70,
        height: 70,
        color: "#1D3F8C".into(),
        transparency: 0,
        highlighter: false,
        rect: false,
    }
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
    let id = window::client_id().ok_or(Error::Other("start OpenNote and connect your account first".into()))?;
    let c = Client::new(&id, &window::tenant(), window::data_dir());
    let nodes = c.nodes(Priority::Interactive)?;
    let sec = nodes.iter().find(|n| n.kind == NodeKind::Section).ok_or(Error::Other("no section found".into()))?;
    println!("Creating the page \"OpenNote ink check\" in section \"{}\"", sec.name);
    let sent = [stroke(2000, 5000), stroke(2000, 7000), stroke(2000, 40000)];
    let page = "<html><head><title>OpenNote ink check</title></head><body><p>typed</p><img src=\"name:part0\" width=\"64\" height=\"64\" /></body></html>";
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

/// Send a PDF with writing as one page, twice: new, and written on again.
/// Uses a store of its own, so the notes on this computer are not involved.
pub fn pdf() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("opennote-pdf-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let r = send_pdf(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    r
}

fn send_pdf(dir: &std::path::Path) -> Result<()> {
    const SLIDES: usize = 40;
    let id = window::client_id().ok_or(Error::Other("start OpenNote and connect your account first".into()))?;
    let client = Arc::new(Client::new(&id, &window::tenant(), window::data_dir()));
    let nodes = client.nodes(Priority::Interactive)?;
    let sec = nodes.iter().find(|n| n.kind == NodeKind::Section).ok_or(Error::Other("no section found".into()))?;
    let mut store = Store::open(&dir.join("check.db"))?;
    store.set_nodes(&nodes)?;
    let file = dir.join("OpenNote PDF check.pdf");
    std::fs::write(&file, demo::pdf(SLIDES))?;
    println!("Creating the page \"OpenNote PDF check\" in section \"{}\". This takes a few minutes.", sec.name);
    import::import(&mut store, &sec.id, &file)?;
    let mut w = Worker {
        client: client.clone(),
        store,
        cache: dir.to_path_buf(),
        notify: Arc::new(|_| {}),
        signed_in: Arc::new(AtomicBool::new(true)),
        ink_quiet: 0,
        sending: Default::default(),
    };
    let ours = |w: &Worker| -> Result<Option<String>> {
        Ok(w.store.pages(&sec.id)?.into_iter().find(|p| p.title == "OpenNote PDF check").map(|p| p.id))
    };
    for (n, what) in ["a PDF as one page", "writing on it"].into_iter().enumerate() {
        let id = ours(&w)?.ok_or(Error::Other("the page is gone".into()))?;
        if n == 1 {
            let was = w.store.page(&id)?.unwrap_or_default();
            let mut d = was.clone();
            d.ink.extend([stroke(2000, 5000), stroke(2000, 40000)]);
            w.store.save_local(&id, &was, &d)?;
        }
        let start = Instant::now();
        while w.store.pending_count()? > 0 && start.elapsed() < Duration::from_secs(420) {
            w.push_all()?;
            std::thread::sleep(Duration::from_secs(3));
        }
        let id = ours(&w)?.unwrap_or_default();
        let got = match client.content(Priority::Interactive, &id) {
            Ok(h) => html::parse(&h),
            Err(e) => {
                println!("{}. {what}: NO  ({e})", n + 1);
                return Ok(());
            }
        };
        println!(
            "{}. {what}: {} of {SLIDES} slides, {} still missing, {} of {} strokes, {} s, {} pictures at once",
            n + 1,
            deck::slides(&got).len(),
            html::waiting_pictures(&got).len(),
            got.ink.len(),
            n * 2,
            start.elapsed().as_secs(),
            w.sending.at_once,
        );
        if let Some(e) = w.store.errors()? {
            println!("   {e}");
        }
        if w.store.pending_count()? > 0 {
            println!("   Not finished. Please report this. Delete the page \"OpenNote PDF check\" in OneNote.");
            return Ok(());
        }
    }
    println!(
        "\nOpen the page in OneNote: there should be {SLIDES} slides below each other, with a wavy line on the first\nand on the third. Then delete it there."
    );
    Ok(())
}
