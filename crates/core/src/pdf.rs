//! Import a PDF as pages to write on.
//!
//! Poppler's command line tools do the rendering, in separate processes: a
//! damaged or hostile file cannot take the application down.
use crate::{Error, Result, doc::*, store::Store};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Picture data per page. The service takes about 4 MB per request; the rest
/// is room for handwriting.
pub const PICTURE_BUDGET: usize = 2_600_000;
/// Keeps pages short enough to scroll and quick to send.
const MAX_PER_PAGE: usize = 12;
/// Slide width in page pixels, and in picture pixels (sharp at 2x).
const WIDTH: f32 = 800.0;
const RENDER_WIDTH: u32 = 1600;
const TOP: f32 = 120.0;
const GAP: f32 = 24.0;

struct Slide {
    src: String,
    size: usize,
    height: f32,
    text: String,
}

fn tool(name: &str) -> Command {
    let mut c = Command::new(name);
    c.stdin(Stdio::null());
    c
}

fn run(mut c: Command) -> Result<Vec<u8>> {
    let o = c.output().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Error::Other("importing PDFs needs the poppler tools (pdftoppm)".into()),
        _ => e.into(),
    })?;
    if o.status.success() {
        return Ok(o.stdout);
    }
    let why = String::from_utf8_lossy(&o.stderr);
    Err(Error::Other(format!("this PDF cannot be read: {}", why.lines().next().unwrap_or("unknown error"))))
}

fn page_count(pdf: &Path) -> Result<usize> {
    let mut c = tool("pdfinfo");
    c.arg(pdf);
    String::from_utf8_lossy(&run(c)?)
        .lines()
        .find_map(|l| l.strip_prefix("Pages:")?.trim().parse().ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::Other("this PDF has no pages".into()))
}

/// Text per page, used to find slides by searching.
fn texts(pdf: &Path) -> Vec<String> {
    let mut c = tool("pdftotext");
    c.args(["-enc", "UTF-8"]).arg(pdf).arg("-");
    let all = run(c).unwrap_or_default();
    String::from_utf8_lossy(&all)
        .split('\u{c}')
        .map(|t| {
            let clean: String = t.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
            clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(3000).collect()
        })
        .collect()
}

/// Render every page to a JPEG in `dir`, several at a time.
fn render(pdf: &Path, dir: &Path, count: usize) -> Result<Vec<PathBuf>> {
    let jobs = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4).min(count);
    let mut running = vec![];
    for j in 0..jobs {
        let (first, last) = (count * j / jobs + 1, count * (j + 1) / jobs);
        let mut c = tool("pdftoppm");
        c.args(["-jpeg", "-jpegopt", "quality=82", "-scale-to-x", &RENDER_WIDTH.to_string(), "-scale-to-y", "-1"])
            .args(["-f", &first.to_string(), "-l", &last.to_string()])
            .arg(pdf)
            .arg(dir.join("s"));
        running.push(std::thread::spawn(move || run(c)));
    }
    for r in running {
        r.join().map_err(|_| Error::Other("rendering failed".into()))??;
    }
    let mut out: Vec<(usize, PathBuf)> = std::fs::read_dir(dir)?
        .filter_map(|e| {
            let p = e.ok()?.path();
            Some((p.file_stem()?.to_str()?.strip_prefix("s-")?.parse().ok()?, p))
        })
        .collect();
    out.sort();
    if out.len() != count {
        return Err(Error::Other(format!("only {} of {count} pages could be read", out.len())));
    }
    Ok(out.into_iter().map(|p| p.1).collect())
}

/// Spread slides over pages, in order.
fn lay_out(name: &str, slides: Vec<Slide>) -> Vec<Doc> {
    let mut groups: Vec<Vec<Slide>> = vec![];
    let mut size = 0;
    for s in slides {
        match groups.last_mut() {
            Some(g) if g.len() < MAX_PER_PAGE && size + s.size <= PICTURE_BUDGET => {
                size += s.size;
                g.push(s);
            }
            _ => {
                size = s.size;
                groups.push(vec![s]);
            }
        }
    }
    let (many, mut first) = (groups.len() > 1, 1);
    groups
        .into_iter()
        .map(|g| {
            let last = first + g.len() - 1;
            let title = match (many, first == last) {
                (false, _) => name.to_string(),
                (true, true) => format!("{name}, {first}"),
                (true, false) => format!("{name}, {first}–{last}"),
            };
            first = last + 1;
            let mut d = Doc::blank(&title);
            // Room for typed notes, to the right of the slides.
            (d.items[0].x, d.items[0].w) = (48.0 + WIDTH + GAP, 320.0);
            let mut y = TOP;
            for (i, s) in g.into_iter().enumerate() {
                let body = Body::Opaque(View::Image { src: s.src, w: WIDTH, h: s.height, alt: s.text });
                let units = vec![Unit { id: format!("new:slide{i}"), body }];
                d.items.push(Item { id: format!("new:slide{i}"), x: 48.0, y, w: WIDTH, outline: false, units });
                y += s.height + GAP;
            }
            d
        })
        .collect()
}

/// Import a PDF into a section. Returns the new pages in order.
pub fn import(store: &mut Store, section: &str, pdf: &Path) -> Result<Vec<String>> {
    // An absolute path cannot be mistaken for an option.
    let pdf = std::path::absolute(pdf)?;
    let name = pdf.file_stem().map_or("PDF".into(), |n| n.to_string_lossy().into_owned());
    let count = page_count(&pdf)?;
    let dir = store.new_work_dir()?;
    let work = || -> Result<Vec<Slide>> {
        let texts = texts(&pdf);
        let mut slides = vec![];
        for (i, p) in render(&pdf, &dir, count)?.into_iter().enumerate() {
            let data = std::fs::read(&p)?;
            let (w, h) = image::image_dimensions(&p).map_err(|e| Error::Other(e.to_string()))?;
            slides.push(Slide {
                src: store.keep_file(&data)?,
                size: data.len(),
                height: (WIDTH * h as f32 / w.max(1) as f32).round(),
                text: texts.get(i).cloned().unwrap_or_default(),
            });
        }
        Ok(slides)
    };
    let slides = work();
    let _ = std::fs::remove_dir_all(&dir);
    store.add_pages(section, &lay_out(&name, slides?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    /// A minimal PDF with one line of text per page.
    pub fn sample(pages: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut at = vec![];
        let mut obj = |out: &mut Vec<u8>, body: String| {
            at.push(out.len());
            out.extend(format!("{} 0 obj\n{body}\nendobj\n", at.len()).bytes());
        };
        let kids: String = (0..pages).map(|i| format!("{} 0 R ", 4 + i * 2)).collect();
        obj(&mut out, "<</Type/Catalog/Pages 2 0 R>>".into());
        obj(&mut out, format!("<</Type/Pages/Count {pages}/Kids[{kids}]>>"));
        obj(&mut out, "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".into());
        for i in 0..pages {
            let text = format!("BT /F 40 Tf 60 200 Td (Glacier slide {}) Tj ET", i + 1);
            obj(
                &mut out,
                format!(
                    "<</Type/Page/Parent 2 0 R/MediaBox[0 0 640 360]/Resources<</Font<</F 3 0 R>>>>/Contents {} 0 R>>",
                    5 + i * 2
                ),
            );
            obj(&mut out, format!("<</Length {}>>stream\n{text}\nendstream", text.len()));
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).bytes());
        at.iter().for_each(|a| out.extend(format!("{a:010} 00000 n \n").bytes()));
        out.extend(format!("trailer<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF", at.len() + 1).bytes());
        out
    }

    #[test]
    fn slides_become_searchable_pages_in_order() {
        let dir = std::env::temp_dir().join(format!("quire-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Store::open(&dir.join("db")).unwrap();
        demo::seed(&mut s).unwrap();
        let file = dir.join("-Lecture.pdf"); // a name that looks like an option
        std::fs::write(&file, sample(14)).unwrap();
        let ids = import(&mut s, "s4", &file).unwrap();
        let docs: Vec<_> = ids.iter().map(|i| s.page(i).unwrap().unwrap()).collect();
        assert_eq!([&*docs[0].title, &*docs[1].title], ["-Lecture, 1–12", "-Lecture, 13–14"]);
        assert_eq!((docs[0].attachments().len(), docs[1].attachments().len()), (12, 2));
        assert_eq!((docs[0].items[2].y, docs[0].items[1].w), (TOP + 450.0 + GAP, WIDTH));
        assert!(docs[0].attachments().iter().all(|a| s.local_file(a).unwrap().exists()));
        let hits: Vec<_> = s.search("glacier 13", "", 9).unwrap().into_iter().map(|h| h.id).collect();
        assert_eq!(hits, [ids[1].clone()]);
        assert!(s.pages("s4").unwrap().iter().skip(1).map(|p| &p.id).eq(&ids));

        std::fs::write(&file, "not a pdf").unwrap();
        let before = s.pending_count().unwrap();
        assert!(import(&mut s, "s4", &file).unwrap_err().to_string().contains("cannot be read"));
        assert_eq!(s.pending_count().unwrap(), before, "a failed import leaves nothing behind");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn heavy_slides_get_more_pages() {
        let slide = |size| Slide { src: String::new(), size, height: 100.0, text: String::new() };
        let n = |sizes: &[usize]| {
            lay_out("x", sizes.iter().map(|s| slide(*s)).collect())
                .iter()
                .map(|d| d.items.len() - 1)
                .collect::<Vec<_>>()
        };
        assert_eq!(n(&[1_000_000; 5]), [2, 2, 1]);
        assert_eq!(n(&[9_000_000, 10]), [1, 1]);
        assert_eq!(lay_out("x", vec![slide(1)])[0].title, "x");
    }
}
