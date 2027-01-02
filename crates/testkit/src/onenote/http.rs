//! Just enough of a web server.
use super::Server;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
};

/// Serve on this computer until the program ends. Returns the address.
pub(super) fn serve(srv: Arc<Mutex<Server>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for c in l.incoming() {
            let mut c = c.unwrap();
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut first = String::new();
            r.read_line(&mut first).unwrap();
            let (mut len, mut host) = (0, String::new());
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_lowercase().strip_prefix("host:") {
                    host = v.trim().into();
                }
                if let Some(v) = h.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut b = vec![0; len];
            r.read_exact(&mut b).unwrap();
            let mut f = first.split(' ');
            let (m, p) = (f.next().unwrap(), f.next().unwrap());
            let (code, out) = srv.lock().unwrap().handle(m, &host, p, &String::from_utf8_lossy(&b));
            let n = if code == 204 { String::new() } else { format!("Content-Length: {}\r\n", out.len()) };
            let t = if out.starts_with("--B") { "Content-Type: multipart/mixed; boundary=B\r\n" } else { "" };
            write!(c, "HTTP/1.1 {code} X\r\n{t}{n}Connection: close\r\n\r\n{out}").unwrap();
        }
    });
    url
}
