//! What OpenNote relies on, checked on the imitation: one test for each.
use libtest_mimic::{Arguments, Trial, run};
use opennote_testkit::{
    contract::{CHECKS, Place},
    onenote::{BODY, rig},
};

const PRIVATE: &str = "the log shows every request and nothing private";

fn main() {
    let args = Arguments::from_args();
    let checks = CHECKS.iter().enumerate().map(|(n, (name, check))| {
        Trial::test(*name, move || {
            let r = rig(&format!("contract{n}"), BODY);
            Ok(check(&mut Place::imitated(&r))?)
        })
    });
    let mut all: Vec<_> = checks.collect();
    all.push(Trial::test(PRIVATE, || {
        nothing_private();
        Ok(())
    }));
    run(&args, all).exit();
}

/// People paste the log in public.
fn nothing_private() {
    let all = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--skip", PRIVATE])
        .env("OPENNOTE_LOG", "debug")
        .output()
        .unwrap();
    let log = String::from_utf8(all.stderr).unwrap();
    for what in ["GET /", "POST /", "PATCH /", "DELETE /", "(sign-in, refresh_token) -> 200", "new page: 3 strokes"] {
        assert!(log.contains(what), "{what} is not in\n{log}");
    }
    for what in ["SECRET", "Bearer", "first line", "changed line", "Used elsewhere"] {
        assert!(!log.contains(what), "{what} is in\n{log}");
    }
}
