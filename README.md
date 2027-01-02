<h1 align="center">
  <img src="crates/app/assets/io.github.nekros.OpenNote.svg" width="50" align="center" alt="">
  OpenNote
</h1>

<p align="center">
  <img src="docs/images/stonks.svg" alt="Joke chart with made-up data: OpenNote goes up, OneNote goes down">
</p>

OpenNote is a high-performance notebook application for typing and pen, **designed to be compatible with OneNote**. It's written in rust with GTK 4 and uses SQLite to store notes locally. It works with your existing OneNote notebooks (see [caveats](#caveats)), can sync notes with its own server, or with both at once. **It's lightweight & fast. Very.**


> [!NOTE]
> We're currently still in beta v0.1. Use at your own risk and expect some rough edges. Feel free to report them. 

## Performance

| | Median | Slowest |
|---|---|---|
| Read a page from a store of 5,000 | 0.03 ms | 0.1 ms (99th percentile) |
| Open a page: short text, or the sample page with a bit of everything | 2 ms, 15 ms | 2.5 ms, 16 ms |
| Search 5,000 pages, depending on the words | 3 to 30 ms | 5 to 36 ms |
| Turn a slide on a page with 6,000 pen strokes | 0.35 ms | 1.6 ms |
| Save one more stroke on a page with 5,000 strokes ¹ | 2.2 ms | 5.4 ms |
| A stroke saved on one device is stored on another ² | 1.8 ms | 4.4 ms |

*Measured on a laptop with an Intel i7-1165G7.*

¹ In an OpenNote notebook. A OneNote page is stored whole: with 6,000 strokes a save takes about 60 ms, on a background
thread. ² Both devices and the server on one computer; add your network's delay.

**The app is one 10 MB program, the server 1.4 MB.**

!!! This speed is local. Microsoft's service is slow and limits requests, and OpenNote cannot change that. A lot of your other frustrations can be solved though.

Uses a negligible amount of RAM.

## OneNote backend, or better

You choose for each notebook where it lives. Unfortunately, there are a lot of limitations imposed by the OneNote API. The performance for multi-device usage is limited by this and subpar to Microsoft by design.

| | OpenNote | OneNote |
|---|---|---|
| Notes are kept | On your computer and, if you want, [your own server](docs/server.md) with multi-device sync. | In your Microsoft account, with a copy on your computer |
| You need | Nothing. for several devices, a server | A Microsoft account and your own free app registration |
| Handwriting reaches the other side | At once, stroke by stroke | After 45 seconds to 10 minutes without edits, as a whole new page |
| Pages you can write on | All | Only those made in OpenNote, the workaround makes a copy |
| Rename, move, delete sections; reorder pages | Yes | No, Microsoft offers no way |
| Request limit | None | 400 an hour, set by Microsoft |
| Opens in OneNote's own apps | No | Yes |

You can copy notebooks from OneNote to OpenNote. It works without any server too!

## Building

You need Linux, a C compiler, Rust **1.92 or newer**, and the development files of SQLite and GTK **4.20 or newer**. On Arch:

```sh
sudo pacman -S --needed base-devel rust gtk4 sqlite
```

On other distributions, look for packages such as `libgtk-4-dev` and `libsqlite3-dev` (Debian, Ubuntu) or `gtk4-devel` and
`sqlite-devel` (Fedora). Check your versions with `rustc --version` and `pkg-config --modversion gtk4`. If Rust is too old, use
[rustup](https://rustup.rs).

Then, in the folder of this project, try it with a sample notebook. This is fully offline and does not touch your notes:

```sh
cargo run --release -p opennote -- --demo
```

Windows is not officially supported (currently untested), and probably will never be.

### Installing

```sh
cargo build --release -p opennote
install -Dm755 target/release/opennote ~/.local/bin/opennote
install -Dm644 opennote.desktop ~/.local/share/applications/io.github.nekros.OpenNote.desktop
install -Dm644 crates/app/assets/io.github.nekros.OpenNote.svg -t ~/.local/share/icons/hicolor/scalable/apps
sed -i "s|^Exec=opennote|Exec=$HOME/.local/bin/opennote|" ~/.local/share/applications/io.github.nekros.OpenNote.desktop
```

The last line lets your menu find OpenNote even if `~/.local/bin` is not in its `PATH`. To start `opennote` from a terminal,
`~/.local/bin` has to be in your `PATH`.

The server is a separate program: `cargo build --release -p opennote-server`. See [how to set it up](docs/server.md).

Optional dependencies: `poppler` (PDF import), `hunspell` with a dictionary (spelling), `ffmpeg` (sound recording), and
`secret-tool` from libsecret (keeps sign-ins in the system keyring).

## Caveats

### The OneNote backend

Microsoft's interface was not made for an app like this, and handwriting uses a part marked **beta**. Microsoft can change or
withdraw it at any time. Daily backups (**File › Backups…**) hold what OpenNote has on this computer; keep an export of anything
important as well.

**Handwriting**

- **You cannot write on pages made in OneNote.** You see their ink, but have to make a copy to add to it. The same goes for
  adding or moving text boxes.
- **Every handwriting change replaces the whole page.** OpenNote creates a new page and checks it. The first page
  replaced on a day stays in OneNote for 30 days, with its version history, as "Lecture (replaced 2026-12-31)"; later ones that
  day are deleted. The new page starts without a history, and links lead to the old one. OpenNote hides replaced pages, but
  OneNote's own apps show them: up to 30 for a page you write on daily.
- **It is slow on purpose.** Sending waits for 45 seconds without edits, and up to 10 minutes for pages with many pictures. Until
  then your writing is only on this computer.
- **Some ink is invisible.** Microsoft does not return all ink from the Windows app. OpenNote cannot always tell, so a page may
  look complete when it is not. A copy lacks that ink too.
- **Strokes are simplified** when sent, by at most 0.02 mm and 2% of the pressure.
- **Very full pages are split.** More than about 5,000 strokes or 150 pictures becomes two or more pages in OneNote.

**Sync**

- **400 requests an hour.** The first download of a large notebook takes hours. Pages you open go first.
- **Not live.** OpenNote asks for changes once a minute, and some show up only after 30 minutes.
- **Conflicts give duplicates.** If a paragraph changed on both sides, both versions stay. If a page with new handwriting also
  changed elsewhere, you get two pages.
- **An interrupted upload can create a page twice.** That was chosen over losing it.
- **Deleted paragraphs can come back as blank lines**, because Microsoft can empty them but not remove them.
- **Signing out deletes your own page templates**, without a warning. Pages with unsent changes are kept on this computer for
  60 days, under Deleted pages.

**Missing, because Microsoft does not offer it**

- Renaming, moving or deleting notebooks and sections; reordering pages; making subpages.
- Password-protected sections, equations, sharing, and who wrote what.
- Files over about 4 MB, custom tags, and the page and section colours chosen in OneNote.

### The OpenNote backend

- None! Enjoy!
- Okay, a couple noteworthy things:
- Notes aren't encrypted.
- The server isn't a true backup, deletions get synced too.
- No server means there's only one copy of the note, besides the daily backups on the same disk. Choose a folder on another
  disk under **File › Backups…**

## Connect a OneNote account

Microsoft only allows access through a registered app, so you need a free registration:

1. Open <https://entra.microsoft.com>, then **App registrations**, **New registration**.
2. Choose *Accounts in any organizational directory and personal Microsoft accounts*.
3. Add a redirect URI of type **Mobile and desktop applications**: `http://localhost`.
4. Under **API permissions**, add the delegated Microsoft Graph permission `Notes.ReadWrite`.
5. Copy the **Application (client) ID**, start OpenNote, and choose **Connect Microsoft account…** in the menu.

If the app is registered for one organisation only, also fill in that organisation (its domain or tenant ID). There is no
client secret. Then test what your account supports, each command makes one test page:

    opennote --ink-check
    opennote --pdf-check

## Connect an OpenNote server

Make a notebook and choose OpenNote as its place; it works at once, without an account. To have it on several devices,
[install the server](docs/server.md) on a machine that is always on, and choose **Connect OpenNote server…** in the menu.

## Documentation

- [Using OpenNote](docs/usage.md): notebooks, handwriting, PDFs, imports, shortcuts
- [Features](docs/features.md): what works, what does not, and what is planned
- [The OpenNote server](docs/server.md): installing, devices, backup, how it works
- [Sync with the OpenNote server](docs/sync.md): records, protocol, conflicts
- [Sync with OneNote](docs/onenote-sync.md): requests, page replacement, conflicts
- [Storage](docs/storage.md): the database, page and stroke format, pens, files on disk
- [What Microsoft's service does](docs/service.md): limits and undocumented behaviour, with how we know
- [Architecture](docs/architecture.md), [Testing](docs/testing.md), [Contributing](CONTRIBUTING.md) and [Changelog](CHANGELOG.md)

## Licence

OpenNote is free software under the [GNU General Public License](LICENSE), version 3 or any later version. You may use, change
and share it. If you share OpenNote or something built on it, you must do so under the same licence and include the source
code. It comes without any warranty.

The OneNote file parser in `vendor/onenote_parser` is by other authors, under the [Mozilla Public License 2.0](vendor/onenote_parser/LICENSE).

OpenNote is an independent project. It is not made or endorsed by Microsoft; OneNote is a Microsoft trademark.
