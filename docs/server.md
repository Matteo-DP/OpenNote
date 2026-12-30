# The OpenNote server

OpenNote can keep notebooks in two places, and use both at once:

| | OpenNote server | OneNote |
|---|---|---|
| Runs | on your own machine: `opennote-server` | at Microsoft |
| Reached through | the protocol in [sync.md](sync.md) | Microsoft Graph, see [onenote-sync.md](onenote-sync.md) |
| Sends | single strokes and paragraphs, at once | updates of a page, or a whole new page for handwriting |
| Learns of changes | at once, through a waiting request | by asking every minute |
| Signs in with | a token for each device | your Microsoft account |

The rest of this page is about the first.

Notebooks made "in OpenNote" live on your computer. To have them on several devices, run `opennote-server` on a machine
that is always on. It is one program with one folder; it needs no database server and no account anywhere.

Without a server these notebooks work too, on one computer.

## Install

Build it on a machine with the same system, or on the server itself:

    cargo build --release -p opennote-server
    sudo install -m755 target/release/opennote-server /usr/local/bin/
    sudo useradd --system --home-dir /var/lib/opennote --shell /usr/sbin/nologin opennote

`/etc/systemd/system/opennote-server.service`:

    [Unit]
    Description=OpenNote notebooks
    After=network.target

    [Service]
    User=opennote
    ExecStart=/usr/local/bin/opennote-server serve
    StateDirectory=opennote
    StateDirectoryMode=0700
    Restart=on-failure
    NoNewPrivileges=yes
    ProtectSystem=strict
    ProtectHome=yes
    PrivateTmp=yes

    [Install]
    WantedBy=multi-user.target

Then:

    sudo systemctl daemon-reload
    sudo systemctl enable --now opennote-server

It listens on `127.0.0.1:7270`, for programs on the same machine only.

## HTTPS

OpenNote refuses an address without HTTPS, except on the same computer. The simplest proxy is
[Caddy](https://caddyserver.com), which gets the certificate by itself. `/etc/caddy/Caddyfile`:

    notes.example.org {
        reverse_proxy 127.0.0.1:7270
    }

With another proxy, allow requests that take 60 seconds, because devices wait for news that way, and bodies as large
as the files you attach. For nginx these are `proxy_read_timeout 90s;` and `client_max_body_size 1g;`.

## Devices

Each device has a token of its own. Make one on the server:

    sudo -u opennote opennote-server device add laptop

In OpenNote, choose **Connect OpenNote server…** in the menu, and enter the address and the token. Everything you already have
in OpenNote notebooks is sent, and what is on the server arrives.

    sudo -u opennote opennote-server device list
    sudo -u opennote opennote-server device remove laptop

A removed device can no longer read or send anything. What it already has stays on it.

## Backup

    sudo -u opennote opennote-server backup /var/lib/opennote/backup

This is safe while the server runs. The next time, only new files are copied. Copy that folder to another machine, for
example with a daily timer: a backup on the same disk does not survive the disk.

To restore, stop the server, put the contents of the backup in an empty `/var/lib/opennote` owned by `opennote`, and start it.
Devices notice that it is another copy and compare everything again; what they have and the backup lacks is sent.
Devices can still sign in with their tokens, including one you removed after the backup was made: remove it again.

## Good to know

- **The notes are not encrypted on the server.** Whoever can read its disk can read them. Tokens are stored as hashes.
- The server is for one person. Every device sees every notebook.
- A file that no page uses any more is removed after 90 days. Backup folders keep it.
- A device that was offline for longer may bring back a page whose picture is gone, if it does not have the picture itself.
- The server has no history. A deletion reaches all devices, and only a backup or a version kept on a device brings it back.
- Disconnecting a device in the app does not remove it here. Use `device remove` as well.

## How it works

The server stores records and files, numbers the changes and tells devices what is new. It does not look into notes: merging is done
by the devices. The code is in `crates/server/src`; `lib.rs` answers requests and `db.rs` stores.

| In the data folder | |
|---|---|
| `opennote.db` | SQLite database |
| `files/ab/ab12…` | pictures and attachments, by SHA-256, in folders by the first two digits |

| Table | Contents |
|---|---|
| `records` | the latest state of each record: `rev`, `page`, `kind`, `id`, `ord`, `value`, `gone`, `at` |
| `devices` | name, SHA-256 of the token, when it was added and last seen |
| `unused` | files that no page uses, and since when |
| `about` | the random name of this copy of the data |

- `rev` is the primary key. A record that changes gets the next number, so "what is new since N" is one read in order.
- A push is one transaction, all or nothing. The database uses `synchronous=FULL`: what was confirmed survives a power cut.
- A change based on an old `rev` is refused, and answered with the current record.
- A file is written under a temporary name, checked against its hash, and only then put in place.
- At its start and once a day the server looks for files that no page uses. It removes one after 90 days, longer than the 60 days
  that devices keep versions and deleted pages. If a device asks for the file, the time starts again.
- Removed records stay as markers, so that a device that was away for a long time still learns about them.
- A backup gets a new random name. That is how devices notice a restored server and compare everything again.

Limits: 32 MB for a push after unpacking, 1 GB for a file, 55 seconds for a waiting request.
