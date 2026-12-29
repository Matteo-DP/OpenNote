//! Runs the interface checks on a private headless display (GTK's Broadway
//! backend), so `cargo test` covers them without opening windows.
use std::{
    process::{Child, Command, Stdio},
    time::Duration,
};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn interface_checks_pass() {
    let n = 100 + std::process::id() % 800;
    let display = format!(":{n}");
    let server = Command::new("gtk4-broadwayd")
        .args(["--address", "127.0.0.1", "--port", &(20_000 + n).to_string(), &display])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("gtk4-broadwayd is needed for interface tests; it is part of GTK 4");
    let _server = Server(server);
    std::thread::sleep(Duration::from_millis(500));
    let out = Command::new(env!("CARGO_BIN_EXE_opennote"))
        .arg("--self-test")
        .env("GDK_BACKEND", "broadway")
        .env("BROADWAY_DISPLAY", &display)
        .env("GSK_RENDERER", "cairo")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}\n{}", String::from_utf8_lossy(&out.stderr));
    assert!(text.contains("all checks passed"), "{text}");
}

/// GTK draws strips at the edges of anything that scrolls. A background on
/// them hides part of the page.
#[test]
fn styles_do_not_cover_the_edges_of_the_page() {
    let css = include_str!("../src/style.css");
    for rule in css.lines().filter(|l| l.contains("background")) {
        let selectors = rule.split('{').next().unwrap();
        assert!(!selectors.split(',').any(|s| s.trim().ends_with("> *")), "{rule}");
    }
}
