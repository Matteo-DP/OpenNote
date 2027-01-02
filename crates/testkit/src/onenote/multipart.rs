//! Requests with several parts: a page, its handwriting and its files.

/// Name and content of each part. Empty if this is something else.
pub(super) fn parts(body: &str) -> Vec<(&str, &str)> {
    let Some(mark) = body.lines().next().filter(|l| l.starts_with("--")) else { return vec![] };
    let mut all = vec![];
    for p in body[mark.len()..].split(&format!("\r\n{mark}")) {
        let Some((head, data)) = p.split_once("\r\n\r\n") else { continue }; // the end
        let name = head.split_once("name=\"").map_or("", |h| h.1).split('"').next().unwrap();
        all.push((name, data));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_taken_apart() {
        let body = "--B\r\nContent-Disposition: form-data; name=\"Commands\"\r\n\r\n[1]\r\n--B\r\nX: name=\"part0\"\r\n\r\na\r\n--c\r\n--B--\r\n";
        assert_eq!(parts(body), [("Commands", "[1]"), ("part0", "a\r\n--c")]);
        assert!(parts("<html></html>").is_empty());
    }
}
