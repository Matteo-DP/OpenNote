# <img src="crates/app/assets/io.github.nekros.OpenNote.svg" width="40" alt=""> OpenNote

A fast, native Linux client for OneNote notebooks, and for notebooks of your own that sync through your own server.
Rust, GTK 4, SQLite; no web view.

OpenNote is an independent project. It is not made or endorsed by Microsoft; OneNote is a Microsoft trademark.

## Try it

    cargo run --release -p opennote -- --demo     # sample notebook, fully offline

## Connect your account

Microsoft only allows OneNote access through a registered app, so you need a free registration:

1. Open <https://entra.microsoft.com>, then **App registrations**, **New registration**.
2. Choose *Accounts in any organizational directory and personal Microsoft accounts*.
3. Add a redirect URI of type **Mobile and desktop applications**: `http://localhost`.
4. Under **API permissions**, add the delegated Microsoft Graph permission `Notes.ReadWrite`.
5. Copy the **Application (client) ID**, start OpenNote, and choose **Connect Microsoft account…** in the menu.

If the app is registered for one organisation only, also fill in that organisation (its domain or tenant ID) when
connecting. There is no client secret. A work or school tenant may require an administrator to approve the app.

## Notebooks in OpenNote

When you make a notebook, choose where it lives: in OneNote, or in OpenNote. Beside its name above the sections, a
notebook in OneNote has the logo of OneNote. One in OpenNote has a laptop while it is on this computer only, and
nothing once it is synced with your server. Rest the pointer on it for an explanation. Results of a search in all
notes have the same signs, and the list of notebooks has a group for each. A notebook in OpenNote needs no Microsoft
account, and Microsoft's limits do not apply to it:

- Each pen stroke and paragraph is saved and sent by itself, at once. There is no waiting for a new version of the page.
- Any page can be written on, whatever its size, and there is no limit on requests.
- Notebooks and sections can be renamed, moved and deleted; pages can be reordered and made subpages.

To have these notebooks on several devices, run [your own server](docs/server.md) and choose **Connect OpenNote server…** in the
menu. Without one they work on this computer, and have a laptop beside their name: there is no other copy, so make
backups of `~/.local/share/opennote` while OpenNote is closed. OneNote's own apps cannot show them.

**Copy to OpenNote**, when you right-click a notebook or section of OneNote, makes a copy that you can write on. The original is
not touched, and later changes to either do not reach the other. Pages that are not on this computer yet come through
Microsoft's request limit, so a large notebook can take hours; it goes on after a restart. At the end OpenNote tells how much
it copied and what was missing. **Import notebook into OpenNote…** reads an exported file instead, without that limit.

There is no app for iPad yet.

## Install

    cargo build --release
    install -Dm755 target/release/opennote ~/.local/bin/opennote
    install -Dm644 opennote.desktop ~/.local/share/applications/io.github.nekros.OpenNote.desktop
    install -Dm644 crates/app/assets/io.github.nekros.OpenNote.svg -t ~/.local/share/icons/hicolor/scalable/apps
    sed -i "s|^Exec=opennote|Exec=$HOME/.local/bin/opennote|" ~/.local/share/applications/io.github.nekros.OpenNote.desktop

The last line writes the full path into the menu entry. Without it, menus such as wofi leave OpenNote out when the desktop
session does not have `~/.local/bin` in its `PATH`, even if the terminal does.

## Shortcuts

| Keys | Action |
|---|---|
| F1 or Alt+Q | Search all commands and shortcuts |
| Ctrl+N | New page |
| Ctrl+P | Print |
| Ctrl+O | Import a PDF |
| Arrows, Page Up / Down, Space | Pages of a PDF |
| Home / End | First or last page of a PDF |
| Ctrl+Alt+G | All pages of a PDF |
| Ctrl+E | Search notes; `"exact words"` in quotes, `tag:` for tagged lines |
| Ctrl+F, Ctrl+H | Find and replace on the page; F3 and Shift+F3 for the next and previous |
| Ctrl+Shift+E | Recent pages |
| Ctrl+Page Up / Down | Previous and next page |
| Ctrl+B / I / U | Bold, italic, underline |
| Ctrl+. and Ctrl+/ | Bulleted and numbered list |
| Tab / Shift+Tab | Indent in a list |
| Ctrl+1 to 9 | Tags: to do, important, question, … |
| Ctrl+Alt+1 to 6 | Headings |
| Ctrl+Shift+V | Paste without formatting |
| Alt+F7 | Next spelling mistake |
| Ctrl+Space | Clear formatting |
| Ctrl+Shift+C | Copy a look, then select the text to give it to |
| Alt+Shift+Up / Down | Move the paragraph |
| Alt+Shift+Right / Left | Indent in a list |
| Ctrl+Shift+N | Normal text |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |
| Ctrl+plus / minus / 0 | Zoom in, out, reset; also Ctrl+scroll or pinch |
| Ctrl+Alt+0 | Fit the page to the window |
| Ctrl+click | Open a link |
| Ctrl+K | Insert or change a link |
| Alt+Shift+D, T, F | Date, time, or both |
| Ctrl+D | Switch between drawing and typing |
| Ctrl+X, Ctrl+C, Ctrl+V, Delete, Esc | With the lasso: act on the selected handwriting |
| F9 | Show or hide the lists |
| Ctrl+F1 | Show or hide the tools |
| F11 | Full page |
| F5 | Sync now |

## The window

The arrangement follows OneNote for the web, in dark colours: tabs in the title bar, one row of tools, then the sections
of one notebook, its pages, and the page. Click the open tab (or press Ctrl+F1) to hide the tools. Colours adapt to the
dark page on screen only. Turn **View › Dark page** off for white paper with colours as they are stored; the rest of
the window stays dark. Switch notebooks with the name above the sections. Section colours are OpenNote's own, because Microsoft does
not share the ones chosen in OneNote.

**File › Customise** sets sizes (also all at once: Small, Large, or Touch), hides tools you do not use, and decides what
hides by itself. Right-click a tool to hide it at once; shortcuts and F1 keep working for it. Under **Colours**, choose a
scheme, or change a colour to make your own. The window stays dark, so colours too light for its text are made darker.
**View › Lines** puts lines or a grid on the page, or on all pages.

F9 hides the lists, also for the next time. Rest the pointer at the left edge to slide them out over the page; they go away when you leave.

## Handwriting

The lasso selects handwriting: drag it to move, pull its corner to resize, right-click for colour, thickness and
more. Shapes and straight lines use the pen in hand. The wand turns rough circles, boxes and lines into exact ones.
Insert space pushes everything below apart, text and pictures included.

A pen draws straight away, with pressure; its eraser end erases. The **Draw** tab has an eraser and your own set of
pens and highlighters. Choose a pen a second time to change its colour or thickness, or to remove it; **+** adds one.

With a pen chosen there, the mouse or touchpad draws too, and **Text** goes back to typing (Ctrl+D switches). Fingers
on a touch screen move the page unless **Draw with touch** is on.

Microsoft documents two calls, both as beta: reading a page's strokes, and creating a *new* page with strokes. There
is no documented way to change the strokes on an existing page. So:

- **Pages made in OpenNote** can be written on freely. After 45 seconds without edits OpenNote creates a new version, checks
  that every stroke and word arrived, and only then deletes the old version. Links to the page and its version history
  do not survive this.
- **Pages made in OneNote** show their handwriting, but to write on one or to rearrange it you make a
  copy. The copy has the pictures, files and handwriting. The original is not touched.
- **Microsoft accepts about 4 MB at a time.** Pictures that do not fit are added to the page in further steps; until all
  have arrived, the old version stays. Handwriting cannot be added later, so a page with more than about 5000 strokes, or
  more than 150 pictures, becomes two pages, cut between slides. OpenNote still shows those as one document.
- **Every new version sends all pictures again.** For a large PDF OpenNote therefore waits longer for a pause in writing, up to
  10 minutes. On this computer your writing is saved at once.
- If a page also changed on another device, both versions are kept.
- Microsoft notes that some ink from the Windows desktop app is not returned. Such strokes are missing in OpenNote, and
  the page may not say so.

Run these once after connecting. Each makes one test page and reports what your account really supports:

    opennote --ink-check
    opennote --pdf-check

### Slides and PDFs

A PDF, or a printout made in OneNote, opens one page at a time, fitted to the window. All drawing and typing tools
work on it. Move with the arrow keys, Page Up and Page Down, Space, the wheel or a touchpad, or type a page number in the
corner. The arrow keys work wherever the focus is, except while you type and in lists, where up and down move in the list.
On a slide that is zoomed in, up and down scroll first. Ctrl+Alt+G shows all pages, and Ctrl+F searches the whole document. **View › Slides** turns this off.
Elsewhere, such as in OneNote itself, it is a normal page with a printout and your writing on it.

**Import PDF…** (Ctrl+O) turns a PDF into one page you can write on, however long it is. Only the slides near the one you
see are kept in memory. Those of a PDF from another computer are downloaded as you go, a few ahead. The text of the slides can be searched. This needs the `poppler` tools. PDFs that
an earlier version cut into pages of 12 slides are still shown as one document; import them again to make them one page.

### Notebooks from files

**File › Import notebook…** reads the files of OneNote for Windows: a notebook exported as one file (`.onepkg`), the
`.onetoc2` file in the folder of a notebook, or a single section (`.one`). You can also drop them on the page. Text, tables,
pictures, files and handwriting with its pressure are kept, and so is the date of each page. An archive (`.zip`) must be
unpacked first.

When an account is connected, an import is sent to OneNote by itself, like everything you make here. OpenNote cannot delete
notebooks, so an import that was not meant has to be deleted in OneNote.

- Files over about 4 MB, and tags you made yourself, become a line of text.
- Subpages lose their indent once sent, because the service has no way to set it.
- Words that OneNote had laid out like text, instead of as a drawing, are placed approximately.

## Limits set by the service

These are for notebooks in OneNote.

- **Handwriting uses a beta interface**; see below.
- **Paragraphs cannot be deleted**, only emptied, so a deleted paragraph can come back as a blank line.
- **400 requests an hour per user.** Large notebooks take several hours to download in full the first time. Pages you open go first.
- Sections cannot be reordered. Moving or adding text boxes writes a new version, as handwriting does.

## Not built yet

See the 🔲 lines in [the feature list](docs/features.md).

## Documentation

- [Architecture](docs/architecture.md): how the parts fit together, and the rules that protect notes
- [What the service does](docs/service.md): Microsoft's limits and undocumented behaviour, with how we know
- [Your own server](docs/server.md): installing, devices, backup
- [How own notebooks are synced](docs/sync.md): the protocol, for writing another client
- [Testing](docs/testing.md): what is covered, how to run it, and what is not covered
- [Contributing](CONTRIBUTING.md) and [Changelog](CHANGELOG.md)
