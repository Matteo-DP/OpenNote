//! OpenNote: a native Linux client for OneNote notebooks.
mod check;
mod drawer;
mod editor;
mod editor_tests;
mod icons;
mod ink;
mod ink_tests;
mod logo;
mod paper;
mod prefs;
mod sheet;
mod spell;
mod table;
mod window;
mod zoom;

use gtk::{gio, glib, prelude::*};
use std::{path::PathBuf, time::Instant};

#[derive(Clone)]
pub struct Options {
    pub demo: bool,
    pub timing: bool,
    pub bulk: usize,
    /// Page to open first, by its place in the list.
    pub page: u32,
    /// Tab to show first.
    pub tab: Option<String>,
    pub screenshot: Option<PathBuf>,
    /// Actions to run on the sample notebook before the screenshot.
    pub actions: Vec<String>,
    pub started: Instant,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            demo: false,
            timing: false,
            bulk: 0,
            page: 0,
            tab: None,
            screenshot: None,
            actions: vec![],
            started: Instant::now(),
        }
    }
}

/// Also the name of the menu entry and of the icon.
const ID: &str = "io.github.nekros.OpenNote";

const HELP: &str = "OpenNote, a fast native client for OneNote notebooks

Usage: opennote [OPTIONS]
  --demo               open a sample notebook in a temporary store, offline
  --bulk N             like --demo, with N generated pages
  --page N             open the Nth page of the first section (from 0)
  --tab NAME           start on the Home, Insert, Draw or View tab
  --timing             print startup and page-open times
  --screenshot FILE    save the window as a PNG and exit
  --do ACTION          with --demo and --screenshot: do this first, such as table::row-below
  --ink-check          test handwriting on your account, on a new page
  --pdf-check          test long PDFs on your account, on a new page
  --self-test          run the interface checks and exit";

fn main() -> glib::ExitCode {
    let mut o = Options::default();
    let mut test = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--demo" => o.demo = true,
            "--page" => o.page = args.next().and_then(|n| n.parse().ok()).unwrap_or(0),
            "--tab" => o.tab = args.next(),
            "--timing" => o.timing = true,
            "--bulk" => o.bulk = args.next().and_then(|n| n.parse().ok()).unwrap_or(5000),
            "--screenshot" => o.screenshot = args.next().map(PathBuf::from),
            "--do" => o.actions.extend(args.next()),
            "--self-test" => test = true,
            "--ink-check" | "--pdf-check" => {
                return match if a == "--ink-check" { check::run() } else { check::pdf() } {
                    Ok(()) => glib::ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("opennote: {e}");
                        glib::ExitCode::FAILURE
                    }
                };
            }
            _ => {
                println!("{HELP}");
                return if a == "--help" || a == "-h" { glib::ExitCode::SUCCESS } else { glib::ExitCode::FAILURE };
            }
        }
    }
    if !o.demo {
        o.actions.clear(); // never on real notes
    }
    if test {
        let ok = editor_tests::run() && table::run() && ink_tests::run() && window::tests::run();
        println!("{}", if ok { "all checks passed" } else { "CHECKS FAILED" });
        return if ok { glib::ExitCode::SUCCESS } else { glib::ExitCode::FAILURE };
    }
    // One instance per store; demo windows stand alone.
    let flags = if o.demo || o.bulk > 0 { gio::ApplicationFlags::NON_UNIQUE } else { gio::ApplicationFlags::empty() };
    let app = gtk::Application::new(Some(ID), flags);
    app.connect_startup(|_| gtk::Window::set_default_icon_name(ID));
    let o = std::rc::Rc::new(o);
    app.connect_activate(move |app| match app.active_window() {
        Some(w) => w.present(),
        None => {
            if let Err(e) = window::open(app, o.clone()) {
                eprintln!("opennote: {e}");
                app.quit();
            }
        }
    });
    app.run_with_args::<&str>(&[])
}
