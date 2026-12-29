//! OAuth sign-in: authorization code with PKCE and a loopback redirect.
use crate::{Error, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Sign-in address. An app registered for one organisation only must use that
/// organisation's own address, given by domain or tenant id.
pub fn authority(tenant: &str) -> String {
    let ok = !tenant.is_empty() && tenant.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    format!("https://login.microsoftonline.com/{}/oauth2/v2.0", if ok { tenant } else { "common" })
}
pub const SCOPE: &str = "Notes.ReadWrite offline_access";

pub struct Grant {
    pub code: String,
    pub verifier: String,
    pub redirect: String,
}

fn random() -> Result<String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| Error::Other(e.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(b))
}

pub fn encode(s: &str) -> String {
    s.bytes().fold(String::new(), |mut o, b| {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
        o
    })
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match b[i] {
            b'%' if i + 2 < b.len() && hex(b[i + 1]).is_some() && hex(b[i + 2]).is_some() => {
                out.push((hex(b[i + 1]).unwrap() * 16 + hex(b[i + 2]).unwrap()) as u8);
                i += 2;
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Opens the sign-in page through `open` and waits for the redirect.
pub fn authorize(authority: &str, client_id: &str, open: impl FnOnce(&str)) -> Result<Grant> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let redirect = format!("http://localhost:{}", listener.local_addr()?.port());
    let (verifier, state) = (random()?, random()?);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
    open(&format!(
        "{authority}/authorize?client_id={}&response_type=code&response_mode=query&prompt=select_account\
         &redirect_uri={}&scope={}&state={state}&code_challenge={challenge}&code_challenge_method=S256",
        encode(client_id),
        encode(&redirect),
        encode(SCOPE)
    ));
    let end = Instant::now() + Duration::from_secs(300);
    while Instant::now() < end {
        let Ok((mut s, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        s.set_nonblocking(false)?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut line = String::new();
        if BufReader::new((&s).take(16 << 10)).read_line(&mut line).is_err() {
            continue;
        }
        let query = line.split(' ').nth(1).and_then(|p| p.split_once('?')).map_or("", |p| p.1);
        let get = |k: &str| query.split('&').find_map(|p| p.split_once('=').filter(|p| p.0 == k)).map(|p| decode(p.1));
        let ours = get("state").as_deref() == Some(&state);
        let text = if ours { "You can close this tab and return to OpenNote." } else { "Unexpected request." };
        let _ = write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
            text.len()
        );
        if !ours {
            continue; // not our redirect (or a forged one)
        }
        return match get("code") {
            Some(code) => Ok(Grant { code, verifier, redirect }),
            None => Err(Error::Other(get("error_description").unwrap_or_else(|| "sign-in was cancelled".into()))),
        };
    }
    Err(Error::Other("sign-in timed out".into()))
}

/// Where the refresh token is kept: the system keyring, or a private file when
/// no keyring is running.
///
/// The keyring is shared by everything the user runs, so only the application
/// itself may use it. Tests and sample notebooks must use `file_only`.
pub struct Tokens {
    dir: PathBuf,
    keyring: bool,
    /// What the token is for, in the keyring and as the name of the file.
    kind: &'static str,
    file: &'static str,
}

impl Tokens {
    pub fn system(dir: PathBuf) -> Tokens {
        Tokens { dir, keyring: true, kind: "refresh-token", file: "token" }
    }

    pub fn file_only(dir: PathBuf) -> Tokens {
        Tokens { keyring: false, ..Tokens::system(dir) }
    }

    /// The same places, for the token of our own server.
    pub fn of_server(self) -> Tokens {
        Tokens { kind: "server-token", file: "server-token", ..self }
    }

    fn attributes(&self) -> [&str; 4] {
        ["application", "opennote", "kind", self.kind]
    }

    fn store_in_keyring(&self, token: &str) -> std::io::Result<bool> {
        let mut c = Command::new("secret-tool")
            .args(["store", "--label=OpenNote sign-in"])
            .args(self.attributes())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        c.stdin.take().unwrap().write_all(token.as_bytes())?;
        Ok(c.wait()?.success())
    }

    pub fn save(&self, token: &str) -> Result<()> {
        let file = self.dir.join(self.file);
        if self.keyring && self.store_in_keyring(token).unwrap_or(false) {
            let _ = std::fs::remove_file(file);
            return Ok(());
        }
        let tmp = self.dir.join(format!("{}.tmp", self.file));
        let _ = std::fs::remove_file(&tmp);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        f.write_all(token.as_bytes())?;
        Ok(std::fs::rename(tmp, file)?)
    }

    pub fn load(&self) -> Option<String> {
        // The file exists only when it is newer than whatever the keyring holds.
        let file = std::fs::read_to_string(self.dir.join(self.file)).ok().filter(|t| !t.is_empty());
        if file.is_some() || !self.keyring {
            return file;
        }
        let o =
            Command::new("secret-tool").arg("lookup").args(self.attributes()).stderr(Stdio::null()).output().ok()?;
        String::from_utf8(o.stdout).ok().filter(|t| o.status.success() && !t.is_empty())
    }

    pub fn clear(&self) {
        let _ = std::fs::remove_file(self.dir.join(self.file));
        if self.keyring {
            let _ = Command::new("secret-tool").arg("clear").args(self.attributes()).stderr(Stdio::null()).status();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;

    #[test]
    fn tenant_selects_the_sign_in_address() {
        assert_eq!(authority("example.org"), "https://login.microsoftonline.com/example.org/oauth2/v2.0");
        for bad in ["", "a/b", "x?y", "a b", "@evil"] {
            assert_eq!(authority(bad), "https://login.microsoftonline.com/common/oauth2/v2.0");
        }
    }

    #[test]
    fn tokens_in_a_file_are_private_and_removable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("opennote-token-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let t = Tokens::file_only(dir.clone());
        assert_eq!(t.load(), None);
        t.save("one").unwrap();
        t.save("two").unwrap();
        assert_eq!(t.load().as_deref(), Some("two"));
        assert_eq!(std::fs::metadata(dir.join("token")).unwrap().permissions().mode() & 0o777, 0o600);
        t.clear();
        assert_eq!(t.load(), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn urls_are_escaped_both_ways() {
        let s = "a b&c=d/é?+%";
        assert_eq!(encode(s), "a%20b%26c%3Dd%2F%C3%A9%3F%2B%25");
        assert_eq!(decode(&encode(s)), s);
        assert_eq!(decode("a+b%2"), "a b%2");
    }

    fn param(url: &str, k: &str) -> String {
        let q = url.split_once('?').unwrap().1;
        decode(q.split('&').find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap())
    }

    fn visit(redirect: &str, query: &str) -> String {
        let port = redirect.rsplit(':').next().unwrap();
        let mut s = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        write!(s, "GET /?{query} HTTP/1.1\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn sign_in_ignores_forged_redirects() {
        let g = authorize("https://login.test", "app", |url| {
            let url = url.to_string();
            assert!(url.starts_with("https://login.test/authorize?client_id=app&"));
            assert_eq!(param(&url, "code_challenge_method"), "S256");
            std::thread::spawn(move || {
                let to = param(&url, "redirect_uri");
                assert!(visit(&to, "code=stolen&state=wrong").contains("Unexpected request"));
                assert!(
                    visit(&to, &format!("code=good%2F1&state={}", param(&url, "state"))).contains("close this tab")
                );
            });
        })
        .unwrap();
        assert_eq!(g.code, "good/1");
        assert!(g.verifier.len() >= 43);
    }

    #[test]
    fn refused_sign_in_reports_the_reason() {
        let r = authorize("https://login.test", "app", |url| {
            let url = url.to_string();
            std::thread::spawn(move || {
                let q = format!("error=access_denied&error_description=Not+today&state={}", param(&url, "state"));
                visit(&param(&url, "redirect_uri"), &q)
            });
        });
        assert_eq!(r.err().unwrap().to_string(), "Not today");
    }
}
