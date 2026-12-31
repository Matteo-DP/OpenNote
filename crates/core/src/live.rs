//! Where the tests on Microsoft's service find their account. Kept apart from
//! the application, so that they cannot reach anyone's real notes by mistake.
use crate::{Error, Result};
use std::path::{Path, PathBuf};

const HOW: &str = "see “Tests on Microsoft's service” in docs/testing.md";

/// The folder that `OPENNOTE_LIVE_DIR` names, if it is not the application's.
pub fn folder() -> Result<PathBuf> {
    let dir = std::env::var_os("OPENNOTE_LIVE_DIR")
        .map(PathBuf::from)
        .ok_or(Error::Other(format!("OPENNOTE_LIVE_DIR is not set: {HOW}")))?;
    check(&dir)?;
    Ok(dir)
}

fn check(dir: &Path) -> Result<()> {
    let no = |why: &str| Err(Error::Other(format!("{}: {why}; {HOW}", dir.display())));
    if !dir.is_dir() {
        return no("there is no such folder");
    }
    // The application keeps its sign-in next to its notes.
    if dir.join("notes.db").exists() || dir.canonicalize()?.ends_with("opennote") {
        return no("this is the folder of the application, not one for tests");
    }
    Ok(())
}

/// The registered app, and the organisation if it is for one only.
pub fn app(dir: &Path) -> Result<(String, String)> {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default().trim().to_string();
    match read("client_id") {
        id if id.is_empty() => Err(Error::Other(format!("there is no client_id in {}; {HOW}", dir.display()))),
        id => Ok((id, read("tenant"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_stay_away_from_the_application() {
        let top = std::env::temp_dir().join(format!("opennote-livedir-{}", std::process::id()));
        let (good, real) = (top.join("account"), top.join("opennote"));
        [&good, &real].iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
        assert!(check(&good).is_ok() && check(&real).is_err() && check(&top.join("none")).is_err());
        assert!(app(&good).is_err());
        std::fs::write(good.join("client_id"), "abc\n").unwrap();
        assert_eq!(app(&good).unwrap(), ("abc".into(), String::new()));
        std::fs::write(good.join("notes.db"), "").unwrap();
        assert!(check(&good).is_err());
        std::fs::remove_dir_all(top).unwrap();
    }
}
