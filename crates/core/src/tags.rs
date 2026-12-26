//! Note tags. A line keeps them as one string, `to-do:completed,important`,
//! the way the service writes them. Unknown tags stay where they are.
use crate::doc::Line;

pub struct Tag {
    pub id: &'static str,
    pub name: &'static str,
    /// Shown before the line. Empty: a box to tick.
    pub sign: &'static str,
    pub colour: &'static str,
}

const fn t(id: &'static str, name: &'static str, sign: &'static str, colour: &'static str) -> Tag {
    Tag { id, name, sign, colour }
}

/// Every tag the service knows. The first nine have Ctrl+1 to Ctrl+9.
pub const TAGS: [Tag; 29] = [
    t("to-do", "To do", "", "#2e7d5b"),
    t("important", "Important", "★", "#c98a00"),
    t("question", "Question", "?", "#7030a0"),
    t("remember-for-later", "Remember for later", "◆", "#b58900"),
    t("definition", "Definition", "≡", "#2f7d4f"),
    t("highlight", "Highlight", "✎", "#a67c00"),
    t("contact", "Contact", "@", "#0070c0"),
    t("address", "Address", "⌂", "#0070c0"),
    t("phone-number", "Phone number", "☎", "#0070c0"),
    t("web-site-to-visit", "Web site to visit", "↗", "#0070c0"),
    t("idea", "Idea", "✦", "#c98a00"),
    t("password", "Password", "⚿", "#7f7f7f"),
    t("critical", "Critical", "!", "#c00000"),
    t("project-a", "Project A", "A", "#c00000"),
    t("project-b", "Project B", "B", "#a67c00"),
    t("movie-to-see", "Movie to see", "▶", "#5b2d90"),
    t("book-to-read", "Book to read", "❐", "#5b2d90"),
    t("music-to-listen-to", "Music to listen to", "♪", "#5b2d90"),
    t("source-for-article", "Source for article", "§", "#5b2d90"),
    t("remember-for-blog", "Remember for blog", "¶", "#5b2d90"),
    t("discuss-with-person-a", "Discuss with person A", "", "#c00000"),
    t("discuss-with-person-b", "Discuss with person B", "", "#0070c0"),
    t("discuss-with-manager", "Discuss with manager", "", "#7030a0"),
    t("send-in-email", "Send in email", "✉", "#0070c0"),
    t("schedule-meeting", "Schedule meeting", "", "#2f7d4f"),
    t("call-back", "Call back", "", "#0070c0"),
    t("to-do-priority-1", "To do, priority 1", "", "#c00000"),
    t("to-do-priority-2", "To do, priority 2", "", "#c98a00"),
    t("client-request", "Client request", "", "#c98a00"),
];

pub fn find(id: &str) -> Option<&'static Tag> {
    TAGS.iter().find(|t| t.id == id)
}

impl Line {
    fn split_tags(&self) -> impl Iterator<Item = (&str, bool)> {
        self.tag.split(',').map(str::trim).filter(|t| !t.is_empty()).map(|t| match t.strip_suffix(":completed") {
            Some(t) => (t, true),
            None => (t, false),
        })
    }
    /// Known tags, with whether their box is ticked.
    pub fn tags(&self) -> Vec<(&'static Tag, bool)> {
        self.split_tags().filter_map(|(t, done)| Some((find(t)?, done))).collect()
    }
    fn put_tags(&mut self, v: Vec<(String, bool)>) {
        let v: Vec<_> = v.iter().map(|(t, done)| format!("{t}{}", if *done { ":completed" } else { "" })).collect();
        self.tag = v.join(",");
    }
    /// Set a tag to open or done, or take it away.
    pub fn set_tag(&mut self, id: &str, state: Option<bool>) {
        let mut v: Vec<(String, bool)> = self.split_tags().map(|(t, d)| (t.to_string(), d)).collect();
        match (v.iter().position(|t| t.0 == id), state) {
            (Some(n), Some(done)) => v[n].1 = done,
            (Some(n), None) => drop(v.remove(n)),
            // Boxes go first, as in OneNote.
            (None, Some(done)) if find(id).is_some_and(|t| t.sign.is_empty()) => v.insert(0, (id.into(), done)),
            (None, Some(done)) => v.push((id.into(), done)),
            (None, None) => {}
        }
        self.put_tags(v);
    }
    /// State of one tag: missing, open or done.
    pub fn tag_state(&self, id: &str) -> Option<bool> {
        self.split_tags().find(|t| t.0 == id).map(|t| t.1)
    }
    /// Start every box afresh, for a new line below this one.
    pub fn reopen_tags(&mut self) {
        let v = self.split_tags().map(|(t, _)| (t.to_string(), false)).collect();
        self.put_tags(v);
    }
    /// Keep only the boxes; other tags belong to one line.
    pub fn only_boxes(&mut self) {
        let v = self.split_tags().filter(|(t, _)| find(t).is_some_and(|t| t.sign.is_empty()));
        let v = v.map(|(t, d)| (t.to_string(), d)).collect();
        self.put_tags(v);
    }
    pub fn todo(&self) -> Option<bool> {
        self.tag_state("to-do")
    }
    pub fn set_todo(&mut self, state: Option<bool>) {
        self.set_tag("to-do", state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_change_one_at_a_time() {
        let mut l = Line { tag: "important, made-up".into(), ..Line::default() };
        l.set_tag("call-back", Some(false));
        assert_eq!(l.tag, "call-back,important,made-up");
        l.set_tag("call-back", Some(true));
        l.set_tag("important", None);
        assert_eq!(l.tag, "call-back:completed,made-up");
        assert_eq!(l.tags().iter().map(|t| (t.0.id, t.1)).collect::<Vec<_>>(), [("call-back", true)]);
        l.set_tag("question", Some(false));
        l.reopen_tags();
        l.only_boxes();
        assert_eq!(l.tag, "call-back");
    }

    #[test]
    fn todo_state_keeps_other_tags() {
        let mut l = Line { tag: "to-do,important".into(), ..Line::default() };
        assert_eq!(l.todo(), Some(false));
        l.set_todo(Some(true));
        assert_eq!((l.todo(), l.tag.as_str()), (Some(true), "to-do:completed,important"));
        l.set_todo(None);
        assert_eq!(l.tag, "important");
    }
}
