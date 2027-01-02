//! What OpenNote relies on, checked on Microsoft's service with a test account:
//! one test for each. See `docs/testing.md`.
//!
//!     OPENNOTE_LIVE_DIR=… cargo test -p opennote-core --test live -- --ignored
use libtest_mimic::{Arguments, Trial, run};
use opennote_core::{
    Error,
    auth::{self, Tokens},
    graph::{Client, GRAPH, Priority::Interactive},
    live, log, observe,
    store::{Node, NodeKind, Store},
    sync::Worker,
};
use opennote_testkit::{
    contract::{CHECKS, Place},
    fixture::Folder,
    onenote::{ONENOTE, US},
    trace::Recorder,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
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

/// Sign in, and make the notebook if needed.
fn set_up(tmp: &Folder) -> Result<Place, String> {
    let dir = live::folder().map_err(|e| e.to_string())?;
    let (id, tenant) = live::app(&dir).map_err(|e| e.to_string())?;
    let client = Client::with_urls(&id, Tokens::file_only(dir), GRAPH, &auth::authority(&tenant));
    let rec = Recorder::default();
    client.observers.add(rec.between(US, ONENOTE));
    let mut nodes = client.nodes(Interactive).map_err(|e| match e {
        Error::SignedOut => "SIGN IN AGAIN: the sign-in of the test account has expired or was withdrawn".into(),
        e => format!("the account cannot be read: {e}"),
    })?;
    let book = nodes.iter().find(|n| n.kind == NodeKind::Notebook && n.name == NOTEBOOK).cloned();
    let book = book.unwrap_or_else(|| {
        let n = client.create_node(None, NodeKind::Notebook, NOTEBOOK).expect("the notebook was not made");
        nodes.push(n.clone());
        n
    });
    let one = section(&client, &mut nodes, &book, "Checks");
    let two = section(&client, &mut nodes, &book, "Moved here");

    let mut store = Store::open(&tmp.join("db")).unwrap();
    store.set_nodes(&nodes).unwrap();
    let mut w = Worker::new(Arc::new(client), store, tmp.to_path_buf(), Arc::new(|_| {}));
    w.ink_quiet = 0;
    let p = Place {
        rec,
        w,
        db: tmp.join("db"),
        graph: GRAPH.into(),
        notebook: book.id,
        section: one.id,
        other: two.id,
        pause: Duration::from_secs(3),
        patience: Duration::from_secs(300),
    };
    clean(&p); // of a run that was cut off
    Ok(p)
}

fn main() {
    let mut args = Arguments::from_args();
    args.test_threads = Some(1); // they share the account and its limits
    let tmp = Arc::new(Folder::new("live"));
    // Not before the first test: listing them must not need the account.
    let place: Arc<Mutex<Option<Result<Place, String>>>> = Arc::default();
    let checks = CHECKS.iter().map(|(name, check)| {
        let (tmp, place) = (tmp.clone(), place.clone());
        let t = Trial::test(*name, move || {
            let mut place = place.lock().unwrap_or_else(|e| e.into_inner());
            let p = place.get_or_insert_with(|| set_up(&tmp)).as_mut().map_err(|e| e.clone())?;
            // One that is stuck must fail only its own check.
            p.start_over();
            Ok(p.run(name, *check)?)
        });
        t.with_ignored_flag(true)
    });
    let done = run(&args, checks.collect());
    if let Some(Ok(p)) = &*place.lock().unwrap_or_else(|e| e.into_inner()) {
        clean(p);
        println!("{} requests in the last hour", p.w.client.requests());
    }
    if done.has_failed() && !log::on(observe::Level::Info) {
        println!("For more, run this again with OPENNOTE_LOG=info, or debug for every request");
    }
    // `exit` drops nothing.
    *place.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let _ = std::fs::remove_dir_all(&**tmp);
    done.exit();
}
