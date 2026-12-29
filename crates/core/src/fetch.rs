//! The queue of downloads, served by a few threads at once.
//!
//! The service takes about a second for a picture, so they are fetched side
//! by side, and what the user looks at goes first. Pictures nobody waits for
//! any more are forgotten: requests are limited.
use crate::{Error, Result};
use std::{
    collections::{HashSet, VecDeque},
    sync::{Condvar, Mutex},
    time::Duration,
};

/// The service allows 5 requests at once; two other threads need one each.
#[cfg(feature = "desktop")]
pub const THREADS: usize = 3;

#[derive(Default)]
struct State {
    /// Asked for one by one, such as a file to open. Never forgotten.
    files: VecDeque<String>,
    /// What the page in view needs, most urgent first.
    pictures: VecDeque<String>,
    /// Counts how often `pictures` was replaced.
    turn: u64,
    busy: HashSet<String>,
    closed: bool,
}

struct Job {
    url: String,
    /// Which list of pictures it came from, if any.
    turn: Option<u64>,
}

impl State {
    fn take(&mut self) -> Option<Job> {
        for (list, turn) in [(&mut self.files, None), (&mut self.pictures, Some(self.turn))] {
            // One that is on its way already arrives for both.
            list.retain(|u| !self.busy.contains(u));
            if let Some(url) = list.pop_front() {
                self.busy.insert(url.clone());
                return Some(Job { url, turn });
            }
        }
        None
    }

    /// Something went wrong that may pass: try again, if still wanted.
    fn put_back(&mut self, job: Job) {
        match job.turn {
            None => self.files.push_front(job.url),
            Some(t) if t == self.turn => self.pictures.push_front(job.url),
            Some(_) => {}
        }
    }
}

#[derive(Default)]
pub struct Queue {
    state: Mutex<State>,
    more: Condvar,
}

impl Queue {
    pub fn file(&self, url: String) {
        let mut s = self.state.lock().unwrap();
        if !s.files.contains(&url) {
            s.files.push_back(url);
        }
        self.more.notify_all();
    }

    /// Replaces the pictures asked for before.
    pub fn pictures(&self, urls: Vec<String>) {
        let mut s = self.state.lock().unwrap();
        s.pictures = urls.into();
        s.turn += 1;
        self.more.notify_all();
    }

    pub fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.more.notify_all();
    }

    /// Work until the queue is closed. After trouble with the network or the
    /// request limit this thread rests for `pause`.
    pub fn serve(&self, pause: Duration, get: impl Fn(&str) -> Result<()>) {
        let mut s = self.state.lock().unwrap();
        while !s.closed {
            let Some(job) = s.take() else {
                s = self.more.wait(s).unwrap();
                continue;
            };
            drop(s);
            let r = get(&job.url);
            s = self.state.lock().unwrap();
            s.busy.remove(&job.url);
            if matches!(r, Err(Error::Offline(_) | Error::Budget | Error::SignedOut)) {
                s.put_back(job);
                s = self.more.wait_timeout_while(s, pause, |s| !s.closed).unwrap().0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// Start threads that note what they get; ends when dropped.
    fn start(q: &Arc<Queue>, n: usize, get: impl Fn(&str) -> Result<()> + Clone + Send + 'static) {
        for _ in 0..n {
            let (q, get) = (q.clone(), get.clone());
            std::thread::spawn(move || q.serve(Duration::from_millis(5), get));
        }
    }

    fn until(f: impl Fn() -> bool) {
        let t = std::time::Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(5), "in time");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn pictures_are_fetched_side_by_side() {
        let q = Arc::new(Queue::default());
        let (now, most, done) =
            (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(vec![])));
        let (n, m, d) = (now.clone(), most.clone(), done.clone());
        start(&q, 3, move |u| {
            m.fetch_max(n.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(30));
            n.fetch_sub(1, Ordering::SeqCst);
            d.lock().unwrap().push(u.to_string());
            Ok(())
        });
        q.pictures(names(&["a", "b", "c", "d", "e", "f"]));
        until(|| done.lock().unwrap().len() == 6);
        assert_eq!(most.load(Ordering::SeqCst), 3);
        q.close();
    }

    #[test]
    fn what_is_in_view_goes_first_and_the_rest_is_forgotten() {
        let mut s = State { pictures: names(&["1", "2", "3"]).into(), ..State::default() };
        assert_eq!(s.take().unwrap().url, "1");
        // Meanwhile the user went elsewhere.
        (s.pictures, s.turn) = (names(&["1", "9"]).into(), 1);
        s.files.push_back("letter".into());
        assert_eq!(s.take().unwrap().url, "letter");
        let nine = s.take().unwrap();
        assert_eq!(nine.url, "9", "and 1 is on its way");
        assert!(s.take().is_none(), "2 and 3 are not needed");
        s.turn = 2;
        s.put_back(nine);
        assert!(s.pictures.is_empty(), "nor is this one now");
    }

    #[test]
    fn trouble_that_passes_is_waited_for() {
        let q = Arc::new(Queue::default());
        let tried = Arc::new(Mutex::new(vec![]));
        let t = tried.clone();
        start(&q, 1, move |u| {
            let mut t = t.lock().unwrap();
            t.push(u.to_string());
            match (u, t.len()) {
                ("gone", _) => Err(Error::Http(404, "gone".into())),
                (_, n) if n < 4 => Err(Error::Budget),
                _ => Ok(()),
            }
        });
        q.pictures(names(&["gone", "a", "b"]));
        until(|| tried.lock().unwrap().iter().any(|u| u == "b"));
        q.close();
        assert_eq!(*tried.lock().unwrap(), ["gone", "a", "a", "a", "b"]);
    }
}
