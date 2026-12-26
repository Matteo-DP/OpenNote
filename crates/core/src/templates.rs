//! Pages to start from.
use crate::{doc::*, html};

/// Name, paper (see the lines in the View tab), and content.
pub const TEMPLATES: [(&str, &str, &str); 5] = [
    ("Lined paper", "college", ""),
    ("Graph paper", "grid", ""),
    (
        "Lecture notes",
        "college",
        r#"<div style="left:48px;top:120px;width:180px"><h2>Questions</h2><p></p></div>
           <div style="left:250px;top:120px;width:560px"><h2>Notes</h2><p></p></div>
           <div style="left:48px;top:900px;width:762px"><h2>Summary</h2><p></p></div>"#,
    ),
    (
        "Meeting",
        "",
        r#"<div style="left:48px;top:120px;width:624px"><h2>Present</h2><ul><li></li></ul><h2>Agenda</h2><ol><li></li></ol>
           <h2>Decisions</h2><ul><li></li></ul><h2>Actions</h2><p data-tag="to-do"></p></div>"#,
    ),
    (
        "To-do list",
        "",
        r#"<div style="left:48px;top:120px;width:624px"><h2>Today</h2><p data-tag="to-do"></p><p data-tag="to-do"></p>
           <h2>This week</h2><p data-tag="to-do"></p><h2>Later</h2><p data-tag="to-do"></p></div>"#,
    ),
];

/// The page of a template, with the ids that new blocks have.
pub fn page(content: &str) -> Doc {
    if content.is_empty() {
        return Doc::blank("");
    }
    // Every element needs an id to be read as something that can be edited.
    let (mut out, mut n) = (String::new(), 0);
    for (i, part) in content.split('<').enumerate() {
        if i > 0 {
            out.push('<');
        }
        let name = part.chars().take_while(|c| c.is_ascii_alphanumeric()).count();
        out.push_str(&part[..name]);
        if name > 0 {
            n += 1;
            out.push_str(&format!(" id=\"new:t{n}\""));
        }
        out.push_str(&part[name..]);
    }
    html::parse(&format!("<html><head><title></title></head><body data-absolute-enabled=\"true\">{out}</body></html>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_can_be_edited_in_full() {
        for (name, _, content) in TEMPLATES {
            let d = page(content);
            assert!(!d.items.is_empty() && d.items.iter().all(|i| i.outline), "{name}");
            assert!(d.units().all(|u| !u.is_opaque()), "{name}: {d:?}");
        }
        let d = page(TEMPLATES[2].2);
        assert_eq!((d.items.len(), d.items[1].x), (3, 250.0));
        let d = page(TEMPLATES[4].2);
        assert_eq!(d.units().flat_map(|u| u.lines()).filter(|l| l.todo() == Some(false)).count(), 4);
    }
}
