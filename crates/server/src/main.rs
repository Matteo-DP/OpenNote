//! The command line of the server.
use opennote_core::{Error, Result};
use opennote_server::{db::Db, serve};
use std::{net::SocketAddr, path::PathBuf};

const HELP: &str = "\
Usage: opennote-server [--data DIR] COMMAND

  serve [--listen ADDRESS]   run the server (default address 127.0.0.1:7270)
  device add NAME            let a device in, and print its token
  device list                devices, and when they were last seen
  device remove NAME         lock a device out
  backup DIR                 copy everything to a folder, also while running

DIR is where the notes are kept: --data, or $OPENNOTE_DATA, or /var/lib/opennote.
The server speaks plain HTTP. Put a proxy with HTTPS in front of it.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(args) {
        eprintln!("opennote-server: {e}");
        std::process::exit(1);
    }
}

fn option(args: &mut Vec<String>, name: &str) -> Result<Option<String>> {
    let Some(i) = args.iter().position(|a| a == name) else { return Ok(None) };
    if i + 1 >= args.len() {
        return Err(Error::Other(format!("{name} needs a value")));
    }
    args.remove(i);
    Ok(Some(args.remove(i)))
}

fn run(mut args: Vec<String>) -> Result<()> {
    let data = option(&mut args, "--data")?.or_else(|| std::env::var("OPENNOTE_DATA").ok());
    let dir = PathBuf::from(data.unwrap_or_else(|| "/var/lib/opennote".into()));
    let listen = option(&mut args, "--listen")?.unwrap_or_else(|| "127.0.0.1:7270".into());
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["serve"] => {
            let at: SocketAddr = listen.parse().map_err(|_| Error::Other(format!("{listen} is not an address")))?;
            if !at.ip().is_loopback() {
                eprintln!("opennote-server: {at} can be reached from outside, without encryption");
            }
            tokio::runtime::Runtime::new()?.block_on(async {
                let l = tokio::net::TcpListener::bind(at).await?;
                println!("opennote-server: listening on http://{}, notes in {}", l.local_addr()?, dir.display());
                serve(l, &dir).await
            })
        }
        ["device", "add", name] => {
            println!("{}", Db::open(&dir)?.add_device(name)?);
            eprintln!("Paste this token in OpenNote on {name}. It is not shown again.");
            Ok(())
        }
        ["device", "list"] => {
            for (name, seen) in Db::open(&dir)?.devices()? {
                let days = (opennote_core::store::now() - seen) / 86400;
                println!("{name}\t{}", if seen == 0 { "never".into() } else { format!("{days} days ago") });
            }
            Ok(())
        }
        ["device", "remove", name] => match Db::open(&dir)?.remove_device(name)? {
            true => Ok(()),
            false => Err(Error::Other(format!("there is no device called {name}"))),
        },
        ["backup", to] => {
            let n = Db::open(&dir)?.backup(to.as_ref())?;
            println!("Backup complete, with {n} new files");
            Ok(())
        }
        _ => {
            println!("{HELP}");
            Ok(())
        }
    }
}
