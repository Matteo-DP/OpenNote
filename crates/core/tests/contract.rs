//! What OpenNote relies on, checked on the imitation: one test for each.
use libtest_mimic::{Arguments, Trial, run};
use opennote_testkit::{
    contract::{CHECKS, Place},
    fixture::Folder,
    onenote::{BODY, rig},
};

const PRIVATE: &str = "the log and the diagrams show every request and nothing private";

fn main() {
    let args = Arguments::from_args();
    let checks = CHECKS.iter().enumerate().map(|(n, (name, check))| {
        Trial::test(*name, move || {
            let r = rig(&format!("contract{n}"), BODY);
            Ok(Place::imitated(&r).run(name, *check)?)
        })
    });
    let mut all: Vec<_> = checks.collect();
    all.push(Trial::test(PRIVATE, || {
        nothing_private();
        Ok(())
    }));
    run(&args, all).exit();
}

/// People paste them in public.
fn nothing_private() {
    let dir = Folder::new("private");
    let all = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--skip", PRIVATE])
        .env("OPENNOTE_LOG", "debug")
        .env("OPENNOTE_DIAGRAMS", "all")
        .env("CARGO_TARGET_DIR", &*dir)
        .output()
        .unwrap();
    let log = String::from_utf8(all.stderr).unwrap();
    for what in ["GET /", "POST /", "PATCH /", "DELETE /", "(sign-in, refresh_token) -> 200", "new page: 3 strokes"] {
        assert!(log.contains(what), "{what} is not in\n{log}");
    }
    let files: Vec<_> =
        std::fs::read_dir(dir.join("test-diagrams/contract")).unwrap().map(|f| f.unwrap().path()).collect();
    assert_eq!(files.len(), 2 * CHECKS.len(), "one diagram for each check, and its trace: {files:?}");
    let mut shown: Vec<_> = files.iter().map(|f| std::fs::read_to_string(f).unwrap()).collect();
    shown.push(log);
    for what in ["SECRET", "Bearer", "first line", "changed line", "Used elsewhere"] {
        for s in &shown {
            assert!(!s.contains(what), "{what} is in\n{s}");
        }
    }
}
