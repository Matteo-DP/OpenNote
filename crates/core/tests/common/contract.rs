//! What OpenNote relies on, as checks that run on the imitation (`contract.rs`)
//! and on Microsoft's service (`live.rs`). One that passes on the first and
//! fails on the second shows what the imitation has wrong.
//!
//! They write only in the two sections they are given.
use super::stroke;
use opennote_core::{
    Error,
    doc::*,
    graph::{Client, Priority::Interactive},
    html,
    ink::{self, Stroke},
    merge::Op,
    sync::Worker,
};
use std::time::{Duration, Instant};

pub struct Place {
    pub w: Worker,
    /// Address of the interface, up to the version.
    pub graph: String,
    pub notebook: String,
    pub section: String,
    pub other: String,
    /// Between two looks at the service.
    pub pause: Duration,
    /// How long a change may take to show.
    pub patience: Duration,
}

type Check = Result<(), String>;

macro_rules! ensure {
    ($ok:expr, $($why:tt)+) => {
        if !$ok {
            return Err(format!($($why)+));
        }
    };
}

/// What it checks, and how.
type Named = (&'static str, fn(&mut Place) -> Check);

pub const CHECKS: &[Named] = &[
    ("notebooks and sections are listed", listed),
    ("$expand works two levels deep, not three", expand),
    ("text and titles change in place, and the date settles", text),
    ("handwriting comes back as it was sent", handwriting),
    ("handwriting added to an existing page is ignored", added_ink),
    ("writing on a page replaces it once the new one is complete", replaced),
    ("a page moves to another section", moved),
    ("a page changed elsewhere is kept", kept),
    ("pictures are added 25 at a time, and stay in a new version", pictures),
    ("a deleted page is gone", deleted),
];

impl Place {
    fn client(&self) -> &Client {
        &self.w.client
    }

    /// Wait for the request limit rather than fail on it.
    pub fn ask<T>(&self, f: impl Fn(&Client) -> opennote_core::Result<T>) -> Result<T, String> {
        let start = Instant::now();
        loop {
            match f(self.client()) {
                Err(Error::Budget | Error::Offline(_)) if start.elapsed() < self.patience => {
                    std::thread::sleep(self.pause.max(Duration::from_millis(10)));
                }
                r => return r.map_err(|e| e.to_string()),
            }
        }
    }

    /// Look until it is so, or say what was waited for.
    fn until(&self, what: &str, f: impl Fn(&Self) -> Result<bool, String>) -> Check {
        let start = Instant::now();
        while !f(self)? {
            ensure!(start.elapsed() < self.patience, "waited in vain until {what}");
            std::thread::sleep(self.pause);
        }
        Ok(())
    }

    fn there(&self, id: &str) -> Result<bool, String> {
        self.ask(|c| match c.stamp(id) {
            Err(Error::Http(404, _)) => Ok(false),
            r => r.map(|_| true),
        })
    }

    fn read(&self, id: &str) -> Result<Doc, String> {
        Ok(html::parse(&self.ask(|c| c.content(Interactive, id))?))
    }

    fn page(&self, id: &str) -> Result<Doc, String> {
        self.w.store.page(id).map_err(|e| e.to_string())?.ok_or(format!("no page {id} here"))
    }

    /// The only page here with this title, which has no other id than its real one.
    fn find(&self, section: &str, title: &str) -> Result<String, String> {
        let v = self.w.store.pages(section).map_err(|e| e.to_string())?;
        let v: Vec<_> = v.into_iter().filter(|p| p.title == title).collect();
        ensure!(v.len() == 1, "{} pages “{title}” here instead of one", v.len());
        Ok(v[0].id.clone())
    }

    /// Send until nothing waits.
    fn send(&mut self) -> Check {
        let start = Instant::now();
        loop {
            match self.w.push_all() {
                Ok(()) | Err(Error::Budget | Error::Offline(_)) => {}
                Err(e) => return Err(e.to_string()),
            }
            let left = self.w.store.pending_count().map_err(|e| e.to_string())?;
            if left == 0 {
                return Ok(());
            }
            let why = self.w.store.errors().ok().flatten().unwrap_or("no reason given".into());
            ensure!(start.elapsed() < self.patience, "{left} pages were not sent: {why}");
            std::thread::sleep(self.pause);
        }
    }

    fn edit(&mut self, id: &str, f: impl Fn(&mut Doc)) -> Check {
        let was = self.page(id)?;
        let mut d = was.clone();
        f(&mut d);
        let known = self.w.store.save_local(id, &was, &d).map_err(|e| e.to_string())?;
        ensure!(known, "the page {id} is not here any more");
        Ok(())
    }

    /// A page on the service with a line of text and this ink.
    fn make(&mut self, title: &str, ink: &[Stroke]) -> Result<String, String> {
        let mut d = Doc::blank(title);
        d.items[0].units[0].body = super::line("first line");
        d.ink = ink.to_vec();
        self.w.store.add_pages(&self.section, &[d]).map_err(|e| e.to_string())?;
        self.send()?;
        self.find(&self.section, title)
    }

    /// Change the title as another program would.
    fn elsewhere(&self, id: &str, title: &str) -> Check {
        let was = self.ask(|c| c.stamp(id))?;
        let op = Op { target: "title".into(), action: "replace", position: None, content: title.into() };
        self.ask(|c| c.patch(id, std::slice::from_ref(&op), &[]))?;
        self.until("the new title shows", |p| Ok(p.read(id)?.title == title))?;
        self.until("the date changes", |p| Ok(p.ask(|c| c.stamp(id))? != was))
    }
}

fn has(d: &Doc, text: &str) -> bool {
    d.units().flat_map(|u| u.lines()).any(|l| l.text() == text)
}

fn listed(p: &mut Place) -> Check {
    p.until("both sections are listed in their notebook", |p| {
        let nodes = p.ask(|c| c.nodes(Interactive))?;
        // Perhaps in a group of sections.
        let top = |id: &str| {
            let mut at = nodes.iter().find(|n| n.id == id)?;
            while let Some(up) = nodes.iter().find(|n| n.id == at.parent) {
                at = up;
            }
            Some(at.id.clone())
        };
        Ok([&p.section, &p.other].iter().all(|s| top(s).as_ref() == Some(&p.notebook)))
    })?;
    p.ask(|c| c.pages(Interactive, &p.section)).map(|_| ())
}

fn expand(p: &mut Place) -> Check {
    let deep = "notebooks?$expand=sections,sectionGroups($expand=sections,sectionGroups($expand=sections))";
    let r = p.ask(|c| match c.get(&format!("{}/me/onenote/{deep}", p.graph)) {
        Err(Error::Http(s, _)) => Ok(Some(s)),
        r => r.map(|_| None),
    })?;
    ensure!(r == Some(400), "three levels gave {r:?} instead of error 400");
    Ok(())
}

fn text(p: &mut Place) -> Check {
    let id = p.make("Text", &[])?;
    let was = p.ask(|c| c.stamp(&id))?;
    p.edit(&id, |d| {
        d.title = "Text & more".into();
        d.items[0].units[0].body = super::line("changed line");
        d.items[0].units.push(Unit { id: "new:1".into(), body: super::line("second line") });
    })?;
    p.send()?;
    p.until("the text shows", |p| {
        let d = p.read(&id)?;
        Ok(d.title == "Text & more" && has(&d, "changed line") && has(&d, "second line") && !has(&d, "first line"))
    })?;
    p.until("the date changes", |p| Ok(p.ask(|c| c.stamp(&id))? != was))?;
    let one = p.ask(|c| c.stamp(&id))?;
    std::thread::sleep(p.pause * 3);
    let two = p.ask(|c| c.stamp(&id))?;
    ensure!(one == two, "the date still changed after the text showed: {one}, then {two}");
    p.until("the list has the new title", |p| {
        let v = p.ask(|c| c.pages(Interactive, &p.section))?;
        Ok(v.iter().any(|q| q.id == id && q.title == "Text & more"))
    })
}

fn handwriting(p: &mut Place) -> Check {
    // Also far down the page, beyond what 16 bits hold.
    let mut far = stroke(2000);
    far.pts.iter_mut().for_each(|q| q.1 += 40000);
    let sent = [stroke(100), stroke(3000), far];
    let id = p.make("Ink", &sent)?;
    let got = p.read(&id)?;
    ensure!(got.ink.len() == 3, "{} strokes of 3 came back", got.ink.len());
    ensure!(ink::covers(&got.ink, &sent), "the strokes changed on the way");
    ensure!(has(&got, "first line"), "the text is missing");
    Ok(())
}

fn added_ink(p: &mut Place) -> Check {
    let id = p.make("Added ink", &[stroke(100)])?;
    p.ask(|c| c.try_patch_ink(&id, &[stroke(5000)]))?;
    // Wherever the service puts it.
    p.until("the text sent along shows", |p| Ok(p.ask(|c| c.content(Interactive, &id))?.contains("patched")))?;
    let n = p.read(&id)?.ink.len();
    ensure!(n == 1, "there are {n} strokes now: pages may no longer have to be replaced");
    Ok(())
}

fn replaced(p: &mut Place) -> Check {
    let old = p.make("Replaced", &[stroke(100)])?;
    p.edit(&old, |d| d.ink.push(stroke(3000)))?;
    p.send()?;
    let new = p.find(&p.section, "Replaced")?;
    ensure!(new != old, "the page was not written again");
    let got = p.read(&new)?;
    ensure!(
        ink::covers(&got.ink, &[stroke(100), stroke(3000)]) && has(&got, "first line"),
        "the new page lacks something"
    );
    p.until("the old page is gone", |p| Ok(!p.there(&old)?))
}

fn moved(p: &mut Place) -> Check {
    let old = p.make("Moved", &[stroke(100)])?;
    let to = p.other.clone();
    let r = p.w.store.move_page(&old, &to).map_err(|e| e.to_string())?;
    ensure!(r.is_some(), "the page cannot be moved");
    p.send()?;
    let new = p.find(&to, "Moved")?;
    p.until("the page is listed in the other section", |p| {
        Ok(p.ask(|c| c.pages(Interactive, &p.other))?.iter().any(|q| q.id == new))
    })?;
    ensure!(p.read(&new)?.ink.len() == 1, "the ink did not come along");
    p.until("the old page is gone", |p| Ok(!p.there(&old)?))
}

fn kept(p: &mut Place) -> Check {
    let old = p.make("Both", &[stroke(100)])?;
    p.elsewhere(&old, "Both, changed elsewhere")?;
    p.edit(&old, |d| d.ink.push(stroke(3000)))?;
    p.send()?;
    let new = p.find(&p.section, "Both (OpenNote)")?;
    ensure!(p.read(&new)?.ink.len() == 2, "our version is not complete");
    ensure!(p.there(&old)?, "the version from elsewhere was deleted");
    ensure!(p.read(&old)?.title == "Both, changed elsewhere", "the version from elsewhere was changed");
    Ok(())
}

fn pictures(p: &mut Place) -> Check {
    const COUNT: usize = 32;
    let mut d = Doc::blank("Pictures");
    for k in 0..COUNT {
        let c = image::Rgb([k as u8 * 7, 90, 200]);
        let mut png = std::io::Cursor::new(vec![]);
        let picture = image::RgbImage::from_pixel(64, 48, c);
        picture.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
        let src = p.w.store.keep_file(png.get_ref()).map_err(|e| e.to_string())?;
        let body = Body::Opaque(View::Image { src, w: 64.0, h: 48.0, alt: format!("picture {k}") });
        let units = vec![Unit { id: format!("new:{k}"), body }];
        let y = 160.0 + k as f32 * 60.0;
        d.items.push(Item { id: format!("new:i{k}"), x: 48.0, y, w: 64.0, outline: false, units });
    }
    d.ink.push(stroke(9000));
    p.w.store.add_pages(&p.section, &[d]).map_err(|e| e.to_string())?;
    let whole = |p: &Place, id: &str| -> Check {
        let got = p.read(id)?;
        let n = got.attachments().len();
        ensure!(n == COUNT && html::waiting_pictures(&got).is_empty(), "{n} of {COUNT} pictures arrived");
        Ok(())
    };
    p.send()?;
    let old = p.find(&p.section, "Pictures")?;
    whole(p, &old)?;
    ensure!(p.w.sending.at_once >= 25, "only {} pictures were taken at once", p.w.sending.at_once);
    p.edit(&old, |d| d.ink.push(stroke(12000)))?;
    p.send()?;
    let new = p.find(&p.section, "Pictures")?;
    ensure!(new != old, "the page was not written again");
    whole(p, &new)
}

fn deleted(p: &mut Place) -> Check {
    let id = p.make("Deleted", &[])?;
    p.w.store.delete_page(&id).map_err(|e| e.to_string())?;
    p.send()?;
    p.until("the page is gone", |p| Ok(!p.there(&id)?))
}
