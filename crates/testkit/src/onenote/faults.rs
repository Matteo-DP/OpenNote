//! Things that go wrong at the service, for tests to ask for:
//! `r.fault(On::Update, Fault::Status(500))`.
//!
//! A new kind is one more `Fault`, and the route that it changes.

/// The requests that it happens to.
#[derive(Clone, Debug, PartialEq)]
pub enum On {
    /// All but signing in.
    Anything,
    SignIn,
    NewNode,
    List,
    /// A list of pages with their addresses.
    ListWithLinks,
    NewPage,
    Date,
    /// The content of this page.
    Read(String),
    Update,
    Delete,
    File,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Refused, with this status.
    Status(u16),
    /// An update is accepted and does nothing.
    Ignored,
    /// A new page arrives without its handwriting.
    NoInk,
    /// An update takes only so many of the files that come along.
    Files(usize),
    /// Someone else changes the page right after it was read.
    EditedAfter,
}

impl Fault {
    /// Whether the imitation does this for such a request. Otherwise a test
    /// would pass because nothing went wrong.
    fn fits(&self, on: &On) -> bool {
        match self {
            Fault::Status(_) => true,
            Fault::Ignored | Fault::Files(_) => *on == On::Update,
            Fault::NoInk => *on == On::NewPage,
            Fault::EditedAfter => matches!(on, On::Read(_)),
        }
    }
}

struct Rule {
    on: On,
    what: Fault,
    once: bool,
}

#[derive(Default)]
pub struct Faults(Vec<Rule>);

impl Faults {
    pub fn add(&mut self, on: On, what: Fault, once: bool) {
        assert!(what.fits(&on), "the imitation cannot do {what:?} on {on:?}");
        self.0.push(Rule { on, what, once });
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Whether all that was asked for once did happen, and nothing else waits.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What goes wrong with this request. The last one asked for wins.
    pub(super) fn hit(&mut self, on: &On) -> Option<Fault> {
        let fits = |r: &Rule| r.on == *on || (r.on == On::Anything && *on != On::SignIn);
        let i = self.0.iter().rposition(fits)?;
        let what = self.0[i].what.clone();
        if self.0[i].once {
            self.0.remove(i);
        }
        Some(what)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_fault_wins_and_one_can_pass() {
        let mut f = Faults::default();
        f.add(On::Anything, Fault::Status(403), false);
        f.add(On::Update, Fault::Ignored, true);
        assert_eq!(f.hit(&On::SignIn), None);
        assert_eq!(f.hit(&On::Update), Some(Fault::Ignored));
        assert_eq!(f.hit(&On::Update), Some(Fault::Status(403)), "it was for once");
        f.clear();
        assert_eq!(f.hit(&On::Update), None);
    }

    #[test]
    #[should_panic(expected = "cannot do NoInk on Update")]
    fn a_fault_that_does_nothing_is_a_mistake() {
        Faults::default().add(On::Update, Fault::NoInk, false);
    }
}
