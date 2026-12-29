//! Spelling, checked on this computer by the `hunspell` program with the
//! dictionaries that are installed. Words never leave the computer.
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
};

/// Suggestions for a wrong word, or nothing for a good one.
pub type Verdict = Option<Vec<String>>;

/// Names of the installed dictionaries, such as `en_US`.
pub fn dictionaries() -> Vec<String> {
    let mut c = Command::new("hunspell");
    let Ok(o) = c.arg("-D").stdin(Stdio::null()).output() else { return vec![] };
    listed(&String::from_utf8_lossy(&o.stderr))
}

fn listed(out: &str) -> Vec<String> {
    let after = out.split_once("AVAILABLE DICTIONARIES").map_or("", |p| p.1);
    let mut v: Vec<_> = after
        .lines()
        .skip(1)
        .take_while(|l| !l.starts_with("LOADED"))
        .filter_map(|l| Some(Path::new(l.trim()).file_name()?.to_str()?.to_string()))
        .filter(|n| !n.starts_with("hyph_") && !n.contains(' '))
        .collect();
    v.sort();
    v.dedup();
    v
}

struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start a checker. Words go in, verdicts come out through `reply`. It stops
/// when the sender is dropped.
pub fn start(
    dictionary: &str,
    reply: impl Fn(HashMap<String, Verdict>) + Send + 'static,
) -> std::io::Result<mpsc::Sender<Vec<String>>> {
    let mut child = Command::new("hunspell")
        .args(["-a", "-i", "utf-8", "-d", dictionary])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let (mut to, from) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
    let (tx, rx) = mpsc::channel::<Vec<String>>();
    std::thread::spawn(move || {
        let _child = Kill(child);
        let mut lines = from.lines();
        // The first line says who is talking.
        if !matches!(lines.next(), Some(Ok(_))) {
            return;
        }
        for words in rx {
            let mut found = HashMap::new();
            for w in words {
                // `^` keeps a word from being read as a command.
                if writeln!(to, "^{w}").and_then(|_| to.flush()).is_err() {
                    return;
                }
                let mut verdict = None;
                loop {
                    match lines.next() {
                        Some(Ok(l)) if l.is_empty() => break,
                        Some(Ok(l)) => verdict = verdict.or(read(&l)),
                        _ => return,
                    }
                }
                found.insert(w, verdict);
            }
            reply(found);
        }
    });
    Ok(tx)
}

/// One line of an answer: `& word 2 0: first, second` or `# word 0` for a
/// wrong word, anything else for a good one.
fn read(line: &str) -> Verdict {
    match line.chars().next()? {
        '&' => Some(line.split_once(": ").map_or(vec![], |p| p.1.split(", ").map(String::from).collect())),
        '#' => Some(vec![]),
        _ => None,
    }
}

/// Words worth checking, with where they start and end, in characters.
pub fn words(text: &str) -> Vec<(i32, i32, String)> {
    let mut v = vec![];
    let (mut at, mut start, mut word) = (0, 0, String::new());
    for c in text.chars().chain([' ']) {
        let inside = c.is_alphanumeric() || (matches!(c, '\'' | '’') && !word.is_empty());
        if inside {
            if word.is_empty() {
                start = at;
            }
            word.push(if c == '’' { '\'' } else { c });
        } else if !word.is_empty() {
            let w = std::mem::take(&mut word);
            let w = w.trim_end_matches('\'');
            let n = w.chars().count() as i32;
            // Not numbers, codes and names in capitals.
            let odd = w.chars().any(|c| c.is_numeric()) || w.chars().skip(1).any(char::is_uppercase);
            if n > 1 && !odd {
                v.push((start, start + n, w.to_string()));
            }
        }
        at += 1;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_picked_with_their_places() {
        let w = words("Don’t check H2O, NASA or iPhone; één 'word'.");
        let list: Vec<_> = w.iter().map(|w| (w.0, w.2.as_str())).collect();
        assert_eq!(list, [(0, "Don't"), (6, "check"), (22, "or"), (33, "één"), (38, "word")]);
        assert!(w.iter().all(|w| w.1 - w.0 == w.2.chars().count() as i32));
    }

    #[test]
    fn dictionary_list_is_read() {
        let out = "SEARCH PATH:\n.::/usr\nAVAILABLE DICTIONARIES (path is not mandatory for -d option):\n/usr/share/hunspell/nl_NL\n/usr/share/hunspell/en_US\n./hyph_en\nLOADED DICTIONARY:\n/x/en_US.aff\n";
        assert_eq!(listed(out), ["en_US", "nl_NL"]);
        assert!(listed("").is_empty());
    }

    #[test]
    fn hunspell_answers() {
        if Command::new("hunspell").arg("-v").output().is_err() {
            return eprintln!("skipped: hunspell is not installed");
        }
        let dir = std::env::temp_dir().join(format!("opennote-spell-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.aff"), "SET UTF-8\nTRY abcdefghijklmnoprstuvwyz\n").unwrap();
        std::fs::write(dir.join("t.dic"), "3\nridge\nhut\néén\n").unwrap();
        let (tx, rx) = mpsc::channel();
        let ask = start(dir.join("t").to_str().unwrap(), move |r| drop(tx.send(r))).unwrap();
        ask.send(["ridge", "rigde", "één", "xqzzy", "*add", "#save"].map(String::from).to_vec()).unwrap();
        let r = rx.recv_timeout(std::time::Duration::from_secs(10));
        let _ = std::fs::remove_dir_all(&dir);
        let r = r.unwrap();
        assert_eq!((&r["ridge"], &r["één"]), (&None, &None));
        assert_eq!(r["rigde"].as_ref().unwrap()[0], "ridge");
        assert_eq!(r["xqzzy"], Some(vec![]));
        assert_eq!(r.len(), 6);
    }
}
