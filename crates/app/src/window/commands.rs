//! One searchable list of everything OpenNote can do, with the shortcuts.
use super::*;

/// Group, name, and action.
#[rustfmt::skip]
pub(super) const COMMANDS: &[(&str, &str, &str)] = &[
    ("File", "New page", "win.new"),
    ("File", "Import PDF", "win.import"),
    ("File", "Import notebook or section from OneNote files", "win.import-notebook"),
    ("File", "Import notebook or section into an OpenNote notebook", "win.import-own"),
    ("File", "New from template: lined paper", "win.template::Lined paper"),
    ("File", "New from template: graph paper", "win.template::Graph paper"),
    ("File", "New from template: lecture notes", "win.template::Lecture notes"),
    ("File", "New from template: meeting", "win.template::Meeting"),
    ("File", "New from template: to-do list", "win.template::To-do list"),
    ("File", "Save this page as a template", "win.keep-template"),
    ("File", "Print", "win.export::print"),
    ("File", "Export as PDF", "win.export::pdf"),
    ("File", "Export as web page", "win.export::html"),
    ("File", "Export as text", "win.export::txt"),
    ("File", "Settings for new pages", "win.settings"),
    ("File", "Sync now", "win.sync"),
    ("File", "Delete page", "win.delete"),
    ("File", "Page versions", "win.open-page::versions"),
    ("File", "Copy link to this page", "win.open-page::link"),
    ("File", "Open this page in the browser", "win.open-page::browse"),
    ("File", "New section", "win.make::here:section"),
    ("File", "New section group", "win.make::here:group"),
    ("File", "New notebook", "win.make::here:notebook"),
    ("File", "Copy this notebook from OneNote to OpenNote", "win.node::here:copy"),
    ("File", "Rename this notebook", "win.node::here:rename"),
    ("File", "Delete this notebook", "win.node::here:delete"),
    ("File", "Backups: make, restore, choose a folder", "win.backups"),
    ("File", "OneNote pages: keep, show or hide replaced ones", "win.replaced"),
    ("File", "Connect Microsoft account", "win.connect"),
    ("File", "Connect OpenNote server", "win.server"),
    ("File", "Disconnect OpenNote server", "win.server-off"),
    ("File", "Close", "win.close"),
    ("Edit", "Undo", "win.undo"),
    ("Edit", "Redo", "win.redo"),
    ("Edit", "Cut", "win.cut"),
    ("Edit", "Copy", "win.copy"),
    ("Edit", "Paste", "win.paste"),
    ("Edit", "Paste without formatting", "win.paste-plain"),
    ("Edit", "Find on the page", "win.find-page"),
    ("Edit", "Replace", "win.replace"),
    ("Edit", "Next match", "win.find-next"),
    ("Edit", "Previous match", "win.find-previous"),
    ("Edit", "Move paragraph up", "win.line-up"),
    ("Edit", "Move paragraph down", "win.line-down"),
    ("Edit", "Count words", "win.words"),
    ("Edit", "Next spelling mistake", "win.next-wrong"),
    ("Text", "Bold", "win.bold"),
    ("Text", "Italic", "win.italic"),
    ("Text", "Underline", "win.underline"),
    ("Text", "Strikethrough", "win.strike"),
    ("Text", "Subscript", "win.sub"),
    ("Text", "Superscript", "win.sup"),
    ("Text", "Highlight", "win.mark"),
    ("Text", "Text colour", "win.recolour"),
    ("Text", "Larger text", "win.grow"),
    ("Text", "Smaller text", "win.shrink"),
    ("Text", "Clear formatting", "win.clear"),
    ("Text", "Bulleted list", "win.bullet"),
    ("Text", "Numbered list", "win.number"),
    ("Text", "Indent", "win.indent"),
    ("Text", "Outdent", "win.outdent"),
    ("Text", "Normal text", "win.look::normal"),
    ("Text", "Heading 1", "win.look::h1"),
    ("Text", "Heading 2", "win.look::h2"),
    ("Text", "Heading 3", "win.look::h3"),
    ("Text", "Align left", "win.align::left"),
    ("Text", "Align right", "win.align::right"),
    ("Text", "Copy formatting", "win.painter"),
    ("Text", "To do", "win.tag::to-do"),
    ("Text", "Remove tags", "win.untag"),
    ("Insert", "Picture", "win.insert-picture"),
    ("Insert", "File", "win.attach"),
    ("Insert", "Link", "win.link"),
    ("Insert", "Table", "win.insert-table::3x3"),
    ("Insert", "Date", "win.date::date"),
    ("Insert", "Time", "win.date::time"),
    ("Insert", "Date and time", "win.date::both"),
    ("Insert", "Record sound", "win.record"),
    ("Insert", "Online video", "win.video"),
    ("Draw", "Pen or typing", "win.draw"),
    ("Draw", "Lasso", "win.tool::lasso"),
    ("Draw", "Eraser, whole strokes", "win.tool::eraser"),
    ("Draw", "Eraser, small", "win.tool::rub:4"),
    ("Draw", "Eraser, medium", "win.tool::rub:9"),
    ("Draw", "Eraser, large", "win.tool::rub:20"),
    ("Draw", "Neat shapes", "win.neat"),
    ("Draw", "Straight lines (ruler)", "win.ruler"),
    ("Draw", "Insert space", "win.tool::space"),
    ("Draw", "Draw a line", "win.tool::shape:line"),
    ("Draw", "Draw an arrow", "win.tool::shape:arrow"),
    ("Draw", "Draw a rectangle", "win.tool::shape:rectangle"),
    ("Draw", "Draw an ellipse", "win.tool::shape:ellipse"),
    ("Draw", "Draw a triangle", "win.tool::shape:triangle"),
    ("Draw", "Draw axes", "win.tool::shape:axes"),
    ("Draw", "Select all handwriting", "win.ink::all"),
    ("Draw", "Replay handwriting", "win.ink::replay"),
    ("Draw", "Draw with touch", "win.touch"),
    ("View", "Commands and shortcuts", "win.commands"),
    ("View", "Dark page", "win.dark-page"),
    ("View", "Lines on the page", "win.lines::college"),
    ("View", "Grid on the page", "win.lines::grid"),
    ("View", "No lines on the page", "win.lines::"),
    ("View", "Slides: PDFs one page at a time", "win.slides"),
    ("View", "Slide: whole page or full width", "win.slide::fit"),
    ("View", "Slide overview", "win.slide::overview"),
    ("Edit", "Copy the text of this slide", "win.slide::text"),
    ("Go", "Next slide", "win.slide::next"),
    ("Go", "Previous slide", "win.slide::previous"),
    ("Go", "First slide", "win.slide::first"),
    ("Go", "Last slide", "win.slide::last"),
    ("View", "Lines on all pages", "win.all-lines::college"),
    ("View", "Grid on all pages", "win.all-lines::grid"),
    ("View", "No lines on all pages", "win.all-lines::"),
    ("View", "Reader", "win.reader"),
    ("View", "Full page", "win.full-page"),
    ("View", "Show or hide the lists", "win.nav"),
    ("View", "Show or hide the toolbar", "win.ribbon"),
    ("View", "Customise sizes, tools and animations", "win.customise"),
    ("View", "Colours of the window", "win.colours"),
    ("View", "Colours: OpenNote", "win.scheme::OpenNote"),
    ("View", "Colours: Black", "win.scheme::Black"),
    ("View", "Colours: Graphite", "win.scheme::Graphite"),
    ("View", "Colours: Midnight", "win.scheme::Midnight"),
    ("View", "Colours: Ocean", "win.scheme::Ocean"),
    ("View", "Colours: Forest", "win.scheme::Forest"),
    ("View", "Colours: Plum", "win.scheme::Plum"),
    ("View", "Colours: Rose", "win.scheme::Rose"),
    ("View", "Colours: Ember", "win.scheme::Ember"),
    ("View", "Hide the tools when not in use, on or off", "win.switch::auto-tools"),
    ("View", "Hide the tools in full page, on or off", "win.switch::bare-full"),
    ("View", "Animations, on or off", "win.switch::animations"),
    ("View", "Small tools and lists", "win.sizes::Small"),
    ("View", "Normal tools and lists", "win.sizes::Normal"),
    ("View", "Large tools and lists", "win.sizes::Large"),
    ("View", "Tools and lists for touch", "win.sizes::Touch"),
    ("View", "Zoom in", "win.zoom-in"),
    ("View", "Zoom out", "win.zoom-out"),
    ("View", "Actual size", "win.zoom-reset"),
    ("View", "Fit width", "win.zoom-fit"),
    ("Go", "Search all notes", "win.find"),
    ("Go", "Tagged notes", "win.find-tags"),
    ("Go", "Recent pages", "win.recent"),
    ("Go", "Deleted pages", "win.deleted"),
    ("Go", "Previous page", "win.previous-page"),
    ("Go", "Next page", "win.next-page"),
];

/// Whether all words occur, in any order and case.
fn fits(words: &str, name: &str) -> bool {
    let name = name.to_lowercase();
    words.to_lowercase().split_whitespace().all(|w| name.contains(w))
}

impl Ui {
    pub(super) fn commands_dialog(self: &Rc<Self>) {
        let app = self.win.application();
        let keys = |action: &str| {
            let v = app.as_ref().map(|a| a.accels_for_action(action)).unwrap_or_default();
            v.first()
                .and_then(gtk::accelerator_parse)
                .map_or(String::new(), |(k, m)| gtk::accelerator_get_label(k, m).into())
        };
        let w = gtk::Window::builder()
            .title("Commands and shortcuts")
            .transient_for(&self.win)
            .modal(true)
            .default_width(460)
            .default_height(520)
            .build();
        let find = gtk::SearchEntry::builder().placeholder_text("What do you want to do?").build();
        let list = gtk::ListBox::builder().css_classes(["commands"]).selection_mode(gtk::SelectionMode::Browse).build();
        for (group, name, action) in COMMANDS {
            let row = gtk::Box::builder().spacing(10).build();
            row.append(&gtk::Label::builder().label(*name).xalign(0.0).hexpand(true).build());
            let k = keys(action);
            row.append(
                &gtk::Label::builder().label(if k.is_empty() { *group } else { &k }).css_classes(["dim-label"]).build(),
            );
            list.append(&row);
        }
        let first = glib::clone!(
            #[weak]
            list,
            move || {
                let mut i = 0;
                while let Some(r) = list.row_at_index(i) {
                    if r.is_child_visible() {
                        return list.select_row(Some(&r));
                    }
                    i += 1;
                }
            }
        );
        list.set_filter_func(glib::clone!(
            #[weak]
            find,
            #[upgrade_or]
            true,
            move |r| COMMANDS.get(r.index() as usize).is_some_and(|c| fits(&find.text(), &format!("{} {}", c.0, c.1)))
        ));
        find.connect_search_changed(glib::clone!(
            #[weak]
            list,
            #[strong]
            first,
            move |_| {
                list.invalidate_filter();
                first();
            }
        ));
        find.set_search_delay(0);
        list.connect_row_activated(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            w,
            move |_, r| {
                let Some(c) = COMMANDS.get(r.index() as usize) else { return };
                w.close();
                // Once the window has the focus back.
                let action = c.2;
                glib::idle_add_local_once(move || ui.run(action));
            }
        ));
        find.connect_activate(glib::clone!(
            #[weak]
            list,
            move |_| {
                if let Some(r) = list.selected_row() {
                    r.emit_by_name::<()>("activate", &[]);
                }
            }
        ));
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            w,
            #[weak]
            list,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                match key {
                    gdk::Key::Escape => w.close(),
                    // Arrows move through the list while the cursor stays in the box.
                    gdk::Key::Down | gdk::Key::Up => {
                        let by = if key == gdk::Key::Down { 1 } else { -1 };
                        let mut i = list.selected_row().map_or(0, |r| r.index()) + by;
                        while let Some(r) = list.row_at_index(i) {
                            if r.is_child_visible() {
                                list.select_row(Some(&r));
                                r.grab_focus();
                                break;
                            }
                            i += by;
                        }
                    }
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        w.add_controller(keys);
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).css_classes(["form"]).build();
        col.append(&find);
        col.append(&lists::scrolled(&list));
        w.set_child(Some(&col));
        first();
        w.present();
        find.grab_focus();
    }

    /// Activate `win.name` or `win.name::target`.
    pub(super) fn run(&self, action: &str) {
        if let Ok((name, target)) = gio::Action::parse_detailed_name(action) {
            let name = name.strip_prefix("win.").unwrap_or(&name).to_string();
            gio::prelude::ActionGroupExt::activate_action(&self.win, &name, target.as_ref());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_found_by_words() {
        assert!(
            fits("", "Draw Lasso") && fits("arrow DRAW", "Draw Draw an arrow") && !fits("arrow x", "Draw an arrow")
        );
        let names: HashSet<_> = COMMANDS.iter().map(|c| c.2).collect();
        assert_eq!(names.len(), COMMANDS.len());
    }
}
