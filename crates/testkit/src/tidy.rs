//! Makes a trace short enough to read, and the same on every run.
use crate::trace::{Step, Trace};

/// Kinds of things in addresses, and what one of them is called.
const KINDS: [(&str, &str); 6] = [
    ("pages", "page"),
    ("sections", "section"),
    ("sectionGroups", "group"),
    ("notebooks", "notebook"),
    ("resources", "picture"),
    ("files", "file"),
];
/// Steps that can be one round of a loop.
const LONGEST_ROUND: usize = 8;

/// Gives ids short names, in the order in which they appear.
#[derive(Default)]
struct Names(Vec<(&'static str, String)>);

impl Names {
    fn of(&mut self, kind: &'static str, id: &str) -> String {
        let known = self.0.iter().filter(|n| n.0 == kind);
        let n = known.clone().position(|n| n.1 == id).unwrap_or_else(|| known.count());
        if !self.0.iter().any(|n| n.0 == kind && n.1 == id) {
            self.0.push((kind, id.into()));
        }
        format!("{kind} {}", n + 1)
    }

    /// `/v1.0/me/onenote/pages/0-ab12/content?x=y` becomes `page 1 / content`.
    fn path(&mut self, path: &str) -> String {
        if !path.starts_with('/') {
            return path.into(); // a label
        }
        let at = path.split('?').next().unwrap();
        let at = at.split_once("/me/onenote/").or_else(|| at.split_once("/v1/")).map_or(at, |a| a.1);
        let mut out = vec![];
        let mut parts = at.split('/').filter(|p| !p.is_empty() && *p != "$value").peekable();
        while let Some(p) = parts.next() {
            let kind = KINDS.iter().find(|k| k.0 == p).map(|k| k.1);
            out.push(match (kind, parts.peek()) {
                (Some(kind), Some(_)) => self.of(kind, parts.next().unwrap()),
                _ => p.to_string(),
            });
        }
        out.join(" / ")
    }

    /// Notes say `page` and then its id.
    fn text(&mut self, text: &str) -> String {
        let words: Vec<_> = text.split(' ').collect();
        let mut out = vec![];
        let mut i = 0;
        while i < words.len() {
            match (words[i], words.get(i + 1)) {
                ("page", Some(next)) if is_id(next) => {
                    let id = next.trim_end_matches([':', ',']);
                    out.push(self.of("page", id) + &next[id.len()..]);
                    i += 1;
                }
                (w, _) => out.push(w.into()),
            }
            i += 1;
        }
        out.join(" ")
    }
}

/// Ids have a digit, are short names of `observe::safe`, or are those of the
/// page that the imitation starts with.
fn is_id(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_digit()) || word.starts_with(['<']) || word.trim_end_matches(':') == "p"
}

/// `after 12 s` is another number on every run.
fn without_times(text: &str) -> String {
    let words: Vec<_> = text.split(' ').collect();
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < words.len() {
        let number = words.get(i + 1).is_some_and(|w| w.parse::<u64>().is_ok());
        let unit = words.get(i + 2).copied().unwrap_or("");
        if words[i] == "after" && number && matches!(unit, "s" | "s:") {
            if let (Some(l), "s:") = (out.last_mut(), unit) {
                l.push(':');
            }
            i += 3;
        } else {
            out.push(words[i].into());
            i += 1;
        }
    }
    out.join(" ")
}

/// The same step without what differs from one round to the next.
fn key(s: &Step) -> Step {
    let mut s = s.clone();
    match &mut s {
        Step::Exchange { ms, .. } => *ms = 0,
        Step::Note { text, .. } => *text = without_times(text),
        _ => {}
    }
    s
}

/// What happens again and again right after itself becomes one loop.
fn fold(steps: Vec<Step>) -> Vec<Step> {
    let keys: Vec<_> = steps.iter().map(key).collect();
    let rounds = |i: usize, n: usize| {
        let round = &keys[i..i + n];
        keys[i..].chunks(n).take_while(|c| *c == round).count()
    };
    let (mut out, mut i) = (vec![], 0);
    while i < steps.len() {
        let sizes = 1..=LONGEST_ROUND.min(steps.len() - i);
        // The loop that replaces most; of equal ones that with the shortest round.
        let best = sizes.map(|n| (rounds(i, n), n)).max_by_key(|(k, n)| ((k - 1) * n, std::cmp::Reverse(*n)));
        match best.unwrap() {
            (1, _) => {
                out.push(steps[i].clone());
                i += 1;
            }
            (times, n) => {
                out.push(Step::Loop { times, steps: steps[i..i + n].to_vec() });
                i += times * n;
            }
        }
    }
    out
}

/// Ids become names, and polling becomes a loop. Without `times` nothing is
/// left that depends on how fast the computer is.
pub fn tidy(t: &Trace, times: bool) -> Trace {
    let mut names = Names::default();
    let steps = t.steps.iter().map(|s| {
        let mut s = s.clone();
        match &mut s {
            Step::Exchange { path, .. } => *path = names.path(path),
            Step::Act { what, .. } => *what = names.text(what),
            Step::Note { text, .. } => *text = names.text(text),
            Step::Loop { .. } => {}
        }
        if times { s } else { key(&s) }
    });
    Trace { title: t.title.clone(), steps: fold(steps.collect()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(path: &str, ms: u64) -> Step {
        let (from, to, method) = ("A".into(), "B".into(), "GET".into());
        Step::Exchange { from, to, method, path: path.into(), answer: Ok(200), why: None, ms }
    }
    fn note(text: &str) -> Step {
        Step::Note { who: "A".into(), text: text.into() }
    }
    fn done(steps: Vec<Step>, times: bool) -> Vec<Step> {
        tidy(&Trace { title: String::new(), steps }, times).steps
    }

    #[test]
    fn ids_become_names_everywhere() {
        let mut n = Names::default();
        assert_eq!(n.path("/beta/me/onenote/pages/<12ab>/content?includeIDs=true"), "page 1 / content");
        assert_eq!(n.path("/v1.0/me/onenote/sections/s/pages?$top=100"), "section 1 / pages");
        assert_eq!(n.path("/v1/changes?since=4&wait=0"), "changes");
        assert_eq!(n.path("(sign-in, refresh_token)"), "(sign-in, refresh_token)");
        assert_eq!(n.text("page <34cd>: 2 changes"), "page 2: 2 changes");
        assert_eq!(n.text("page <12ab> after 3 s: complete"), "page 1 after 3 s: complete");
        assert_eq!(n.text("new page: 3 strokes, a page is kept"), "new page: 3 strokes, a page is kept");
    }

    #[test]
    fn polling_is_one_loop() {
        let round = |s| [get("/v1.0/me/onenote/pages/p", s), note(&format!("page p after {s} s: not yet"))];
        let mut v = vec![note("first")];
        (1..5).for_each(|s| v.extend(round(s)));
        v.push(note("last"));
        let d = done(v, false);
        let [_, Step::Loop { times: 4, steps }, _] = &d[..] else { panic!("{d:?}") };
        assert_eq!(steps[1], note("page 1: not yet"));
    }

    #[test]
    fn times_stay_for_debugging_only() {
        let v = vec![get("/v1/hello", 7), note("page p after 12 s: complete")];
        assert_eq!(done(v.clone(), true), [get("hello", 7), note("page 1 after 12 s: complete")]);
        assert_eq!(done(v, false), [get("hello", 0), note("page 1: complete")]);
    }
}
