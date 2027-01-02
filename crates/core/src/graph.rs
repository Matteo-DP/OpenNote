//! Minimal Microsoft Graph client with a request budget.
use crate::{
    Error, Result,
    auth::{self, Tokens},
    ink::{self, Stroke},
    log::{self, Level},
    merge::Op,
    store::{Node, NodeKind, PageMeta},
};
use serde::Deserialize;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

pub const GRAPH: &str = "https://graph.microsoft.com/v1.0";

/// Documented limits are 120 requests a minute and 400 an hour per user.
/// Stay below both, and leave room for things the user is waiting on.
const PER_MINUTE: usize = 100;
const PER_HOUR: usize = 380;
const BACKGROUND_PER_HOUR: usize = 240;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Interactive,
    /// Now or not at all: it relies on what was read a moment ago.
    AtOnce,
    Background,
}

#[derive(Default)]
struct Budget {
    sent: VecDeque<Instant>,
    paused_until: Option<Instant>,
    backoff: u32,
}

impl Budget {
    /// `None` when a request may go out now, otherwise how long to wait.
    fn wait(&mut self, now: Instant, p: Priority) -> Option<Duration> {
        while self.sent.front().is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(3600)) {
            self.sent.pop_front();
        }
        if let Some(d) = self.paused_until.and_then(|t| t.checked_duration_since(now)).filter(|d| !d.is_zero()) {
            return Some(d);
        }
        let hour = if p == Priority::Background { BACKGROUND_PER_HOUR } else { PER_HOUR };
        let over = |max: usize, win: u64| {
            let t = *self.sent.get(self.sent.len().checked_sub(max)?)?;
            Duration::from_secs(win).checked_sub(now.duration_since(t)).filter(|d| !d.is_zero())
        };
        over(PER_MINUTE, 60).max(over(hour, 3600))
    }
}

#[derive(Default)]
struct Token {
    access: String,
    expires: Option<Instant>,
}

pub struct Client {
    http: ureq::Agent,
    base: String,
    authority: String,
    client_id: String,
    tokens: Tokens,
    token: Mutex<Token>,
    budget: Mutex<Budget>,
}

#[derive(Deserialize)]
struct List<T> {
    value: Vec<T>,
    #[serde(rename = "@odata.nextLink")]
    next: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Container {
    id: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    last_modified_date_time: Option<String>,
    #[serde(default)]
    sections: Vec<Container>,
    #[serde(default)]
    section_groups: Option<Vec<Container>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPage {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    level: Option<u8>,
    #[serde(default)]
    order: Option<i64>,
    #[serde(default)]
    last_modified_date_time: Option<String>,
    #[serde(default)]
    created_date_time: Option<String>,
    #[serde(default)]
    links: Option<Links>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Links {
    #[serde(default)]
    one_note_web_url: Option<Link>,
    #[serde(default)]
    one_note_client_url: Option<Link>,
}
#[derive(Deserialize)]
struct Link {
    #[serde(default)]
    href: Option<String>,
}

/// Media type from the first bytes; only what pages commonly hold.
fn media_type(data: &[u8]) -> &'static str {
    match data {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'B', b'M', ..] => "image/bmp",
        [b'I', b'I', 0x2a, 0, ..] | [b'M', b'M', 0, 0x2a, ..] => "image/tiff",
        [b'%', b'P', b'D', b'F', ..] => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn multipart(parts: &[(String, &str, &[u8])]) -> (String, Vec<u8>) {
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    let b: String = b.iter().map(|b| format!("{b:02x}")).collect();
    let mut s = Vec::new();
    for (name, kind, data) in parts {
        s.extend(
            format!("--{b}\r\nContent-Disposition: form-data; name=\"{name}\"\r\nContent-Type: {kind}\r\n\r\n").bytes(),
        );
        s.extend_from_slice(data);
        s.extend(b"\r\n");
    }
    s.extend(format!("--{b}--\r\n").bytes());
    (format!("multipart/form-data; boundary={b}"), s)
}

/// What the service says went wrong, never empty, and its code for that.
fn reason(body: &str) -> (String, String) {
    let v = serde_json::from_str::<serde_json::Value>(body).unwrap_or_default();
    let text = |k: &str| v["error"][k].as_str().unwrap_or("").to_string();
    let msg = match (text("message"), body.trim()) {
        (m, _) if !m.is_empty() => m,
        (_, "") => "no reason given by Microsoft".into(),
        (_, b) => b.chars().take(200).collect(),
    };
    (msg, text("code"))
}

type Response = ureq::http::Response<ureq::Body>;

impl Client {
    pub fn new(client_id: &str, tenant: &str, dir: PathBuf) -> Client {
        Self::with_urls(client_id, Tokens::system(dir), GRAPH, &auth::authority(tenant))
    }

    pub fn with_urls(client_id: &str, tokens: Tokens, base: &str, authority: &str) -> Client {
        let http = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(90)))
            .user_agent("opennote")
            .build()
            .into();
        Client {
            http,
            base: base.into(),
            authority: authority.into(),
            client_id: client_id.into(),
            tokens,
            token: Mutex::default(),
            budget: Mutex::default(),
        }
    }

    pub fn sign_in(&self, open: impl FnOnce(&str)) -> Result<()> {
        let g = auth::authorize(&self.authority, &self.client_id, open)?;
        let mut t = self.token.lock().unwrap();
        self.redeem(
            &mut t,
            &[
                ("grant_type", "authorization_code"),
                ("code", &g.code),
                ("code_verifier", &g.verifier),
                ("redirect_uri", &g.redirect),
            ],
        )
    }

    fn redeem(&self, t: &mut Token, form: &[(&str, &str)]) -> Result<()> {
        #[derive(Deserialize)]
        struct Reply {
            access_token: Option<String>,
            refresh_token: Option<String>,
            expires_in: Option<u64>,
            error: Option<String>,
            error_description: Option<String>,
        }
        let mut f = vec![("client_id", self.client_id.as_str()), ("scope", auth::SCOPE)];
        f.extend_from_slice(form);
        let mut r = self
            .http
            .post(format!("{}/token", self.authority))
            .send_form(f)
            .map_err(|e| Error::Offline(e.to_string()))?;
        let status = r.status().as_u16();
        // Nothing of what is sent or answered here, apart from the kind of error.
        log::write(Level::Debug, || format!("POST (sign-in, {}) -> {status}", form[0].1));
        let body = r.body_mut().read_to_string().map_err(|e| Error::Offline(e.to_string()))?;
        if status >= 500 || status == 429 {
            return Err(Error::Offline(format!("sign-in service returned {status}")));
        }
        let r: Reply = serde_json::from_str(&body)?;
        if let Some(e) = &r.error {
            log::write(Level::Error, || format!("sign-in refused: {e}"));
        }
        match (r.access_token, r.error.as_deref()) {
            (Some(a), _) => {
                t.access = a;
                t.expires =
                    Some(Instant::now() + Duration::from_secs(r.expires_in.unwrap_or(3600).saturating_sub(120)));
                if let Some(rt) = r.refresh_token {
                    self.tokens.save(&rt)?;
                }
                Ok(())
            }
            (_, Some("invalid_grant" | "interaction_required")) if form[0].1 == "refresh_token" => {
                self.tokens.clear();
                Err(Error::SignedOut)
            }
            (_, e) => Err(Error::Other(
                r.error_description
                    .and_then(|d| d.lines().next().map(String::from))
                    .or(e.map(String::from))
                    .unwrap_or_else(|| "sign-in failed".into()),
            )),
        }
    }

    fn bearer(&self) -> Result<String> {
        let mut t = self.token.lock().unwrap();
        if t.expires.is_none_or(|e| e <= Instant::now()) {
            let rt = self.tokens.load().ok_or(Error::SignedOut)?;
            self.redeem(&mut t, &[("grant_type", "refresh_token"), ("refresh_token", &rt)])?;
        }
        Ok(format!("Bearer {}", t.access))
    }

    /// How many requests went out in the last hour.
    pub fn requests(&self) -> usize {
        let mut b = self.budget.lock().unwrap();
        b.wait(Instant::now(), Priority::Interactive);
        b.sent.len()
    }

    pub fn forget_access(&self) {
        *self.token.lock().unwrap() = Token::default();
    }

    /// Only the Graph origin may ever see the access token.
    fn trusted(&self, url: &str) -> bool {
        let origin = self.base.trim_end_matches("/v1.0");
        url.strip_prefix(origin).is_some_and(|r| r.starts_with('/'))
    }

    fn call(
        &self,
        p: Priority,
        method: &str,
        url: &str,
        send: impl Fn(&ureq::Agent, &str) -> std::result::Result<Response, ureq::Error>,
    ) -> Result<Response> {
        if !self.trusted(url) {
            return Err(Error::Other("refusing to send credentials to another host".into()));
        }
        let path = url.strip_prefix(self.base.trim_end_matches("/v1.0")).unwrap_or("");
        let mut refreshed = false;
        loop {
            loop {
                let mut b = self.budget.lock().unwrap();
                match b.wait(Instant::now(), p) {
                    None => {
                        b.sent.push_back(Instant::now());
                        break;
                    }
                    Some(d) if p == Priority::Interactive && d <= Duration::from_secs(5) => {
                        drop(b);
                        std::thread::sleep(d);
                    }
                    Some(d) => {
                        let why = if b.paused_until.is_some_and(|t| t > Instant::now()) {
                            "Microsoft asked for a pause"
                        } else {
                            "our own limit on requests"
                        };
                        log::write(Level::Info, || {
                            format!(
                                "{method} {path} not sent: {why}, {} s left, {} requests this hour",
                                d.as_secs(),
                                b.sent.len()
                            )
                        });
                        return Err(Error::Budget);
                    }
                }
            }
            let auth = self.bearer()?;
            let start = Instant::now();
            let mut r = send(&self.http, &auth).map_err(|e| {
                log::write(Level::Error, || format!("{method} {path} -> no answer: {e}"));
                Error::Offline(e.to_string())
            })?;
            log::write(Level::Debug, || {
                let head = |n: &str| r.headers().get(n).and_then(|h| h.to_str().ok()).unwrap_or("-").to_string();
                let (size, took) = (head("content-length"), start.elapsed().as_secs_f32());
                format!("{method} {path} -> {} in {took:.2} s, {size} bytes", r.status().as_u16())
            });
            match r.status().as_u16() {
                200..=299 => {
                    self.budget.lock().unwrap().backoff = 0;
                    return Ok(r);
                }
                401 if !refreshed => {
                    refreshed = true;
                    self.forget_access();
                }
                429 | 503 => {
                    // OneNote sends no Retry-After with 429, so back off ourselves.
                    let hint = r.headers().get("retry-after").and_then(|h| h.to_str().ok()?.parse::<u64>().ok());
                    let mut b = self.budget.lock().unwrap();
                    let secs = hint.unwrap_or(15 << b.backoff.min(5));
                    b.backoff += 1;
                    b.paused_until = Some(Instant::now() + Duration::from_secs(secs.min(3600)));
                    let n = b.sent.len();
                    drop(b);
                    let status = r.status().as_u16();
                    let (_, code) = reason(&r.body_mut().read_to_string().unwrap_or_default());
                    log::write(Level::Error, || {
                        format!("{method} {path} -> {status} {code}: pause of {secs} s, after {n} requests this hour")
                    });
                    return Err(Error::Budget);
                }
                s => {
                    let body = r.body_mut().read_to_string().unwrap_or_default();
                    let (msg, code) = reason(&body);
                    log::write(Level::Error, || format!("{method} {path} -> {s} {code}: {msg}"));
                    return Err(if s >= 500 { Error::Offline(format!("{s} {msg}")) } else { Error::Http(s, msg) });
                }
            }
        }
    }

    fn text(&self, p: Priority, url: &str) -> Result<String> {
        let mut r = self.call(p, "GET", url, |h, a| h.get(url).header("Authorization", a).call())?;
        r.body_mut().with_config().limit(64 << 20).read_to_string().map_err(|e| Error::Offline(e.to_string()))
    }

    /// Raw read, for diagnosis.
    pub fn get(&self, url: &str) -> Result<String> {
        self.text(Priority::Interactive, url)
    }

    fn list<T: for<'a> Deserialize<'a>>(&self, p: Priority, path: &str) -> Result<Vec<T>> {
        let mut url = format!("{}/me/onenote/{path}", self.base);
        let mut out = vec![];
        loop {
            let l: List<T> = serde_json::from_str(&self.text(p, &url)?)?;
            out.extend(l.value);
            match l.next {
                Some(n) if n != url => url = n,
                _ => return Ok(out),
            }
        }
    }

    /// The whole hierarchy. The service expands at most two levels, so each
    /// section group costs one more request to look for groups inside it.
    pub fn nodes(&self, p: Priority) -> Result<Vec<Node>> {
        let books: Vec<Container> = self.list(p, "notebooks?$expand=sections,sectionGroups($expand=sections)")?;
        let mut out = vec![];
        for b in books {
            self.walk(p, b, "", NodeKind::Notebook, &mut out)?;
        }
        Ok(out)
    }

    fn walk(&self, p: Priority, c: Container, parent: &str, kind: NodeKind, out: &mut Vec<Node>) -> Result<()> {
        out.push(Node {
            id: c.id.clone(),
            kind,
            parent: parent.into(),
            name: c.display_name.unwrap_or_default(),
            modified: c.last_modified_date_time.unwrap_or_default(),
        });
        for s in c.sections {
            self.walk(
                p,
                Container { sections: vec![], section_groups: Some(vec![]), ..s },
                &c.id,
                NodeKind::Section,
                out,
            )?;
        }
        let groups = match c.section_groups {
            Some(g) => g,
            // Not part of the expansion: ask for it.
            None if kind == NodeKind::Group => {
                self.list(p, &format!("sectionGroups/{}/sectionGroups?$expand=sections", auth::encode(&c.id)))?
            }
            None => vec![],
        };
        for g in groups {
            self.walk(p, g, &c.id, NodeKind::Group, out)?;
        }
        Ok(())
    }

    pub fn pages(&self, p: Priority, section: &str) -> Result<Vec<PageMeta>> {
        let ask = |more: &str| -> Result<Vec<RawPage>> {
            self.list(
                p,
                &format!(
                    "sections/{}/pages?pagelevel=true&$top=100&$orderby=createdDateTime\
                     &$select=id,title,level,order,createdDateTime,lastModifiedDateTime{more}",
                    auth::encode(section)
                ),
            )
        };
        let mut v = match ask(",links") {
            // Addresses are nice to have; the list of pages is not.
            Err(Error::Http(400, _)) => ask("")?,
            r => r?,
        };
        v.sort_by_key(|p| p.order.unwrap_or(i64::MAX));
        let href = |l: Option<Link>| l.and_then(|l| l.href).unwrap_or_default();
        Ok(v.into_iter()
            .map(|p| {
                let l = p.links.unwrap_or_default();
                PageMeta {
                    id: p.id,
                    title: p.title.unwrap_or_default(),
                    level: p.level.unwrap_or(0),
                    modified: p.last_modified_date_time.unwrap_or_default(),
                    created: p.created_date_time.unwrap_or_default(),
                    web: href(l.one_note_web_url),
                    client: href(l.one_note_client_url),
                }
            })
            .collect())
    }

    fn page_url(&self, id: &str) -> String {
        format!("{}/me/onenote/pages/{}", self.base, auth::encode(id))
    }

    pub fn content(&self, p: Priority, id: &str) -> Result<String> {
        // Only the beta endpoint is known to return handwriting.
        let url =
            format!("{}/content?includeIDs=true&includeinkML=true", self.page_url(id).replacen("/v1.0/", "/beta/", 1));
        let mut r = self.call(p, "GET", &url, |h, a| h.get(&url).header("Authorization", a).call())?;
        let kind = r.headers().get("content-type").and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
        let body =
            r.body_mut().with_config().limit(128 << 20).read_to_string().map_err(|e| Error::Offline(e.to_string()))?;
        Ok(ink::join_parts(&kind, body))
    }

    /// Make a notebook (`parent` is `None`), section group or section.
    pub fn create_node(&self, parent: Option<&Node>, kind: NodeKind, name: &str) -> Result<Node> {
        let what = if kind == NodeKind::Section { "sections" } else { "sectionGroups" };
        let path = match parent {
            None => "notebooks".to_string(),
            Some(p) if p.kind == NodeKind::Notebook => format!("notebooks/{}/{what}", auth::encode(&p.id)),
            Some(p) => format!("sectionGroups/{}/{what}", auth::encode(&p.id)),
        };
        let url = format!("{}/me/onenote/{path}", self.base);
        let body = serde_json::json!({ "displayName": name }).to_string();
        let mut r = self.call(Priority::Interactive, "POST", &url, |h, a| {
            h.post(&url).header("Authorization", a).header("Content-Type", "application/json").send(&body)
        })?;
        let c: Container =
            serde_json::from_str(&r.body_mut().read_to_string().map_err(|e| Error::Offline(e.to_string()))?)?;
        Ok(Node {
            id: c.id,
            kind,
            parent: parent.map_or(String::new(), |p| p.id.clone()),
            name: c.display_name.unwrap_or_else(|| name.into()),
            modified: c.last_modified_date_time.unwrap_or_default(),
        })
    }

    /// The server's modification time for one page.
    pub fn stamp(&self, id: &str) -> Result<String> {
        let t = self.text(Priority::Interactive, &format!("{}?$select=id,lastModifiedDateTime", self.page_url(id)))?;
        Ok(serde_json::from_str::<RawPage>(&t)?.last_modified_date_time.unwrap_or_default())
    }

    /// Change a page in place. `files` are request parts the changes refer to.
    pub fn patch(&self, id: &str, ops: &[Op], files: &[(String, Vec<u8>)]) -> Result<()> {
        let body = serde_json::to_string(ops)?;
        let url = format!("{}/content", self.page_url(id));
        if !files.is_empty() {
            let mut parts = vec![("Commands".to_string(), "application/json", body.as_bytes())];
            parts.extend(files.iter().map(|(n, f)| (n.clone(), media_type(f), f.as_slice())));
            let (kind, body) = multipart(&parts);
            self.call(Priority::Interactive, "PATCH", &url, |h, a| {
                h.patch(&url).header("Authorization", a).header("Content-Type", &kind).send(&body[..])
            })?;
            return Ok(());
        }
        self.call(Priority::Interactive, "PATCH", &url, |h, a| {
            h.patch(&url).header("Authorization", a).header("Content-Type", "application/json").send(&body)
        })?;
        Ok(())
    }

    pub fn create(&self, section: &str, html: &str, strokes: &[Stroke], files: &[Vec<u8>]) -> Result<(String, String)> {
        let url = format!("{}/me/onenote/sections/{}/pages", self.base, auth::encode(section));
        let mut r = if strokes.is_empty() && files.is_empty() {
            self.call(Priority::Interactive, "POST", &url, |h, a| {
                h.post(&url).header("Authorization", a).header("Content-Type", "text/html").send(html)
            })?
        } else {
            let url = url.replacen("/v1.0/", "/beta/", 1);
            let inkml = ink::render(strokes);
            let mut parts = vec![("presentation".to_string(), "text/html", html.as_bytes())];
            if !strokes.is_empty() {
                parts.push(("presentation-onenote-inkml".into(), "application/inkml+xml", inkml.as_bytes()));
            }
            parts.extend(files.iter().enumerate().map(|(i, f)| (format!("part{i}"), media_type(f), f.as_slice())));
            let (kind, body) = multipart(&parts);
            self.call(Priority::Interactive, "POST", &url, |h, a| {
                h.post(&url).header("Authorization", a).header("Content-Type", &kind).send(&body[..])
            })
            // The service answers ink it dislikes with a plain 500.
            .map_err(|e| match e {
                Error::Offline(m) if m.starts_with("500") => {
                    Error::Http(500, format!("the page was not accepted ({m})"))
                }
                Error::Http(413, _) => Error::Http(413, "too large for Microsoft's upload limit of about 4 MB".into()),
                e => e,
            })?
        };
        let body = r.body_mut().read_to_string().map_err(|e| Error::Offline(e.to_string()))?;
        let p: RawPage = serde_json::from_str(&body)?;
        Ok((p.id, p.last_modified_date_time.unwrap_or_default()))
    }

    /// Undocumented: try to add ink to an existing page. Used by the check only.
    pub fn try_patch_ink(&self, id: &str, strokes: &[Stroke]) -> Result<()> {
        let url = format!("{}/content", self.page_url(id).replacen("/v1.0/", "/beta/", 1));
        let (kind, body) = multipart(&[
            (
                "Commands".into(),
                "application/json",
                br#"[{"target":"body","action":"append","content":"<p>patched</p>"}]"#.as_slice(),
            ),
            ("presentation-onenote-inkml".into(), "application/inkml+xml", ink::render(strokes).as_bytes()),
        ]);
        self.call(Priority::Interactive, "PATCH", &url, |h, a| {
            h.patch(&url).header("Authorization", a).header("Content-Type", &kind).send(&body[..])
        })?;
        Ok(())
    }

    pub fn delete(&self, p: Priority, id: &str) -> Result<()> {
        let url = self.page_url(id);
        match self.call(p, "DELETE", &url, |h, a| h.delete(&url).header("Authorization", a).call()) {
            Ok(_) | Err(Error::Http(404, _)) => Ok(()),
            Err(e) => Err(e),
        }
    }

    pub fn resource(&self, url: &str) -> Result<Vec<u8>> {
        let mut r =
            self.call(Priority::Interactive, "GET", url, |h, a| h.get(url).header("Authorization", a).call())?;
        r.body_mut().with_config().limit(200 << 20).read_to_vec().map_err(|e| Error::Offline(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_reserves_room_for_the_user() {
        let mut b = Budget::default();
        let t = Instant::now();
        let mut now = t;
        for _ in 0..BACKGROUND_PER_HOUR {
            assert!(b.wait(now, Priority::Background).is_none());
            b.sent.push_back(now);
            now += Duration::from_secs(1);
        }
        assert!(b.wait(now, Priority::Background).is_some());
        assert!(b.wait(now, Priority::Interactive).is_none());
        assert!(b.wait(t + Duration::from_secs(7200), Priority::Background).is_none());
    }

    #[test]
    fn token_stays_on_origin() {
        let c = Client::new("x", "", "/nonexistent".into());
        assert!(c.trusted("https://graph.microsoft.com/v1.0/me/onenote/resources/1/$value"));
        for u in [
            "https://graph.microsoft.com.evil.org/v1.0",
            "https://evil.org/",
            "http://graph.microsoft.com/v1.0/x",
            "https://graph.microsoft.com@evil.org/",
        ] {
            assert!(!c.trusted(u), "{u}");
        }
    }
}
