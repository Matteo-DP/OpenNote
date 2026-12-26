//! Shows misspelled words and offers corrections.
use super::*;
use crate::spell::{self, Verdict};

#[derive(Default)]
pub(super) struct Spelling {
    ask: RefCell<Option<std::sync::mpsc::Sender<Vec<String>>>>,
    /// What is known about words. `None` inside means the answer is awaited.
    known: RefCell<HashMap<String, Option<Verdict>>>,
    /// Words added by the user.
    own: RefCell<HashSet<String>>,
}

const OWN: &str = "words";

impl Ui {
    /// Start checking with the chosen dictionary. Does nothing without one.
    pub(super) fn start_spelling(self: &Rc<Self>) {
        let s = &self.spelling;
        s.ask.take();
        s.known.borrow_mut().clear();
        *s.own.borrow_mut() =
            self.prefs.get(OWN).unwrap_or_default().split(' ').filter(|w| !w.is_empty()).map(String::from).collect();
        let Some(dict) = self.prefs.get("dictionary") else { return self.check_spelling() };
        let (tx, rx) = async_channel::unbounded();
        match spell::start(&dict, move |r| drop(tx.send_blocking(r))) {
            Ok(ask) => *s.ask.borrow_mut() = Some(ask),
            Err(e) => return self.say(&format!("Spelling needs the program hunspell ({e})")),
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            async move {
                while let Ok(r) = rx.recv().await {
                    ui.spelling.known.borrow_mut().extend(r.into_iter().map(|(w, v)| (w, Some(v))));
                    ui.check_spelling();
                }
            }
        ));
        self.check_spelling();
    }

    /// Mark wrong words on the open page, and ask about new ones.
    pub(super) fn check_spelling(&self) {
        let s = &self.spelling;
        let on = s.ask.borrow().is_some();
        let mut new = vec![];
        for o in self.texts() {
            if !on {
                o.mark("x:wrong", &[]);
                continue;
            }
            let cursor = o.buffer().cursor_position();
            let typing = o.view.has_focus();
            let mut wrong = vec![];
            for (a, b, w) in spell::words(&o.all_text()) {
                let known = s.known.borrow().get(&w).cloned();
                match known {
                    _ if s.own.borrow().contains(&w) => {}
                    None => {
                        s.known.borrow_mut().insert(w.clone(), None);
                        new.push(w);
                    }
                    // Not the word that is being typed.
                    Some(Some(Some(_))) if !(typing && cursor == b) => wrong.push((a, b)),
                    _ => {}
                }
            }
            o.mark("x:wrong", &wrong);
        }
        if let Some(ask) = s.ask.borrow().as_ref().filter(|_| !new.is_empty()) {
            let _ = ask.send(new);
        }
    }

    /// For checks: answers without the program.
    pub(super) fn spell_with(&self, words: &[(&str, Option<Vec<&str>>)]) {
        let known = |v: &Option<Vec<&str>>| Some(v.as_ref().map(|v| v.iter().map(|w| w.to_string()).collect()));
        *self.spelling.ask.borrow_mut() = Some(std::sync::mpsc::channel().0);
        self.spelling.known.borrow_mut().extend(words.iter().map(|(w, v)| (w.to_string(), known(v))));
        self.check_spelling();
    }

    /// The wrong word at a place, with suggestions.
    fn wrong_at(&self, o: &Outline, at: i32) -> Option<((i32, i32), Vec<String>, String)> {
        self.spelling.ask.borrow().as_ref()?;
        let (a, b, w) = spell::words(&o.all_text()).into_iter().find(|w| (w.0..=w.1).contains(&at))?;
        if self.spelling.own.borrow().contains(&w) {
            return None;
        }
        let v = self.spelling.known.borrow().get(&w)?.clone()??;
        Some(((a, b), v, w))
    }

    /// What a right click at a place offers besides the usual.
    pub(super) fn context_menu(&self, o: &Outline, at: i32) -> gio::Menu {
        let m = gio::Menu::new();
        if let Some((r, list, word)) = self.wrong_at(o, at) {
            o.buffer().select_range(&o.buffer().iter_at_offset(r.0), &o.buffer().iter_at_offset(r.1));
            let fix = gio::Menu::new();
            let add = |m: &gio::Menu, label: &str, action: &str, v: &str| {
                let i = gio::MenuItem::new(Some(&label.replace('_', "__")), None);
                i.set_action_and_target_value(Some(action), Some(&v.to_variant()));
                m.append_item(&i);
            };
            list.iter().take(6).for_each(|w| add(&fix, w, "win.correct", w));
            m.append_section(Some(if list.is_empty() { "No suggestions" } else { "Spelling" }), &fix);
            let keep = gio::Menu::new();
            add(&keep, "Add to my words", "win.learn", &word);
            m.append_section(None, &keep);
        }
        if at >= 0 && !o.link_at(at).is_empty() {
            // The menu acts on the link at the cursor.
            if !o.buffer().has_selection() {
                o.buffer().place_cursor(&o.buffer().iter_at_offset(at));
            }
            *self.focus.borrow_mut() = Some(o.clone());
            m.append_section(None, &Self::link_menu());
        }
        if o.table().is_some() {
            m.append_section(None, &insert::table_menu());
        }
        m
    }

    /// Replace the selected word.
    pub(super) fn correct(self: &Rc<Self>, with: &str) {
        self.format(|o| {
            if let Some((a, b)) = o.buffer().selection_bounds() {
                o.replace(&[(a.offset(), b.offset())], with);
            }
        });
        self.check_spelling();
    }

    pub(super) fn learn(&self, word: &str) {
        self.spelling.own.borrow_mut().insert(word.into());
        let mut all: Vec<_> = self.spelling.own.borrow().iter().cloned().collect();
        all.sort();
        self.prefs.set(OWN, &all.join(" "));
        self.check_spelling();
    }

    /// Select the next wrong word after the cursor, going round.
    pub(super) fn next_wrong(self: &Rc<Self>) {
        if self.spelling.ask.borrow().is_none() {
            return self.say("Choose a dictionary first, under View › Spelling");
        }
        let all = self.texts();
        let focus = self.focus.borrow().clone();
        let here = focus.as_ref().and_then(|f| all.iter().position(|o| o.view == f.view)).unwrap_or(0);
        let from =
            focus.map_or(0, |f| f.buffer().selection_bounds().map_or(f.buffer().cursor_position(), |b| b.1.offset()));
        for k in 0..=all.len() {
            let o = &all[(here + k) % all.len()];
            for (a, _, _) in spell::words(&o.all_text()) {
                if k == 0 && a < from {
                    continue;
                }
                if let Some(((a, b), _, _)) = self.wrong_at(o, a) {
                    o.view.grab_focus();
                    o.buffer().select_range(&o.buffer().iter_at_offset(a), &o.buffer().iter_at_offset(b));
                    return self.scroll_to(o, a);
                }
            }
        }
        self.say("No spelling mistakes found");
    }

    /// Choose a dictionary, or none.
    pub(super) fn set_dictionary(self: &Rc<Self>, name: &str) {
        self.prefs.set("dictionary", name);
        if let Some(a) = self.win.lookup_action("dictionary").and_downcast::<gio::SimpleAction>() {
            a.set_state(&name.to_variant());
        }
        self.start_spelling();
    }

    /// The menu lists the dictionaries when it is opened.
    pub(super) fn spelling_menu(&self) -> gtk::MenuButton {
        let b = ribbon::drop_down(&ribbon::labelled("spell", "Spelling"), "Check spelling", &gio::Menu::new());
        b.set_create_popup_func(|b| {
            let m = gio::Menu::new();
            let all = spell::dictionaries();
            m.append(Some("Off"), Some("win.dictionary::"));
            let list = gio::Menu::new();
            all.iter().for_each(|d| list.append(Some(&d.replace('_', "__")), Some(&format!("win.dictionary::{d}"))));
            if all.len() > 1 {
                let both = all.join(",");
                list.append(Some("All of these"), Some(&format!("win.dictionary::{both}")));
            }
            let head = if all.is_empty() {
                "No dictionaries found. Install one, such as hunspell-en_us"
            } else {
                "Dictionary"
            };
            m.append_section(Some(head), &list);
            let next = gio::Menu::new();
            next.append(Some("Next mistake (Alt+F7)"), Some("win.next-wrong"));
            m.append_section(None, &next);
            b.set_menu_model(Some(&m));
        });
        b
    }
}
