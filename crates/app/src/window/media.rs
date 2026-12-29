//! Files, sound and video on the page.
use super::*;
use opennote_core::picture;
use std::{
    io::Write,
    path::Path,
    process::{Child, Command, Stdio},
};

/// The service takes about 4 MB in one go, the page included.
const LIMIT: u64 = 3_800_000;

/// What to do with a file once it is here.
pub(super) type Then = Box<dyn FnOnce(&Rc<Ui>, &Path)>;

pub(super) struct Recording {
    child: Child,
    path: PathBuf,
    since: Instant,
}

fn sound(name: &str, mime: &str) -> bool {
    let end = name.rsplit('.').next().unwrap_or_default().to_lowercase();
    mime.starts_with("audio/") || matches!(end.as_str(), "m4a" | "mp3" | "wav" | "wma" | "ogg" | "opus" | "flac")
}

fn mime_of(name: &str) -> String {
    let (kind, _) = gio::functions::content_type_guess(Some(name), None::<&[u8]>);
    gio::functions::content_type_get_mime_type(&kind).map_or("application/octet-stream".into(), String::from)
}

impl Ui {
    // ---- putting files on the page ----

    pub(super) fn choose_files(self: &Rc<Self>, pictures: bool) {
        let d = gtk::FileDialog::builder().title(if pictures { "Insert pictures" } else { "Attach files" }).build();
        if pictures {
            let only = gtk::FileFilter::new();
            only.set_name(Some("Pictures"));
            only.add_mime_type("image/*");
            d.set_default_filter(Some(&only));
        }
        d.open_multiple(
            Some(&self.win),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |r| {
                    let Ok(list) = r else { return };
                    let paths = list.iter::<gio::File>().filter_map(|f| f.ok()?.path()).collect();
                    ui.add_files(paths, false);
                }
            ),
        );
    }

    /// Pictures are shown, other files are attached. A dropped PDF is
    /// imported to write on.
    pub(super) fn add_files(self: &Rc<Self>, paths: Vec<PathBuf>, dropped: bool) {
        for p in paths {
            // These need no page to go on.
            if dropped && opennote_core::onenote::is_onenote(&p) {
                self.import_onenote(p, false);
                continue;
            }
            if self.focus.borrow().is_none() {
                self.say("Open a page first");
                continue;
            }
            let name = p.file_name().map_or("file".into(), |n| n.to_string_lossy().into_owned());
            let mime = mime_of(&name);
            if dropped && mime == "application/pdf" {
                self.import_pdf(p);
                continue;
            }
            let image = mime.starts_with("image/");
            let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            if !image && size > LIMIT && !self.on_own() {
                self.say(&format!("{name} is too large: OneNote accepts about 4 MB from other apps"));
                continue;
            }
            match std::fs::read(&p) {
                Ok(b) if image => self.add_picture(b, &name),
                Ok(b) => self.attach(&b, &name, &mime),
                Err(e) => self.say(&format!("{name} cannot be read: {e}")),
            }
        }
    }

    /// Make a picture small enough to send, then insert it.
    pub(super) fn add_picture(self: &Rc<Self>, data: Vec<u8>, name: &str) {
        let (ui, name, page) = (self.clone(), name.to_string(), self.open_id());
        glib::spawn_future_local(async move {
            let data = gio::spawn_blocking(move || {
                // Kinds that only GTK can read become PNG first.
                picture::fit(data.clone()).or_else(|| {
                    picture::fit(
                        gdk::Texture::from_bytes(&glib::Bytes::from_owned(data)).ok()?.save_to_png_bytes().to_vec(),
                    )
                })
            });
            match data.await {
                Ok(Some(d)) if ui.open_id() == page => ui.insert_picture(&d, &name),
                Ok(Some(_)) => ui.say("The picture was not inserted, because another page was opened"),
                _ => ui.say(&format!("{name} is not a picture that can be shown")),
            }
        });
    }

    pub(super) fn attach(self: &Rc<Self>, data: &[u8], name: &str, mime: &str) {
        let kept = self.store.borrow().keep_file(data);
        match kept {
            Ok(url) => self.insert_block(Body::Opaque(View::File { name: name.into(), url, mime: mime.into() })),
            Err(e) => self.say(&format!("Could not keep the file: {e}")),
        }
    }

    pub(super) fn accept_drops(self: &Rc<Self>) {
        let t = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        // Before the text gets to see the file names.
        t.set_propagation_phase(gtk::PropagationPhase::Capture);
        t.connect_drop(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[upgrade_or]
            false,
            move |_, v, _, _| {
                let Ok(list) = v.get::<gdk::FileList>() else { return false };
                ui.add_files(list.files().iter().filter_map(|f| f.path()).collect(), true);
                true
            }
        ));
        self.scroll.add_controller(t);
    }

    // ---- using files ----

    /// Do something with a file of the page, after downloading it if needed.
    pub(super) fn with_file(self: &Rc<Self>, url: &str, then: impl FnOnce(&Rc<Ui>, &Path) + 'static) {
        let here = self.store.borrow().local_file(url).filter(|p| p.exists());
        match here {
            Some(p) => then(self, &p),
            None => {
                self.wanted.borrow_mut().entry(url.into()).or_default().push(Box::new(then));
                self.send(Cmd::Resource(url.into()));
            }
        }
    }

    pub(super) fn save_as(self: &Rc<Self>, name: &str, then: impl FnOnce(&Rc<Ui>, &Path) + 'static) {
        // Names come from notes, so keep only the last part.
        let name = name.rsplit(['/', '\\']).next().unwrap_or("file");
        gtk::FileDialog::builder().title("Save").initial_name(name).build().save(
            Some(&self.win),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |r| {
                    if let Some(p) = r.ok().and_then(|f| f.path()) {
                        then(&ui, &p);
                    }
                }
            ),
        );
    }

    pub(super) fn save_file(self: &Rc<Self>, name: &str, url: &str) {
        let url = url.to_string();
        self.save_as(name, move |ui, to| {
            let to = to.to_path_buf();
            ui.with_file(&url, move |ui, from| {
                let r = std::fs::copy(from, &to);
                ui.say(&r.map_or_else(
                    |e| format!("Could not save the attachment: {e}"),
                    |_| format!("Saved {}", to.display()),
                ));
            });
        });
    }

    /// A file on the page: save it, remove it, and play it if it is sound.
    pub(super) fn file_widget(self: &Rc<Self>, id: &str, name: &str, url: &str, mime: &str) -> gtk::Widget {
        let row = gtk::Box::builder().css_classes(["linked", "file"]).build();
        if sound(name, mime) {
            let b = gtk::Button::builder().child(&crate::icons::icon("replay")).tooltip_text("Play or stop").build();
            let url = url.to_string();
            b.connect_clicked(glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |b| {
                    let stopped = ui.stop_playing();
                    if stopped.as_ref() != Some(b) {
                        let b = b.clone();
                        ui.with_file(&url, move |ui, p| ui.play(p, b));
                    }
                }
            ));
            row.append(&b);
        }
        let b = gtk::Button::builder().child(&ribbon::labelled("attach", name)).tooltip_text("Save attachment").build();
        b.connect_clicked(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[strong(rename_to = name)]
            name.to_string(),
            #[strong(rename_to = url)]
            url.to_string(),
            move |_| ui.save_file(&name, &url)
        ));
        row.append(&b);
        let ask = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        ask.connect_pressed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            #[weak]
            row,
            #[strong(rename_to = id)]
            id.to_string(),
            move |g, _, x, y| {
                g.set_state(gtk::EventSequenceState::Claimed);
                *ui.pointed.borrow_mut() = id.clone();
                ribbon::menu_at(&row, &ribbon::menu(&[("Remove from the page", "win.remove-block")]), x, y);
            }
        ));
        row.add_controller(ask);
        row.upcast()
    }

    // ---- sound ----

    fn play(&self, path: &Path, b: gtk::Button) {
        let child = Command::new("ffplay")
            .args(["-nodisp", "-autoexit", "-loglevel", "quiet"])
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match child {
            Ok(c) => {
                b.add_css_class("playing");
                *self.player.borrow_mut() = Some((c, b));
            }
            Err(e) => self.say(&format!("Playing sound needs the program ffplay, from ffmpeg ({e})")),
        }
    }

    /// Returns the button that was playing, if it still was.
    fn stop_playing(&self) -> Option<gtk::Button> {
        let (mut c, b) = self.player.take()?;
        b.remove_css_class("playing");
        let ended = matches!(c.try_wait(), Ok(Some(_)));
        let _ = c.kill();
        let _ = c.wait();
        (!ended).then_some(b)
    }

    pub(super) fn toggle_recording(self: &Rc<Self>) {
        if self.recording.borrow().is_some() {
            return self.finish_recording();
        }
        if self.focus.borrow().is_none() {
            return self.say("Open a page first");
        }
        self.record_from(&["-f", "pulse", "-i", "default"]);
    }

    /// Record from an ffmpeg source.
    pub(super) fn record_from(self: &Rc<Self>, source: &[&str]) {
        let path = self.cache.join("recording.m4a");
        let child = Command::new("ffmpeg")
            .args(["-y", "-hide_banner", "-loglevel", "quiet"])
            .args(source)
            // Speech at this rate fits about a quarter of an hour in the limit.
            .args(["-ac", "1", "-c:a", "aac", "-b:a", "32k", "-fs", &LIMIT.to_string()])
            .arg(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match child {
            Ok(child) => *self.recording.borrow_mut() = Some(Recording { child, path, since: Instant::now() }),
            Err(e) => return self.say(&format!("Recording needs the program ffmpeg ({e})")),
        }
        self.show_recording();
        glib::timeout_add_local(
            Duration::from_millis(500),
            glib::clone!(
                #[weak(rename_to = ui)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    let ended = match ui.recording.borrow_mut().as_mut() {
                        None => return glib::ControlFlow::Break,
                        Some(r) => !matches!(r.child.try_wait(), Ok(None)),
                    };
                    if ended {
                        ui.finish_recording(); // no microphone, or full
                        return glib::ControlFlow::Break;
                    }
                    ui.show_recording();
                    glib::ControlFlow::Continue
                }
            ),
        );
    }

    fn show_recording(&self) {
        let time = self.recording.borrow().as_ref().map(|r| r.since.elapsed().as_secs());
        if let Some(a) = self.win.lookup_action("record").and_downcast::<gio::SimpleAction>() {
            a.set_state(&time.is_some().to_variant());
        }
        if let Some(s) = time {
            self.say(&format!("Recording {}:{:02}. Choose Record again to stop", s / 60, s % 60));
        }
    }

    /// Stop, and put the recording on the open page.
    pub(super) fn finish_recording(self: &Rc<Self>) {
        let Some(mut r) = self.recording.take() else { return };
        // `q` lets it finish the file; that takes a few hundredths of a second.
        let _ = r.child.stdin.take().map(|mut i| i.write_all(b"q"));
        let end = Instant::now() + Duration::from_secs(3);
        while matches!(r.child.try_wait(), Ok(None)) {
            if Instant::now() > end {
                let _ = r.child.kill();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.show_recording();
        let data = std::fs::read(&r.path).unwrap_or_default();
        let _ = std::fs::remove_file(&r.path);
        if data.is_empty() {
            return self.say("Nothing was recorded. Is there a microphone?");
        }
        let now = glib::DateTime::now_local().and_then(|t| t.format("%Y-%m-%d %H.%M")).unwrap_or_default();
        self.attach(&data, &format!("Recording {now}.m4a"), "audio/mp4");
        self.say("Recording added");
    }

    /// Stop everything that makes or takes sound, before leaving a page.
    pub(super) fn leave_sound(self: &Rc<Self>) {
        self.finish_recording();
        self.stop_playing();
    }

    // ---- video ----

    pub(super) fn video_dialog(self: &Rc<Self>) {
        self.form("Online video", &[("Address, from YouTube, Vimeo and others", "")], "Insert", |ui, v| {
            ui.insert_video(&v[0])
        });
    }

    pub(super) fn insert_video(self: &Rc<Self>, url: &str) -> bool {
        let url = links::complete(url);
        let good = url.starts_with("https://") || url.starts_with("http://");
        if good {
            self.insert_block(Body::Opaque(View::Video { url, w: 480.0, h: 270.0 }));
        }
        good
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_is_recognised() {
        assert!(sound("a.M4A", "") && sound("x", "audio/mpeg"));
        assert!(!sound("notes.pdf", "application/pdf"));
        assert_eq!(mime_of("a.pdf"), "application/pdf");
        assert_eq!(mime_of("a.png"), "image/png");
    }
}
