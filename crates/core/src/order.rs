//! Places in a list that several devices change at once. A place is a text,
//! and texts sort like the list. There is always room between two of them, so
//! putting one thing somewhere changes no other.
//!
//! It is eight hexadecimal digits, then a fraction where those are used up.
use std::collections::{HashMap, HashSet};

const FIRST: u32 = 0x4000_0000;
const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

fn parts(k: &str) -> (u32, &str) {
    k.split_at_checked(8).and_then(|(n, f)| Some((u32::from_str_radix(n, 16).ok()?, f))).unwrap_or((FIRST, ""))
}

/// Whether this is a place as they are made here. One that ends in a zero
/// would leave no room before it.
pub fn is_place(k: &str) -> bool {
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    k.split_at_checked(8)
        .is_some_and(|(n, f)| n.bytes().all(hex) && f.bytes().all(|b| DIGITS.contains(&b)) && !f.ends_with('0'))
}

/// Two devices rarely take the same step, so they rarely get equal places.
fn step() -> u32 {
    let mut b = [0u8; 1];
    let _ = getrandom::fill(&mut b);
    256 + b[0] as u32
}

/// A fraction after `a` and before `b`, or before 1.
fn middle(a: &str, b: Option<&str>) -> String {
    let digit =
        |s: &str, i: usize| s.as_bytes().get(i).and_then(|c| DIGITS.iter().position(|d| d == c)).map(|d| d as u8);
    let (mut out, mut b) = (String::new(), b);
    for i in 0.. {
        // No room before `b`, which is `a` and zeros. Without this it would
        // be looked for without end.
        b = b.filter(|b| i < b.len());
        let x = digit(a, i).unwrap_or(0);
        let y = b.map_or(36, |b| digit(b, i).unwrap_or(0));
        if y > x + 1 {
            out.push(DIGITS[(x + y) as usize / 2] as char);
            break;
        }
        out.push(DIGITS[x as usize] as char);
        if y != x {
            b = None;
        }
    }
    out
}

/// A place so close after `a` that whatever follows it still does.
pub fn right_after(a: &str) -> String {
    format!("{a}0i")
}

/// A place after `a` and before `b`, where there are such.
pub fn between(a: Option<&str>, b: Option<&str>) -> String {
    match (a, b) {
        (None, None) => format!("{FIRST:08x}"),
        (Some(a), None) => {
            let (n, f) = parts(a);
            match n.checked_add(step()) {
                Some(n) => format!("{n:08x}"),
                None => format!("{n:08x}{}", middle(f, None)),
            }
        }
        (None, Some(b)) => match parts(b).0.checked_sub(step()) {
            Some(n) => format!("{n:08x}"),
            None => between(Some("00000000"), Some(b)),
        },
        (Some(a), Some(b)) => {
            let ((n, f), (m, g)) = (parts(a), parts(b));
            match m.saturating_sub(n) {
                0 => format!("{n:08x}{}", middle(f, Some(g).filter(|g| *g > f))),
                1 => format!("{n:08x}{}", middle(f, None)),
                d => format!("{:08x}", n + d / 2),
            }
        }
    }
}

/// The longest part of `v` that rises already, as positions.
fn rising(v: &[(usize, &str)]) -> HashSet<usize> {
    let mut ends: Vec<usize> = vec![];
    let mut before = vec![None; v.len()];
    for i in 0..v.len() {
        let at = ends.partition_point(|e| v[*e].1 < v[i].1);
        before[i] = at.checked_sub(1).map(|p| ends[p]);
        if at == ends.len() { ends.push(i) } else { ends[at] = i }
    }
    let mut out = HashSet::new();
    let mut at = ends.last().copied();
    while let Some(i) = at {
        out.insert(v[i].0);
        at = before[i];
    }
    out
}

/// Whether a list that was `was` and is `now` needs new places at all.
pub fn rearranged(was: &[&str], now: &[&str]) -> bool {
    let (a, b): (HashSet<_>, HashSet<_>) = (was.iter().collect(), now.iter().collect());
    now.iter().any(|i| !a.contains(i)) || was.iter().filter(|i| b.contains(i)).ne(now.iter())
}

/// The new places for that, given those there are: as few as possible. What
/// has no place although it is not new was removed elsewhere, and is left out.
pub fn arrange(was: &[&str], now: &[&str], places: &HashMap<String, String>) -> Vec<(String, String)> {
    let old: HashSet<_> = was.iter().collect();
    let known: Vec<(usize, &str)> = now
        .iter()
        .enumerate()
        .filter(|(_, id)| old.contains(id))
        .filter_map(|(i, id)| Some((i, places.get(*id)?.as_str())))
        .collect();
    let stay = rising(&known);
    let mut next = known.iter().filter(|(i, _)| stay.contains(i)).copied().peekable();
    let (mut last, mut out): (Option<String>, _) = (None, vec![]);
    for (i, id) in now.iter().enumerate() {
        if let Some((_, k)) = next.next_if(|n| n.0 == i) {
            last = Some(k.into());
        } else if !old.contains(id) || places.contains_key(*id) {
            let k = between(last.as_deref(), next.peek().map(|n| n.1));
            out.push((id.to_string(), k.clone()));
            last = Some(k);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_always_room() {
        let (mut a, b) = (between(None, None), between(Some(&between(None, None)), None));
        for _ in 0..2000 {
            let m = between(Some(&a), Some(&b));
            assert!(is_place(&m) && a < m && m < b, "{a} < {m} < {b}");
            a = m;
        }
        let (a, mut b) = (between(None, None), between(Some(&between(None, None)), None));
        for _ in 0..2000 {
            let m = between(Some(&a), Some(&b));
            assert!(is_place(&m) && a < m && m < b, "{a} < {m} < {b}");
            b = m;
        }
        let mut k = between(None, None);
        for _ in 0..20_000 {
            let n = between(Some(&k), None);
            assert!(n > k && n.len() == 8, "adding at the end stays short");
            k = n;
        }
        let mut low = "00000300".to_string();
        for _ in 0..50 {
            let n = between(None, Some(&low));
            assert!(n < low, "{n} < {low}");
            low = n;
        }
        let top = between(Some("fffffff0"), None);
        assert!(top.as_str() > "fffffff0");
    }

    #[test]
    fn odd_places_do_no_harm() {
        for good in ["40000000", "00000000", "4000000f0i", "40000000z"] {
            assert!(is_place(good), "{good}");
        }
        for bad in
            ["", "4000000", "400000000", "40000000a0", "4000000G", "+0000000", "40000000A", "4000000é", "40000000 "]
        {
            assert!(!is_place(bad), "{bad}");
        }
        for b in ["400000000", "4000000000000", "40000000A", "40000000é", "x", ""] {
            assert!(is_place(&between(Some("40000000"), Some(b))), "{b}");
            assert!(is_place(&between(None, Some(b))), "{b}");
        }
        let mut k = between(None, None);
        for _ in 0..50 {
            k = right_after(&k);
            assert!(is_place(&k));
        }
    }

    /// Give a list places, apply a change, and read it back sorted.
    fn change(was: &[&str], now: &[&str]) -> usize {
        let mut places: HashMap<String, String> = arrange(&[], was, &HashMap::new()).into_iter().collect();
        let new = arrange(was, now, &places);
        let n = new.len();
        places.extend(new);
        let mut v: Vec<&str> = now.to_vec();
        v.sort_by_key(|i| &places[*i]);
        assert_eq!(v, now);
        n
    }

    #[test]
    fn few_places_change() {
        let was = ["a", "b", "c", "d", "e"];
        assert!(!rearranged(&was, &["a", "c", "e"]) && rearranged(&was, &["b", "a"]) && rearranged(&[], &["x"]));
        assert_eq!(change(&was, &["a", "x", "b", "c", "d", "e"]), 1);
        assert_eq!(change(&was, &["e", "a", "b", "c", "d"]), 1, "the last one to the front");
        assert_eq!(change(&was, &["b", "c", "d", "e", "a"]), 1, "the first one to the end");
        assert_eq!(change(&was, &["e", "d", "c", "b", "a"]), 4);
        assert_eq!(change(&was, &["x", "y", "c", "z"]), 3);
    }

    #[test]
    fn equal_places_make_room() {
        let same = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let mut p: HashMap<String, String> = same(&[("a", "40000000"), ("b", "40000000"), ("c", "40000100")]);
        let new = arrange(&["a", "b", "c"], &["a", "x", "b", "c"], &p);
        p.extend(new);
        assert!(p["a"] < p["x"] && p["x"] < p["b"] && p["b"] < p["c"], "{p:?}");
        let gone = arrange(&["a", "z", "c"], &["a", "z", "y", "c"], &p);
        assert_eq!(gone.len(), 1, "what was removed elsewhere stays removed");
    }
}
