//! The checks for the real service, on the imitation.
mod common;
use common::{BODY, contract::*, rig};
use std::time::Duration;

#[test]
fn the_imitation_does_what_opennote_relies_on() {
    let mut failed = vec![];
    for (n, (name, check)) in CHECKS.iter().enumerate() {
        let r = rig(&format!("contract{n}"), BODY);
        r.srv.lock().unwrap().stuck_dates = true;
        let mut p = Place {
            w: r.worker(),
            db: r.dir.join("db"),
            graph: format!("{}/v1.0", r.url),
            notebook: "n".into(),
            section: "s".into(),
            other: "s2".into(),
            pause: Duration::from_millis(50),
            patience: Duration::from_secs(4),
        };
        if let Err(e) = check(&mut p) {
            failed.push(format!("{name}: {e}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// People paste the log in public.
#[test]
fn the_log_shows_every_request_and_nothing_private() {
    let all = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["the_imitation_does_what_opennote_relies_on", "--exact", "--nocapture"])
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
