//! The checks for the real service, on the imitation.
mod common;
use common::{BODY, contract::*, rig};
use std::time::Duration;

#[test]
fn the_imitation_does_what_opennote_relies_on() {
    let mut failed = vec![];
    for (n, (name, check)) in CHECKS.iter().enumerate() {
        let r = rig(&format!("contract{n}"), BODY);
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
