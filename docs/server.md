# Running your own server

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
- Files that no page uses any more are not removed from the server yet.
