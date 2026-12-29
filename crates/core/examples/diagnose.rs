//! Read-only: send each request shape and report only status and error text.
use opennote_core::graph::{Client, Priority};
fn main() {
    run();
}
fn full_sync(c: Client) {
    use opennote_core::{
        store::{NodeKind, Store},
        sync::Worker,
    };
    let tmp = std::env::temp_dir().join(format!("opennote-diagnose-{}", std::process::id()));
    std::fs::create_dir(&tmp).unwrap();
    let store = Store::open(&tmp.join("db")).unwrap();
    let mut w = Worker {
        client: std::sync::Arc::new(c),
        store,
        cache: tmp.clone(),
        notify: std::sync::Arc::new(|_| {}),
        signed_in: std::sync::Arc::new(true.into()),
        ink_quiet: 0,
        sending: Default::default(),
    };
    println!("full sync into a temporary store: {:?}", w.refresh().map_err(|e| e.to_string()));
    let nodes = w.store.nodes().unwrap();
    for n in nodes.iter().filter(|n| n.kind == NodeKind::Section) {
        for (i, p) in w.store.pages(&n.id).unwrap().iter().enumerate() {
            let Some(d) = w.store.page(&p.id).unwrap() else {
                println!("page {i}: not downloaded");
                continue;
            };
            let b = d
                .ink
                .iter()
                .map(|s| s.bounds())
                .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
            let px = b.map(|b| [b.0, b.1, b.2, b.3].map(|v| (v as f32 * opennote_core::ink::PX) as i32));
            println!(
                "page {i}: {} strokes at {px:?} px, {} blocks, hidden content: {}",
                d.ink.len(),
                d.units().count(),
                d.has_hidden
            );
        }
    }
    drop(w);
    let _ = std::fs::remove_dir_all(tmp);
}
fn run() {
    let home = std::env::var("HOME").unwrap();
    let dir = |v: &str, d: &str| std::env::var(v).unwrap_or(format!("{home}/{d}")) + "/opennote";
    let id = std::fs::read_to_string(dir("XDG_CONFIG_HOME", ".config") + "/client_id").unwrap();
    let c = Client::new(
        id.trim(),
        std::fs::read_to_string(dir("XDG_CONFIG_HOME", ".config") + "/tenant").unwrap_or_default().trim(),
        dir("XDG_DATA_HOME", ".local/share").into(),
    );
    let g = "https://graph.microsoft.com/v1.0/me/onenote/";
    let show = |name: &str, path: &str| -> Option<serde_json::Value> {
        match c.get(&format!("{g}{path}")) {
            Ok(t) => {
                let v: serde_json::Value = serde_json::from_str(&t).unwrap_or_default();
                println!("ok    {name}: {} entries", v["value"].as_array().map_or(0, |a| a.len()));
                Some(v)
            }
            Err(e) => {
                println!("FAIL  {name}: {e}");
                None
            }
        }
    };
    show("notebooks, plain", "notebooks");
    show("notebooks, 2 levels", "notebooks?$expand=sections,sectionGroups($expand=sections)");
    show(
        "notebooks, 3 levels (used now)",
        "notebooks?$expand=sections,sectionGroups($expand=sections,sectionGroups($expand=sections))",
    );
    show("section groups", "sectionGroups?$expand=sections");
    let Some(s) = show("sections", "sections?$top=1&$select=id") else { return };
    let Some(id) = s["value"][0]["id"].as_str() else { return };
    let p = format!("sections/{}/pages", opennote_core::auth::encode(id));
    show("pages, plain", &p);
    show("pages, raw id", &format!("sections/{id}/pages"));
    show("pages, level only", &format!("{p}?pagelevel=true"));
    show("pages, level + top", &format!("{p}?pagelevel=true&$top=100"));
    show("pages, select without level", &format!("{p}?$top=100&$select=id,title,lastModifiedDateTime"));
    show(
        "pages, all (used now)",
        &format!(
            "{p}?pagelevel=true&$top=100&$orderby=createdDateTime&$select=id,title,level,order,createdDateTime,lastModifiedDateTime"
        ),
    );
    let Some(v) = show("one page", &format!("{p}?$top=1&$select=id")) else { return };
    let Some(id) = v["value"][0]["id"].as_str() else { return };
    match c.content(Priority::Interactive, id) {
        Ok(h) => println!("ok    page content with ink: {} strokes", opennote_core::html::parse(&h).ink.len()),
        Err(e) => println!("FAIL  page content with ink: {e}"),
    }
    full_sync(c);
}
