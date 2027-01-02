//! Turns local edits into the smallest set of service updates.
//!
//! Rules: never touch opaque units, never overwrite a unit that changed on the
//! server since we last saw it (keep both versions), never lose local text.
use crate::{doc::*, html, ink};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Op {
    pub target: String,
    pub action: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<&'static str>,
    pub content: String,
}

/// Longest common subsequence as index pairs, after trimming equal ends.
fn lcs(n: usize, m: usize, eq: impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
    let mut pre = 0;
    while pre < n && pre < m && eq(pre, pre) {
        pre += 1;
    }
    let mut suf = 0;
    while suf < n - pre && suf < m - pre && eq(n - 1 - suf, m - 1 - suf) {
        suf += 1;
    }
    let (a, b) = (n - pre - suf, m - pre - suf);
    let mut out: Vec<_> = (0..pre).map(|i| (i, i)).collect();
    if a > 0 && b > 0 && a.saturating_mul(b) <= 4_000_000 {
        let w = b + 1;
        let mut t = vec![0u32; (a + 1) * w];
        for i in (0..a).rev() {
            for j in (0..b).rev() {
                t[i * w + j] = if eq(pre + i, pre + j) {
                    t[(i + 1) * w + j + 1] + 1
                } else {
                    t[(i + 1) * w + j].max(t[i * w + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a && j < b {
            if eq(pre + i, pre + j) {
                out.push((pre + i, pre + j));
                i += 1;
                j += 1;
            } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    out.extend((0..suf).rev().map(|k| (n - 1 - k, m - 1 - k)));
    out
}

/// Match units of `a` to units of `b`: by id, then by content in order.
fn align<'b>(a: &Doc, b: &'b Doc, loose: bool) -> HashMap<String, &'b Unit> {
    let by_id: HashMap<&str, &Unit> = b.units().map(|u| (u.id.as_str(), u)).collect();
    let mut map: HashMap<String, &Unit> = HashMap::new();
    let mut used = HashSet::new();
    for u in a.units().filter(|u| !u.id.is_empty()) {
        if let Some(f) = by_id.get(u.id.as_str()) {
            map.insert(u.id.clone(), f);
            used.insert(f.id.as_str());
        }
    }
    let left: Vec<&Unit> = a.units().filter(|u| !u.id.is_empty() && !map.contains_key(&u.id)).collect();
    let right: Vec<&'b Unit> = b.units().filter(|u| !u.id.is_empty() && !used.contains(u.id.as_str())).collect();
    let text = |u: &Unit| {
        let mut s = String::new();
        match &u.body {
            // The service may reword descriptions; match these by order.
            Body::Opaque(View::Image { .. }) => s.push_str("\u{1}image"),
            Body::Opaque(View::File { .. }) => s.push_str("\u{1}file"),
            _ => u.plain(&mut s),
        }
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let (lt, rt): (Vec<_>, Vec<_>) = if loose {
        (left.iter().map(|u| text(u)).collect(), right.iter().map(|u| text(u)).collect())
    } else {
        (vec![], vec![])
    };
    for (i, j) in lcs(left.len(), right.len(), |i, j| if loose { lt[i] == rt[j] } else { left[i].same(right[j]) }) {
        map.insert(left[i].id.clone(), right[j]);
    }
    map
}

/// Old id to new id, for carrying local edits over to a fresh server copy.
pub fn remap(old: &Doc, fresh: &Doc) -> HashMap<String, String> {
    let mut m: HashMap<String, String> =
        align(old, fresh, true).into_iter().filter(|(k, v)| *k != v.id).map(|(k, v)| (k, v.id.clone())).collect();
    for kind in [true, false] {
        let of = |d: &'_ Doc| d.items.iter().filter(|i| i.outline == kind).map(|i| i.id.clone()).collect::<Vec<_>>();
        for (a, b) in of(old).into_iter().zip(of(fresh)) {
            if a != b && a.starts_with("new:") {
                m.insert(a, b);
            }
        }
    }
    m
}

pub fn apply_ids(d: &mut Doc, m: &HashMap<String, String>) {
    let fix = |id: &mut String| {
        if let Some(n) = m.get(id) {
            *id = n.clone();
        }
    };
    for i in &mut d.items {
        fix(&mut i.id);
        i.units.iter_mut().for_each(|u| fix(&mut u.id));
    }
}

/// `local` was edited starting from `prev`, but the server copy is now `fresh`.
/// Returns an equivalent (base, local) pair that uses the ids in `fresh`.
/// Units that differ in `fresh` keep their old text in the base, so `plan`
/// still sees them as server-side changes and does not revert them.
pub fn rebase(prev: &Doc, local: &Doc, fresh: &Doc) -> (Doc, Doc) {
    let ids = remap(prev, fresh);
    let (mut base, mut local) = (prev.clone(), local.clone());
    apply_ids(&mut base, &ids);
    apply_ids(&mut local, &ids);
    let text = |u: &Unit| {
        let mut s = String::new();
        u.plain(&mut s);
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let server: HashMap<&str, &Unit> = fresh.units().map(|u| (u.id.as_str(), u)).collect();
    // Adopt the server's spelling of styles where the text agrees.
    let mut adopted: HashMap<String, (Unit, &Unit)> = HashMap::new();
    // Resources belong to one version of the page: use the new addresses.
    for u in [&mut base, &mut local].into_iter().flat_map(|d| &mut d.items).flat_map(|i| &mut i.units) {
        // Without an id there is no telling which picture is which.
        let new = server.get(u.id.as_str()).filter(|f| !f.id.is_empty()).map(|f| &f.body);
        if let (Body::Opaque(old), Some(Body::Opaque(new))) = (&mut u.body, new)
            && std::mem::discriminant(old) == std::mem::discriminant(new)
        {
            old.clone_from(new);
        }
    }
    for b in base.items.iter_mut().flat_map(|i| &mut i.units) {
        if let Some(f) = server.get(b.id.as_str()).filter(|f| !f.is_opaque() && !f.same(b) && text(f) == text(b)) {
            let old = std::mem::replace(b, (*f).clone());
            adopted.insert(old.id.clone(), (old, f));
        }
    }
    for l in local.items.iter_mut().flat_map(|i| &mut i.units) {
        if let Some((_, f)) = adopted.get(&l.id).filter(|(old, _)| old.same(l)) {
            *l = (*f).clone();
        }
    }
    if local.title == prev.title {
        local.title.clone_from(&fresh.title);
        base.title.clone_from(&fresh.title);
    }
    local.ink = ink::merge(&prev.ink, &local.ink, &fresh.ink);
    base.ink.clone_from(&fresh.ink);
    (base, local)
}

/// Whether `local` differs from `base` in a way the service cannot change in
/// place: blocks added, moved, resized or taken away. Text, lists, tables and
/// pictures added between paragraphs can be sent as updates.
pub fn structural(base: &Doc, local: &Doc) -> bool {
    let place = |a: &Item, b: &Item| {
        a.id == b.id
            && a.outline == b.outline
            && [(a.x, b.x), (a.y, b.y), (a.w, b.w)].iter().all(|(a, b)| (a - b).abs() <= 1.0)
    };
    let fixed = |i: &Item, new: bool| -> Vec<Unit> {
        i.units.iter().filter(|u| u.is_opaque() && !(new && i.outline && u.is_added())).cloned().collect()
    };
    base.items.len() != local.items.len()
        || base.items.iter().zip(&local.items).any(|(a, b)| !place(a, b) || fixed(a, false) != fixed(b, true))
}

/// Plan the update that applies the `base` → `local` edits on top of `fresh`.
pub fn plan(base: &Doc, local: &Doc, fresh: &Doc) -> Vec<Op> {
    let mut inserts = vec![];
    let mut replaces = vec![];
    if local.title != base.title {
        replaces.push(Op::title(&local.title));
    }
    let map = align(base, fresh, false);
    let empty = Item::default();
    for li in local.items.iter().filter(|i| i.outline) {
        let bi = base.items.iter().find(|b| b.id == li.id).unwrap_or(&empty);
        // Keep ids only while they appear in base order; moved units are new.
        let pos: HashMap<&str, usize> =
            bi.units.iter().enumerate().filter(|(_, u)| !u.id.is_empty()).map(|(i, u)| (u.id.as_str(), i)).collect();
        let mut kept: Vec<(Option<usize>, &Unit)> = vec![];
        let mut next = 0;
        for u in &li.units {
            let p = pos.get(u.id.as_str()).copied().filter(|p| *p >= next);
            if let Some(p) = p {
                next = p + 1;
            } else if u.is_opaque() && !u.is_added() {
                continue;
            }
            kept.push((p, u));
        }

        let mut anchor: Option<&str> = None;
        let mut pending: Vec<&Unit> = vec![]; // inserts with no anchor before them
        let mut i = 0;
        let mut at = 0; // next base position
        loop {
            // One gap: new units, then the next kept unit (or the end).
            let start = i;
            while i < kept.len() && kept[i].0.is_none() {
                i += 1;
            }
            let mut fresh_units = kept[start..i].iter().map(|k| k.1);
            let stop = kept.get(i).and_then(|k| k.0).unwrap_or(bi.units.len());
            let mut extra: Vec<&Unit> = vec![];
            for b in &bi.units[at..stop] {
                // Deleted locally. The service cannot delete, so reuse the slot.
                let Some(f) = map.get(&b.id).filter(|f| !b.is_opaque() && f.same(b)) else { continue };
                match fresh_units.next() {
                    Some(n) => replaces.push(replace(&f.id, n)),
                    None if b.is_blank() => {}
                    None => replaces.push(Op {
                        target: f.id.clone(),
                        action: "replace",
                        position: None,
                        content: "<p></p>".into(),
                    }),
                }
                insert(&mut inserts, &mut pending, &mut anchor, &f.id);
            }
            extra.extend(fresh_units);
            flush(&mut inserts, &mut pending, &mut extra, anchor);
            let Some(&(Some(p), u)) = kept.get(i) else { break };
            let b = &bi.units[p];
            match map.get(&b.id) {
                Some(f) => {
                    insert(&mut inserts, &mut pending, &mut anchor, &f.id);
                    if !b.is_opaque() && !u.is_opaque() && !u.same(b) && !u.same(f) {
                        if f.same(b) {
                            replaces.push(replace(&f.id, u));
                        } else {
                            extra.push(u); // changed on both sides: keep both
                        }
                    }
                }
                None if !u.is_opaque() && !u.same(b) => extra.push(u),
                None => {}
            }
            flush(&mut inserts, &mut pending, &mut extra, anchor);
            at = p + 1;
            i += 1;
        }
        if !pending.is_empty() {
            let known = fresh.items.iter().any(|f| f.id == li.id && !f.id.is_empty());
            inserts.push(Op {
                target: if known { li.id.clone() } else { "body".into() },
                action: "append",
                position: None,
                content: render_all(&pending),
            });
        }
    }
    // The service refuses to add something beside a block that it replaces in
    // the same update, so then the replacement brings that along.
    inserts.retain(|i: &Op| {
        let Some(r) = replaces.iter_mut().find(|r| r.target == i.target && i.action == "insert") else { return true };
        match i.position {
            Some("before") => r.content.insert_str(0, &i.content),
            _ => r.content.push_str(&i.content),
        }
        false
    });
    // Inserts first: they refer to ids that a replace may retire.
    inserts.extend(replaces);
    inserts
}

impl Op {
    /// The service takes a title as plain text, unlike all other content.
    pub fn title(t: &str) -> Op {
        Op { target: "title".into(), action: "replace", position: None, content: t.into() }
    }
}

fn render_all(us: &[&Unit]) -> String {
    let mut s = String::new();
    us.iter().for_each(|u| html::render(u, &mut s));
    s
}

fn replace(target: &str, u: &Unit) -> Op {
    Op { target: target.into(), action: "replace", position: None, content: render_all(&[u]) }
}

/// Move the anchor to `id`, placing units that had no anchor in front of it.
fn insert<'a>(ops: &mut Vec<Op>, pending: &mut Vec<&Unit>, anchor: &mut Option<&'a str>, id: &'a str) {
    if !pending.is_empty() {
        ops.push(Op { target: id.into(), action: "insert", position: Some("before"), content: render_all(pending) });
        pending.clear();
    }
    *anchor = Some(id);
}

fn flush<'a>(ops: &mut Vec<Op>, pending: &mut Vec<&'a Unit>, extra: &mut Vec<&'a Unit>, anchor: Option<&str>) {
    if extra.is_empty() {
        return;
    }
    match anchor {
        None => pending.append(extra),
        Some(a) => {
            // Everything after one anchor goes in one op, in reading order.
            let content = render_all(extra);
            match ops.iter_mut().find(|o| o.target == a && o.position == Some("after")) {
                Some(o) => o.content.push_str(&content),
                None => ops.push(Op { target: a.into(), action: "insert", position: Some("after"), content }),
            }
            extra.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(body: &str) -> Doc {
        html::parse(&format!("<head><title>T</title></head><body><div id=\"d\">{body}</div></body>"))
    }
    fn p(id: &str, t: &str) -> String {
        format!("<p id=\"{id}\">{t}</p>")
    }
    fn unit(id: &str, t: &str) -> Unit {
        let mut l = Line::default();
        l.push(t, Style::default());
        Unit { id: id.into(), body: Body::Text(l) }
    }
    fn brief(ops: &[Op]) -> Vec<String> {
        ops.iter().map(|o| format!("{} {} {} {}", o.action, o.position.unwrap_or("-"), o.target, o.content)).collect()
    }

    #[test]
    fn no_edit_no_ops() {
        let b = page(&(p("a", "1") + &p("b", "2")));
        assert!(plan(&b, &b, &b).is_empty());
        // Even when the server moved on or regenerated ids.
        assert!(plan(&b, &b, &page(&p("z", "other"))).is_empty());
    }

    #[test]
    fn edit_insert_delete() {
        let b = page(&(p("a", "1") + &p("b", "2") + &p("c", "3")));
        let mut l = b.clone();
        l.items[0].units =
            vec![unit("new:0", "zero"), unit("a", "one"), unit("new:1", "x"), unit("new:2", "y"), unit("c", "3")];
        assert_eq!(
            brief(&plan(&b, &l, &b)),
            [
                // Nothing is added beside a block that is replaced.
                "replace - a <p>zero</p><p>one</p>",
                "replace - b <p>x</p><p>y</p>",
            ]
        );
    }

    #[test]
    fn titles_are_sent_as_plain_text() {
        let b = page(&p("a", "1"));
        let l = Doc { title: "A & B <c>".into(), ..b.clone() };
        assert_eq!(brief(&plan(&b, &l, &b)), ["replace - title A & B <c>"]);
    }

    #[test]
    fn tables_are_replaced_whole_and_pictures_added_in_place() {
        let b = page(&format!("{}<table id=\"t\"><tr><td>1</td></tr></table><img id=\"i\" src=\"u\" />", p("a", "x")));
        let mut l = b.clone();
        let Body::Table(t) = &mut l.items[0].units[1].body else { panic!() };
        t.rows[0][0].lines[0].push("2", Style::default());
        let pic = View::Image { src: format!("{LOCAL_FILE}ab"), w: 9.0, h: 8.0, alt: "n".into() };
        l.items[0].units.insert(1, Unit { id: "new:p".into(), body: Body::Opaque(pic) });
        assert!(!structural(&b, &l));
        assert_eq!(
            brief(&plan(&b, &l, &b)),
            [
                r#"insert after a <img src="name:fab" alt="n" width="9" height="8" />"#,
                r#"replace - t <table border="0"><tr><td>12</td></tr></table>"#,
            ]
        );
    }

    #[test]
    fn moving_and_removing_blocks_is_structural() {
        let b = page(&format!("{}<img id=\"i\" src=\"u\" width=\"5\" />", p("a", "x")));
        assert!(!structural(&b, &b));
        let change = |f: &dyn Fn(&mut Doc)| {
            let mut l = b.clone();
            f(&mut l);
            structural(&b, &l)
        };
        assert!(change(&|d| d.items[0].x += 20.0));
        assert!(!change(&|d| d.items[0].y += 0.5), "rounding is not a move");
        assert!(change(&|d| drop(d.items[0].units.pop())));
        assert!(change(&|d| d.items.push(Item { id: "new:1".into(), outline: true, ..Item::default() })));
        assert!(change(&|d| {
            let Body::Opaque(View::Image { w, .. }) = &mut d.items[0].units[1].body else { panic!() };
            *w = 50.0;
        }));
        assert!(!change(&|d| d.items[0].units[0] = unit("a", "other text")));
    }

    #[test]
    fn conflict_keeps_both() {
        let b = page(&p("a", "1"));
        let mut l = b.clone();
        l.items[0].units[0] = unit("a", "mine");
        assert_eq!(brief(&plan(&b, &l, &page(&p("a", "theirs")))), ["insert after a <p>mine</p>"]);
        // Deleted remotely: the edit survives as a new paragraph.
        assert_eq!(brief(&plan(&b, &l, &page(""))), ["append - d <p>mine</p>"]);
    }

    #[test]
    fn regenerated_ids_are_followed() {
        let b = page(&(p("a", "1") + &p("b", "2")));
        let f = page(&(p("a2", "1") + &p("b2", "2")));
        let mut l = b.clone();
        l.items[0].units[1] = unit("b", "two");
        assert_eq!(brief(&plan(&b, &l, &f)), ["replace - b2 <p>two</p>"]);
        assert_eq!(remap(&b, &f)["b"], "b2");
    }

    #[test]
    fn opaque_is_never_touched() {
        let b = page(&(p("a", "1") + "<img id=\"t\" src=\"u\" />"));
        let mut l = b.clone();
        l.items[0].units.truncate(1);
        assert!(plan(&b, &l, &b).is_empty());
    }

    #[test]
    fn moved_unit_is_not_lost() {
        let b = page(&(p("a", "1") + &p("b", "2")));
        let mut l = b.clone();
        l.items[0].units.swap(0, 1);
        let ops = brief(&plan(&b, &l, &b));
        assert_eq!(ops, ["insert after b <p>1</p>", "replace - a <p></p>"]);
    }

    #[test]
    fn pictures_get_new_addresses_but_are_never_mixed_up() {
        let pics = |a: &str, b: &str, ids: [&str; 2]| {
            page(&format!("<img id=\"{}\" src=\"{a}\" /><object id=\"{}\" data=\"{b}\"></object>", ids[0], ids[1]))
        };
        let old = pics("u1", "u2", ["i", "o"]);
        // New ids: matched by order and kind.
        let (b, l) = rebase(&old, &old, &pics("v1", "v2", ["i2", "o2"]));
        assert_eq!((b.attachments(), l.attachments()), (vec!["v1", "v2"], vec!["v1", "v2"]));
        // No ids at all: keep what we have rather than guess.
        let none = pics("u1", "u2", ["", ""]);
        let (_, l) = rebase(&none, &none, &pics("v1", "v2", ["", ""]));
        assert_eq!(l.attachments(), ["u1", "u2"]);
        // An id that now names something else.
        let (_, l) = rebase(&old, &old, &pics("v1", "v2", ["o", "i"]));
        assert_eq!(l.attachments(), ["u1", "u2"]);
    }
}
