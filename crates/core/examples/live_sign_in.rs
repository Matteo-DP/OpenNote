//! Sign in to the account for tests on Microsoft's service, see
//! `docs/testing.md`. Never touches the application's own sign-in.
use opennote_core::{
    auth::{self, Tokens},
    graph::{Client, GRAPH},
    live,
};

fn main() {
    let run = || {
        let dir = live::folder()?;
        let (id, tenant) = live::app(&dir)?;
        let c = Client::with_urls(&id, Tokens::file_only(dir.clone()), GRAPH, &auth::authority(&tenant));
        c.sign_in(|url| println!("Open this address, and choose the TEST account:\n\n{url}\n"))?;
        opennote_core::Result::Ok(dir)
    };
    match run() {
        Ok(dir) => println!("Signed in. The sign-in is in {}", dir.join("token").display()),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
