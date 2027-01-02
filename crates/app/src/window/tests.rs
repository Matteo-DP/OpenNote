//! Window checks on the sample notebook, run by `--self-test`.
use super::{lists::row, *};
use crate::check;
use crate::ink::Act;
use opennote_core::ink::Stroke;

/// Let the interface work for a while.
fn run_for(ms: u64) {
    let done = Rc::new(Cell::new(false));
    let d = done.clone();
    glib::timeout_add_local_once(Duration::from_millis(ms), move || d.set(true));
    while !done.get() {
        glib::MainContext::default().iteration(true);
    }
}

/// Wait for something that should happen soon, however busy the computer is.
fn until(f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() && start.elapsed() < Duration::from_secs(5) {
        run_for(10);
    }
}

/// The headless display draws one frame and then waits for a viewer that never
/// comes, so later layouts have to be asked for.
fn lay_out(ui: &Ui) {
    run_for(20);
    let (w, h) = (ui.win.width(), ui.win.height());
    ui.win.measure(gtk::Orientation::Horizontal, -1);
    ui.win.allocate(w, h, -1, None);
    run_for(20);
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
    // No frames are drawn here, so nothing can move gradually.
    ui.win.settings().set_gtk_enable_animations(false);
    run_for(50);

    check!("the first section and page open by themselves", open_id(&ui), "p1");
    check!("pages are listed in order", titles(&ui), ["Field station handover", "Keys and codes", "Snow log"]);
    check!("one notebook is shown at a time", sections(&ui), ["North hut", "Instruments", "Archive", "Last season"]);
    let books = ui.store.borrow().nodes().unwrap();
    let home = books.iter().find(|n| n.name == "Home").unwrap().id.clone();
    let field = books.iter().find(|n| n.name == "Field work").unwrap().id.clone();
    gio::prelude::ActionGroupExt::activate_action(&ui.win, "notebook", Some(&home.to_variant()));
    check!(
        "switching notebooks lists its sections",
        (sections(&ui), &*ui.book_name.text()),
        (vec!["Garden".to_string()], "Home")
    );
    check!("choosing a section lists its pages", titles(&ui), ["Seed order"]);

    ui.choose_notebook(&field);
    select(&ui, "Archive");
    until(|| sections(&ui).len() == 3);
    check!("choosing a group folds it", sections(&ui).len(), 3);
    select(&ui, "Archive");
    until(|| sections(&ui).len() == 4);
    check!("and unfolds it", sections(&ui).len(), 4);
    ui.choose_notebook(&home);
    let tints: HashSet<_> = (0..200).map(|i| lists::tint(&format!("1-ab{i}"))).collect();
    let css = include_str!("../style.css");
    check!(
        "sections use every colour",
        (tints.len(), tints.iter().all(|t| css.contains(&format!(".{t} ")))),
        (8, true)
    );

    ui.search.set_text("anemometer");
    until(|| titles(&ui).len() == 2);
    check!("search finds titles and text", titles(&ui), ["Anemometer calibration", "Field station handover"]);
    ui.search.set_text("");
    until(|| titles(&ui).len() == 1);
    check!("clearing the search returns to the section", titles(&ui), ["Seed order"]);

    ui.choose_notebook(&field);
    select(&ui, "North hut");
    ui.open_page("p2");
    let (title, outline) = {
        let p = ui.page.borrow();
        let p = p.as_ref().unwrap();
        (p.title.clone(), p.outlines().next().unwrap().clone())
    };
    title.set_text("Keys");
    outline.buffer().insert(&mut outline.buffer().start_iter(), "Moved: ");
    until(|| !ui.unsaved());
    let saved = ui.store.borrow().page("p2").unwrap().unwrap();
    check!("edits save by themselves", (saved.title.as_str(), saved.plain().starts_with("Moved: ")), ("Keys", true));
    check!("a new title shows in the list", titles(&ui)[1], "Keys");
    ui.open_page("p3");
    ui.open_page("p2");
    check!("an edited page reopens as saved", ui.page.borrow().as_ref().unwrap().title.text(), "Keys");

    let blue = Pen { color: "#1d3f8c".into(), width: 50, highlighter: false };
    ui.new_page();
    let id = open_id(&ui);
    let ink = ui.page.borrow().as_ref().unwrap().ink.clone().unwrap();
    check!("a new page takes handwriting", (id.starts_with("local:"), ui.may_ink()), (true, true));
    ink.begin(&Act::Draw(blue.clone()), 100.0, 200.0, 0.5);
    ink.extend(180.0, 240.0, 0.9);
    ui.open_page("p1"); // leaving in mid-stroke must not lose the page
    ui.open_page(&id);
    let ink = ui.page.borrow().as_ref().unwrap().ink.clone().unwrap();
    ink.begin(&Act::Draw(blue.clone()), 100.0, 200.0, 0.5);
    ink.extend(180.0, 240.0, 0.9);
    ink.finish();
    ui.open_page("p1");
    check!("handwriting saves when leaving the page", ui.store.borrow().page(&id).unwrap().unwrap().ink.len(), 1);
    ui.open_page(&id);
    let ink = ui.page.borrow().as_ref().unwrap().ink.clone().unwrap();
    check!("and shows again", ink.strokes().len(), 1);

    ui.zoom_to(2.0);
    lay_out(&ui);
    let canvas = ink.parent().unwrap();
    let seen = canvas.compute_point(&ui.desk, &gtk::graphene::Point::new(100.0, 50.0)).unwrap();
    check!("zoom doubles the page", (seen.x(), seen.y()), (200.0, 100.0));
    let v = ui.scroll.vadjustment();
    v.set_value(300.0);
    ui.zoom_at(3.0, 0.0, 100.0);
    lay_out(&ui);
    check!("the point under the pointer stays put", v.value(), 500.0);
    ui.zoom_to(99.0);
    check!("zoom has limits", ui.desk.level(), crate::zoom::MAX);
    ui.open_page("p1");
    lay_out(&ui);
    check!("another page opens at the top", v.value(), 0.0);
    ui.zoom_fit();
    lay_out(&ui);
    let h = ui.scroll.hadjustment();
    check!("fit to width leaves nothing to the side", h.upper() <= h.page_size(), true);
    ui.zoom_to(1.0);
    ui.open_page(&id);

    // Blocks on the page
    let doc = || ui.current().unwrap();
    let boxes = || doc().items.iter().filter(|i| i.outline).count();
    let first = ui.page.borrow().as_ref().unwrap().outlines().next().unwrap().clone();
    first.buffer().insert_at_cursor("first");
    let was = boxes();
    ui.new_box(500.0, 400.0);
    check!("an empty text box is not kept", boxes(), was);
    let o = ui.focus.borrow().clone().unwrap();
    o.buffer().insert_at_cursor("over here");
    check!("a click makes a text box there", (boxes(), doc().items.last().unwrap().x), (was + 1, 500.0));
    ui.insert_table("2x2");
    let table = || doc().units().find_map(|u| if let Body::Table(t) = &u.body { Some(t.clone()) } else { None });
    check!("a table goes in at the cursor", table().map(|t| t.rows.len()), Some(2));
    ui.table_action("row-below");
    ui.table_action("shade-#ffe699");
    let shaded = |t: &Table| t.rows[0][0].css.contains("ffe699") || t.rows[1][0].css.contains("ffe699");
    check!("the table menu works on the cell", table().map(|t| (t.rows.len(), shaded(&t))), Some((3, true)));
    ui.step_history(true);
    ui.step_history(true);
    check!("undo takes back the row", table().map(|t| (t.rows.len(), shaded(&t))), Some((2, false)));
    ui.step_history(true);
    check!("undo takes the table out", (table().is_none(), boxes()), (true, was + 1));
    ui.step_history(false);
    check!("redo puts it back", table().is_some(), true);
    ui.save();
    let stored = ui.store.borrow().page(&id).unwrap().unwrap();
    check!("the page is stored that way", stored.same(&doc()), true);
    let tid = stored.units().find(|u| matches!(u.body, Body::Table(_))).unwrap().id.clone();
    ui.edit_unit(&tid, |_| false);
    check!("a block can be removed", table().is_none(), true);
    let before = doc();
    ui.page.borrow().as_ref().unwrap().outlines().last().unwrap().set_place(10.0, 700.0, 300.0);
    ui.moved(before);
    check!("a box can be moved", doc().items.last().unwrap().y, 700.0);
    ui.step_history(true);
    check!("and moved back", doc().items.last().unwrap().y, 390.0);

    // Finding
    let first = || ui.page.borrow().as_ref().unwrap().outlines().next().unwrap().clone();
    let text =
        || first().buffer().text(&first().buffer().start_iter(), &first().buffer().end_iter(), false).to_string();
    let was = text();
    first().buffer().insert(&mut first().buffer().start_iter(), "blue sky, blue sea ");
    ui.open_find(false);
    ui.finder.entry.set_text("blue");
    check!("the find bar counts", ui.mark_words(&["blue"]), 2);
    ui.find_step(true);
    ui.replace_one();
    check!("replace takes the one shown", text().starts_with("blue sky,  sea "), true);
    ui.replace_all();
    check!("replace all takes the rest", text().starts_with(" sky,  sea "), true);
    ui.close_find();
    (0..3).for_each(|_| ui.step_history(true));
    check!("replacing can be undone", text(), was);
    let mut l = Line::default();
    l.push("pasted", Style::default());
    let units = vec![
        Unit { id: String::new(), body: Body::Text(l.clone()) },
        Unit { id: String::new(), body: Body::Table(Table::blank(1, 2)) },
        Unit { id: String::new(), body: Body::Text(l) },
    ];
    let at = first();
    at.buffer().place_cursor(&at.buffer().iter_at_line(1).unwrap());
    ui.paste_units(&at, units);
    let kinds: Vec<_> = doc().items[0].units.iter().map(|u| matches!(u.body, Body::Table(_))).collect();
    check!("a table is pasted between text", kinds.iter().filter(|t| **t).count(), 1);
    check!("with the text around it", doc().plain().matches("pasted").count(), 2);
    while text() != was {
        ui.step_history(true);
    }

    // Spelling, with answers as hunspell gives them
    let was = text();
    first().buffer().insert(&mut first().buffer().start_iter(), "helo world ");
    ui.spell_with(&[("helo", Some(vec!["hello", "help"])), ("world", None)]);
    let wrong = || first().buffer().start_iter().tags().iter().any(|t| t.name().as_deref() == Some("x:wrong"));
    check!("a wrong word is marked", wrong(), true);
    check!("a right click offers corrections", ui.context_menu(&first(), 2).n_items(), 2);
    ui.correct("hello");
    check!("a correction replaces it", (text().starts_with("hello world "), wrong()), (true, false));
    while text() != was {
        ui.step_history(true);
    }
    ui.set_dictionary("");

    {
        // Links
        let was = text();
        let o1 = first();
        o1.buffer().insert(&mut o1.buffer().start_iter(), "see site now ");
        check!("an address must make sense", ui.put_link(&o1, (4, 8), "site", "nonsense"), false);
        ui.put_link(&o1, (4, 8), "site", "example.org");
        let run =
            |n: usize| doc().items[0].units[0].lines()[0].runs.get(n).map(|r| (r.text.clone(), r.style.href.clone()));
        check!("a link is put in", run(1), Some(("site".to_string(), "https://example.org".to_string())));
        o1.buffer().place_cursor(&o1.buffer().iter_at_offset(6));
        check!(
            "it is found from inside",
            o1.link_here(),
            ((4, 8), "site".to_string(), "https://example.org".to_string())
        );
        check!("a right click offers to edit it", ui.context_menu(&o1, 6).n_items(), 1);
        ui.put_link(&o1, (4, 8), "their page", "https://example.org/2");
        check!(
            "text and address can change",
            run(1),
            Some(("their page".to_string(), "https://example.org/2".to_string()))
        );
        o1.buffer().place_cursor(&o1.buffer().iter_at_offset(6));
        ui.link_action("remove");
        check!("a link can be removed", run(0).unwrap().0.starts_with("see their page now "), true);
        o1.buffer().place_cursor(&o1.buffer().start_iter());
        ui.format(|o| o.type_text("Ω"));
        ui.insert_date("time");
        let t = text();
        check!("symbols and the time are typed", (t.starts_with('Ω'), t.chars().nth(3)), (true, Some(':')));
        while text() != was {
            ui.step_history(true);
        }

        // Pictures and files
        let media = || -> Vec<View> {
            doc().units().filter_map(|u| if let Body::Opaque(v) = &u.body { Some(v.clone()) } else { None }).collect()
        };
        let size = || media().iter().find_map(|v| if let View::Image { w, h, .. } = v { Some((*w, *h)) } else { None });
        let n = media().len();
        let dir = ui.dir.join("drop");
        std::fs::create_dir_all(&dir).unwrap();
        let pic =
            gdk::MemoryTexture::new(40, 20, gdk::MemoryFormat::R8g8b8, &glib::Bytes::from_owned(vec![90u8; 2400]), 120);
        pic.save_to_png(dir.join("hut.png")).unwrap();
        std::fs::write(dir.join("log.csv"), "a,b").unwrap();
        std::fs::write(dir.join("bad.png"), "no").unwrap();
        ui.focus_box(&first().id());
        ui.add_files(vec![dir.join("hut.png")], true);
        until(|| media().len() == n + 1);
        check!("a dropped picture is shown", size(), Some((40.0, 20.0)));
        ui.add_files(vec![dir.join("log.csv"), dir.join("bad.png")], true);
        run_for(100);
        let file = media()
            .into_iter()
            .find_map(|v| if let View::File { name, mime, url } = v { Some((name, mime, url)) } else { None });
        let (name, mime, url) = file.unwrap();
        check!(
            "another file is attached, a broken picture is not",
            (media().len(), name.as_str(), mime.as_str()),
            (n + 2, "log.csv", "text/csv")
        );
        let got = Rc::new(RefCell::new(vec![]));
        let g = got.clone();
        ui.with_file(&url, move |_, p| *g.borrow_mut() = std::fs::read(p).unwrap());
        check!("its content is kept", got.borrow().as_slice(), b"a,b");
        let pick = || {
            let id = doc().units().find(|u| matches!(u.body, Body::Opaque(View::Image { .. }))).unwrap().id.clone();
            *ui.pointed.borrow_mut() = id;
        };
        pick();
        ui.picture_action("size:200");
        check!("a picture can be resized", size(), Some((80.0, 40.0)));
        ui.picture_action("right");
        until(|| size() == Some((40.0, 80.0)));
        check!("and turned", size(), Some((40.0, 80.0)));
        pick();
        let id = ui.pointed.borrow().clone();
        ui.change_picture(&id, opennote_core::picture::Change::Crop(0.0, 0.0, 1.0, 0.5));
        until(|| size() == Some((40.0, 40.0)));
        check!("and cropped", size(), Some((40.0, 40.0)));
        pick();
        let id = ui.pointed.borrow().clone();
        ui.describe(&id, "The hut");
        check!("and described", ui.picture(&id).unwrap().3, "The hut");
        ui.step_history(true);
        ui.step_history(true);
        check!("cropping can be undone", size(), Some((40.0, 80.0)));
        pick();
        ui.picture_action("delete");
        check!("and deleted", size().is_none(), true);
        check!("a video needs an address", ui.insert_video("a film"), false);
        ui.insert_video("https://youtu.be/x");
        check!(
            "a video goes in",
            media().iter().any(|v| matches!(v, View::Video { url, .. } if url == "https://youtu.be/x")),
            true
        );
        // A made tone, never the microphone
        if std::process::Command::new("ffmpeg").arg("-version").output().is_ok() {
            let n = media().len();
            ui.record_from(&["-re", "-f", "lavfi", "-i", "sine=frequency=300"]);
            run_for(700);
            check!("recording shows", ui.win.action_state("record").unwrap().get::<bool>(), Some(true));
            ui.finish_recording();
            let ok = media()
                .iter()
                .any(|v| matches!(v, View::File { name, mime, .. } if name.ends_with(".m4a") && mime == "audio/mp4"));
            check!("a recording is attached", (media().len(), ok), (n + 1, true));
            ui.record_from(&["-f", "lavfi", "-i", "nothing"]);
            until(|| ui.recording.borrow().is_none());
            check!("without a microphone nothing is added", media().len(), n + 1);
        }
    }

    // One history for everything
    let o = || ui.page.borrow().as_ref().unwrap().outlines().next().unwrap().clone();
    let (text, inks) = (
        || o().buffer().text(&o().buffer().start_iter(), &o().buffer().end_iter(), false).to_string(),
        || doc().ink.len(),
    );
    let (start, drawn) = (text(), inks());
    o().buffer().insert(&mut o().buffer().start_iter(), "one ");
    let layer = ui.page.borrow().as_ref().unwrap().ink.clone().unwrap();
    let pen = crate::ink::Pen { color: "#1f1f1f".into(), width: 50, highlighter: false };
    layer.begin(&crate::ink::Act::Draw(pen), 100.0, 600.0, 0.5);
    layer.extend(120.0, 620.0, 0.5);
    layer.finish();
    o().buffer().select_range(&o().buffer().start_iter(), &o().buffer().iter_at_offset(3));
    o().toggle_mark(Mark::Bold);
    let bold = || doc().items[0].units[0].lines()[0].runs[0].style.bold;
    check!("three kinds of edits", (text().starts_with("one "), inks(), bold()), (true, drawn + 1, true));
    ui.step_history(true);
    check!("undo takes the last first", (bold(), inks()), (false, drawn + 1));
    ui.step_history(true);
    check!("then the ink", (inks(), text().starts_with("one ")), (drawn, true));
    ui.step_history(true);
    check!("then the text", text(), start);
    (0..3).for_each(|_| ui.step_history(false));
    check!("redo brings back all of it", (text().starts_with("one "), inks(), bold()), (true, drawn + 1, true));
    (0..3).for_each(|_| ui.step_history(true));

    // Pages: order, colours, versions, deleting and moving
    {
        let here = open_id(&ui);
        ui.go_to_page("p1");
        ui.set_sort("name");
        let by_name = titles(&ui);
        ui.set_sort("");
        let mut want = titles(&ui);
        check!("pages can be sorted", by_name.len(), want.len());
        want.sort_by_key(|t| t.to_lowercase());
        check!("the first by name comes first", by_name[0].is_empty() || want.contains(&by_name[0]), true);
        let window = |f: &dyn Fn(&str) -> bool| {
            let all = gtk::Window::list_toplevels().into_iter().filter_map(|w| w.downcast::<gtk::Window>().ok());
            all.into_iter().find(|w| w.title().is_some_and(|t| f(&t)))
        };
        *ui.pointed.borrow_mut() = ui.section.borrow().clone();
        ui.set_tint("6");
        let tint = |ui: &Ui| {
            let at = ui.section.borrow().clone();
            (0..ui.tree.n_items())
                .filter_map(|i| lists::row::<TreeRow>(ui.tree.item(i)))
                .find(|r| r.node.id == at)
                .unwrap()
                .tint
        };
        check!("a section takes a colour", tint(&ui), "tint6");
        let home = ui.section.borrow().clone();
        check!("a name with a slash is refused", ui.make_node(NodeKind::Section, "a/b"), false);
        ui.make_dialog("here:section");
        let form = window(&|t: &str| t == "New section");
        check!("a form asks for the name", form.is_some(), true);
        form.unwrap().close();
        ui.make_node(NodeKind::Section, "Cellar");
        let cellar = ui.section.borrow().clone();
        check!("a new section opens", (cellar != home, titles(&ui).len()), (true, 0));

        ui.new_page();
        let id = open_id(&ui);
        first().buffer().insert(&mut first().buffer().start_iter(), "before");
        ui.save();
        let kept = ui.store.borrow().page(&id).unwrap().unwrap();
        ui.store.borrow().keep_version(&id, &kept, |_| None, true).unwrap();
        first().buffer().set_text("after");
        ui.save();
        ui.show_versions(&id);
        let top = || lists::row::<PageRow>(ui.pages.item(0));
        until(|| top().is_some_and(|p| p.id.starts_with("past:")));
        let old = top().unwrap();
        ui.open_page(&old.id);
        check!("an old version is shown", (text(), ui.past_bar.is_visible()), ("before\n".to_string(), true));
        check!("but cannot be changed", (ui.may_ink(), ui.focus.borrow().is_none()), (false, true));
        ui.restore(&old.id);
        check!(
            "restoring puts it back",
            (open_id(&ui) == id, text(), ui.past_bar.is_visible()),
            (true, "before\n".to_string(), false)
        );
        ui.delete_page(&id);
        ui.search.set_text("deleted:");
        until(|| top().is_some_and(|p| p.id.starts_with("past:")));
        let gone = top().unwrap();
        check!("a deleted page is listed", gone.id.starts_with("past:"), true);
        check!("its menu restores it", ui.page_menu(&gone.id).n_items(), 1);
        ui.restore(&gone.id);
        check!(
            "and it comes back",
            (text(), titles(&ui).len(), ui.section.borrow().clone()),
            ("before\n".to_string(), 1, cellar.clone())
        );
        let id = open_id(&ui);
        *ui.pointed.borrow_mut() = id.clone();
        ui.copy_to(&home);
        ui.move_to(&home);
        check!("moving empties the section", titles(&ui).len(), 0);
        let there = ui.store.borrow().pages(&home).unwrap();
        check!(
            "copy and original are in the other",
            there.iter().filter(|p| p.id.starts_with("local:")).count() >= 2,
            true
        );
        ui.search.set_text("recent:");
        until(|| top().is_some_and(|p| p.id == id));
        check!("recent pages start with the last one", lists::row::<PageRow>(ui.pages.item(0)).unwrap().id, id);
        ui.search.set_text("");
        // A link to a page opens it here
        let sec = ui.store.borrow().section_of("p1").unwrap().unwrap();
        let mut v = ui.store.borrow().pages(&sec).unwrap();
        v.retain(|p| !p.id.starts_with("local:"));
        let n = v.iter().position(|p| p.id == "p1").unwrap();
        v[n].web = "https://web/p1".into();
        ui.store.borrow_mut().set_pages(&sec, "", &v).unwrap();
        ui.open_link("https://web/p1");
        check!(
            "a link to a page here opens it",
            (open_id(&ui), ui.section.borrow().clone()),
            ("p1".to_string(), sec.clone())
        );
        let (o, title) = (first(), v[n].title.clone());
        check!("a page title is an address too", ui.put_link(&o, (0, 0), "", &title), true);
        check!("with the address of that page", o.link_at(1), "https://web/p1");
        ui.step_history(true);
        check!("the place is remembered", (ui.prefs.get("note:last"), ui.reopen()), (Some("p1".to_string()), true));
        ui.commands_dialog();
        let list = window(&|t: &str| t.starts_with("Commands"));
        list.unwrap().close();
        ui.run("win.zoom-in");
        ui.run("win.zoom-reset");
        ui.go_to_page(&here);
    }

    let empty = |ui: &Ui| {
        let pages = ui.tabs.pages();
        let kids = (0..pages.n_items()).filter_map(|i| pages.item(i).and_downcast::<gtk::StackPage>());
        kids.filter(|p| p.child().downcast::<gtk::ScrolledWindow>().unwrap().child().is_none()).count()
    };
    until(|| empty(&ui) == 0);
    check!("every toolbar gets its tools", empty(&ui), 0);

    // Paper, templates, settings and export
    {
        let here = open_id(&ui);
        ui.set_look("lines", "grid");
        ui.set_look("paper", "blue");
        let looks = |ui: &Ui| {
            let s = |a: &str| ui.win.action_state(a).unwrap().get::<String>().unwrap();
            (s("lines"), s("paper"), ui.scroll.has_css_class("paper-blue"))
        };
        check!("a page takes lines and a colour", looks(&ui), ("grid".to_string(), "blue".to_string(), true));
        let chosen = ui.section.replace(String::new());
        check!("new pages have a section before the lists load", ui.section_here(), chosen);
        ui.new_from_template("Lecture notes");
        *ui.section.borrow_mut() = chosen;
        let boxes = doc().items.iter().filter(|i| i.outline).count();
        check!("a template makes a page", (boxes, looks(&ui)), (3, ("college".to_string(), String::new(), false)));
        ui.carry_look(&here, "elsewhere");
        check!("the look follows a page to its new id", ui.prefs.get("note:lines:elsewhere").as_deref(), Some("grid"));
        ui.carry_look("elsewhere", &here);
        ui.keep_template();
        let own = ui.store.borrow().templates().unwrap();
        check!("a page can become a template", (own.len(), ui.templates.n_items()), (1, 3));
        ui.new_from_template(&own[0].0);
        check!("and be used", doc().items.iter().filter(|i| i.outline).count(), 3);
        ui.prefs.set("font", "Serif");
        ui.prefs.set("font-size", "14");
        ui.new_page();
        first().buffer().insert_at_cursor("in my font");
        let css = doc().items[0].units[0].lines()[0].runs[0].style.css.clone();
        check!("new pages use the chosen font", (css.contains("Serif"), css.contains("14pt")), (true, true));
        check!("they show their date", ui.date_label(&open_id(&ui)).text().len() > 10, true);
        ui.prefs.set("font", "");
        ui.prefs.set("font-size", "");
        ui.settings_dialog();

        ui.go_to_page("p3");
        let (pdf, web, txt) = (ui.dir.join("a.pdf"), ui.dir.join("a.html"), ui.dir.join("a.txt"));
        ui.export_to("html", &web);
        ui.export_to("txt", &txt);
        let read = |p: &PathBuf| std::fs::read_to_string(p).unwrap();
        check!(
            "a page saves as web page and text",
            (read(&web).contains("<svg"), read(&txt).contains("First snow")),
            (true, true)
        );
        let done = Rc::new(Cell::new(None));
        glib::spawn_future_local(glib::clone!(
            #[strong]
            done,
            #[strong]
            ui,
            #[strong]
            pdf,
            async move { done.set(Some(ui.print_page(Some(pdf)).await)) }
        ));
        until(|| done.get().is_some());
        let bytes = std::fs::read(&pdf).unwrap_or_default();
        check!("and as PDF", (done.get(), bytes.starts_with(b"%PDF"), bytes.len() > 3000), (Some(true), true, true));
        check!(
            "after which the page is dark again",
            (paper::is_light(), ui.scroll.has_css_class("light")),
            (false, false)
        );
        if let Ok(o) = std::process::Command::new("pdftotext").arg(&pdf).arg("-").output() {
            check!("with its text as text", String::from_utf8_lossy(&o.stdout).contains("First snow"), true);
        }
        ui.go_to_page("p1");
        let w = ui.open_reader();
        check!("the reader opens", w.is_some(), true);
        w.unwrap().close();
        ui.go_to_page(&here);
        ui.set_look("lines", "");
        ui.set_look("paper", "");
    }

    // Lines for all pages, and pages that differ
    {
        let here = open_id(&ui);
        let lines = |ui: &Ui| {
            let sheet = ui.ink().and_then(|i| i.parent()).and_downcast::<crate::sheet::Sheet>();
            sheet.map(|s| s.lines()).unwrap_or_default()
        };
        ui.set_look("lines", "default");
        ui.set_default_lines("grid");
        check!("a page follows the lines of all pages", lines(&ui), "grid");
        ui.set_look("lines", "");
        check!("a page can be without", lines(&ui), "");
        ui.set_look("lines", "college");
        ui.set_default_lines("");
        check!("or have its own", lines(&ui), "college");
        ui.set_default_lines("grid");
        ui.open_page("p1");
        check!("other pages open with the default", lines(&ui), "grid");
        ui.open_page(&here);
        check!("and this one with its own", lines(&ui), "college");
        ui.set_default_lines("");
        ui.set_look("lines", "default");
    }

    // Customising the window
    {
        let known: HashSet<_> = custom::PARTS.iter().flat_map(|p| p.1).map(|p| p.0).collect();
        let styled = HashSet::from(["tints", "date", "scroll-bars", "window-buttons", "page-bar"]);
        check!("everything that can be hidden is there", &ui.made_parts() | &styled, known);
        let dividers = |ui: &Ui| {
            let strip = ui.shown_strip("Insert");
            let mut kids = vec![];
            let mut next = strip.first_child();
            while let Some(w) = next {
                next = w.next_sibling();
                kids.extend(w.get_visible().then(|| w.is::<gtk::Separator>()));
            }
            kids
        };
        let before = dividers(&ui);
        for id in ["page", "link", "clock", "symbols", "record", "video"] {
            ui.hide(id, true);
        }
        check!("hidden tools take their dividers along", dividers(&ui), [false, false, true, false, false, false]);
        ui.hide("tab:Home", true);
        ui.tabs.set_visible_child_name("View");
        ui.hide("tab:View", true);
        check!("a hidden tab closes", ui.tabs.visible_child_name().unwrap(), "Insert");
        ui.hide("search", true);
        ui.hide("pages", true);
        let shown = |ui: &Ui| (ui.search.get_visible(), ui.custom.columns.end_child().unwrap().get_visible());
        check!("the search and pages hide", shown(&ui), (false, false));
        ui.search.set_text("hut");
        until(|| shown(&ui).0);
        check!("but show while searching", shown(&ui), (true, true));
        ui.search.set_text("");
        until(|| !shown(&ui).0);
        check!("and hide again", shown(&ui), (false, false));

        ui.switch("auto-tools", true);
        check!("floating tools start hidden", (ui.custom.floating.get(), ui.ribbon.reveals_child()), (true, false));
        ui.tools_pointer(1.0, false);
        until(|| ui.ribbon.reveals_child());
        check!("they come out at the top", ui.ribbon.reveals_child(), true);
        ui.tools_pointer(900.0, true);
        run_for(500);
        check!("stay while something is dragged", ui.ribbon.reveals_child(), true);
        ui.tools_pointer(900.0, false);
        until(|| !ui.ribbon.reveals_child());
        check!("and go away", (ui.ribbon.reveals_child(), ui.prefs.is("ribbon-hidden")), (false, false));
        ui.switch("auto-tools", false);
        check!("fixed tools show", (ui.custom.floating.get(), ui.ribbon.reveals_child()), (false, true));
        ui.switch("bare-full", true);
        ui.toggle_full_page();
        let full = ui.custom.floating.get();
        ui.toggle_full_page();
        check!("a full page can do without tools", (full, ui.custom.floating.get()), (true, false));
        ui.switch("edge", false);
        ui.switch("auto-lists", true);
        ui.drawer.pointer_at(1.0, false);
        run_for(200);
        check!("lists can ignore the edge", ui.drawer.state(), Lists::Hidden);

        ui.use_preset("Large");
        ui.set_size("lists", 5000);
        check!("sizes stay within limits", (ui.size("icons"), ui.size("lists"), ui.drawer.width()), (26, 700, 700));
        ui.customise("sizes");
        ui.keep_widths();
        let accent = |ui: &Ui| (ui.scheme(), ui.colour_css().lines().last().unwrap().to_string());
        let said = |name: &str, c: &str| (name.to_string(), format!("@define-color accent #{c};"));
        ui.use_scheme("Plum");
        check!("a colour scheme applies", accent(&ui), said("Plum", "c393e6"));
        check!("also to what is drawn", paper::accent(), gdk::RGBA::parse("#c393e6").unwrap());
        ui.set_colour(4, &gdk::RGBA::parse("#ffcc00").unwrap());
        check!("changing a colour makes an own scheme", ui.scheme(), "My colours");
        ui.use_scheme("Plum");
        check!("and leaves the given one", accent(&ui).1, "@define-color accent #c393e6;");
        ui.use_scheme("My colours");
        ui.rename_scheme("Plum");
        check!("names stay apart", accent(&ui), said("Plum 2", "ffcc00"));
        ui.rename_scheme("Sun=day");
        check!("a new name moves the scheme", ui.prefs.names("scheme:"), ["Sun day"]);
        ui.use_scheme("no such");
        check!("unknown schemes are ignored", ui.scheme(), "Sun day");
        ui.customise("colours");
        ui.reset_custom();
        check!(
            "a reset keeps own schemes",
            (ui.scheme(), ui.prefs.names("scheme:").len()),
            ("OpenNote".to_string(), 1)
        );
        ui.use_scheme("Sun day");
        ui.delete_scheme();
        check!("until deleted", (ui.scheme(), ui.prefs.names("scheme:").len()), ("OpenNote".to_string(), 0));
        ui.reset_custom();
        check!(
            "resetting brings everything back",
            (dividers(&ui) == before, shown(&ui), ui.size("icons"), ui.drawer.width(), ui.drawer.state()),
            (true, (true, true), 20, 360, Lists::Docked)
        );
        check!("and leaves nothing behind", ui.prefs.get("ui:icons").or(ui.prefs.get("hide:page")).is_none(), true);
        ui.close_customise();
        // Animations are off in these checks.
        ui.win.settings().set_gtk_enable_animations(false);
        ui.open_page(&id);
    }

    // Every command exists and takes the value it is given
    for (_, name, action) in commands::COMMANDS {
        let (n, v) = gio::Action::parse_detailed_name(action).unwrap();
        let a = ui.win.lookup_action(n.strip_prefix("win.").unwrap()).unwrap_or_else(|| panic!("{name}: {action}"));
        assert_eq!(a.parameter_type(), v.as_ref().map(|v| v.type_().to_owned()), "{name}");
    }

    // Drawing tools
    let act = |name: &str, v: Option<&str>| {
        gio::prelude::ActionGroupExt::activate_action(&ui.win, name, v.map(|v| v.to_variant()).as_ref())
    };
    let state = || ui.win.action_state("tool").unwrap().get::<String>().unwrap();
    act("ribbon", None);
    check!("the toolbar can be hidden", (ui.ribbon.reveals_child(), ui.prefs.is("ribbon-hidden")), (false, true));
    act("ribbon", None);
    check!("and shown", ui.ribbon.reveals_child(), true);
    ui.status.set_text("Saved something");
    check!("a message shows in the corner", ui.status.is_visible(), true);
    ui.status.set_text("Up to date");
    check!("good news needs no message", ui.status.is_visible(), false);
    let dark = || ui.win.action_state("dark-page").unwrap().get::<bool>().unwrap();
    check!("pages start dark", (dark(), ui.scroll.has_css_class("light")), (true, false));
    act("dark-page", None);
    check!(
        "a page can be light",
        (dark(), ui.scroll.has_css_class("light"), ui.prefs.is("light-paper")),
        (false, true, true)
    );
    let scheme = ui.win.settings().gtk_interface_color_scheme();
    check!("while the window stays dark", scheme, gtk::InterfaceColorScheme::Dark);
    act("dark-page", None);
    check!("and dark again", (dark(), ui.scroll.has_css_class("light"), paper::is_light()), (true, false, false));
    let ink = ui.page.borrow().as_ref().unwrap().ink.clone().unwrap();
    check!("the page is still there", ink.strokes().len(), 1);
    act("draw", None);
    check!("Ctrl+D takes a pen and shows the pens", (ui.tool.get(), state()), (Tool::Pen, "0".to_string()));
    check!("the Draw tab opens", ui.tabs.visible_child_name().unwrap(), "Draw");
    let title = ui.page.borrow().as_ref().unwrap().title.clone();
    check!("the mouse then draws over text", title.can_target(), false);
    ui.open_page("p1");
    check!("also on the next page", ui.page.borrow().as_ref().unwrap().title.can_target(), false);
    ui.open_page(&id);
    act("tool", Some("eraser"));
    act("tool", Some("2"));
    check!("choosing a pen", (ui.tool.get(), ui.pen.get()), (Tool::Pen, 2));
    let names = ["eraser", "rub:9", "lasso", "space", "shape:arrow", "2"];
    let taken = names.map(|n| {
        act("tool", Some(n));
        state() == n
    });
    check!("every tool can be taken", taken, [true; 6]);
    check!("the pen's other end erases as chosen last", ui.act_in_hand(true), Act::Rub(9.0));
    act("ruler", None);
    check!("the ruler makes straight lines", matches!(ui.act_in_hand(false), Act::Rule(_)), true);
    act("ruler", None);
    act("tool", Some("lasso"));
    act("ink", Some("all"));
    act("ink", Some("duplicate"));
    check!("a selection can be doubled", (ui.ink().unwrap().strokes().len(), ui.ink().unwrap().picked().len()), (2, 1));
    act("ink", Some("copy"));
    let clip = ui.win.clipboard().formats();
    check!(
        "it is copied as ink and as a picture",
        (clip.contain_mime_type(select::INK), clip.contains_type(gdk::Texture::static_type())),
        (true, true)
    );
    act("ink", Some("delete"));
    act("paste", None);
    until(|| ui.ink().unwrap().strokes().len() == 2);
    check!("and pasted", ui.ink().unwrap().strokes().len(), 2);
    act("ink", Some("cut"));
    check!("or cut", ui.ink().unwrap().strokes().len(), 1);
    // Space moves the text too, as one step
    ui.new_box(60.0, 500.0);
    let low = || ui.current().unwrap().items.last().unwrap().y;
    ui.focus.borrow().as_ref().unwrap().buffer().set_text("low");
    ui.checkpoint();
    act("tool", Some("space"));
    let layer = ui.ink().unwrap();
    let (y, top) = (low(), ui.current().unwrap().items[0].y);
    let inked = || ui.ink().unwrap().strokes()[0].bounds().1;
    let drawn = inked();
    ui.ink_begin(&layer, false, 10.0, 150.0, 0.5);
    layer.extend(10.0, 250.0, 0.5);
    ui.ink_finish(&layer);
    check!(
        "space moves text and ink",
        (low(), inked() > drawn + 2000, ui.current().unwrap().items[0].y),
        (y + 100.0, true, top)
    );
    ui.step_history(true);
    check!("and undoes both at once", (low(), inked()), (y, drawn));
    ui.step_history(false);
    check!("and does both again", (low(), inked() > drawn), (y + 100.0, true));
    (0..2).for_each(|_| ui.step_history(true));
    act("tool", Some("2"));
    act("tool", Some("77"));
    check!("a pen that does not exist changes nothing", (state(), ui.pen.get()), ("2".to_string(), 2));
    act("tool", Some("2"));
    let open = |ui: &Ui| {
        let b = ui.pens_box.observe_children().item(2).and_downcast::<gtk::Widget>().unwrap();
        b.last_child().and_downcast::<gtk::Popover>().is_some_and(|p| p.is_visible())
    };
    check!("choosing it again opens its settings", open(&ui), true);
    let pop = ui.pens_box.observe_children().item(2).and_downcast::<gtk::Widget>().unwrap().last_child().unwrap();
    check!("on a solid background", pop.has_css_class("background"), true);
    ui.change_pen(2, |p| (p.width, p.color) = (200, "#138a86".into()));
    let n = ui.pens.borrow().len();
    ui.add_pen(true);
    check!("a new highlighter is in hand", (ui.pens.borrow().len(), ui.pen.get()), (n + 1, n));
    ui.delete_pen(n);
    check!("and can be removed", (ui.pens.borrow().len(), ui.pen.get()), (n, n - 1));
    let kept = pens::read_pens(&std::fs::read_to_string(ui.config.join("pens")).unwrap());
    check!("the toolbox is remembered", (&kept, kept[2].width), (&*ui.pens.borrow(), 200));
    ui.tabs.set_visible_child_name("Home");
    check!("the Home tab goes back to typing", (ui.tool.get(), state()), (Tool::Text, "text".to_string()));
    ui.toggle_full_page();
    check!("full page hides the lists", ui.drawer.state(), Lists::Hidden);
    let place = |ui: &Ui| {
        lay_out(ui);
        let at = |w: &gtk::Widget| w.compute_point(&ui.drawer, &gtk::graphene::Point::zero()).map(|p| p.x());
        (ui.books.is_child_visible() && ui.books.is_mapped(), at(ui.scroll.upcast_ref()))
    };
    check!("the page then starts at the edge", place(&ui), (false, Some(0.0)));
    ui.drawer.pointer_at(300.0, false);
    run_for(150);
    check!("the pointer elsewhere changes nothing", ui.drawer.state(), Lists::Hidden);
    ui.drawer.pointer_at(2.0, true);
    run_for(150);
    check!("nor does dragging along the edge", ui.drawer.state(), Lists::Hidden);
    ui.drawer.pointer_at(2.0, false);
    ui.drawer.pointer_at(200.0, false);
    run_for(150);
    check!("nor does passing by the edge", ui.drawer.state(), Lists::Hidden);
    ui.drawer.pointer_at(2.0, false);
    until(|| ui.drawer.state() == Lists::Floating);
    check!("resting at the edge brings the lists out", ui.drawer.state(), Lists::Floating);
    check!("over the page, which stays in place", place(&ui), (true, Some(0.0)));
    ui.drawer.pointer_at(900.0, false);
    ui.drawer.pointer_at(100.0, false);
    run_for(350);
    check!("coming back in time keeps them", ui.drawer.state(), Lists::Floating);
    ui.drawer.pointer_at(900.0, false);
    until(|| ui.drawer.state() == Lists::Hidden);
    check!("leaving puts them away", ui.drawer.state(), Lists::Hidden);
    act("find", None);
    ui.drawer.pointer_at(900.0, false);
    run_for(350);
    check!("searching holds them open", ui.drawer.state(), Lists::Floating);
    ui.toggle_full_page();
    check!("leaving full page docks them again", (ui.drawer.state(), place(&ui)), (Lists::Docked, (true, Some(360.0))));
    act("nav", None);
    ui.toggle_full_page();
    ui.toggle_full_page();
    check!("unless they were hidden before", ui.drawer.state(), Lists::Hidden);
    act("nav", None);

    // Notebooks from files
    {
        let (book, here, page) = (ui.notebook.borrow().clone(), ui.section.borrow().clone(), open_id(&ui));
        ui.import_onenote("/nonexistent.one".into(), false);
        until(|| ui.status.text().starts_with("Not imported"));
        check!("an import that fails says so", ui.status.text().starts_with("Not imported"), true);
        ui.notebook.borrow_mut().clear();
        ui.import_onenote(concat!(env!("CARGO_MANIFEST_DIR"), "/../core/tests/files/sample.one").into(), false);
        until(|| ui.status.text().starts_with("Imported"));
        let said = ui.status.text();
        check!(
            "a section file becomes a notebook",
            said.starts_with("Imported 2 pages in 1 section, 62 pen strokes"),
            true
        );
        let (old, section) = (ui.notebook.borrow().clone(), ui.section.borrow().clone());
        check!(
            "which opens",
            (old.starts_with("local:"), ui.pages.n_items(), ui.current().unwrap().title.as_str()),
            (true, 2, "Test Page")
        );
        let node = |ui: &Ui, id: &str| ui.store.borrow().nodes().unwrap().into_iter().find(|n| n.id == id).unwrap();
        let tint = ui.tint_of(&section);
        for (from, to) in [(&old, "book-1"), (&section, "section-1")] {
            let n = Node { id: to.into(), ..node(&ui, from) };
            ui.store.borrow_mut().settle_node(from, &n).unwrap();
            ui.node_moved(from, to);
        }
        check!(
            "it stays open when the server gives it another id",
            (ui.notebook.borrow().as_str(), ui.section.borrow().as_str(), ui.tint_of("section-1")),
            ("book-1", "section-1", tint.clone())
        );
        ui.choose_notebook(&book);
        ui.open_section(&here);
        ui.load_tree();
        ui.open_page(&page);
    }

    ui.import_pdf("/nonexistent.pdf".into());
    until(|| ui.status.text().starts_with("Not imported"));
    check!("a failed import says so", ui.status.text().starts_with("Not imported"), true);

    let n = titles(&ui).len();
    {
        let id = open_id(&ui);
        ui.delete_page(&id);
    };
    check!(
        "deleting removes the page",
        (titles(&ui).len(), ui.store.borrow().page(&id).unwrap().is_none()),
        (n - 1, true)
    );

    if !own_notebooks(&ui) {
        return false;
    }

    let poppler = std::process::Command::new("pdftoppm").arg("-v").output().is_ok();
    if poppler && !(large_page(&ui) && slides(&ui)) {
        return false;
    }
    if !shows_replaced_pages(&ui) || !signs_out(&ui) {
        return false;
    }

    let dir = ui.dir.clone();
    ui.win.close();
    check!("sample data is removed on closing", dir.exists(), false);
    true
}

fn write(ui: &Rc<Ui>, y: f32) {
    let ink = ui.ink().unwrap();
    ui.choose_tool("0");
    ui.ink_begin(&ink, false, 100.0, y, 0.5);
    (1..20).for_each(|k| ink.extend(100.0 + 5.0 * k as f32, y, 0.5));
    ui.ink_finish(&ink);
}

fn stored(ui: &Ui, id: &str) -> Doc {
    ui.store.borrow().page(id).unwrap().unwrap()
}

/// A long PDF as normal pages: only what is near is loaded, and saving does
/// not get in the way.
fn large_page(ui: &Rc<Ui>) -> bool {
    let pdf = ui.dir.join("Lecture.pdf");
    std::fs::write(&pdf, demo::pdf(30)).unwrap();
    ui.switch_slides(false);
    ui.import_pdf(pdf);
    until(|| ui.status.text().starts_with("Imported"));
    check!("a PDF is imported", ui.status.text().as_str(), "Imported the PDF");
    until(|| ui.pictures_ready());
    let loaded = ui.pics.borrow().iter().filter(|p| p.widget.upgrade().unwrap().paintable().is_some()).count();
    check!(
        "a long PDF is one page, and only pictures in view are loaded",
        (ui.pics.borrow().len(), (1..9).contains(&loaded)),
        (30, true)
    );
    let id = open_id(ui);
    write(ui, 200.0);
    until(|| !ui.unsaved());
    check!("writing is saved aside", stored(ui, &id).ink.len(), 1);
    write(ui, 230.0);
    until(|| ui.saving.borrow().is_some());
    write(ui, 260.0);
    ui.open_page("p1");
    check!("leaving during a save loses nothing", (stored(ui, &id).ink.len(), ui.unsaved()), (3, false));
    ui.open_page(&id);
    check!("and it is there again", ui.ink().unwrap().strokes().len(), 3);
    write(ui, 290.0);
    ui.save_aside();
    ui.save(); // before the interface had a moment to do anything
    check!("saving again at once does not wait for ever", stored(ui, &id).ink.len(), 4);
    ui.step_history(true);
    ui.save();
    true
}

/// The list of pages, somewhere in the window.
fn page_list(w: &gtk::Widget, ui: &Ui) -> Option<gtk::ListView> {
    let mine = |l: &gtk::ListView| l.model().as_ref() == Some(ui.pages_sel.upcast_ref());
    if let Some(l) = w.downcast_ref::<gtk::ListView>().filter(|l| mine(l)) {
        return Some(l.clone());
    }
    std::iter::successors(w.first_child(), |c| c.next_sibling()).find_map(|c| page_list(&c, ui))
}

/// Arrow keys, with the focus in different places.
fn slide_keys(ui: &Rc<Ui>) -> bool {
    use gdk::Key;
    let press = |k: Key| (ui.slide_key(k, gdk::ModifierType::empty()), ui.slide_number());
    ui.go_to_slide(5);
    ui.scroll.grab_focus();
    lay_out(ui);
    check!("the right arrow is the next slide", press(Key::Right), (true, 6));
    check!("the left arrow the one before", press(Key::Left), (true, 5));
    check!("so are down and up", [press(Key::Down), press(Key::Up)], [(true, 6), (true, 5)]);
    let held = ui.slide_key(Key::Right, gdk::ModifierType::CONTROL_MASK);
    check!("with Ctrl they are something else", (held, ui.slide_number()), (false, 5));
    ui.go_to_slide(30);
    check!("the last slide is the end", press(Key::Right), (true, 30));
    ui.go_to_slide(1);
    check!("the first one as well", press(Key::Left), (true, 1));

    // As after choosing the document in the list, or a tool
    page_list(ui.win.upcast_ref(), ui).expect("the list of pages").grab_focus();
    let listed =
        gtk::prelude::GtkWindowExt::focus(&ui.win).is_some_and(|w| w.ancestor(gtk::ListView::static_type()).is_some());
    check!("in the list of pages, sideways turns", (listed, press(Key::Right)), (true, (true, 2)));
    check!("but down goes to the next page there", press(Key::Down), (false, 2));
    ui.slides.bar.first_child().unwrap().grab_focus();
    check!("a button does not hold them up", press(Key::Right), (true, 3));

    ui.zoom_to(3.0);
    lay_out(ui);
    ui.scroll.vadjustment().set_value(0.0);
    check!("down first moves over a slide zoomed in", press(Key::Down), (true, 3));
    check!("which it did", ui.scroll.vadjustment().value() > 1.0, true);
    let a = ui.scroll.vadjustment();
    a.set_value(a.upper());
    check!("and turns at its end", press(Key::Down), (true, 4));
    ui.set_fit(slides::Fit::Page);

    ui.choose_tool("text");
    ui.new_box(200.0, ui.desk.frame().unwrap().1 as f64 + 60.0);
    ui.focus.borrow().clone().unwrap().view.grab_focus();
    check!("while typing they move the cursor", [press(Key::Right), press(Key::Down)], [(false, 4), (false, 4)]);
    ui.scroll.grab_focus();
    ui.step_history(true);
    true
}

/// Long documents used to be cut into pages. Those are still one document.
fn old_documents(ui: &Rc<Ui>, whole: &str) -> bool {
    let d = stored(ui, whole);
    let all: Vec<_> = d.items.iter().filter(|i| !i.outline).collect();
    let part = |from: usize, to: usize| Doc {
        title: format!("Old, {}–{to}", from + 1),
        items: all[from..to].iter().map(|i| Item { y: i.y - all[from].y + 120.0, ..(*i).clone() }).collect(),
        ..Default::default()
    };
    let section = ui.section.borrow().clone();
    let ids = ui.store.borrow_mut().add_pages(&section, &[part(0, 12), part(12, 24), part(24, 30)]).unwrap();
    ui.load_pages();
    ui.open_page(&ids[0]);
    let at = |ui: &Ui| (ui.slide_number(), open_id(ui) == ids[0]);
    ui.go_to_slide(12);
    until(|| ui.slides.ahead.borrow().iter().any(|a| a.0 != ids[0]));
    check!("the next page is read ahead", ui.slides.ahead.borrow().len(), 1);
    until(|| ui.slides.ahead_pics.borrow().iter().all(|s| ui.textures.borrow().contains_key(s)));
    ui.slide_action("next");
    check!("paging crosses into the next page", at(ui), (13, false));
    let now = ui.pics.borrow()[0].widget.upgrade().unwrap().paintable().is_some();
    check!("without waiting for its picture", now, true);
    check!("which is chosen in the list", row::<PageRow>(ui.pages_sel.selected_item()).unwrap().id, open_id(ui));
    ui.slide_action("previous");
    check!("and back to its last slide", at(ui), (12, true));

    // From another computer: pictures are downloaded as one gets there.
    let mut far = d.clone();
    far.ink.clear();
    for (k, i) in far.items.iter_mut().filter(|i| !i.outline).enumerate() {
        if let Some(Body::Opaque(View::Image { src, .. })) = i.units.first_mut().map(|u| &mut u.body) {
            *src = format!("https://example.invalid/{k}");
        }
    }
    let id = ui.store.borrow_mut().add_pages(&section, &[far]).unwrap().remove(0);
    ui.open_page(&id);
    run_for(20);
    let asked = || -> Vec<usize> {
        ui.asked.borrow().iter().map(|s| s.rsplit('/').next().unwrap().parse::<usize>().unwrap() + 1).collect()
    };
    check!("the first slides are downloaded, in order", asked(), [1, 2, 3, 4, 5, 6, 7]);
    ui.go_to_slide(20);
    run_for(20);
    check!("the one in view first, and not those skipped", asked(), [20, 21, 22, 19, 23, 24, 25, 26]);
    for id in ids.iter().chain([&id]) {
        ui.delete_page(id);
    }
    ui.open_page(whole);
    true
}

fn slides(ui: &Rc<Ui>) -> bool {
    let first = open_id(ui);
    let at = |ui: &Ui| (ui.slide_number(), open_id(ui) == first);
    let level = ui.desk.level();
    ui.switch_slides(true);
    check!("a PDF is shown one slide at a time", (ui.in_slides(), at(ui)), (true, (1, true)));
    check!(
        "the desk shows just the slide",
        ui.desk.frame().map(|f| (f.0, f.1, f.2, f.3)),
        Some((48.0, 120.0, 800.0, 450.0))
    );
    check!(
        "the whole document is one page",
        ui.parts().iter().map(|p| (p.first, p.last)).collect::<Vec<_>>(),
        [(1, 30)]
    );
    lay_out(ui);
    ui.fit_slide();
    let (w, h) = (ui.scroll.width() as f32, ui.scroll.height() as f32);
    let z = ui.desk.level();
    check!(
        "a slide fits the window",
        (800.0 * z <= w && 450.0 * z <= h, 800.0 * z > w - 3.0 || 450.0 * z > h - 3.0),
        (true, true)
    );

    ui.slide_action("next");
    check!("paging goes to the next slide", (at(ui), ui.desk.frame().unwrap().1), ((2, true), 594.0));
    write(ui, 700.0);
    // Past the edge of the slide, where nobody could see it
    write(ui, 5000.0);
    let low = ui.ink().unwrap().strokes().last().unwrap().bounds().3 as f32 * opennote_core::ink::PX;
    check!("the pen stays on the slide", low <= 594.0 + 450.5, true);
    ui.step_history(true);
    until(|| !ui.unsaved());
    let y = stored(ui, &first).ink.last().unwrap().bounds().1 as f32 * opennote_core::ink::PX;
    check!("ink is stored at its place on the page", (y - 700.0).abs() < 1.0, true);
    ui.go_to_slide(9);
    ui.step_history(true);
    check!("undo shows the slide it changes", (at(ui).0, stored(ui, &first).ink.len()), (2, 4));
    ui.step_history(false);
    check!("redo as well", ui.ink().unwrap().strokes().len(), 4);

    let n = ui.ink().unwrap().strokes().len();
    ui.choose_tool("space");
    ui.ink_begin(&ui.ink().unwrap(), false, 100.0, 700.0, 0.5);
    check!("insert space cannot pull slides apart", (ui.ink().unwrap().busy(), n), (false, 4));

    // Typing on a slide
    ui.choose_tool("text");
    ui.new_box(200.0, 650.0);
    ui.focus.borrow().clone().unwrap().buffer().insert_at_cursor("typed remark");
    until(|| ui.focus.borrow().as_ref().is_some_and(|o| o.view.has_css_class("on-picture")));
    check!("text on a slide is dark", ui.focus.borrow().as_ref().unwrap().view.has_css_class("on-picture"), true);
    ui.go_to_slide(4);
    check!("the cursor does not stay behind", ui.focus.borrow().is_none(), true);
    ui.insert_block(Body::Table(Table::blank(2, 2)));
    let y = ui.focus.borrow().clone().and_then(|o| ui.outer(&o).or(Some(o))).map(|o| o.place().1);
    check!("a table goes on the slide in view", y, Some(ui.desk.frame().unwrap().1 + 40.0));
    ui.step_history(true);

    // Only slides nearby take memory, wherever one goes
    ui.go_to_slide(20);
    until(|| ui.pictures_ready());
    let loaded: Vec<_> = (0..30)
        .filter(|k| ui.pics.borrow()[*k].widget.upgrade().unwrap().paintable().is_some())
        .map(|k| k + 1)
        .collect();
    check!("the slides around this one are ready", loaded, [19, 20, 21, 22]);
    check!("others are not kept", ui.textures.borrow().len() <= 10, true);
    ui.slide_action("next");
    let now = ui.pics.borrow()[20].widget.upgrade().unwrap().paintable().is_some();
    check!("so the next one is there at once", (at(ui), now), ((21, true), true));
    ui.slide_action("last");
    check!("the last slide", (at(ui), ui.turn(true, false)), ((30, true), false));
    ui.go_to_slide(12);
    ui.open_page("p1");
    check!(
        "other pages are normal",
        (ui.in_slides(), ui.desk.frame().is_none(), ui.desk.level()),
        (false, true, level)
    );
    ui.open_page(&first);
    check!("a document opens where it was left", at(ui), (12, true));
    if !slide_keys(ui) || !old_documents(ui, &first) {
        return false;
    }

    // Wheel and touchpad
    ui.go_to_slide(2);
    ui.pull(1.0, false);
    check!("the wheel turns at the edge", at(ui).0, 3);
    ui.pull(-30.0, true);
    check!("a small movement does not", at(ui).0, 3);
    ui.slides_rest();
    ui.pull(-60.0, true);
    ui.pull(-60.0, true);
    check!("one long movement turns one slide", at(ui).0, 2);
    ui.zoom_to(3.0);
    lay_out(ui);
    ui.pull(1.0, false);
    check!("a slide zoomed in scrolls first", (at(ui).0, ui.slides.fit.get()), (2, slides::Fit::Free));
    ui.set_fit(slides::Fit::Page);

    // Finding
    ui.open_find(false);
    ui.finder.entry.set_text("slide 2");
    until(|| ui.finder.count.text() == "1 of 11");
    check!("words are found in the whole document", (ui.finder.count.text().as_str(), at(ui).0), ("1 of 11", 2));
    ui.find_step(true);
    check!("and so is the next one", at(ui), (20, true));
    ui.finder.entry.set_text("typed remark");
    until(|| at(ui).0 == 2);
    check!("typed text is found too", (at(ui).0, ui.finder.count.text().as_str()), (2, "1 of 1"));
    ui.close_find();

    ui.slide_action("overview");
    until(|| ui.thumbs_ready() > 0);
    check!("the overview draws small pictures", (ui.overview.is_visible(), ui.thumbs_ready() > 0), (true, true));
    ui.close_overview();

    // Elsewhere it is a printout with writing on it
    ui.go_to_slide(3);
    ui.switch_slides(false);
    check!("slides can be turned off", (ui.in_slides(), ui.desk.frame().is_none()), (false, true));
    let html = opennote_core::html::render_page(&stored(ui, &first));
    check!("other clients get every slide", html.matches("<img").count(), 30);
    ui.open_page("p1");
    ui.open_page(&first);
    check!("and stay off", ui.in_slides(), false);
    ui.switch_slides(true);
    check!("until turned on again", ui.in_slides(), true);
    ui.hide("page-bar", true);
    ui.slide_action("next");
    check!("the page bar can be hidden", ui.slides.bar.get_visible(), false);
    ui.hide("page-bar", false);
    check!("and brought back", ui.slides.bar.get_visible(), true);
    let z = ui.desk.level();
    ui.set_size("zoom", 200);
    check!("the start zoom leaves slides fitted", (ui.desk.level(), ui.slides.fit.get()), (z, slides::Fit::Page));
    ui.set_size("zoom", 100);
    true
}

/// Take over what is waiting to be sent, as if a server passed it on.
fn pass_on(from: &mut Store, to: &mut Store, rev: &mut u64) -> opennote_core::store::Touched {
    let v: Vec<_> = from.outgoing(9999, 1 << 30).unwrap().into_iter().map(|c| c.0).collect();
    let v: Vec<_> = v
        .into_iter()
        .map(|r| {
            *rev += 1;
            opennote_core::records::Record { rev: *rev, ..r }
        })
        .collect();
    from.received(&v, None).unwrap();
    to.received(&v, None).unwrap()
}

/// Notebooks of our own, and another device that writes in them.
fn own_notebooks(ui: &Rc<Ui>) -> bool {
    ui.search.set_text("");
    check!("a notebook needs a name", ui.make_own(NodeKind::Notebook, "", "  "), false);
    ui.make_own(NodeKind::Notebook, "", "My notes / 100%");
    let book = ui.notebook.borrow().clone();
    let first = ui.section.borrow().clone();
    check!("it opens with a section", (is_own(&book), sections(ui)), (true, vec!["Notes".to_string()]));
    let badge = |ui: &Ui| {
        let b = &ui.book_place;
        let icon = |w: Option<gtk::Widget>| b.get_visible() && w.unwrap().get_visible();
        (icon(b.first_child()), icon(b.last_child()), ui.books.tooltip_text().unwrap().to_string())
    };
    check!("without a server it is here only", badge(ui), (false, true, "OpenNote, only local".to_string()));
    let theirs = ui.store.borrow().nodes().unwrap().into_iter().find(|n| n.name == "Home").unwrap().id;
    ui.choose_notebook(&theirs);
    check!("or in OneNote", badge(ui), (true, false, "Only on OneNote".to_string()));
    ui.choose_notebook(&book);
    let heads = |m: gio::MenuModel| {
        (0..m.n_items()).filter_map(|i| m.item_attribute_value(i, "label", None)?.get::<String>()).collect::<Vec<_>>()
    };
    let here = "In OpenNote, on this computer only";
    check!("the list says so too", heads(ui.books.menu_model().unwrap()), [here, "In OneNote"]);
    std::fs::write(ui.config.join("server"), "https://notes.example.org").unwrap();
    ui.load_tree();
    check!("with a server there is no sign", badge(ui), (false, false, "Synced with OpenNote".to_string()));
    check!("notebooks are listed by place", heads(ui.books.menu_model().unwrap()), ["In OpenNote", "In OneNote"]);
    check!("also to copy a page to", heads(ui.section_choice("win.copy-page").upcast()), ["In OpenNote", "In OneNote"]);
    std::fs::remove_file(ui.config.join("server")).unwrap();
    ui.load_tree();
    ui.pointed.take();
    ui.make_node(NodeKind::Section, "What? More: this");
    check!("sections go into it, by any name", sections(ui), ["Notes", "What? More: this"]);
    ui.node_action("up");
    *ui.pointed.borrow_mut() = ui.section.borrow().clone();
    ui.node_action("up");
    check!("and can be moved", sections(ui), ["What? More: this", "Notes"]);
    ui.open_section(&first);
    ui.new_page();
    let id = open_id(ui);
    check!("a page of our own takes handwriting", (is_own(&id), ui.may_ink()), (true, true));
    write(ui, 200.0);
    let t = Instant::now();
    until(|| !ui.unsaved());
    check!("which is saved at once", (stored(ui, &id).ink.len(), t.elapsed().as_millis() < 300), (1, true));

    // The same notebook on another device.
    let mut other = Store::open(&ui.dir.join("other.db")).unwrap();
    let mut rev = 0;
    pass_on(&mut ui.store.borrow_mut(), &mut other, &mut rev);
    let there = |other: &mut Store, f: &dyn Fn(&mut Doc)| {
        let was = other.page(&id).unwrap().unwrap();
        let mut d = was.clone();
        f(&mut d);
        other.save_local(&id, &was, &d).unwrap();
    };
    let far = Stroke { id: "far".into(), ..stored(ui, &id).ink[0].clone() };
    there(&mut other, &|d| d.ink.push(far.clone()));
    pass_on(&mut other, &mut ui.store.borrow_mut(), &mut rev);
    let layer = ui.ink().unwrap();
    ui.event(Event::Page(id.clone()));
    until(|| layer.strokes().len() == 2);
    check!("a stroke from elsewhere appears", (layer.strokes().len(), ui.ink().as_ref() == Some(&layer)), (2, true));
    ui.step_history(true);
    let ids: Vec<_> = layer.strokes().into_iter().map(|s| s.id).collect();
    check!("undo takes back only what was written here", ids, ["far"]);
    ui.step_history(false);
    check!("and redo brings it back", layer.strokes().len(), 2);
    ui.save();
    check!("nothing is stored twice", stored(ui, &id).ink.len(), 2);

    // Text, while this page is written on.
    pass_on(&mut ui.store.borrow_mut(), &mut other, &mut rev);
    there(&mut other, &|d| {
        d.title = "From afar".into();
        d.ink.retain(|s| s.id != "far");
    });
    pass_on(&mut other, &mut ui.store.borrow_mut(), &mut rev);
    write(ui, 300.0);
    ui.event(Event::Page(id.clone()));
    until(|| ui.page.borrow().as_ref().is_some_and(|p| p.title.text() == "From afar"));
    let shown = ui.ink().unwrap().strokes().len();
    check!("both sides end up on the page", (shown, stored(ui, &id).title.as_str()), (2, "From afar"));

    // Results from both places say which is which.
    let found = |ui: &Ui| {
        (0..ui.pages.n_items())
            .filter_map(|i| row::<PageRow>(ui.pages.item(i)))
            .map(|r| (r.id, r.place))
            .collect::<HashMap<_, _>>()
    };
    ui.open_page("p1");
    ui.open_page(&id);
    ui.set_scope("section");
    ui.search.set_text("recent:");
    ui.search_now();
    until(|| found(ui).get("p1") == Some(&Some(own::Home::OneNote)));
    check!(
        "pages in mixed lists say where they are",
        (found(ui)["p1"], found(ui)[&id]),
        (Some(own::Home::OneNote), Some(own::Home::Local))
    );
    ui.set_scope("all");
    ui.search.set_text("");
    ui.search_now();
    until(|| found(ui).values().all(|p| p.is_none()));
    check!("those of one section do not", found(ui).values().all(|p| p.is_none()), true);

    // Pages can be arranged, and copied from and to OneNote.
    ui.new_page();
    let second = open_id(ui);
    ui.arrange_page(&second, "up");
    let listed = |ui: &Ui| {
        (0..ui.pages.n_items()).filter_map(|i| row::<PageRow>(ui.pages.item(i))).map(|r| r.id).collect::<Vec<_>>()
    };
    check!("a page moves up", listed(ui), [second.clone(), id.clone()]);
    *ui.pointed.borrow_mut() = "p1".into();
    ui.move_to(&first);
    check!("pages are not moved out of OneNote", listed(ui).len(), 2);
    ui.copy_to(&first);
    check!("but copied", listed(ui).len(), 3);

    // Removed on another device: while it is open, and while it is written on.
    pass_on(&mut ui.store.borrow_mut(), &mut other, &mut rev);
    ui.open_page(&id);
    ui.shown.look.set_text("Heading 1");
    write(ui, 400.0);
    other.delete_page(&id).unwrap();
    pass_on(&mut other, &mut ui.store.borrow_mut(), &mut rev);
    ui.event(Event::Tree);
    until(|| !ui.unsaved());
    check!("a page that is written on stays", (open_id(ui) == id, stored(ui, &id).ink.len()), (true, 3));
    pass_on(&mut ui.store.borrow_mut(), &mut other, &mut rev);
    other.delete_page(&id).unwrap();
    pass_on(&mut other, &mut ui.store.borrow_mut(), &mut rev);
    ui.event(Event::Tree);
    check!("another one is closed", open_id(ui), "");
    // The boxes for font, size and style are never blank, nor from that page.
    let boxes = |ui: &Ui| ui.shown.texts();
    check!("without a page the tools show how a new one starts", boxes(ui), ["Calibri", "11", "Normal"]);
    ui.prefs.set("font", "Georgia");
    ui.show_format_now();
    check!("also in a font of your choice", boxes(ui), ["Georgia", "11", "Normal"]);
    ui.prefs.set("font", "");
    let fresh = format::Shown::new();
    check!("and so they do from the start", fresh.texts(), ["Calibri", "11", "Normal"]);
    ui.delete_node(&book);
    let left = ui.store.borrow().nodes().unwrap().into_iter().filter(|n| is_own(&n.id)).count();
    check!("a notebook is deleted with its sections", (left, *ui.section.borrow() == first), (0, false));
    true
}

fn shows_replaced_pages(ui: &Rc<Ui>) -> bool {
    ui.search.set_text("");
    // The service lists it like any other page. Earlier checks left it out.
    let home = "s1".to_string();
    {
        let mut s = ui.store.borrow_mut();
        let mut v = s.pages(&home).unwrap();
        v.push(opennote_core::store::PageMeta {
            id: "old3".into(),
            title: "Snow log (replaced)".into(),
            modified: "1".into(),
            ..Default::default()
        });
        s.set_pages(&home, "", &v).unwrap();
        let ink = opennote_core::ink::render(&opennote_core::demo::scribble(1, 0));
        let html =
            "<html><head><title>Snow log</title></head><body><div id=\"d\"><p id=\"p\">Snow</p></div></body></html>";
        s.set_base("old3", &format!("{html}{}{ink}", opennote_core::ink::MARK), "1").unwrap();
    }
    ui.go_to_page(&ui.store.borrow().pages(&home).unwrap()[0].id);
    let rows = || (0..ui.pages.n_items()).filter_map(|i| lists::row::<PageRow>(ui.pages.item(i))).collect::<Vec<_>>();
    let old = || rows().into_iter().filter(|r| r.until.is_some()).map(|r| r.id).collect::<Vec<_>>();
    let all = rows().len();
    check!("replaced pages are hidden", old().len(), 0);
    ui.replaced_dialog();
    ui.set_replaced(false, true);
    check!("until they are asked for", (old(), rows().len()), (vec!["old3".to_string()], all + 1));
    let a = gtk::Label::new(None);
    replaced::show_as(&a, rows().last().unwrap().until);
    check!(
        "they are grey, and say when they go",
        (a.has_css_class("replaced"), a.tooltip_text().is_some()),
        (true, true)
    );
    replaced::show_as(&a, None);
    check!("which does not stick to a row", (a.has_css_class("replaced"), a.tooltip_text().is_some()), (false, false));
    ui.open_page("old3");
    let strokes = stored(ui, "old3").ink.len();
    check!("one can be read, not written on", (ui.past_bar.is_visible(), ui.may_ink()), (true, false));
    ui.restore("old3");
    let new = open_id(ui);
    check!("restoring makes a new page", (new != "old3", stored(ui, &new).ink.len()), (true, strokes));
    check!("that can be written on", (ui.past_bar.is_visible(), ui.may_ink()), (false, true));
    ui.delete_page(&new);
    ui.set_replaced(false, false);
    check!("and they can be hidden again", (old().len(), rows().len()), (0, all));
    true
}

/// Last, because all else goes.
fn signs_out(ui: &Rc<Ui>) -> bool {
    // First a backup, which the notes can come back from.
    ui.backups_dialog();
    ui.back_up(true);
    until(|| ui.status.text() == "Backup made");
    let made = opennote_core::backup::list(&ui.backup_folder());
    check!("a backup is made", (made.len(), ui.backup_folder().starts_with(&ui.dir)), (1, true));
    ui.restore_backup("2000-01-01T000000Z", |_| ());
    until(|| ui.win.child().unwrap().is_sensitive());
    check!("one that is not there changes nothing", ui.dir.join("restore").exists(), false);
    std::thread::sleep(Duration::from_millis(1100)); // names have seconds
    ui.restore_backup(&made[0].name, |ui| ui.say("ready"));
    until(|| ui.status.text() == "ready");
    let ready = ui.dir.join("restore/notes.db").exists();
    check!("a backup is made ready for the next start", (ready, open_id(ui)), (true, String::new()));
    check!("and how it was before is kept too", opennote_core::backup::list(&ui.backup_folder()).len(), 2);

    ui.choose_notebook(&ui.store.borrow().nodes().unwrap().iter().find(|n| n.kind == NodeKind::Notebook).unwrap().id);
    ui.new_page();
    write(ui, 300.0);
    ui.save();
    ui.sign_out();
    until(|| ui.store.borrow().nodes().unwrap().is_empty());
    until(|| ui.win.child().unwrap().is_sensitive());
    check!("signing out closes the page", (open_id(ui), ui.tree.n_items()), (String::new(), 0));
    let kept = ui.store.borrow().search("deleted:", "", 99).unwrap();
    let unsent = |h: &Hit| ui.store.borrow().past(&h.id).unwrap().unwrap().unsent;
    let kept = kept.into_iter().filter(unsent).filter(|h| stored(ui, &h.id).ink.len() == 1).count();
    check!("but keeps a page that was not sent", kept, 1);
    true
}
