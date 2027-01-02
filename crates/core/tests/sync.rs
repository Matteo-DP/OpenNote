//! End-to-end sync against an in-process imitation of the OneNote endpoints.
use opennote_core::{
    auth::Tokens,
    doc::*,
    ink::{self, Stroke},
    store::{NodeKind, OWN, is_own},
    sync::*,
};
use opennote_testkit::{fixture::*, onenote::*};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

#[test]
fn edits_reach_the_server_as_small_patches() {
    let mut r = rig("edit", BODY);
    let prev = r.doc("p");
    let mut d = prev.clone();
    d.title = "New & title".into();
    d.items[0].units[1].body = line("TWO");
    d.items[0].units.insert(2, Unit { id: "new:1".into(), body: line("three") });
    assert!(r.w.store.save_local("p", &prev, &d).unwrap());
    r.sync();
    assert_eq!(r.server_texts("p"), ["one", "TWO", "three"]);
    assert_eq!(r.texts("p"), ["one", "TWO", "three"]);
    assert_eq!(r.doc("p").title, "New & title");
    assert_eq!(r.w.store.pending_count().unwrap(), 0);
    let s = r.srv.lock().unwrap();
    assert_eq!(s.patches.len(), 1);
    // The title, and the changed paragraph together with the one after it.
    assert_eq!(s.patches[0].as_array().unwrap().len(), 2);
    assert!(s.pages["p"].0.contains("<table id=\"t\"><tr><td>x</td></tr></table>"));
}

#[test]
fn concurrent_edits_are_merged_or_kept() {
    let mut r = rig("merge", BODY);
    let prev = r.doc("p");
    let mut d = prev.clone();
    d.items[0].units[1].body = line("mine");
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.server_edit(">one<", ">ONE<");
    r.sync();
    assert_eq!(r.texts("p"), ["ONE", "mine"]);

    let prev = r.doc("p");
    let mut d = prev.clone();
    d.items[0].units[0].body = line("local one");
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.server_edit(">ONE<", ">remote one<");
    r.sync();
    assert_eq!(r.texts("p"), ["remote one", "local one", "mine"]);
}

#[test]
fn server_change_under_an_open_editor_is_not_reverted() {
    let mut r = rig("open", BODY);
    let prev = r.doc("p"); // the editor loaded this
    r.server_edit(">one<", ">ONE<");
    r.w.refresh().unwrap(); // downloaded while the editor holds old text
    // Second download only happens when the list is re-read; force it.
    let h = r.srv.lock().unwrap().pages["p"].0.clone();
    r.w.store.set_base("p", &h, "2").unwrap();
    let mut d = prev.clone();
    d.items[0].units[1].body = line("typed");
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.sync();
    assert_eq!(r.server_texts("p"), ["ONE", "typed"]);
}

#[test]
fn typing_while_a_send_is_in_flight() {
    let mut r = rig("flight", BODY);
    let prev = r.doc("p");
    let mut d = prev.clone();
    d.items[0].units.push(Unit { id: "new:1".into(), body: line("hel") });
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.w.push_all().unwrap(); // sent, not confirmed
    let mut e = d.clone();
    e.items[0].units[3].body = line("hello");
    r.w.store.save_local("p", &d, &e).unwrap();
    r.server_edit(">one<", ">ONE<");
    r.w.push_all().unwrap(); // confirmed, ids rewritten
    // The editor still uses its original ids.
    let mut f = e.clone();
    f.items[0].units[3].body = line("hello!");
    r.w.store.save_local("p", &e, &f).unwrap();
    r.sync();
    assert_eq!(r.server_texts("p"), ["ONE", "two", "hello!"]);
    assert_eq!(r.texts("p"), ["ONE", "two", "hello!"]);
}

#[test]
fn create_edit_delete_page() {
    let mut r = rig("create", BODY);
    let id = r.w.store.create_page("s", "Fresh").unwrap();
    let prev = r.doc(&id);
    let mut d = prev.clone();
    d.items[0].units[0].body = line("first");
    r.w.store.save_local(&id, &prev, &d).unwrap();
    r.sync();
    assert!(r.w.store.page(&id).unwrap().is_none());
    assert!(!r.w.store.save_local(&id, &prev, &d).unwrap());
    assert_eq!(r.server_texts("made1"), ["first"]);
    assert_eq!(r.w.store.search("fres", "", 9).unwrap()[0].id, "made1");
    // The editor carries on with the ids it had.
    let mut e = d.clone();
    e.items[0].units[0].body = line("first!");
    assert!(r.w.store.save_local("made1", &d, &e).unwrap());
    r.sync();
    assert_eq!(r.server_texts("made1"), ["first!"]);
    r.w.store.delete_page("made1").unwrap();
    r.sync();
    assert_eq!(r.srv.lock().unwrap().pages.len(), 1);
}

#[test]
fn failures_keep_the_edit_and_do_not_hammer() {
    let mut r = rig("fail", BODY);
    let prev = r.doc("p");
    let mut d = prev.clone();
    d.items[0].units[0].body = line("kept");
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.fault(On::Anything, Fault::Status(400));
    r.w.push_all().unwrap();
    let n = r.srv.lock().unwrap().requests;
    r.w.push_all().unwrap();
    assert_eq!(r.srv.lock().unwrap().requests, n, "deferred after a rejection");
    assert_eq!(r.texts("p"), ["kept", "two"]);
    // Rate limited: requests stop until the pause is over.
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.fault(On::Anything, Fault::Status(429));
    assert!(r.w.push_all().is_err());
    let n = r.srv.lock().unwrap().requests;
    assert!(r.w.push_all().is_err());
    assert_eq!(r.srv.lock().unwrap().requests, n);
    assert_eq!(r.w.store.pending_count().unwrap(), 1);
}

#[test]
fn existing_handwriting_is_read() {
    let mut r = rig("inkread", BODY);
    r.srv.lock().unwrap().ink.insert("p".into(), ink::render(&[stroke(1), stroke(900)]));
    r.server_edit(">one<", ">ONE<");
    let h = r.w.client.content(opennote_core::graph::Priority::Interactive, "p").unwrap();
    r.w.store.set_base("p", &h, "2").unwrap();
    assert_eq!(r.doc("p").ink, [stroke(1), stroke(900)]);
    assert_eq!(r.texts("p"), ["ONE", "two"]);
    // A page made elsewhere is never rewritten.
    assert!(!r.w.store.can_ink("p").unwrap());
    r.draw("p", |i| i.clear());
    r.sync();
    assert_eq!((r.server_ink("p"), r.server_ids()), (2, vec!["p".to_string()]));
    // Copying keeps the ink and leaves the original.
    let c = r.w.store.copy_page("p", None, |_| None).unwrap().unwrap();
    assert!(r.w.store.can_ink(&c).unwrap());
}

#[test]
fn handwriting_is_written_edited_and_erased() {
    let mut r = rig("inkwrite", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    assert_eq!(r.server_ink("made1"), 1);
    r.draw("made1", |i| i.push(stroke(2000)));
    r.sync();
    assert_eq!(r.server_ids(), ["made2", "p"], "old version removed after verification");
    assert_eq!(r.server_ink("made2"), 2);
    r.draw("made2", |i| drop(i.remove(0)));
    r.sync();
    assert_eq!(r.doc("made3").ink, [stroke(2000)]);
    assert_eq!(r.server_ids(), ["made3", "p"]);
    assert_eq!(r.w.store.pending_count().unwrap(), 0);
}

#[test]
fn lost_ink_never_deletes_the_old_page_or_the_local_copy() {
    let mut r = rig("inklost", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r.fault(On::NewPage, Fault::NoInk);
    r.draw("made1", |i| i.push(stroke(2000)));
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "p"]);
    assert_eq!(r.server_ink("made1"), 1);
    assert_eq!(r.doc("made2").ink.len(), 2);
}

#[test]
fn a_page_changed_elsewhere_is_kept() {
    let mut r = rig("inkboth", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r.srv.lock().unwrap().pages.get_mut("made1").unwrap().1 += 1;
    r.draw("made1", |i| i.push(stroke(2000)));
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "p"]);
    assert_eq!(r.doc("made2").title, "Lecture (OpenNote)");
}

/// The old version may change after the new one was made from it.
#[test]
fn an_edit_during_a_replacement_is_kept() {
    let edit = |r: &Rig, id: &str| {
        let mut s = r.srv.lock().unwrap();
        let p = s.pages.get_mut(id).unwrap();
        *p = (p.0.replace("</title>", " edited</title>"), p.1 + 1);
    };
    let mut r = rig("inklate", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r.draw("made1", |i| i.push(stroke(2000)));
    r.w.push_all().unwrap();
    assert_eq!(r.server_ids(), ["made1", "made2", "p"], "made, not verified yet");
    // The listing hides the old version, so it has to be listed again.
    r.fetch_again();
    edit(&r, "made1");
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "p"]);
    assert_eq!((r.doc("made1").title.as_str(), r.doc("made1").ink.len()), ("Lecture edited", 1));
    assert_eq!(r.doc("made2").ink.len(), 2);
    assert_eq!(r.w.store.pages("s").unwrap().len(), 3, "both are shown");
    assert_eq!(r.w.store.pending_count().unwrap(), 0);

    // A page that moves is replaced in the same way.
    let moved = r.w.store.move_page("made2", "s2").unwrap().unwrap();
    r.w.push_all().unwrap();
    assert!(r.w.store.page(&moved).unwrap().is_none(), "it has its real id");
    edit(&r, "made2");
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "made3", "p"]);
    assert!(r.w.store.pages("s").unwrap().iter().any(|p| p.id == "made2"), "shown again");

    // Deleted already, such as just before a crash: nothing to keep.
    r.draw("made3", |i| i.push(stroke(4000)));
    r.w.push_all().unwrap();
    r.srv.lock().unwrap().pages.remove("made3");
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "made4", "p"]);
    assert_eq!(r.w.store.pending_count().unwrap(), 0);
}

/// Such an edit is not part of what was verified, so it is not ours.
#[test]
fn an_edit_during_verification_is_kept() {
    let mut r = rig("inkverify", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.w.push_all().unwrap();
    r.fault_once(On::Read("made1".into()), Fault::EditedAfter);
    r.sync();
    assert!(r.srv.lock().unwrap().faults.is_empty());
    r.draw("made1", |i| i.push(stroke(2000)));
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "made2", "p"]);
    assert!(r.srv.lock().unwrap().pages["made1"].0.contains("Lecture edited"));
    assert_eq!(r.doc("made2").title, "Lecture (OpenNote)");
}

#[test]
fn nested_section_groups_are_found() {
    let r = rig("groups", BODY);
    let v = r.w.store.nodes().unwrap();
    let ids: Vec<_> = v.iter().map(|n| (n.id.as_str(), n.parent.as_str())).collect();
    assert_eq!(ids, [("n", ""), ("g", "n"), ("s", "g"), ("g2", "g"), ("s2", "g2")]);
}

#[test]
fn long_page_lists_arrive_in_parts() {
    let r = rig("paging", BODY);
    let p = r.srv.lock().unwrap().pages["p"].clone();
    r.srv.lock().unwrap().pages.extend([("q".to_string(), p.clone()), ("r".to_string(), p)]);
    r.srv.lock().unwrap().paged = true;
    assert_eq!(r.w.client.pages(opennote_core::graph::Priority::Interactive, "s").unwrap().len(), 3);
}

#[test]
fn an_expired_token_is_renewed_and_a_revoked_one_signs_out() {
    let mut r = rig("token", BODY);
    let before = r.srv.lock().unwrap().tokens;
    r.fault_once(On::Anything, Fault::Status(401));
    r.w.refresh().unwrap();
    assert_eq!(r.srv.lock().unwrap().tokens, before + 1);
    r.fault(On::SignIn, Fault::Status(400));
    r.w.client.forget_access();
    assert!(matches!(r.w.refresh(), Err(opennote_core::Error::SignedOut)));
    assert!(!r.dir.join("token").exists());
}

#[test]
fn signing_out_removes_the_sign_in_and_all_notes() {
    let mut r = rig("signout", BODY);
    let cache = r.dir.join("cache");
    std::fs::create_dir(&cache).unwrap();
    std::fs::write(cache.join("x"), "picture").unwrap();
    sign_out(&Tokens::file_only(r.dir.to_path_buf()), &cache, &mut r.w.store, None).unwrap();
    assert!(!r.dir.join("token").exists() && !cache.join("x").exists());
    assert!(r.w.store.page("p").unwrap().is_none() && r.w.store.nodes().unwrap().is_empty());
}

#[test]
fn signing_out_keeps_what_was_not_sent() {
    let mut r = rig("signout-unsent", BODY);
    let cache = r.dir.join("cache");
    let tokens = Tokens::file_only(r.dir.to_path_buf());
    r.srv.lock().unwrap().files.insert("p-x".into(), "PICTURE".into());
    let img = format!("<p id=\"b\">two</p><img id=\"i\" src=\"{}/v1.0/me/onenote/resources/p-x/$value\" />", r.url);
    r.server_edit("<p id=\"b\">two</p>", &img);
    r.fetch_again();
    // One page that the service has in an older state, one it never saw, and
    // one that waits to be deleted.
    r.draw("p", |i| i.push(stroke(7)));
    let new = r.w.store.create_page("s", "New").unwrap();
    r.draw(&new, |i| i.push(stroke(8)));
    let gone = r.w.store.create_page("s", "Gone").unwrap();
    r.draw(&gone, |i| i.push(stroke(9)));
    r.w.store.delete_page(&gone).unwrap();

    // When they cannot be kept, nothing is removed.
    let files = r.dir.join("files");
    let _ = std::fs::remove_dir_all(&files);
    std::fs::write(&files, "in the way").unwrap();
    let client = r.w.client.clone();
    assert!(sign_out(&tokens, &cache, &mut r.w.store, Some(&client)).is_err());
    assert!(r.dir.join("token").exists() && r.doc("p").ink.len() == 1 && r.doc(&new).ink.len() == 1);
    assert_eq!(r.w.store.search("deleted:", "", 9).unwrap().len(), 1, "only the one deleted before");
    std::fs::remove_file(&files).unwrap();

    assert_eq!(sign_out(&tokens, &cache, &mut r.w.store, Some(&client)).unwrap(), 2);
    assert!(!r.dir.join("token").exists() && r.w.store.page("p").unwrap().is_none());
    let kept = r.w.store.search("deleted:", "", 9).unwrap();
    assert_eq!(kept.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), ["New", "T"]);
    assert!(r.w.store.past(&kept[1].id).unwrap().unwrap().unsent);
    let d = r.doc(&kept[1].id);
    assert_eq!(std::fs::read(r.w.store.local_file(d.attachments()[0]).unwrap()).unwrap(), b"PICTURE");

    // After signing in again they go back to their section.
    std::fs::write(r.dir.join("token"), "refresh").unwrap();
    r.w.refresh().unwrap();
    let back = r.w.store.revive(&kept[0].id, "elsewhere").unwrap().unwrap();
    assert_eq!((r.w.store.section_of(&back).unwrap().as_deref(), r.doc(&back).ink.len()), (Some("s"), 1));
    r.sync();
    assert_eq!(r.w.store.search("deleted:", "", 9).unwrap().len(), 1);
}

#[test]
fn deleting_during_a_replacement_removes_both_versions() {
    let mut r = rig("inkdelete", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r.draw("made1", |i| i.push(stroke(2000)));
    r.w.push_all().unwrap(); // the new version exists, the old one still does
    assert_eq!(r.server_ids(), ["made1", "made2", "p"]);
    r.w.store.delete_page("made2").unwrap();
    r.sync();
    assert_eq!(r.server_ids(), ["p"]);
}

#[test]
fn a_page_moves_to_another_section() {
    let mut r = rig("move", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    assert!(r.w.store.move_page("p", "s2").unwrap().is_none(), "made in OneNote: only a copy");
    let new = r.w.store.move_page("made1", "s2").unwrap().unwrap();
    let titles = |r: &Rig, s: &str| r.w.store.pages(s).unwrap().into_iter().map(|p| p.title).collect::<Vec<_>>();
    assert_eq!((titles(&r, "s"), titles(&r, "s2")), (vec!["T".to_string()], vec!["Lecture".to_string()]));
    assert_eq!(r.server_ids(), ["made1", "p"], "nothing is deleted before the new page is complete");
    assert!(new.starts_with("local:"));
    r.sync();
    assert_eq!((r.server_ids(), r.server_ink("made2")), (vec!["made2".to_string(), "p".to_string()], 1));
    assert_eq!((titles(&r, "s"), titles(&r, "s2")), (vec!["T".to_string()], vec!["Lecture".to_string()]));

    // Changed elsewhere in the meantime: both stay.
    r.w.store.move_page("made2", "s").unwrap().unwrap();
    r.srv.lock().unwrap().pages.get_mut("made2").unwrap().1 += 1;
    r.sync();
    assert_eq!(r.server_ids(), ["made2", "made3", "p"]);

    // Not sent yet: it just moves.
    let id = r.w.store.create_page("s", "New").unwrap();
    assert_eq!(r.w.store.move_page(&id, "s2").unwrap(), Some(id));
    assert_eq!(titles(&r, "s2").len(), 2);
}

#[test]
fn a_deleted_page_keeps_its_pictures() {
    let mut r = rig("bin", BODY);
    r.srv.lock().unwrap().files.insert("p-x".into(), "PICTURE".into());
    let img = format!("<p id=\"b\">two</p><img id=\"i\" src=\"{}/v1.0/me/onenote/resources/p-x/$value\" />", r.url);
    r.server_edit("<p id=\"b\">two</p>", &img);
    r.fetch_again();
    r.w.store.delete_page("p").unwrap();
    r.sync();
    assert!(r.server_ids().is_empty());
    let gone = r.w.store.search("deleted:", "", 9).unwrap();
    let d = r.doc(&gone[0].id);
    let file = r.w.store.local_file(d.attachments()[0]).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"PICTURE");
    r.w.store.sweep_files(std::time::Duration::ZERO).unwrap();
    assert!(file.exists(), "the bin still needs it");
    let id = r.w.store.revive(&gone[0].id, "s").unwrap().unwrap();
    assert!(id.starts_with("local:"));
    r.sync();
    assert_eq!(r.server_ids(), ["made1"]);
    assert_eq!(r.srv.lock().unwrap().files["made1-0"], "PICTURE");
}

#[test]
fn a_version_is_kept_when_another_device_changes_a_page() {
    let mut r = rig("versions", BODY);
    r.server_edit("one", "changed");
    r.fetch_again();
    let v = r.w.store.search("versions:p", "", 9).unwrap();
    assert_eq!(v.len(), 1);
    assert!(r.doc(&v[0].id).plain().contains("one") && r.texts("p").contains(&"changed".to_string()));
}

#[test]
fn sections_and_notebooks_can_be_made() {
    let mut r = rig("make", BODY);
    let nodes = r.w.store.nodes().unwrap();
    let find = |id: &str| nodes.iter().find(|n| n.id == id);
    r.w.make(None, NodeKind::Notebook, "Physics").unwrap();
    r.w.make(find("n"), NodeKind::Section, "Optics").unwrap();
    r.w.make(find("g"), NodeKind::Group, "Old").unwrap();
    r.w.make(find("n"), NodeKind::Section, "What?").unwrap();
    let made = |p: &str, n: &str| (p.to_string(), n.to_string());
    let want = [
        made("notebooks", "Physics"),
        made("notebooks/n/sections", "Optics"),
        made("sectionGroups/g/sectionGroups", "Old"),
    ];
    assert_eq!(r.srv.lock().unwrap().nodes, want);
    let names: Vec<_> = r.w.store.nodes().unwrap().into_iter().map(|n| (n.name, n.parent)).collect();
    assert!(names.contains(&made("Optics", "n")) && !names.contains(&made("What?", "n")));
}

fn sample() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/sample.one")
}

#[test]
fn an_imported_notebook_is_made_on_the_server_with_its_pages() {
    let mut r = rig("import", BODY);
    // Somebody has a notebook of this name that was not listed yet.
    r.srv.lock().unwrap().nodes.push(("notebooks".into(), "sample".into()));
    let i = opennote_core::onenote::import(&mut r.w.store, "", &sample()).unwrap();
    let section = r.w.store.nodes().unwrap().into_iter().find(|n| n.parent == i.node.id).unwrap();
    assert!(r.w.store.pending().unwrap().is_empty(), "pages wait for their section");
    // A refresh of the lists knows nothing of these, and leaves them alone.
    r.w.refresh().unwrap();
    assert_eq!(r.w.store.pages(&section.id).unwrap().len(), 2);
    // Something new in a notebook that waits, waits too.
    r.w.make(Some(&i.node), NodeKind::Section, "More").unwrap();
    r.sync();
    let made = r.srv.lock().unwrap().nodes[1..].to_vec();
    let at = |p: &str, n: &str| (p.to_string(), n.to_string());
    let want = [
        at("notebooks", "sample (2)"),
        at("notebooks/node2/sections", "sample"),
        at("notebooks/node2/sections", "More"),
    ];
    assert_eq!(made, want);
    assert!(r.w.store.nodes().unwrap().iter().all(|n| !n.id.starts_with("local:")));
    assert_eq!(r.w.store.pages("node3").unwrap().len(), 2);
    let ids: Vec<_> = r.server_ids().into_iter().filter(|i| i != "p").collect();
    assert_eq!(ids.len(), 2, "both pages arrived");
    let ink = |i: &&String| r.srv.lock().unwrap().ink.contains_key(*i);
    assert_eq!(ids.iter().filter(ink).map(|i| r.server_ink(i)).collect::<Vec<_>>(), [62]);
    let srv = r.srv.lock().unwrap();
    assert!(ids.iter().any(|i| srv.pages[i].0.contains("content=\"2020-10-27T10:47:23Z\"")), "with their date");
    drop(srv);
    // A page that was still being written for the old id finds its section.
    let late = r.w.store.create_page(&section.id, "Late").unwrap();
    r.sync();
    assert!(r.w.store.pages("node3").unwrap().iter().any(|p| p.title == "Late" && p.id != late));
}

#[test]
fn a_notebook_the_server_refuses_stays_here_and_says_why() {
    let mut r = rig("import-refused", BODY);
    let i = opennote_core::onenote::import(&mut r.w.store, "", &sample()).unwrap();
    r.fault(On::Anything, Fault::Status(403));
    let _ = r.w.push_all();
    assert!(r.w.store.errors().unwrap().unwrap().contains("nope"));
    assert!(r.w.store.nodes().unwrap().iter().any(|n| n.id == i.node.id));
    r.mend();
    let before = r.srv.lock().unwrap().requests;
    let _ = r.w.push_all();
    assert_eq!(r.srv.lock().unwrap().requests, before, "not again at once");
}

/// A page of slides with writing on each. The data is text, because the
/// imitation server reads requests as text.
fn slides(r: &mut Rig, count: usize, bytes: usize) -> (String, Vec<String>) {
    let mut d = Doc::blank("Slides");
    let mut data = vec![];
    for k in 0..count {
        data.push(format!("{k:04}").repeat(bytes / 4));
        let src = r.w.store.keep_file(data[k].as_bytes()).unwrap();
        let body = Body::Opaque(View::Image { src, w: 800.0, h: 500.0, alt: format!("text {k}") });
        let units = vec![Unit { id: format!("new:{k}"), body }];
        let y = 120.0 + k as f32 * 524.0;
        d.items.push(Item { id: format!("new:i{k}"), x: 48.0, y, w: 800.0, outline: false, units });
        d.ink.push(stroke(5000 + k as i32 * 100));
    }
    (r.w.store.add_pages("s", &[d]).unwrap().remove(0), data)
}

#[test]
fn a_long_pdf_is_one_page_that_is_sent_in_steps() {
    let mut r = rig("steps", BODY);
    let (id, data) = slides(&mut r, 14, 1_000_000);
    r.w.push_all().unwrap();
    assert!(r.w.store.page(&id).unwrap().is_none(), "it has its real id at once");
    assert!(r.server_pictures("made1").len() < 14);
    for _ in 0..8 {
        r.w.push_all().unwrap();
    }
    assert_eq!(r.server_pictures("made1"), data, "every picture is in its place");
    assert!(!r.srv.lock().unwrap().pages["made1"].0.contains("on its way"));
    assert_eq!((r.w.store.pending_count().unwrap(), r.server_ids().len()), (0, 2), "one page");
    let d = r.doc("made1");
    let all = opennote_core::deck::slides(&d);
    assert_eq!(
        (all.len(), all[13].area.1, all[13].text.as_str(), d.ink.len()),
        (14, 120.0 + 13.0 * 524.0, "text 13", 14)
    );

    // Writing on it makes a new version. The old one stays until all is there.
    r.draw("made1", |i| i.push(stroke(9000)));
    r.w.push_all().unwrap();
    for _ in 0..8 {
        let ids = r.server_ids();
        let new = ids.iter().find(|i| *i != "p" && *i != "made1").unwrap().clone();
        assert!(ids.contains(&"made1".to_string()) || r.server_pictures(&new) == data);
        r.w.push_all().unwrap();
    }
    let ids = r.server_ids();
    assert_eq!(ids.len(), 2, "{ids:?}");
    let new = ids.iter().find(|i| *i != "p").unwrap();
    assert_eq!((r.server_pictures(new), r.server_ink(new)), (data, 15));
    let s = r.srv.lock().unwrap();
    assert!(s.largest < 4_000_000 && s.file_reads == 0, "nothing is downloaded again");
}

#[test]
fn a_service_that_takes_fewer_pictures_gets_them_in_more_steps() {
    let mut r = rig("fewer", BODY);
    r.fault(On::Update, Fault::Files(6));
    let (_, data) = slides(&mut r, 40, 400);
    for _ in 0..12 {
        r.w.push_all().unwrap();
    }
    assert_eq!(r.server_pictures("made1"), data);
    assert_eq!((r.w.sending.at_once, r.w.store.pending_count().unwrap()), (5, 0));
}

#[test]
fn pictures_that_never_arrive_delete_nothing() {
    let mut r = rig("never", BODY);
    let (_, data) = slides(&mut r, 8, 400);
    for _ in 0..4 {
        r.w.push_all().unwrap();
    }
    assert_eq!(r.server_pictures("made1"), data);
    r.fault(On::Update, Fault::Files(0));
    r.draw("made1", |i| i.push(stroke(9000)));
    for _ in 0..10 {
        r.w.push_all().unwrap();
    }
    assert_eq!(r.server_pictures("made1"), data, "the old version is still there");
    assert!(r.w.store.errors().unwrap().unwrap().contains("nothing was deleted"));
    assert_eq!(r.server_ids().len(), 3);
    let open = r.w.store.pages("s").unwrap().into_iter().find(|p| p.title == "Slides").unwrap();
    assert_eq!(r.doc(&open.id).ink.len(), 9, "and so is the new one, here");
}

#[test]
fn only_what_the_service_cannot_hold_becomes_two_pages() {
    let mut r = rig("hold", BODY);
    slides(&mut r, 160, 40);
    for _ in 0..14 {
        r.w.push_all().unwrap();
    }
    let mut titles: Vec<_> = r.w.store.pages("s").unwrap().into_iter().map(|p| p.title).collect();
    titles.sort();
    assert_eq!(titles, ["Slides (1 of 2)", "Slides (2 of 2)", "T"]);
    assert_eq!(r.w.store.pending_count().unwrap(), 0);
}

#[test]
fn page_addresses_are_read_and_not_required() {
    let r = rig("links", BODY);
    assert_eq!(r.w.store.links("p").unwrap().0, "https://web/p");
    r.fault(On::ListWithLinks, Fault::Status(400));
    r.server_edit("one", "1");
    r.w.client.pages(opennote_core::graph::Priority::Interactive, "s").unwrap();
}

#[test]
fn handwriting_waits_for_a_pause() {
    let mut r = rig("inkpause", BODY);
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r.w.ink_quiet = INK_QUIET;
    r.draw("made1", |i| i.push(stroke(2000)));
    r.sync();
    assert_eq!(r.server_ids(), ["made1", "p"], "still writing: no new version yet");
    assert_eq!(r.w.store.pending_count().unwrap(), 1);

    // A large document waits longer, because it takes many requests.
    let mut r = rig("inkpause2", BODY);
    slides(&mut r, 40, 400);
    (0..5).for_each(|_| r.w.push_all().unwrap());
    (r.w.ink_quiet, r.w.sending.at_once) = (1, 5);
    r.draw("made1", |i| i.push(stroke(2000)));
    std::thread::sleep(std::time::Duration::from_millis(2100));
    r.w.push_all().unwrap();
    assert_eq!(r.server_ids(), ["made1", "p"]);
}

/// The real engine with its threads, as the application runs it.
#[test]
fn engine_downloads_attachments_and_stops_when_dropped() {
    use std::{sync::mpsc, time::Duration};
    let r = rig("engine", BODY);
    r.srv.lock().unwrap().files.insert("1".into(), "PICTURE".into());
    let (tx, rx) = mpsc::channel();
    let client = r.client();
    let cache = r.dir.join("cache");
    let tx = Mutex::new(tx);
    let notify: Notify = Arc::new(move |e| drop(tx.lock().unwrap().send(e)));
    let engine = Engine::start(client, &r.w.store, cache.clone(), notify).unwrap();
    let url = format!("{}/v1.0/me/onenote/resources/1/$value", r.url);
    engine.send(Cmd::Resource(url.clone()));
    let path = loop {
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Resource { url: u, path } if u == url => break path,
            _ => {}
        }
    };
    assert_eq!((std::fs::read(&path).unwrap(), &path), (b"PICTURE".to_vec(), &cache_path(&cache, &url)));
    // Pictures as well, side by side
    let many: Vec<_> = (10..18).map(|n| format!("{}/v1.0/me/onenote/resources/{n}/$value", r.url)).collect();
    (10..18).for_each(|n| drop(r.srv.lock().unwrap().files.insert(n.to_string(), format!("P{n}"))));
    engine.send(Cmd::Pictures(many.clone()));
    let mut left: std::collections::HashSet<_> = many.iter().cloned().collect();
    while !left.is_empty() {
        if let Event::Resource { url, path } = rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            assert!(left.remove(&url) && std::fs::read(path).unwrap().starts_with(b"P"));
        }
    }
    drop(engine);
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while rx.recv_timeout(Duration::from_millis(200)) != Err(mpsc::RecvTimeoutError::Disconnected) {
        assert!(std::time::Instant::now() < end, "the threads end with the engine");
    }
}

#[test]
fn pictures_and_files_survive_copying_and_every_new_version() {
    let mut r = rig("pictures", BODY);
    r.srv.lock().unwrap().files.extend([("a".into(), "PHOTO".into()), ("b".into(), "NOTES".into())]);
    let res = |id: &str| format!("{}/v1.0/me/onenote/resources/{id}/$value", r.url);
    let html = format!(
        "<html><head><title>Slides</title></head><body><div id=\"d\"><p id=\"x\">text</p><img id=\"i\" src=\"{}\" width=\"40\" \
         alt=\"slide\" /></div><object id=\"o\" data=\"{}\" data-attachment=\"n.pdf\" type=\"application/pdf\" \
         style=\"position:absolute;left:9px;top:9px\"></object></body></html>",
        res("a"),
        res("b")
    );
    r.w.store.set_base("p", &html, "1").unwrap();
    let id = r.w.store.copy_page("p", None, |_| None).unwrap().unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    assert_eq!(r.texts("made1"), ["text"]);
    let prev = r.doc("made1");
    r.draw("made1", |i| i.push(stroke(3000)));
    r.w.push_all().unwrap();
    let mut d = r.doc("made2");
    let before = d.clone();
    d.ink.push(stroke(6000)); // drawn while that version is on its way
    r.w.store.save_local("made2", &before, &d).unwrap();
    r.sync();
    r.sync();
    let last = r.doc("made3");
    assert_eq!((last.ink.len(), last.attachments().len()), (3, 2));
    assert_ne!(last.attachments(), prev.attachments());
    let s = r.srv.lock().unwrap();
    let mut files: Vec<_> = s.files.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    files.sort();
    // Those of made1 stay with it: it is the version that is kept today.
    let first = [("made1-0", "PHOTO"), ("made1-1", "NOTES")];
    assert_eq!(files[2..4], first);
    files.drain(2..4);
    assert_eq!(files, [("a", "PHOTO"), ("b", "NOTES"), ("made3-0", "PHOTO"), ("made3-1", "NOTES")]);
    assert_eq!(s.file_reads, 2, "each picture is downloaded once, not for every version");
    assert_eq!((s.pages.len(), last.items[1].x), (3, 9.0));
}

#[test]
fn a_page_that_is_too_large_stays_here_and_says_why() {
    let mut r = rig("large", BODY);
    let id = r.w.store.create_page("s", "Big").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.fault(On::Anything, Fault::Status(413));
    r.w.push_all().unwrap();
    assert!(r.w.store.errors().unwrap().unwrap().contains("upload limit"));
    assert_eq!(r.doc(&id).ink.len(), 1);
    assert!(r.w.store.pending().unwrap().is_empty(), "not retried right away");
}

#[test]
fn a_picture_can_be_added_to_a_page_made_in_onenote() {
    let mut r = rig("addpic", BODY);
    let mut d = r.doc("p");
    let prev = d.clone();
    let src = r.w.store.keep_file(b"CAT").unwrap();
    let pic = Body::Opaque(View::Image { src, w: 20.0, h: 10.0, alt: "cat".into() });
    d.items[0].units.insert(1, Unit { id: "new:pic".into(), body: pic });
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.sync();
    let after = r.doc("p");
    let urls: Vec<_> = after.attachments().into_iter().filter(|u| u.contains("p-x")).collect();
    assert_eq!(urls.len(), 1, "{after:?}");
    assert!(r.w.store.pending().unwrap().is_empty());
    assert_eq!(r.srv.lock().unwrap().files.iter().filter(|f| f.1 == "CAT").count(), 1);
}

#[test]
fn moving_a_block_writes_a_new_version_or_explains() {
    let mut r = rig("moving", BODY);
    // A page from OneNote stays as it is.
    let mut d = r.doc("p");
    let prev = d.clone();
    d.items[0].x += 100.0;
    r.w.store.save_local("p", &prev, &d).unwrap();
    r.w.push_all().unwrap();
    assert!(r.w.store.errors().unwrap().unwrap().contains("make a copy"));
    assert_eq!(r.srv.lock().unwrap().pages.len(), 1);
    r.w.store.save_local("p", &d, &prev).unwrap();
    r.sync();

    let id = r.w.store.create_page("s", "Mine").unwrap();
    let prev = r.doc(&id);
    let mut d = prev.clone();
    d.items[0].units[0] = Unit { id: "new:first".into(), body: line("hello") };
    r.w.store.save_local(&id, &prev, &d).unwrap();
    r.sync();
    let prev = r.doc("made1");
    let mut d = prev.clone();
    d.items[0].x = 300.0;
    let more = Item {
        id: "new:b".into(),
        x: 20.0,
        y: 500.0,
        w: 200.0,
        outline: true,
        units: vec![Unit { id: "new:c".into(), body: line("more") }],
    };
    d.items.push(more);
    r.w.store.save_local("made1", &prev, &d).unwrap();
    r.sync();
    let now = r.doc("made2");
    assert_eq!((now.items.len(), now.items[0].x, now.items[1].y), (2, 300.0, 500.0));
    assert_eq!(now.words(), ["hello", "more"]);
    let s = r.srv.lock().unwrap();
    assert!(s.pages["made1"].0.contains("(replaced 20") && s.pages.contains_key("p"));
}

#[test]
fn a_onenote_notebook_is_copied_to_our_own() {
    let mut r = rig("adopt", BODY);
    let pic = format!("{}/v1.0/me/onenote/resources/pic/$value", r.url);
    let lost = format!("{}/v1.0/me/onenote/resources/lost/$value", r.url);
    {
        let mut s = r.srv.lock().unwrap();
        s.files.insert("pic".into(), "PICTURE".into());
        let body = format!(
            "<html><head><title>Second</title></head><body><div id=\"d\"><p id=\"a\">text</p>\
             <img id=\"i\" width=\"10\" height=\"10\" src=\"{pic}\" />\
             <img id=\"j\" width=\"10\" height=\"10\" src=\"{lost}\" /></div></body></html>"
        );
        s.pages.insert("q".into(), (body, 1));
        s.ink.insert("p".into(), ink::render(&[stroke(100), stroke(900)]));
        s.pages.get_mut("p").unwrap().1 += 1;
    }
    let done = Arc::new(Mutex::new(vec![]));
    let d = done.clone();
    r.w.notify = Arc::new(move |e| {
        if let Event::Copied(i) = e {
            d.lock().unwrap().push(i);
        }
    });
    r.w.store.want_copy("n").unwrap();
    // The service has trouble halfway; what was done stays done.
    r.fault_once(On::Anything, Fault::Status(500));
    assert!(r.w.copy_waiting().is_err());
    r.w.copy_waiting().unwrap();
    let made = done.lock().unwrap().remove(0);
    assert_eq!((made.pages, made.sections, made.node.name.as_str()), (2, 2, "N"));
    assert_eq!((made.strokes, made.files), (2, 1));
    assert_eq!(made.notes, ["Second: a picture is not on the server any more"]);

    let nodes = r.w.store.nodes().unwrap();
    let own: Vec<_> = nodes.iter().filter(|n| is_own(&n.id)).collect();
    assert_eq!(own.iter().map(|n| &*n.name).collect::<HashSet<_>>(), HashSet::from(["N", "G", "S", "G2", "S2"]));
    let sec = own.iter().find(|n| n.name == "S").unwrap().id.clone();
    let pages = r.w.store.pages(&sec).unwrap();
    assert_eq!(pages.len(), 2);
    let find = |t: &str| r.doc(&pages.iter().find(|p| p.title == t).unwrap().id);
    assert_eq!(find("T").ink.len(), 2);
    let second = find("Second");
    let files = second.attachments();
    assert_eq!(files.len(), 1);
    assert_eq!(std::fs::read(r.w.store.local_file(files[0]).unwrap()).unwrap(), b"PICTURE");
    assert_eq!(r.srv.lock().unwrap().pages.len(), 2, "OneNote has what it had");

    // From here on the two have nothing to do with each other.
    let id = pages[0].id.clone();
    let before = r.doc(&id);
    let mut after = before.clone();
    after.ink.push(Stroke { id: "mine".into(), ..stroke(5000) });
    r.w.store.save_local(&id, &before, &after).unwrap();
    let requests = {
        let s = r.srv.lock().unwrap();
        (s.patches.len(), s.pages.len(), s.nodes.len())
    };
    r.sync();
    r.fetch_again();
    let s = r.srv.lock().unwrap();
    assert_eq!((s.patches.len(), s.pages.len(), s.nodes.len()), requests, "nothing of ours was sent");
    drop(s);
    assert_eq!(r.doc(&id), after);
    let tokens = Tokens::file_only(r.dir.to_path_buf());
    let cache = r.dir.join("cache");
    sign_out(&tokens, &cache, &mut r.w.store, None).unwrap();
    assert_eq!((r.doc(&id), r.w.store.nodes().unwrap().len()), (after, 5));
    // Asking again makes another copy; asking for something gone does nothing.
    r.w.store.want_copy("n").unwrap();
    r.w.copy_waiting().unwrap();
    assert!(done.lock().unwrap().is_empty());
}

#[test]
fn a_copy_says_which_pages_are_missing() {
    let mut r = rig("adopt-locked", BODY);
    {
        let mut s = r.srv.lock().unwrap();
        let page = s.pages["p"].clone();
        s.pages.insert("q".into(), page);
        s.faults.add(On::Read("q".into()), Fault::Status(403), false);
    }
    let done = Arc::new(Mutex::new(vec![]));
    let d = done.clone();
    r.w.notify = Arc::new(move |e| {
        if let Event::Copied(i) = e {
            d.lock().unwrap().push(i);
        }
    });
    r.w.store.want_copy("s").unwrap();
    r.w.copy_waiting().unwrap();
    let made = done.lock().unwrap().remove(0);
    assert_eq!((made.pages, made.notes.len()), (1, 1), "only what is really there counts: {:?}", made.notes);
}

#[test]
fn files_can_be_imported_into_our_own() {
    let mut r = rig("import-own", BODY);
    let i = opennote_core::onenote::import(&mut r.w.store, OWN, &sample()).unwrap();
    assert!(is_own(&i.node.id) && i.node.kind == NodeKind::Notebook && i.pages > 0);
    let sec = r.w.store.nodes().unwrap().into_iter().find(|n| n.parent == i.node.id).unwrap();
    let pages = r.w.store.pages(&sec.id).unwrap();
    assert!(pages.iter().any(|p| !r.doc(&p.id).ink.is_empty()));
    r.sync();
    assert!(r.srv.lock().unwrap().nodes.is_empty());
    // Another section goes into the notebook that is open.
    let again = opennote_core::onenote::import(&mut r.w.store, &i.node.id, &sample()).unwrap();
    assert_eq!((again.node.kind, again.node.parent.as_str()), (NodeKind::Section, i.node.id.as_str()));
    // One page to the other side and back.
    let copy = r.w.store.copy_page("p", Some(&sec.id), |_| None).unwrap().unwrap();
    assert!(is_own(&copy) && r.doc(&copy).same_text(&r.doc("p")));
    let back = r.w.store.copy_page(&copy, Some("s"), |_| None).unwrap().unwrap();
    assert!(!is_own(&back));
}

#[test]
fn our_own_server_cannot_delete_at_microsoft() {
    use opennote_core::records::{Kind, Record};
    let mut r = rig("foreign", "<p id=\"p1\">a</p>");
    let value = r#"{"title":"T","section":"s","level":0,"created":""}"#.to_string();
    let (page, id, ord) = ("p".to_string(), "p".to_string(), "40000000".to_string());
    let gone = Record { page, kind: Kind::Page, id, ord, value, gone: true, rev: 1, at: 1 };
    r.w.store.received(&[gone], Some(1)).unwrap();
    r.sync();
    assert!(r.srv.lock().unwrap().pages.contains_key("p"));
}

#[test]
fn an_opened_page_is_read_again_even_if_its_date_did_not_change() {
    use opennote_core::sync::Cmd;
    let r = rig("reopen", BODY);
    r.srv.lock().unwrap().stuck_dates = true;
    r.server_write("p", "from elsewhere");
    let (tx, rx) = std::sync::mpsc::channel();
    let client = r.client();
    let notify = std::sync::Arc::new(move |e| drop(tx.send(e)));
    let e = opennote_core::sync::Engine::start(client, &r.w.store, r.dir.join("cache"), notify).unwrap();
    e.send(Cmd::Open("p".into()));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !r.texts("p").iter().any(|t| t.contains("from elsewhere")) {
        assert!(std::time::Instant::now() < end, "the change is not here");
        let _ = rx.recv_timeout(std::time::Duration::from_millis(50));
    }
}

#[test]
fn a_change_that_is_refused_says_so_and_holds_up_no_other_page() {
    let mut r = rig("refused", BODY);
    let other = r.w.store.create_page("s", "Other").unwrap();
    edit(&mut r.w.store, "p", |d| d.title = "Changed".into());
    r.fault(On::Update, Fault::Status(500));
    r.w.push_all().unwrap();
    assert!(r.w.store.errors().unwrap().unwrap().contains("did not take this change"));
    assert!(r.w.store.section_of(&other).unwrap().is_none(), "the other page was sent");
    r.srv.lock().unwrap().faults.clear();
    // It is sent again later, and nothing was lost.
    r.sql("UPDATE pages SET retry_at=0,pushed_at=pushed_at-300");
    r.sync();
    r.sync();
    assert_eq!((r.w.store.pending_count().unwrap(), r.w.store.errors().unwrap()), (0, None));
    assert!(r.srv.lock().unwrap().pages["p"].0.contains("<title>Changed</title>"));
}
