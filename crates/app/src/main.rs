//! Quire: a native Linux client for OneNote notebooks.
mod editor;
mod editor_tests;
mod ink;
mod ink_tests;

use gtk::glib;

fn main() -> glib::ExitCode {
    let ok = editor_tests::run() && ink_tests::run();
    println!("{}", if ok { "all checks passed" } else { "CHECKS FAILED" });
    if ok { glib::ExitCode::SUCCESS } else { glib::ExitCode::FAILURE }
}
