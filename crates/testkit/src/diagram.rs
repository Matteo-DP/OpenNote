//! Shows a trace. Another format is one more `Renderer`.
use crate::{
    tidy::tidy,
    trace::{Recorder, Step, Trace},
};

pub trait Renderer {
    fn render(&self, t: &Trace) -> String;
}

/// A sequence diagram that GitHub and most editors draw: <https://mermaid.js.org>.
#[derive(Default)]
pub struct Mermaid {
    /// Say how long requests took, and how often a loop went round.
    pub times: bool,
}

/// Characters in a line of a note.
const WIDTH: usize = 48;
/// Steps in a diagram for debugging. Mermaid refuses very long ones.
const MOST: usize = 150;

/// What has a meaning in Mermaid is written as a code.
fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '#' | ';' | '<' | '>' | '&' | '"' | '%' | '{' | '}' => out.push_str(&format!("#{};", c as u32)),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// In lines, because a long one makes the whole picture small.
fn wrap(s: &str) -> String {
    let mut lines = vec![String::new()];
    for w in s.split_whitespace() {
        let l = lines.last_mut().unwrap();
        match l.is_empty() || l.chars().count() + w.chars().count() < WIDTH {
            true => *l += &format!("{}{w}", if l.is_empty() { "" } else { " " }),
            false => lines.push(w.into()),
        }
    }
    lines.iter().map(|l| escape(l)).collect::<Vec<_>>().join("<br/>")
}

fn people<'a>(steps: &'a [Step], all: &mut Vec<&'a str>) {
    for s in steps {
        let two: [&str; 2] = match s {
            Step::Exchange { from, to, .. } | Step::Act { from, to, .. } => [from, to],
            Step::Note { who, .. } => [who, who],
            Step::Loop { steps, .. } => {
                people(steps, all);
                continue;
            }
        };
        for p in two {
            if !all.contains(&p) {
                all.push(p);
            }
        }
    }
}

impl Mermaid {
    fn steps(&self, steps: &[Step], who: &[&str], indent: usize, out: &mut String) {
        let id = |name: &str| format!("P{}", who.iter().position(|w| *w == name).unwrap());
        let line = |out: &mut String, s: String| *out += &format!("{}{s}\n", " ".repeat(indent));
        for s in steps {
            match s {
                Step::Exchange { from, to, method, path, answer, why, ms } => {
                    let (a, b) = (id(from), id(to));
                    line(out, format!("{a}->>{b}: {method} {}", escape(path)));
                    let took = if self.times { format!(" ({ms} ms)") } else { String::new() };
                    let (arrow, text) = match (answer, why) {
                        (Ok(s), None) if *s < 400 => ("-->>", s.to_string()),
                        (Ok(s), why) => ("--x", why.clone().unwrap_or(s.to_string())),
                        (Err(e), _) => ("--x", format!("no answer: {e}")),
                    };
                    line(out, format!("{b}{arrow}{a}: {}{took}", wrap(&text)));
                }
                Step::Act { from, to, what } => line(out, format!("{}->>{}: {}", id(from), id(to), wrap(what))),
                Step::Note { who, text } => line(out, format!("Note over {}: {}", id(who), wrap(text))),
                Step::Loop { times, steps } => {
                    let times = if self.times { format!("{times} times") } else { "until it is done".into() };
                    line(out, format!("loop {times}"));
                    self.steps(steps, who, indent + 4, out);
                    line(out, "end".into());
                }
            }
        }
    }
}

impl Renderer for Mermaid {
    fn render(&self, t: &Trace) -> String {
        let mut who = vec![];
        people(&t.steps, &mut who);
        let mut out = "sequenceDiagram\n".to_string();
        for (i, p) in who.iter().enumerate() {
            out += &format!("    participant P{i} as {}\n", escape(p));
        }
        self.steps(&t.steps, &who, 4, &mut out);
        out
    }
}

/// A file with text and a diagram.
fn markdown(title: &str, text: &str, diagram: &str) -> String {
    format!("# {title}\n\n{text}\n\n```mermaid\n{}\n```\n", diagram.trim_end())
}

/// For `docs/flows`: the same on every run.
fn for_docs(t: &Trace, text: &str) -> String {
    let t = tidy(t, false);
    markdown(&t.title, text, &Mermaid::default().render(&t))
}

/// What was recorded so far must be the diagram `docs/flows/{name}.md`. With
/// `UPDATE_EXPECT=1` the file is written instead.
pub fn compare(r: &Recorder, name: &str, title: &str, text: &str) {
    // In full: a path from here would be looked for in the outermost checkout.
    let file = format!("{}/../../docs/flows/{name}.md", env!("CARGO_MANIFEST_DIR"));
    expect_test::expect_file![file].assert_eq(&for_docs(&Trace { title: title.into(), steps: r.steps() }, text));
}

/// With times, and only the end of what is long: that is where it failed.
pub fn for_debugging(t: &Trace) -> String {
    let mut t = tidy(t, true);
    let all = t.steps.len();
    t.steps.drain(..all.saturating_sub(MOST));
    let text = match t.steps.len() {
        n if n < all => format!("The last {n} of {all} steps. The `.json` next to this has everything."),
        _ => "The `.json` next to this has the full addresses.".into(),
    };
    markdown(&t.title, &text, &Mermaid { times: true }.render(&t))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exchange(path: &str, answer: Result<u16, String>, why: Option<&str>) -> Step {
        let (from, to, method) = ("OpenNote".into(), "Our server".into(), "GET".into());
        Step::Exchange { from, to, method, path: path.into(), answer, why: why.map(Into::into), ms: 5 }
    }

    #[test]
    fn every_kind_of_step_is_drawn() {
        let steps = vec![
            Step::Act { from: "Another app".into(), to: "OpenNote".into(), what: "says hello".into() },
            Step::Loop { times: 3, steps: vec![exchange("page 1", Ok(200), None)] },
            exchange("page 1", Ok(500), Some("500 19999: broken")),
            exchange("page 1", Err("timeout".into()), None),
            Step::Note { who: "OpenNote".into(), text: "waits".into() },
        ];
        let t = Trace { title: "T".into(), steps };
        let want = "sequenceDiagram
    participant P0 as Another app
    participant P1 as OpenNote
    participant P2 as Our server
    P0->>P1: says hello
    loop 3 times
        P1->>P2: GET page 1
        P2-->>P1: 200 (5 ms)
    end
    P1->>P2: GET page 1
    P2--xP1: 500 19999: broken (5 ms)
    P1->>P2: GET page 1
    P2--xP1: no answer: timeout (5 ms)
    Note over P1: waits
";
        assert_eq!(Mermaid { times: true }.render(&t), want);
        let plain = Mermaid::default().render(&t);
        assert!(plain.contains("loop until it is done") && !plain.contains("ms"), "{plain}");
    }

    #[test]
    fn text_cannot_break_a_diagram() {
        assert_eq!(wrap("a; b #1 \"c\"\n<d> %%"), "a#59; b #35;1 #34;c#34; #60;d#62; #37;#37;");
        assert!(wrap(&"word ".repeat(30)).split("<br/>").all(|l| l.len() <= WIDTH));
    }

    #[test]
    fn a_long_trace_shows_its_end() {
        let note = |n: usize| Step::Note { who: "A".into(), text: format!("step {n}") };
        let t = Trace { title: "T".into(), steps: (1..=400).map(note).collect() };
        let s = for_debugging(&t);
        assert!(s.contains("last 150 of 400") && s.contains(": step 400\n") && !s.contains(": step 250\n"));
    }
}
