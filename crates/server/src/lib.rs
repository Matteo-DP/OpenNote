//! A server for notebooks of our own. It stores records and files, numbers
//! the changes, and tells devices what is new. It does not look into notes.
#![forbid(unsafe_code)]
pub mod db;

use axum::{
    Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path as At, Query, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use db::{Db, file_path, hex};
use futures_util::StreamExt;
use opennote_core::{Error, wire};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{io::AsyncWriteExt, sync::watch, time::Instant};

/// Largest file, such as an attached recording.
const LARGEST_FILE: usize = 1 << 30;
/// How often to look for files that nothing uses.
const SWEEP: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone)]
struct App {
    db: Arc<Mutex<Db>>,
    dir: PathBuf,
    /// The number of the last change.
    last: Arc<watch::Sender<u64>>,
}

struct Failed(StatusCode, String);
impl IntoResponse for Failed {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}
impl From<Error> for Failed {
    fn from(e: Error) -> Failed {
        match e {
            Error::Http(code, m) => Failed(StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST), m),
            e => {
                eprintln!("opennote-server: {e}");
                Failed(StatusCode::INTERNAL_SERVER_ERROR, "the server could not do this".into())
            }
        }
    }
}
impl From<std::io::Error> for Failed {
    fn from(e: std::io::Error) -> Failed {
        Error::from(e).into()
    }
}
type Reply<T> = Result<T, Failed>;

impl App {
    /// Use the database, away from the threads that serve connections.
    async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Db) -> opennote_core::Result<T> + Send + 'static,
    ) -> Reply<T> {
        let db = self.db.clone();
        let r = tokio::task::spawn_blocking(move || f(&mut db.lock().unwrap_or_else(|e| e.into_inner()))).await;
        Ok(r.map_err(|e| Failed(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??)
    }
}

fn json(v: &impl serde::Serialize) -> Reply<Response> {
    let s = serde_json::to_string(v).map_err(Error::from)?;
    Ok(([(header::CONTENT_TYPE, "application/json")], s).into_response())
}

async fn only_devices(State(app): State<App>, r: Request, next: Next) -> Reply<Response> {
    let token = r.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
    let token = token.and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("").to_string();
    if token.is_empty() || !app.with(move |db| db.knows(&token)).await? {
        return Err(Failed(StatusCode::UNAUTHORIZED, "this device is not known here".into()));
    }
    Ok(next.run(r).await)
}

async fn hello(State(app): State<App>) -> Reply<Response> {
    json(&app.with(|db| db.hello()).await?)
}

async fn push(State(app): State<App>, body: Bytes) -> Reply<Response> {
    let p: wire::Push =
        serde_json::from_slice(&body).map_err(|e| Failed(StatusCode::BAD_REQUEST, format!("not understood: {e}")))?;
    let (results, last) = app.with(move |db| Ok((db.put(&p.changes)?, db.last()?))).await?;
    // Wakes the devices that wait, if there is something new.
    app.last.send_if_modified(|n| last > std::mem::replace(n, last.max(*n)));
    json(&wire::Pushed { results })
}

#[derive(serde::Deserialize)]
struct Since {
    since: u64,
    #[serde(default)]
    wait: u64,
}

async fn news(State(app): State<App>, Query(q): Query<Since>) -> Reply<Response> {
    let end = Instant::now() + Duration::from_secs(q.wait.min(wire::LONGEST_WAIT));
    // Before looking, so that nothing slips in between.
    let mut last = app.last.subscribe();
    loop {
        last.borrow_and_update();
        let news = app.with(move |db| db.since(q.since)).await?;
        if !news.records.is_empty() || tokio::time::timeout_at(end, last.changed()).await.is_err() {
            return json(&news);
        }
    }
}

async fn file(State(app): State<App>, At(name): At<String>) -> Reply<Response> {
    let none = || Failed(StatusCode::NOT_FOUND, "no such file".into());
    let path = file_path(&app.dir, &name).ok_or_else(none)?;
    // First, so that it is not removed between this answer and its use.
    app.with(move |db| db.wanted(&name)).await?;
    let f = tokio::fs::File::open(path).await.map_err(|_| none())?;
    let size = f.metadata().await?.len();
    let body = Body::from_stream(tokio_util::io::ReaderStream::new(f));
    let kind = "application/octet-stream".to_string();
    Ok(([(header::CONTENT_TYPE, kind), (header::CONTENT_LENGTH, size.to_string())], body).into_response())
}

/// Removes a file that was not finished.
struct Part(PathBuf);
impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn keep_file(State(app): State<App>, At(name): At<String>, mut r: Request) -> Reply<StatusCode> {
    let bad = |m: &str| Failed(StatusCode::BAD_REQUEST, m.into());
    let path = file_path(&app.dir, &name).ok_or_else(|| bad("not the name of a file"))?;
    let asked = name.clone();
    app.with(move |db| db.wanted(&asked)).await?;
    if path.exists() {
        return Ok(StatusCode::OK);
    }
    tokio::fs::create_dir_all(path.parent().unwrap()).await?;
    let part = Part(path.with_extension(format!("{}.part", opennote_core::doc::fresh_id(""))));
    let mut f = tokio::fs::File::create(&part.0).await?;
    let (mut hash, mut size) = (Sha256::new(), 0);
    let mut body = std::mem::take(r.body_mut()).into_data_stream();
    while let Some(b) = body.next().await {
        let b = b.map_err(|_| bad("the file did not arrive whole"))?;
        size += b.len();
        if size > LARGEST_FILE {
            return Err(Failed(StatusCode::PAYLOAD_TOO_LARGE, "this file is too large".into()));
        }
        hash.update(&b);
        f.write_all(&b).await?;
    }
    if hex(&hash.finalize()) != name {
        return Err(bad("the file was damaged on the way"));
    }
    f.sync_all().await?;
    tokio::fs::rename(&part.0, path).await?;
    Ok(StatusCode::CREATED)
}

async fn sweeping(app: App) {
    let mut days = tokio::time::interval(SWEEP);
    loop {
        days.tick().await;
        match app.with(|db| db.sweep(db::KEEP_UNUSED)).await {
            Ok(0) => {}
            Ok(n) => println!("opennote-server: removed {n} files that no page used for 90 days"),
            Err(_) => {} // said already
        }
    }
}

fn app(dir: &Path) -> opennote_core::Result<App> {
    let db = Db::open(dir)?;
    let last = Arc::new(watch::channel(db.last()?).0);
    Ok(App { db: Arc::new(Mutex::new(db)), dir: dir.into(), last })
}

/// Everything the server answers.
fn router(app: App) -> Router {
    let changes = Router::new()
        .route("/v1/hello", get(hello))
        .route("/v1/changes", get(news).post(push))
        .layer(DefaultBodyLimit::max(wire::MOST_BYTES))
        .layer(tower_http::decompression::RequestDecompressionLayer::new())
        .layer(tower_http::compression::CompressionLayer::new());
    Router::new()
        .route("/v1/files/{name}", get(file).put(keep_file))
        .merge(changes)
        .layer(middleware::from_fn_with_state(app.clone(), only_devices))
        .with_state(app)
}

/// Serve until the process ends.
pub async fn serve(listener: tokio::net::TcpListener, dir: &Path) -> opennote_core::Result<()> {
    let app = app(dir)?;
    tokio::spawn(sweeping(app.clone()));
    Ok(axum::serve(listener, router(app)).await?)
}
