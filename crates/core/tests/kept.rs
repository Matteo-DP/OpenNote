//! Replaced pages stay at Microsoft for a while, with their history.
use opennote_core::{auth::Tokens, doc::*, sync::sign_out};
use opennote_testkit::{fixture::*, onenote::*};
use std::sync::atomic::Ordering::Relaxed;

/// As the documentation promises, whatever the code says.
const KEPT_DAYS: i64 = 30;

fn days_pass(r: &Rig, n: i64) {
    r.sql(&format!("UPDATE kept SET at=at-{n}*86400, day=date(day,'-{n} days')"));
}
/// A page on the service with one stroke, called made1. Dates do not move when
/// it changes, as on the service.
fn lecture(name: &str) -> Rig {
    let mut r = rig(name, BODY);
    r.srv.lock().unwrap().stuck_dates = true;
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r
}
fn write_on(r: &mut Rig, id: &str, x: i32) {
    r.draw(id, |i| i.push(stroke(x)));
    r.sync();
}
fn title(r: &Rig, id: &str) -> String {
    opennote_core::html::parse(&r.srv.lock().unwrap().pages[id].0).title
}
fn is_marked(t: &str) -> bool {
    t.starts_with("Lecture (replaced 20") && t.ends_with(')')
}
fn shown(r: &Rig, section: &str) -> Vec<String> {
    let mut v: Vec<_> = r.w.store.pages(section).unwrap().into_iter().map(|p| p.id).collect();
    v.sort();
    v
}
fn refresh(r: &mut Rig) {
    r.fetch_again();
}

#[test]
fn a_replaced_page_keeps_its_history() {
    let mut r = lecture("kept-history");
    // Two edits of text, which OneNote remembers as versions of the page.
    for t in ["first", "second"] {
        let was = r.doc("made1");
        let mut d = was.clone();
        d.items[0].units[0].body = line(t);
        r.w.store.save_local("made1", &was, &d).unwrap();
        r.sync();
    }
    let before = r.srv.lock().unwrap().history["made1"].clone();
    assert!(before.len() >= 2 && before.last().unwrap().contains("first"), "{before:?}");
    let ink = r.srv.lock().unwrap().ink["made1"].clone();

    write_on(&mut r, "made1", 2000);
    assert_eq!(r.all_ids(), ["made1", "made2", "p"]);
    assert!(is_marked(&title(&r, "made1")) && title(&r, "made2") == "Lecture");
    {
        let s = r.srv.lock().unwrap();
        assert_eq!(s.history["made1"][..before.len()], before[..], "all versions are still there");
        assert!(s.history["made1"].last().unwrap().contains("second"), "and the last one before the new title");
        assert!(s.pages["made1"].0.contains("second") && s.ink["made1"] == ink, "only the title changed");
        assert!(!s.history.contains_key("made2"), "the new page starts without any");
    }
    // Later versions of the same day go, and take only their own history along.
    write_on(&mut r, "made2", 3000);
    write_on(&mut r, "made3", 4000);
    assert_eq!(r.all_ids(), ["made1", "made4", "p"]);
    assert_eq!(r.srv.lock().unwrap().history["made1"][..before.len()], before[..]);
    assert_eq!((r.server_ink("made1"), r.server_ink("made4")), (1, 4));
    assert_eq!(r.w.store.pending_count().unwrap(), 0);
}

#[test]
fn one_is_kept_each_day_and_for_thirty_days() {
    let mut r = lecture("kept-days");
    write_on(&mut r, "made1", 2000);
    days_pass(&r, 1);
    write_on(&mut r, "made2", 3000);
    write_on(&mut r, "made3", 4000);
    assert_eq!(r.all_ids(), ["made1", "made2", "made4", "p"], "the first of each day");
    days_pass(&r, KEPT_DAYS - 2);
    refresh(&mut r);
    assert_eq!(r.all_ids().len(), 4, "not yet");
    days_pass(&r, 1);
    r.sql("UPDATE kept SET at=at-60");
    refresh(&mut r);
    assert_eq!(r.all_ids(), ["made2", "made4", "p"], "the older one is over");
    days_pass(&r, 1);
    refresh(&mut r);
    assert_eq!(r.all_ids(), ["made4", "p"]);
    assert_eq!(r.doc("made4").ink.len(), 4);
    // Another page has a day of its own.
    let other = r.w.store.create_page("s", "Other").unwrap();
    r.draw(&other, |i| i.push(stroke(1)));
    write_on(&mut r, "made4", 5000);
    let id = shown(&r, "s").into_iter().find(|i| r.doc(i).title == "Other").unwrap();
    write_on(&mut r, &id, 2);
    assert_eq!(r.all_ids().len(), 5, "{:?}", r.all_ids());
}

#[test]
fn replaced_pages_stay_out_of_the_way() {
    let mut r = lecture("kept-hidden");
    write_on(&mut r, "made1", 2000);
    refresh(&mut r);
    assert_eq!(shown(&r, "s"), ["made2", "p"]);
    let s = &r.w.store;
    s.mark_opened("made1").unwrap();
    let hits = |q: &str| s.search(q, "", 9).unwrap().into_iter().map(|h| h.id).collect::<Vec<_>>();
    assert_eq!(hits("lecture"), ["made2"]);
    assert!(!hits("recent:").contains(&"made1".to_string()));
    assert_eq!(s.page_by_title("Lecture").unwrap().as_deref(), Some("made2"));
    assert!(!s.stale_pages(20).unwrap().contains(&"made1".to_string()), "nor are they downloaded");
    assert!(!s.can_ink("made1").unwrap() && s.can_ink("made2").unwrap());
    // Unless they are asked for.
    let all = s.pages_and_kept("s").unwrap();
    let kept: Vec<_> = all.iter().filter(|p| p.1).map(|p| p.0.id.as_str()).collect();
    assert_eq!((all.len(), kept), (3, vec!["made1"]));
    assert!(is_marked(&all[2].0.title) && s.kept_until("made1").unwrap().is_some());
    assert_eq!(r.doc("made1").ink, [stroke(100)]);

    assert_eq!((s.kept_of("made2").unwrap(), s.kept_of("p").unwrap()), (1, 0));
    // An edit that comes late is refused, and the interface sends it on to the
    // page that has the new id.
    let was = r.doc("made1");
    let mut d = was.clone();
    d.ink.push(stroke(9));
    assert!(!r.w.store.save_local("made1", &was, &d).unwrap());
    assert_eq!(r.doc("made1").ink, [stroke(100)]);

    // Restoring makes a new page of it, and leaves it where it is.
    let id = r.w.store.restore("made1", "s").unwrap().unwrap();
    assert_eq!((r.doc(&id).title.as_str(), r.doc(&id).ink.len()), ("Lecture (restored)", 1));
    r.sync();
    assert_eq!(r.all_ids().len(), 4);

    // Signing out forgets which they were. They are pages like any other then.
    let cache = r.dir.join("cache");
    sign_out(&Tokens::file_only(r.dir.to_path_buf()), &cache, &mut r.w.store, None).unwrap();
    std::fs::write(r.dir.join("token"), "refresh").unwrap();
    r.w.refresh().unwrap();
    assert_eq!(shown(&r, "s").len(), 4);
    assert_eq!(r.all_ids().len(), 4);
}

#[test]
fn a_replaced_page_that_someone_uses_is_never_deleted() {
    // After it got its title.
    let mut r = lecture("kept-used");
    write_on(&mut r, "made1", 2000);
    r.edit_elsewhere("made1");
    days_pass(&r, KEPT_DAYS + 1);
    refresh(&mut r);
    assert_eq!(r.all_ids(), ["made1", "made2", "p"]);
    assert_eq!(shown(&r, "s"), ["made1", "made2", "p"], "it is an ordinary page again");
    days_pass(&r, 300);
    refresh(&mut r);
    assert_eq!(r.all_ids().len(), 3);

    // While it gets its title: the change is not taken for our own.
    let mut r = lecture("kept-used2");
    r.draw("made1", |i| i.push(stroke(2000)));
    r.fault(On::Update, Fault::Status(403));
    r.sync();
    assert!(!is_marked(&title(&r, "made1")) && shown(&r, "s") == ["made2", "p"]);
    r.mend();
    r.server_write("made1", "written elsewhere");
    r.sql("UPDATE kept SET retry_at=0");
    r.sync();
    assert_eq!(shown(&r, "s"), ["made1", "made2", "p"]);
    days_pass(&r, KEPT_DAYS + 1);
    refresh(&mut r);
    assert!(r.srv.lock().unwrap().pages["made1"].0.contains("written elsewhere"));

    // Deleted elsewhere: nothing to do.
    let mut r = lecture("kept-gone");
    write_on(&mut r, "made1", 2000);
    r.srv.lock().unwrap().pages.remove("made1");
    days_pass(&r, KEPT_DAYS + 1);
    refresh(&mut r);
    assert!(!r.w.store.is_kept("made1").unwrap() && shown(&r, "s") == ["made2", "p"]);
}

/// Some handwriting is not shown to us. Then a new date is the only sign.
#[test]
fn a_replaced_page_with_a_new_date_stays_too() {
    let mut r = lecture("kept-date");
    write_on(&mut r, "made1", 2000);
    r.srv.lock().unwrap().stuck_dates = false;
    r.srv.lock().unwrap().pages.get_mut("made1").unwrap().1 = 7;
    days_pass(&r, KEPT_DAYS + 1);
    refresh(&mut r);
    assert_eq!(r.all_ids(), ["made1", "made2", "p"]);
}

/// Each with a change elsewhere that leaves the date as it was.
#[test]
fn nothing_is_deleted_on_the_word_of_a_date() {
    let wrote = |r: &Rig, id: &str| r.srv.lock().unwrap().pages.get(id).is_some_and(|p| p.0.contains("from elsewhere"));
    // The second version of a day, which would be deleted at once.
    let mut r = lecture("date-second");
    write_on(&mut r, "made1", 2000);
    r.draw("made2", |i| i.push(stroke(3000)));
    r.w.push_all().unwrap(); // the third is made from the second
    r.server_write("made2", "from elsewhere");
    r.sync();
    assert!(wrote(&r, "made2"));
    assert_eq!(shown(&r, "s"), ["made2", "made3", "p"], "both are shown");

    // Before anything was sent: ours becomes a page beside it.
    let mut r = lecture("date-before");
    r.server_write("made1", "from elsewhere");
    write_on(&mut r, "made1", 2000);
    assert!(wrote(&r, "made1"));
    assert_eq!((title(&r, "made1").as_str(), title(&r, "made2").as_str()), ("Lecture", "Lecture (OpenNote)"));

    // Handwriting is a change as well.
    let mut r = lecture("date-ink");
    let more = opennote_core::ink::render(&[stroke(100), stroke(7000)]);
    r.srv.lock().unwrap().ink.insert("made1".into(), more);
    write_on(&mut r, "made1", 2000);
    assert_eq!((r.server_ink("made1"), title(&r, "made1").as_str()), (2, "Lecture"));

    // The original of a page that moves, also if an older one was kept today.
    let mut r = lecture("date-moved");
    write_on(&mut r, "made1", 2000);
    r.w.store.move_page("made2", "s2").unwrap().unwrap();
    r.server_write("made2", "from elsewhere");
    r.sync();
    assert!(wrote(&r, "made2") && shown(&r, "s").contains(&"made2".into()));
}

/// Text from elsewhere arrives together with ours, while someone goes on
/// writing by hand. The page that is made next does not have it.
#[test]
fn text_that_came_during_a_send_is_not_replaced_away() {
    let mut r = lecture("date-unmerged");
    let was = r.doc("made1");
    let mut d = was.clone();
    d.items[0].units[0].body = line("typed here");
    r.w.store.save_local("made1", &was, &d).unwrap();
    r.w.push_all().unwrap(); // sent, and not yet seen to arrive
    r.server_write("made1", "from elsewhere");
    r.draw("made1", |i| i.push(stroke(2000)));
    r.sync();
    r.sync();
    let s = r.srv.lock().unwrap();
    let (t, h) = (&s.pages["made1"].0, opennote_core::html::parse(&s.pages["made1"].0));
    assert!(t.contains("from elsewhere") && !h.title.contains("replaced"), "{}", h.title);
}

/// Someone who writes on while a page is being sent gets no second page.
#[test]
fn writing_on_during_a_send_is_not_taken_for_a_change_elsewhere() {
    let mut r = lecture("date-busy");
    for k in 0..4 {
        let id = shown(&r, "s").into_iter().find(|i| i != "p").unwrap();
        r.draw(&id, |i| i.push(stroke(2000 + k * 1500)));
        r.w.push_all().unwrap();
        let id = shown(&r, "s").into_iter().find(|i| i != "p").unwrap();
        r.draw(&id, |i| i.push(stroke(2700 + k * 1500)));
        r.w.push_all().unwrap();
    }
    r.sync();
    r.sync();
    assert_eq!((shown(&r, "s").len(), r.all_ids().len()), (2, 3), "{:?}", r.all_ids());
    let id = shown(&r, "s").into_iter().find(|i| i != "p").unwrap();
    assert_eq!((r.server_ink(&id), title(&r, &id).as_str()), (9, "Lecture"));
}

#[test]
fn being_cut_off_never_costs_a_page() {
    // Before the title was sent, or before its answer came.
    for sent in [false, true] {
        let mut r = lecture(&format!("kept-cut{sent}"));
        r.draw("made1", |i| i.push(stroke(2000)));
        if !sent {
            r.fault(On::Update, Fault::Status(403));
        }
        r.sync();
        r.mend();
        assert!(r.all_ids().contains(&"made1".into()));
        r.sql("UPDATE kept SET state=0, stamp='', retry_at=0");
        r.sync();
        r.sync();
        assert!(!sent || title(&r, "made1").matches("replaced").count() == 1, "one title, not two");
        assert!(sent || is_marked(&title(&r, "made1")));
        assert_eq!(r.all_ids(), ["made1", "made2", "p"]);
    }

    // The title never arrives: after a day it is a page like any other.
    let mut r = lecture("kept-unnamed");
    r.fault(On::Update, Fault::Ignored);
    write_on(&mut r, "made1", 2000);
    r.sql("UPDATE kept SET retry_at=0");
    r.sync();
    assert!(r.w.store.is_kept("made1").unwrap());
    days_pass(&r, 2);
    r.sql("UPDATE kept SET retry_at=0");
    r.sync();
    assert_eq!(shown(&r, "s"), ["made1", "made2", "p"]);
    days_pass(&r, KEPT_DAYS);
    refresh(&mut r);
    assert_eq!(r.all_ids().len(), 3);

    // Without a date nothing is deleted, however old.
    let mut r = lecture("kept-undated");
    write_on(&mut r, "made1", 2000);
    r.sql("UPDATE kept SET stamp=''");
    days_pass(&r, KEPT_DAYS + 1);
    refresh(&mut r);
    assert_eq!(r.all_ids().len(), 3);

    // No connection at any point: it goes on later.
    let mut r = lecture("kept-offline");
    r.draw("made1", |i| i.push(stroke(2000)));
    for _ in 0..12 {
        r.fault_once(On::Anything, Fault::Status(500));
        let _ = r.w.push_all();
        r.sql("UPDATE pages SET retry_at=0; UPDATE kept SET retry_at=0");
        r.w.push_all().unwrap();
        r.sql("UPDATE pages SET retry_at=0; UPDATE kept SET retry_at=0");
        assert!(r.all_ids().contains(&"made1".into()));
    }
    assert!(is_marked(&title(&r, "made1")));
    assert_eq!((r.server_ids().len(), r.w.store.pending_count().unwrap()), (2, 0));
}

#[test]
fn replaced_pages_can_go_to_a_section_of_their_own() {
    let mut r = lecture("kept-apart");
    r.w.sending.apart.store(true, Relaxed);
    r.draw("made1", |i| i.push(stroke(2000)));
    r.w.push_all().unwrap();
    r.w.push_all().unwrap();
    assert!(r.all_ids().contains(&"made1".into()), "it stays until the copy is complete");
    r.sync();
    r.sync();
    assert_eq!(r.srv.lock().unwrap().nodes, [("notebooks/n/sections".to_string(), "Replaced".to_string())]);
    assert_eq!(r.all_ids(), ["made2", "made3", "p"]);
    assert!(is_marked(&title(&r, "made3")));
    assert_eq!((r.server_ink("made3"), r.server_ink("made2")), (1, 2));
    assert_eq!(r.srv.lock().unwrap().homes["made3"], "node1");
    assert_eq!(r.w.store.pages("node1").unwrap().len(), 0, "hidden there too");
    assert_eq!(r.w.store.pages_and_kept("node1").unwrap().len(), 1);
    assert_eq!(r.w.store.replaced_sections().unwrap(), ["node1"]);
    assert!(!r.w.store.can_ink("made3").unwrap());
    // It goes back to where it was.
    let id = r.w.store.restore("made3", "elsewhere").unwrap().unwrap();
    assert_eq!(r.w.store.section_of(&id).unwrap().as_deref(), Some("s"));
    r.w.store.delete_page(&id).unwrap();

    // The same day no more, the next day in the same section.
    write_on(&mut r, "made2", 3000);
    assert_eq!(r.all_ids().len(), 3);
    days_pass(&r, 1);
    let now = shown(&r, "s").into_iter().find(|i| i != "p").unwrap();
    write_on(&mut r, &now, 4000);
    r.sync();
    assert_eq!(r.srv.lock().unwrap().nodes.len(), 1);
    assert_eq!(r.w.store.pages_and_kept("node1").unwrap().len(), 2);
    days_pass(&r, KEPT_DAYS);
    r.sql("UPDATE kept SET at=at-60");
    refresh(&mut r);
    assert_eq!(r.all_ids().len(), 2, "both are over: {:?}", r.all_ids());

    // With a page of one's own in it, it is a section like any other.
    r.w.store.create_page("node1", "Mine").unwrap();
    assert!(r.w.store.replaced_sections().unwrap().is_empty());
}

#[test]
fn the_original_stays_until_its_copy_is_complete() {
    // The copy arrives without its ink.
    let mut r = lecture("kept-badcopy");
    r.w.sending.apart.store(true, Relaxed);
    r.draw("made1", |i| i.push(stroke(2000)));
    r.w.push_all().unwrap(); // the new version is made
    r.w.push_all().unwrap(); // and verified; the copy waits
    r.fault(On::NewPage, Fault::NoInk);
    r.sync();
    assert_eq!(r.server_ink("made1"), 1);
    assert_eq!(r.w.store.pending_count().unwrap(), 1);

    // If the new version is asked to replace it once more, such as after a
    // crash, that does not delete it either.
    let mut r = lecture("kept-twice");
    r.w.sending.apart.store(true, Relaxed);
    r.draw("made1", |i| i.push(stroke(2000)));
    r.w.push_all().unwrap();
    r.w.push_all().unwrap();
    let stamp = r.srv.lock().unwrap().pages["made1"].1.to_string();
    let sent = serde_json::to_string(&r.doc("made2")).unwrap();
    r.sql(&format!(
        "UPDATE pages SET supersedes='made1',replaced_at='{stamp}',pushed='{sent}',acked=1,
         seen=(SELECT seen FROM pages WHERE supersedes='made1') WHERE id='made2'"
    ));
    r.fault(On::NewPage, Fault::Status(403));
    r.sync();
    assert!(r.all_ids().contains(&"made1".into()));

    // Changed elsewhere while it is copied: both stay.
    let mut r = lecture("kept-copyrace");
    r.w.sending.apart.store(true, Relaxed);
    r.draw("made1", |i| i.push(stroke(2000)));
    r.w.push_all().unwrap();
    r.w.push_all().unwrap();
    r.edit_elsewhere("made1");
    r.sync();
    r.sync();
    refresh(&mut r);
    assert!(shown(&r, "s").contains(&"made1".to_string()), "{:?}", shown(&r, "s"));

    // No section can be made: then in its place.
    let mut r = lecture("kept-nosection");
    r.w.sending.apart.store(true, Relaxed);
    r.fault(On::NewNode, Fault::Status(403));
    write_on(&mut r, "made1", 2000);
    assert!(is_marked(&title(&r, "made1")));
    assert_eq!(r.all_ids(), ["made1", "made2", "p"]);
}

#[test]
fn deleting_a_page_leaves_its_replaced_versions_until_they_are_deleted_too() {
    let mut r = lecture("kept-delete");
    write_on(&mut r, "made1", 2000);
    r.w.store.delete_page("made2").unwrap();
    r.sync();
    assert_eq!(r.all_ids(), ["made1", "p"]);
    r.w.store.delete_page("made1").unwrap();
    r.sync();
    assert_eq!(r.all_ids(), ["p"]);
    assert!(!r.w.store.is_kept("made1").unwrap());
}

#[test]
fn a_moved_page_leaves_its_original_too() {
    let mut r = lecture("kept-moved");
    r.w.store.move_page("made1", "s2").unwrap().unwrap();
    r.sync();
    assert!(is_marked(&title(&r, "made1")));
    assert_eq!((shown(&r, "s"), shown(&r, "s2")), (vec!["p".to_string()], vec!["made2".to_string()]));
    assert_eq!(r.w.store.pages_and_kept("s").unwrap().len(), 2);
}

#[test]
fn a_replaced_page_with_pictures_is_copied_whole() {
    let mut r = rig("kept-pictures", BODY);
    r.w.sending.apart.store(true, Relaxed);
    let mut d = Doc::blank("Lecture");
    for k in 0..9 {
        let src = r.w.store.keep_file(format!("PICTURE {k}").as_bytes()).unwrap();
        let body = Body::Opaque(View::Image { src, w: 80.0, h: 50.0, alt: format!("{k}") });
        let units = vec![Unit { id: format!("new:{k}"), body }];
        let y = 120.0 + k as f32 * 60.0;
        d.items.push(Item { id: format!("new:i{k}"), x: 48.0, y, w: 80.0, outline: false, units });
    }
    d.ink.push(stroke(100));
    r.w.store.add_pages("s", &[d]).unwrap();
    (0..3).for_each(|_| r.sync());
    write_on(&mut r, "made1", 2000);
    (0..6).for_each(|_| r.sync());
    let copy = r.all_ids().into_iter().find(|i| is_marked(&title(&r, i))).unwrap();
    let html = r.srv.lock().unwrap().pages[&copy].0.clone();
    assert_eq!(opennote_core::html::parse(&html).attachments().len(), 9);
    assert!(!html.contains("on its way") && !r.all_ids().contains(&"made1".into()));
}

#[test]
fn a_title_with_special_characters_is_kept_too() {
    let mut r = rig("kept-title", BODY);
    let id = r.w.store.create_page("s", "Q & A <1>").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    write_on(&mut r, "made1", 2000);
    assert!(title(&r, "made1").starts_with("Q & A <1> (replaced 20"), "{}", title(&r, "made1"));
    days_pass(&r, KEPT_DAYS + 1);
    refresh(&mut r);
    assert_eq!(r.all_ids(), ["made2", "p"], "it was recognised, and deleted after its time");
}
