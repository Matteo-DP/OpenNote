//! The checks on Microsoft's service, with a test account. See `docs/testing.md`.
//!
//!     OPENNOTE_LIVE_DIR=… cargo test -p opennote-core --test live -- --ignored --nocapture
mod common;
use common::contract::*;
use opennote_core::{
    Error,
    auth::{self, Tokens},
    graph::{Client, GRAPH, Priority::Interactive},
    live,
    store::{Node, NodeKind, Store},
    sync::Worker,
};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

/// Everything happens in here. Notebooks and sections cannot be deleted
/// through the interface, so these are made once and used again.
const NOTEBOOK: &str = "OpenNote live tests";

fn section(c: &Client, nodes: &mut Vec<Node>, book: &Node, name: &str) -> Node {
    let known = nodes.iter().find(|n| n.kind == NodeKind::Section && n.parent == book.id && n.name == name);
    known.cloned().unwrap_or_else(|| {
        let n = c.create_node(Some(book), NodeKind::Section, name).expect("the section was not made");
        nodes.push(n.clone());
        n
    })
}

/// Only pages in our own notebook.
fn clean(p: &Place) {
    let nodes = p.w.store.nodes().unwrap();
    for s in nodes.iter().filter(|n| n.kind == NodeKind::Section && n.parent == p.notebook) {
        for page in p.ask(|c| c.pages(Interactive, &s.id)).expect("the pages were not listed") {
            p.ask(|c| c.delete(Interactive, &page.id)).expect("a page was not deleted");
        }
    }
}

#[test]
#[ignore = "needs a Microsoft test account"]
fn the_service_does_what_opennote_relies_on() {
    let dir = live::folder().unwrap_or_else(|e| panic!("{e}"));
    let (id, tenant) = live::app(&dir).unwrap_or_else(|e| panic!("{e}"));
    let client = Client::with_urls(&id, Tokens::file_only(dir), GRAPH, &auth::authority(&tenant));
    let mut nodes = match client.nodes(Interactive) {
        Err(Error::SignedOut) => panic!("SIGN IN AGAIN: the sign-in of the test account has expired or was withdrawn"),
        r => r.unwrap_or_else(|e| panic!("the account cannot be read: {e}")),
    };
    let book = nodes.iter().find(|n| n.kind == NodeKind::Notebook && n.name == NOTEBOOK).cloned();
    let book = book.unwrap_or_else(|| {
        let n = client.create_node(None, NodeKind::Notebook, NOTEBOOK).expect("the notebook was not made");
        nodes.push(n.clone());
        n
    });
    let one = section(&client, &mut nodes, &book, "Checks");
    let two = section(&client, &mut nodes, &book, "Moved here");

    let tmp = std::env::temp_dir().join(format!("opennote-live-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let mut store = Store::open(&tmp.join("db")).unwrap();
    store.set_nodes(&nodes).unwrap();
    let mut p = Place {
        w: Worker {
            client: Arc::new(client),
            store,
            cache: tmp.clone(),
            notify: Arc::new(|_| {}),
            signed_in: Arc::new(AtomicBool::new(true)),
            ink_quiet: 0,
            sending: Default::default(),
        },
        db: tmp.join("db"),
        graph: GRAPH.into(),
        notebook: book.id,
        section: one.id,
        other: two.id,
        pause: Duration::from_secs(3),
        patience: Duration::from_secs(300),
    };
    clean(&p); // of a run that was cut off
    let only = std::env::var("OPENNOTE_LIVE_ONLY").unwrap_or_default();
    let mut failed = 0;
    for (name, check) in CHECKS.iter().filter(|c| c.0.contains(&only)) {
        println!("...  {name}");
        let start = Instant::now();
        let r = check(&mut p);
        p.start_over();
        failed += r.is_err() as u32;
        let (word, why) = r.map_or_else(|e| ("FAIL", format!(": {e}")), |_| ("ok  ", String::new()));
        println!("{word} {name} ({} s){why}", start.elapsed().as_secs());
    }
    clean(&p);
    if failed > 0 && !opennote_core::log::on(opennote_core::log::Level::Info) {
        println!("For more, run this again with OPENNOTE_LOG=info, or debug for every request");
    }
    println!("{} requests in the last hour", p.w.client.requests());
    drop(p);
    let _ = std::fs::remove_dir_all(tmp);
    assert!(failed == 0, "{failed} checks failed: see docs/testing.md for what to do");
}
