//! The diagrams in `docs/flows`. Each is made from what happens here, so it
//! cannot fall behind the code. After a change that is meant:
//! `UPDATE_EXPECT=1 cargo test -p opennote-core --test flows`.
use opennote_testkit::{
    diagram::{compare, expect_file},
    fixture::*,
    onenote::*,
};
use std::sync::atomic::Ordering::Relaxed;

fn says(r: &Rig, what: &str) {
    r.rec.recorder.note(US, what);
}
/// A page of our own with one stroke, which is called made1 on the service.
fn lecture(name: &str) -> Rig {
    let mut r = rig(name, BODY);
    r.srv.lock().unwrap().stuck_dates = true;
    let id = r.w.store.create_page("s", "Lecture").unwrap();
    r.draw(&id, |i| i.push(stroke(100)));
    r.sync();
    r.rec.recorder.take();
    r
}
fn write_on(r: &mut Rig, id: &str, x: i32) {
    r.draw(id, |i| i.push(stroke(x)));
    r.w.push_all().unwrap();
    r.w.push_all().unwrap();
}

#[test]
fn a_text_edit() {
    let mut r = rig("flow-text", BODY);
    r.edit("p", |d| d.items[0].units[0].body = line("changed"));
    r.w.push_all().unwrap();
    r.w.push_all().unwrap();
    assert_eq!(r.server_texts("p")[0], "changed");
    compare(
        &r.rec.recorder,
        expect_file!["../../../docs/flows/text-edit.md"],
        "A text edit",
        "Text is changed in place. OpenNote reads the page first, so that it sends only what differs, and afterwards, \
         to see that the change arrived.",
    );
}

#[test]
fn a_conflict() {
    let mut r = rig("flow-conflict", BODY);
    r.edit("p", |d| d.items[0].units[0].body = line("ours"));
    r.server_edit(">one<", ">theirs<");
    r.w.push_all().unwrap();
    r.w.push_all().unwrap();
    assert_eq!(r.server_texts("p"), ["theirs", "ours", "two"]);
    says(&r, "both versions of the paragraph are on the page");
    compare(
        &r.rec.recorder,
        expect_file!["../../../docs/flows/conflict.md"],
        "The same paragraph changed on both sides",
        "OpenNote reads the page right before it sends, and so sees what the other app did. Theirs stays, and ours is \
         added after it.",
    );
}

#[test]
fn handwriting() {
    let mut r = lecture("flow-ink");
    write_on(&mut r, "made1", 2000);
    assert_eq!((r.all_ids().len(), r.server_ink("made2")), (3, 2));
    says(&r, "page made1 stays for 30 days, with its history");
    compare(
        &r.rec.recorder,
        expect_file!["../../../docs/flows/handwriting.md"],
        "Handwriting",
        "OneNote takes handwriting only with a new page. Page 2 is that new page. Page 1 is the one before; only when \
         page 2 is complete, and nobody else changed page 1, does it get a title that says it was replaced.",
    );
}

#[test]
fn the_section_for_replaced_pages() {
    let mut r = lecture("flow-apart");
    r.w.sending.apart.store(true, Relaxed);
    write_on(&mut r, "made1", 2000);
    r.sync();
    assert_eq!(r.srv.lock().unwrap().homes["made3"], "node1");
    says(&r, "page made3 is the copy, in the section Replaced");
    compare(
        &r.rec.recorder,
        expect_file!["../../../docs/flows/replaced-section.md"],
        "Handwriting, with replaced pages in a section of their own",
        "As [without that section](handwriting.md), but page 1 is then copied to the section “Replaced” as page 3. \
         Page 1 is deleted only when page 3 is complete.",
    );
}

#[test]
fn a_replaced_page_expires() {
    let mut r = lecture("flow-expiry");
    write_on(&mut r, "made1", 2000);
    r.sync();
    r.rec.recorder.take();
    says(&r, "31 days pass");
    r.sql("UPDATE kept SET at=at-31*86400, day=date(day,'-31 days')");
    r.w.refresh().unwrap();
    assert!(!r.all_ids().contains(&"made1".into()));
    compare(
        &r.rec.recorder,
        expect_file!["../../../docs/flows/expiry.md"],
        "A replaced page after 30 days",
        "OpenNote reads the page once more, and deletes it only if it is still as OpenNote left it. If someone changed \
         it, it becomes an ordinary page again.",
    );
}
