//! Window checks on the sample notebook, run by `--self-test`.
use super::{lists::row, *};
use crate::check;

/// Let the interface work for a while.
fn run_for(ms: u64) {
    let done = Rc::new(Cell::new(false));
    let d = done.clone();
    glib::timeout_add_local_once(Duration::from_millis(ms), move || d.set(true));
    while !done.get() {
        glib::MainContext::default().iteration(true);
    }
}

fn titles(ui: &Ui) -> Vec<String> {
    (0..ui.pages.n_items()).filter_map(|i| row::<PageRow>(ui.pages.item(i))).map(|r| r.title).collect()
}

fn sections(ui: &Ui) -> Vec<String> {
    (0..ui.tree.n_items()).filter_map(|i| row::<TreeRow>(ui.tree.item(i))).map(|r| r.node.name).collect()
}

fn select(ui: &Ui, name: &str) {
    let i = sections(ui).iter().position(|n| n == name).expect("section is listed");
    ui.tree_sel.set_selected(i as u32);
}

fn open_id(ui: &Ui) -> String {
    ui.page.borrow().as_ref().map(|p| p.id.clone()).unwrap_or_default()
}

pub fn run() -> bool {
    let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).expect("application registers");
    let ui = open(&app, Rc::new(Options { demo: true, ..Options::default() })).expect("window opens");
    run_for(50);

    check!("the first section and page open by themselves", open_id(&ui), "p1");
    check!("pages are listed in order", titles(&ui), ["Field station handover", "Keys and codes", "Snow log"]);
    select(&ui, "Garden");
    check!("choosing a section lists its pages", titles(&ui), ["Seed order"]);

    let all = sections(&ui).len();
    select(&ui, "Home");
    run_for(20);
    check!("choosing a notebook folds it", sections(&ui).len(), all - 1);
    select(&ui, "Home");
    run_for(20);
    check!("and unfolds it", sections(&ui).len(), all);

    ui.search.set_text("anemometer");
    run_for(300);
    check!("search finds titles and text", titles(&ui), ["Anemometer calibration", "Field station handover"]);
    ui.search.set_text("");
    run_for(100);
    check!("clearing the search returns to the section", titles(&ui), ["Seed order"]);

    select(&ui, "North hut");
    ui.open_page("p2");
    let (title, outline) = {
        let p = ui.page.borrow();
        let p = p.as_ref().unwrap();
        (p.title.clone(), p.outlines[0].clone())
    };
    title.set_text("Keys");
    outline.buffer().insert(&mut outline.buffer().start_iter(), "Moved: ");
    run_for(600);
    let saved = ui.store.borrow().page("p2").unwrap().unwrap();
    check!("edits save by themselves", (saved.title.as_str(), saved.plain().starts_with("Moved: ")), ("Keys", true));
    check!("a new title shows in the list", titles(&ui)[1], "Keys");
    ui.open_page("p3");
    ui.open_page("p2");
    check!("an edited page reopens as saved", ui.page.borrow().as_ref().unwrap().title.text(), "Keys");

    ui.new_page();
    let id = open_id(&ui);
    let ink = ui.page.borrow().as_ref().unwrap().ink.clone().unwrap();
    check!("a new page takes handwriting", (id.starts_with("local:"), ui.may_ink()), (true, true));
    ink.begin(Tool::Pen, "#1d3f8c", 100.0, 200.0, 0.5);
    ink.extend(180.0, 240.0, 0.9);
    ui.open_page("p1"); // leaving in mid-stroke must not lose the page
    ui.open_page(&id);
    let ink = ui.page.borrow().as_ref().unwrap().ink.clone().unwrap();
    ink.begin(Tool::Pen, "#1d3f8c", 100.0, 200.0, 0.5);
    ink.extend(180.0, 240.0, 0.9);
    ink.finish();
    ui.open_page("p1");
    check!("handwriting saves when leaving the page", ui.store.borrow().page(&id).unwrap().unwrap().ink.len(), 1);
    ui.open_page(&id);
    let ink = ui.page.borrow().as_ref().unwrap().ink.clone().unwrap();
    check!("and shows again", ink.strokes().len(), 1);

    ui.import_pdf("/nonexistent.pdf".into());
    run_for(400);
    check!("a failed import says so", ui.status.text().starts_with("Not imported"), true);

    let n = titles(&ui).len();
    ui.delete_open_page();
    check!(
        "deleting removes the page",
        (titles(&ui).len(), ui.store.borrow().page(&id).unwrap().is_none()),
        (n - 1, true)
    );

    let dir = ui.dir.clone();
    ui.win.close();
    check!("sample data is removed on closing", dir.exists(), false);
    true
}
