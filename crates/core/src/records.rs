//! Our own notebooks as records: small things that are saved, sent and merged
//! one by one. A page is a record for itself and one for every box, paragraph
//! and stroke on it. No storage and no network here.
use crate::{
    Result,
    doc::{Body, Doc, Item, Unit, fresh_id},
    ink::Stroke,
    order,
    store::{NodeKind, is_own},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::value::RawValue;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, hash_map::Entry},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A notebook, section group or section.
    Node = 0,
    Page = 1,
    /// A text box, or a picture or file with a place of its own.
    Item = 2,
    /// A paragraph, list, table or picture in a box.
    Unit = 3,
    Stroke = 4,
}

impl Kind {
    pub fn of(n: u8) -> Kind {
        [Kind::Node, Kind::Page, Kind::Item, Kind::Unit, Kind::Stroke][n.min(4) as usize]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// The page it is on; for a page its own id, for a node nothing.
    pub page: String,
    pub kind: Kind,
    pub id: String,
    /// Where it comes among its like, see `order`.
    pub ord: String,
    /// JSON, passed on as it is.
    #[serde(serialize_with = "raw", deserialize_with = "text")]
    pub value: String,
    pub gone: bool,
    /// The server numbers all changes. 0: not there yet.
    #[serde(default)]
    pub rev: u64,
    /// When the server got it, in seconds since 1970.
    #[serde(default)]
    pub at: i64,
}

fn raw<S: Serializer>(v: &str, s: S) -> std::result::Result<S::Ok, S::Error> {
    RawValue::from_string(v.into()).map_err(serde::ser::Error::custom)?.serialize(s)
}
fn text<'a, D: Deserializer<'a>>(d: D) -> std::result::Result<String, D::Error> {
    Ok(Box::<RawValue>::deserialize(d)?.get().into())
}

impl Record {
    /// Same content, whoever numbered it.
    pub fn same(&self, o: &Record) -> bool {
        self.ord == o.ord && self.gone == o.gone && self.value == o.value
    }
    /// Whether it names something in our own notebooks, in a way that fits its
    /// kind.
    pub fn is_ours(&self) -> bool {
        match self.kind {
            Kind::Node => self.page.is_empty() && is_own(&self.id),
            Kind::Page => self.page == self.id && is_own(&self.id),
            _ => is_own(&self.page) && !self.id.is_empty(),
        }
    }
    /// Whether this version can use what it holds. If not, it is damaged, or
    /// from a newer version.
    pub fn is_readable(&self) -> bool {
        if !order::is_place(&self.ord) {
            return false;
        }
        if self.gone && matches!(self.kind, Kind::Unit | Kind::Stroke) {
            return self.value == "null";
        }
        let once = tidy(self.kind, &self.value);
        // Numbers that are too large cannot be read back after an edit.
        // Strokes have only whole ones, and are many.
        once.is_ok_and(|v| self.kind == Kind::Stroke || tidy(self.kind, &v).is_ok())
    }
    pub fn read<T: DeserializeOwned>(&self) -> Result<T> {
        Ok(serde_json::from_str(&self.value)?)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeValue {
    pub name: String,
    /// 0 a notebook, 1 a section group, 2 a section.
    pub what: u8,
    pub parent: String,
}
impl NodeValue {
    pub fn kind(&self) -> NodeKind {
        [NodeKind::Notebook, NodeKind::Group, NodeKind::Section][self.what.min(2) as usize]
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PageValue {
    pub title: String,
    pub section: String,
    pub level: u8,
    pub created: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ItemValue {
    x: f32,
    y: f32,
    w: f32,
    outline: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct UnitValue {
    item: String,
    body: Body,
}

pub fn json(v: &impl Serialize) -> Result<String> {
    Ok(serde_json::to_string(v)?)
}

/// What one edit did to one record.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub kind: Kind,
    pub id: String,
    /// What the edit started from; nothing for something new.
    pub was: Option<String>,
    /// Nothing when it was removed.
    pub value: Option<String>,
    /// Its new place, if it got one.
    pub ord: Option<String>,
}

/// A page taken apart, everything with an id that occurs once.
struct Flat<'a> {
    items: Vec<(Name<'a>, &'a Item)>,
    units: Vec<(Name<'a>, Vec<(Name<'a>, &'a Unit)>)>,
    ink: Vec<(Name<'a>, &'a Stroke)>,
}
type Name<'a> = Cow<'a, str>;

/// Ids should be there and differ. If not, make them so in the same way every
/// time: `prev` and `doc` then still agree on what did not change.
struct Names<'a>(HashSet<Name<'a>>);
impl<'a> Names<'a> {
    fn take(&mut self, id: &'a str) -> Name<'a> {
        let mut name = Cow::Borrowed(id);
        let mut n = 0;
        while name.is_empty() || !self.0.insert(name.clone()) {
            n += 1;
            name = Cow::Owned(format!("{id}~{n}"));
        }
        name
    }
}

fn flat(d: &Doc) -> Flat<'_> {
    let names = || Names(HashSet::new());
    let (mut boxes, mut units, mut ink) = (names(), names(), names());
    let items: Vec<_> = d.items.iter().map(|i| (boxes.take(&i.id), i)).collect();
    Flat {
        units: items
            .iter()
            .map(|(id, i)| (id.clone(), i.units.iter().map(|u| (units.take(&u.id), u)).collect()))
            .collect(),
        items,
        ink: d.ink.iter().map(|s| (ink.take(&s.id), s)).collect(),
    }
}

fn item_json(i: &Item) -> Result<String> {
    json(&ItemValue { x: i.x, y: i.y, w: i.w, outline: i.outline })
}
fn unit_json(item: &str, u: &Unit) -> Result<String> {
    #[derive(Serialize)]
    struct V<'a> {
        item: &'a str,
        body: &'a Body,
    }
    json(&V { item, body: &u.body })
}
fn stroke_json(s: &Stroke) -> Result<String> {
    // Its id is the record's.
    json(&Stroke { id: String::new(), ..s.clone() })
}

/// What `doc` changes about `prev`, apart from the title. `places` tells where
/// everything of a kind on the page is now, or only the one with an id. It is
/// asked when needed.
pub fn diff(
    prev: &Doc,
    doc: &Doc,
    mut places: impl FnMut(Kind, Option<&str>) -> Result<HashMap<String, String>>,
) -> Result<Vec<Change>> {
    let (a, b) = (flat(prev), flat(doc));
    let mut out = vec![];
    {
        let was: HashMap<&str, &Item> = a.items.iter().map(|i| (&*i.0, i.1)).collect();
        for (id, i) in &b.items {
            let old = was.get(&**id);
            if old.is_none_or(|o| (o.x, o.y, o.w, o.outline) != (i.x, i.y, i.w, i.outline)) {
                let was = old.map(|o| item_json(o)).transpose()?;
                out.push(Change { kind: Kind::Item, id: id.to_string(), was, value: Some(item_json(i)?), ord: None });
            }
        }
        for (id, i) in a.items.iter().filter(|i| !b.items.iter().any(|j| j.0 == i.0)) {
            out.push(Change { kind: Kind::Item, id: id.to_string(), was: Some(item_json(i)?), value: None, ord: None });
        }
    }
    {
        type Units<'a> = HashMap<&'a str, (&'a str, &'a Unit)>;
        fn all<'a>(f: &'a Flat) -> Units<'a> {
            f.units.iter().flat_map(|(i, v)| v.iter().map(move |u| (&*u.0, (&**i, u.1)))).collect()
        }
        let (was, now) = (all(&a), all(&b));
        for (item, v) in &b.units {
            for (id, u) in v {
                let old = was.get(&**id);
                if old.is_none_or(|o| o.0 != item || o.1.body != u.body) {
                    let was = old.map(|o| unit_json(o.0, o.1)).transpose()?;
                    let value = Some(unit_json(item, u)?);
                    out.push(Change { kind: Kind::Unit, id: id.to_string(), was, value, ord: None });
                }
            }
        }
        for (item, v) in &a.units {
            for (id, u) in v.iter().filter(|u| !now.contains_key(&*u.0)) {
                let was = Some(unit_json(item, u)?);
                out.push(Change { kind: Kind::Unit, id: id.to_string(), was, value: None, ord: None });
            }
        }
    }
    // Handwriting goes on at the end, so most of it is in the same position.
    let same = a.ink.iter().zip(&b.ink).take_while(|(a, b)| a.0 == b.0 && a.1 == b.1).count();
    {
        let was: HashMap<&str, &Stroke> = a.ink[same..].iter().map(|s| (&*s.0, s.1)).collect();
        let now: HashSet<&str> = b.ink[same..].iter().map(|s| &*s.0).collect();
        for (id, s) in &b.ink[same..] {
            let old = was.get(&**id);
            if old.is_none_or(|o| *o != *s) {
                let was = old.map(|o| stroke_json(o)).transpose()?;
                out.push(Change {
                    kind: Kind::Stroke,
                    id: id.to_string(),
                    was,
                    value: Some(stroke_json(s)?),
                    ord: None,
                });
            }
        }
        for (id, s) in a.ink[same..].iter().filter(|s| !now.contains(&*s.0)) {
            let was = Some(stroke_json(s)?);
            out.push(Change { kind: Kind::Stroke, id: id.to_string(), was, value: None, ord: None });
        }
    }

    // Places. Boxes and strokes each are one list, paragraphs one for each box.
    fn ids<'a, T>(v: &'a [(Name, T)]) -> Vec<&'a str> {
        v.iter().map(|i| &*i.0).collect()
    }
    let empty = vec![];
    let mut lists = vec![(Kind::Item, ids(&a.items), ids(&b.items)), (Kind::Stroke, ids(&a.ink), ids(&b.ink))];
    lists.extend(b.units.iter().map(|(item, v)| {
        let was = a.units.iter().find(|u| u.0 == *item).map_or(&empty, |u| &u.1);
        (Kind::Unit, ids(was), ids(v))
    }));
    let mut asked: HashMap<Kind, HashMap<String, String>> = HashMap::new();
    let mut at: HashMap<(Kind, String), usize> =
        out.iter().enumerate().map(|(n, c)| ((c.kind, c.id.clone()), n)).collect();
    for (kind, was, now) in lists.into_iter().filter(|(_, a, b)| order::rearranged(a, b)) {
        // Mostly something was added at the end, and only the last place counts.
        let last = was.len().checked_sub(1).filter(|_| now.starts_with(&was));
        let end = last.map(|n| places(kind, Some(was[n]))).transpose()?.filter(|p| !p.is_empty());
        let new = match (last, end) {
            (Some(n), Some(p)) => order::arrange(&was[n..], &now[n..], &p),
            _ => {
                if let Entry::Vacant(e) = asked.entry(kind) {
                    e.insert(places(kind, None)?);
                }
                order::arrange(&was, &now, &asked[&kind])
            }
        };
        for (id, ord) in new {
            match at.get(&(kind, id.clone())) {
                Some(n) => out[*n].ord = Some(ord),
                None => {
                    // Moved, and otherwise the same.
                    let v = match kind {
                        Kind::Item => b.items.iter().find(|i| i.0 == id).map(|i| item_json(i.1)),
                        Kind::Stroke => b.ink.iter().find(|i| i.0 == id).map(|i| stroke_json(i.1)),
                        _ => b.units.iter().find_map(|(i, v)| Some(unit_json(i, v.iter().find(|u| u.0 == id)?.1))),
                    };
                    let Some(v) = v.transpose()? else { continue };
                    at.insert((kind, id.clone()), out.len());
                    out.push(Change { kind, id, was: Some(v.clone()), value: Some(v), ord: Some(ord) });
                }
            }
        }
    }
    Ok(out)
}

/// Put a page together from its records. Removed boxes are given too: one
/// that something was added to on another device is still shown.
pub fn compose(title: &str, mut records: Vec<Record>) -> Result<Doc> {
    // The id decides where two places are equal, so all devices agree.
    records.sort_by(|a, b| (a.kind, &a.ord, &a.id).cmp(&(b.kind, &b.ord, &b.id)));
    let mut d = Doc { title: title.into(), ..Default::default() };
    let mut gone = HashSet::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for r in records {
        match r.kind {
            Kind::Item => {
                let v: ItemValue = r.read()?;
                if r.gone {
                    gone.insert(r.id.clone());
                }
                at.insert(r.id.clone(), d.items.len());
                d.items.push(Item { id: r.id, x: v.x, y: v.y, w: v.w, outline: v.outline, units: vec![] });
            }
            Kind::Unit if !r.gone => {
                let v: UnitValue = r.read()?;
                let i = *at.entry(v.item.clone()).or_insert_with(|| {
                    let blank = Doc::blank("").items.remove(0);
                    d.items.push(Item { id: v.item, units: vec![], ..blank });
                    d.items.len() - 1
                });
                d.items[i].units.push(Unit { id: r.id, body: v.body });
            }
            Kind::Stroke if !r.gone => d.ink.push(Stroke { id: r.id.clone(), ..r.read()? }),
            _ => {}
        }
    }
    d.items.retain(|i| !(i.units.is_empty() && gone.contains(&i.id)));
    Ok(d)
}

/// The same JSON written by this version, for comparing.
pub fn tidy(kind: Kind, value: &str) -> Result<String> {
    Ok(match kind {
        Kind::Node => json(&serde_json::from_str::<NodeValue>(value)?)?,
        Kind::Page => json(&serde_json::from_str::<PageValue>(value)?)?,
        Kind::Item => json(&serde_json::from_str::<ItemValue>(value)?)?,
        Kind::Unit => json(&serde_json::from_str::<UnitValue>(value)?)?,
        Kind::Stroke => json(&serde_json::from_str::<Stroke>(value)?)?,
    })
}

/// Both sides changed a record that was `base`. Returns what it becomes, and
/// a second paragraph where one had to be kept beside the other.
///
/// - What was changed on one side only is taken from that side.
/// - What was removed on one side and changed on the other stays.
/// - Two versions of a text both stay, the other side's first.
/// - Anything else that both changed becomes ours, the last to arrive.
pub fn resolve(base: Option<&Record>, ours: &Record, theirs: &Record) -> Result<(Record, Option<Record>)> {
    if ours.same(theirs) {
        return Ok((theirs.clone(), None));
    }
    let changed = |r: &Record| base.is_none_or(|b| !b.same(r));
    if !changed(ours) || (ours.gone && !theirs.gone && changed(theirs)) {
        return Ok((theirs.clone(), None));
    }
    if !changed(theirs) || (theirs.gone && !ours.gone) {
        return Ok((Record { rev: theirs.rev, at: theirs.at, ..ours.clone() }, None));
    }
    let mut out = theirs.clone();
    if base.is_none_or(|b| b.ord != ours.ord) {
        out.ord.clone_from(&ours.ord);
    }
    let was = base.map(|b| b.value.as_str());
    if ours.value == theirs.value || was == Some(&ours.value) {
        return Ok((out, None));
    }
    if was == Some(&theirs.value) || ours.kind == Kind::Stroke {
        out.value.clone_from(&ours.value);
        return Ok((out, None));
    }
    let field = |s: &str| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(s);
    let was = was.map(field).transpose()?.unwrap_or_default();
    let (mine, mut both) = (field(&ours.value)?, field(&theirs.value)?);
    let mut beside = None;
    for (k, v) in mine {
        if was.get(&k) == Some(&v) || both.get(&k) == Some(&v) {
            continue;
        }
        if ours.kind == Kind::Unit && k == "body" && was.get(&k) != both.get(&k) {
            let u: UnitValue = ours.read()?;
            if !(Unit { id: String::new(), body: u.body }).is_blank() {
                let ord = order::right_after(&out.ord);
                beside = Some(Record { id: fresh_id("new:"), ord, rev: 0, ..ours.clone() });
            }
            continue;
        }
        both.insert(k, v);
    }
    // In the order of the fields, as if it had been written at once.
    out.value = tidy(ours.kind, &json(&both)?)?;
    Ok((out, beside))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{demo, doc::Line};

    #[test]
    fn a_paragraph_that_is_kept_comes_right_after_the_other() {
        for _ in 0..50 {
            let first = order::between(None, None);
            let next = order::between(Some(&first), None);
            let unit = |text: &str| {
                let mut l = Line::default();
                l.push(text, Default::default());
                let value = json(&UnitValue { item: "i".into(), body: Body::Text(l) }).unwrap();
                Record {
                    page: "p".into(),
                    kind: Kind::Unit,
                    id: "u".into(),
                    ord: first.clone(),
                    value,
                    gone: false,
                    rev: 0,
                    at: 0,
                }
            };
            let (_, beside) = resolve(Some(&unit("a")), &unit("ours"), &unit("theirs")).unwrap();
            let ord = beside.unwrap().ord;
            assert!(first < ord && ord < next, "{first} {ord} {next}");
        }
    }

    /// Records of a page, as the store would keep them.
    #[derive(Default)]
    struct Page(HashMap<(Kind, String), Record>);
    impl Page {
        fn save(&mut self, prev: &Doc, doc: &Doc) -> usize {
            let places = |k: Kind, one: Option<&str>| {
                let here = |r: &&Record| r.kind == k && !r.gone && one.is_none_or(|i| i == r.id);
                Ok(self.0.values().filter(here).map(|r| (r.id.clone(), r.ord.clone())).collect())
            };
            let v = diff(prev, doc, places).unwrap();
            let n = v.len();
            for c in v {
                let r = self.0.entry((c.kind, c.id.clone())).or_insert_with(|| Record {
                    page: "p".into(),
                    kind: c.kind,
                    id: c.id,
                    ord: String::new(),
                    value: String::new(),
                    gone: false,
                    rev: 0,
                    at: 0,
                });
                r.gone = c.value.is_none();
                if let Some(v) = c.value {
                    r.value = v;
                }
                if let Some(o) = c.ord {
                    r.ord = o;
                }
            }
            n
        }
        fn doc(&self, title: &str) -> Doc {
            let v = self.0.values().filter(|r| !r.gone || r.kind == Kind::Item).cloned().collect();
            compose(title, v).unwrap()
        }
    }

    fn text(id: &str, t: &str) -> Unit {
        let mut l = Line::default();
        l.push(t, Default::default());
        Unit { id: id.into(), body: Body::Text(l) }
    }

    #[test]
    fn a_page_comes_back_after_any_edits() {
        // Not random numbers: a failure has to happen again.
        let mut seed = 7u64;
        let mut roll = move |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n.max(1)
        };
        let (mut page, mut d) = (Page::default(), Doc::blank("T"));
        page.save(&Doc::default(), &d);
        let ink = demo::scribble(1, 3);
        for step in 0..600 {
            let prev = d.clone();
            for _ in 0..1 + roll(3) {
                let i = roll(d.items.len());
                let units = &mut d.items[i].units;
                let at = roll(units.len());
                match roll(11) {
                    0 | 1 => units.insert(at, text(&fresh_id("new:"), "new")),
                    2 if units.len() > 1 => drop(units.remove(at)),
                    3 if !units.is_empty() => units[at] = text(&units[at].id.clone(), &format!("edit {step}")),
                    4 if units.len() > 1 => {
                        let u = units.remove(at);
                        let to = roll(units.len() + 1);
                        units.insert(to, u);
                    }
                    5 if d.items.len() < 5 => {
                        d.items.push(Item { id: fresh_id("new:"), units: vec![text("", "x")], ..prev.items[0].clone() })
                    }
                    6 if d.items.len() > 1 => drop(d.items.remove(i)),
                    7 | 8 => d.ink.push(Stroke { id: fresh_id(""), ..ink[roll(ink.len())].clone() }),
                    9 if !d.ink.is_empty() => drop(d.ink.remove(roll(d.ink.len()))),
                    10 if !d.ink.is_empty() => {
                        let k = roll(d.ink.len());
                        d.ink[k].color = format!("#{step:06}");
                    }
                    _ => {}
                }
            }
            page.save(&prev, &d);
            let mut got = page.doc("T");
            // Only the ids that were missing are allowed to differ.
            let plain = |d: &mut Doc| d.items.iter_mut().flat_map(|i| &mut i.units).for_each(|u| u.id.clear());
            let mut want = d.clone();
            plain(&mut got);
            plain(&mut want);
            assert_eq!(got, want, "step {step}");
        }
    }

    #[test]
    fn small_edits_are_small() {
        let mut d = Doc::blank("T");
        d.ink = demo::scribble(4, 1);
        d.ink.iter_mut().for_each(|s| s.id = fresh_id(""));
        let mut page = Page::default();
        page.save(&Doc::default(), &d);
        let mut e = d.clone();
        e.ink.push(Stroke { id: "new".into(), ..d.ink[0].clone() });
        assert_eq!(page.save(&d, &e), 1);
        assert_eq!(page.save(&e, &e), 0);
        let mut f = e.clone();
        f.items[0].x += 5.0;
        f.ink.remove(3);
        assert_eq!(page.save(&e, &f), 2);
        assert_eq!(page.doc("T"), f);
    }

    fn rec(kind: Kind, value: String) -> Record {
        let ord = order::between(None, None);
        Record { page: "p".into(), kind, id: "a".into(), ord, value, gone: false, rev: 1, at: 0 }
    }

    #[test]
    fn both_sides_of_a_conflict_survive() {
        let unit = |t: &str| rec(Kind::Unit, unit_json("i", &text("a", t)).unwrap());
        let gone = |r: &Record| Record { gone: true, ..r.clone() };
        let (base, ours, theirs) = (unit("was"), unit("ours"), Record { rev: 9, ..unit("theirs") });
        let (r, beside) = resolve(Some(&base), &ours, &theirs).unwrap();
        let beside = beside.unwrap();
        assert_eq!((r.value, beside.value.clone()), (theirs.value.clone(), ours.value.clone()));
        assert!(beside.ord > r.ord && beside.id != r.id && beside.rev == 0);
        // Deleted here, changed there, and the other way round.
        let r = resolve(Some(&base), &gone(&base), &theirs).unwrap();
        assert_eq!(r, (theirs.clone(), None));
        let r = resolve(Some(&base), &ours, &Record { rev: 9, ..gone(&base) }).unwrap().0;
        assert_eq!((r.value.as_str(), r.gone, r.rev), (ours.value.as_str(), false, 9));
        // Only one side changed something.
        assert_eq!(resolve(Some(&base), &base, &theirs).unwrap(), (theirs.clone(), None));
        // Moved here, edited there.
        let moved = Record { ord: "50000000".into(), ..base.clone() };
        let (r, beside) = resolve(Some(&base), &moved, &theirs).unwrap();
        assert_eq!((r.ord.as_str(), &r.value, beside), ("50000000", &theirs.value, None));
        // Emptied here: nothing to keep.
        assert_eq!(resolve(Some(&base), &unit(""), &theirs).unwrap().1, None);
    }

    #[test]
    fn fields_merge_one_by_one() {
        let page = |t: &str, s: &str| {
            let v = PageValue { title: t.into(), section: s.into(), level: 0, created: "c".into() };
            rec(Kind::Page, json(&v).unwrap())
        };
        let r = resolve(Some(&page("t", "s")), &page("new title", "s"), &page("t", "other")).unwrap();
        assert_eq!((r.0.value, r.1), (page("new title", "other").value, None));
        let r = resolve(Some(&page("t", "s")), &page("ours", "s"), &page("theirs", "s")).unwrap();
        assert_eq!(r.0.value, page("ours", "s").value, "the last to arrive");
    }

    #[test]
    fn text_added_to_a_removed_box_is_shown() {
        let mut item = rec(Kind::Item, item_json(&Doc::blank("").items[0]).unwrap());
        item.gone = true;
        let unit = Record { id: "u".into(), ..rec(Kind::Unit, unit_json("a", &text("u", "late")).unwrap()) };
        assert!(compose("", vec![item.clone()]).unwrap().items.is_empty());
        let d = compose("", vec![item, unit.clone()]).unwrap();
        assert_eq!((d.items.len(), d.items[0].y, d.plain().trim()), (1, 120.0, "late"));
        assert_eq!(compose("", vec![unit]).unwrap().items.len(), 1, "its box has not arrived");
    }

    #[test]
    fn a_record_travels_unchanged() {
        let r = rec(Kind::Item, r#"{"x":1.5,"y":2.0,"w":3.0,"outline":true}"#.into());
        let s = serde_json::to_string(&r).unwrap();
        assert!(s.contains(r#""value":{"x":1.5,"#), "{s}");
        assert_eq!(serde_json::from_str::<Record>(&s).unwrap(), r);
    }
}
