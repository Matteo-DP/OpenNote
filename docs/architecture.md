# Architecture

Related: [storage](storage.md), [sync with the OpenNote server](sync.md), [sync with OneNote](onenote-sync.md).

    crates/core   everything without a user interface; no GTK, no unsafe code
      doc.rs      page model: outlines made of units (a paragraph, heading, list or table), and strokes
      html.rs     OneNote page HTML to the model and back
      ink.rs      strokes, InkML, and merging handwriting
      draw.rs     cutting, selecting and moving strokes; shapes
      paste.rs    HTML from other programs to units
      tags.rs     note tags
      merge.rs    three-way merge, and planning the smallest update
      store.rs    SQLite store and full-text search
      auth.rs     sign-in (authorization code with PKCE) and token storage
      log.rs      what the sync does, for finding faults; never shows secrets or notes
      live.rs     where the tests on the real service find their account
      graph.rs    Microsoft Graph client and request budget
      deck.rs     finding slides, and the pages of one document
      onenote.rs  importing notebooks from OneNote files
      pdf.rs      importing PDFs, with poppler in separate processes
      sync.rs     the background threads for OneNote
      fetch.rs    the queue of downloads
      records.rs  pages of our own as small records: comparing, composing, conflicts
      order.rs    places in a list that several devices change
      backup.rs   daily backups, and restoring one
      store/own.rs  those records in the store
      own_sync.rs the threads for our own server; wire.rs is what is sent
      adopt.rs    copying notebooks from OneNote to our own
      event.rs    what the threads tell the interface
      demo.rs     sample notebook and generated data
    crates/server the server for our own notebooks; db.rs is what it stores
    crates/testkit what tests share, such as an imitation of OneNote
    crates/app    the GTK 4 interface
      editor.rs   one text outline; table.rs is a table in it, with an outline per cell
      ink.rs      the handwriting layer
      drawer.rs   the sliding lists; zoom.rs scales the page
      spell.rs    spelling, through the hunspell program
      window/     the main window, one file per subject

## Flow

The interface reads and writes only the local store. An edit is saved there within 400 ms and then sent by a
background thread. Downloads go into the store, and the interface is told what changed. Nothing in the interface
waits for the network.

A page can hold hundreds of slides and thousands of strokes. Saving it therefore runs on a thread of its own while the
user writes (`window/saving.rs`); leaving a page waits for it. Pictures are decoded, and strokes prepared for drawing,
only near the part in view (`window/near.rs`).

Three threads only download (`core/fetch.rs`), because the service takes about a second for each picture. What is in view
comes first; pictures that were asked for and are out of view again are dropped from the queue.

Two more threads share the same client. `sync-user` serves what the user is waiting for; `sync-back` keeps the store up to
date. Background work may use 240 of the 400 requests allowed per hour, so opening a page always finds room.

## A page in the store

| Column | Meaning |
|---|---|
| `base` | what the server last had |
| `local` | edits not sent yet |
| `pushed` | what we sent and have not seen come back |
| `sent_over` | the server copy just before an update; when it differs, the update has landed |
| `owned` | server timestamp of a page OpenNote wrote completely; empty if anyone else changed it |
| `supersedes` | older version to keep for a while, or delete, once this one is verified |

The table `kept` lists replaced pages that stay in OneNote for 30 days with their history (`store/kept.rs`).

The table `past` keeps earlier versions and deleted pages (`store/past.rs`), compressed, for 60 days. Before a page is
deleted from the service its pictures are downloaded, because they disappear with it. Such a state opens under an id
like `past:12` and cannot be edited, only restored.

A page moves to another section by being written again there. The original stays, hidden, until the new page is
complete, and is kept when another device changed it in the meantime.

A request may hold about 4 MB, and one that makes a page only a few pictures. A page is therefore made with its text, all
its handwriting (thinned by `ink::light`), its files, and the first pictures. In place of every other picture it has a box
with the text `Picture 7 is on its way from OpenNote`. `Worker::confirm` reads the page back, and as long as it finds such texts,
`Worker::fill` replaces the next ones by their pictures. The page on the server is the only record of how far it is, so it
continues after a crash. The version before is retired when nothing is missing. If the service takes fewer pictures at a
time than were sent, the next steps are smaller.

What cannot follow in steps is handwriting. Only if that is too much, or with over 150 pictures, a page is cut between its
blocks into several (`split.rs`); handwriting stays with the slide it is on.

## Notebooks of our own

Their ids start with `own:`. They share the tables `nodes`, `pages` and `search` with the notebooks in OneNote, so lists and
search need not know the difference, but their pages are kept in `records`: one row for each box, paragraph and stroke.
Saving compares the page with what it was before (`records::diff`) and writes only the rows that differ. Each row has
the state the server last had, and whether ours still has to be sent.

**The two kinds never mix.** Every query that serves Graph leaves out `own:`, and signing out of Microsoft keeps them;
a test in `tests/sync.rs` runs all of it and looks for requests that should not be there. The interface sends each
command to the right side (`Ui::send`).

One thread sends changes, one has a request open for news, and others fetch files. What arrives is merged row by row
in `Store::received`; the rules are in [sync.md](sync.md). If only handwriting on the open page changed, it joins what is
on screen (`InkLayer::take_in`), also in the steps to undo, so undoing takes back only what was written here. Other
changes load the page again, but never during a stroke.

`adopt.rs` copies from OneNote. It remembers what every section and page became, so it goes on after a restart. Whatever
cannot be copied is named in the report, and leaves a line of text in its place.

Without its feature `desktop`, `opennote-core` has no sign-in, Graph or PDF import, because these start other programs. The
server uses it that way, and an app on a tablet can.

## Documents, one slide at a time

An imported PDF is stored as an ordinary page: slides below each other, writing on top. Other clients see a printout.
OpenNote shows such a page through a frame of one slide (`Zoom::set_frame`). The page underneath is complete, so tools,
undo, search, saving and sending do not know about it. Nothing about this view is stored in the notebook:

- `core/deck.rs` recognises slides by their size and place, and the other pages of a PDF that had to be cut by their
  titles (`Lecture (2 of 3)`, and `Lecture, 13–24` from earlier versions). If someone renames one, it is simply shown as a document of its own.
- `window/near.rs` decodes the slide before the one in view, and the two after it, and has six ahead downloaded. Others have a widget
  without a picture, which costs little: 200 slides open in about 15 ms.
- `window/slides.rs` pages, fits, searches, and reads the neighbouring page ahead. `window/overview.rs` draws the grid.
- The ink layer has a fence, so that a stroke cannot end up on a slide that is out of sight.

## Notebooks from files

`core/onenote.rs` turns OneNote's own files into pages. It reads the whole file first and stores all of it in one step, so
a damaged file leaves nothing behind. The parsing is done by a copy of `onenote_parser` in `vendor/`, which also passes on
pen pressure; see `OPENNOTE.md` there.

Notebooks and sections that are not on the server have ids that begin with `local:`. Listings from the server leave them
alone, and their pages wait. The sync thread makes them first, parents before children, and gives them their real id
(`Event::Moved`). The table `moved` remembers the old id for pages that are just being made for it.

## Customising

`window/custom.rs` has a table for each kind of choice: sizes, switches and parts that can be hidden. A choice is stored as
`ui:<key>` or `hide:<id>`, only when it differs from the default. A new tool is added with `ui.put(&strip, "id", &widget)`
and needs a line in `PARTS`; a check fails without it. Sizes are variables in `style.css`, which a second style sheet
overrides.

A colour scheme (`window/colours.rs`) is five colours. `style.css` mixes all other shades of the window from them, so new
rules should use its named colours. What is drawn without the style sheet asks `paper.rs`.

Printing (`window/print.rs`) draws the page's own widgets on white paper into the printer's canvas. There is no second
layout that could differ from the screen, and ink stays on the text it belongs to. `export.rs` writes web pages and
plain text without the interface.

The service has no place for page colours, lines, section colours and sort order. They are settings on this computer,
and follow a page when it gets another id.

Pictures that exist only here (imported slides) are kept in `files/` next to the store, not in the cache, and are
referred to as `opennote:<sha256>`. They are removed an hour after no unsent page needs them.

## Two ways to send an edit

Text, tables, and pictures added between paragraphs go as an update of the page (`merge::plan`). The service cannot
move, resize or remove blocks, and takes handwriting only with a new page. `merge::structural` recognises such edits,
and `push_ink` writes a new version of the page for them. That is only allowed for pages in `owned`.

## Rules that protect notes

1. **Never rewrite what is not understood.** A block with an unknown element, attribute or entity becomes opaque:
   shown, never edited, never sent.
2. **Never overwrite someone else's edit.** If a paragraph changed on both sides, both versions stay.
3. **Never delete before verifying.** Handwriting needs a new page version. The old one is deleted only after every
   stroke, word, picture and file is accounted for, and only if nobody else changed it. The first of each day stays 30 days
   longer, under the same id, so that its history in OneNote stays too.
4. **Unsent edits outlive everything**: lists, sections, restarts, failed requests, and signing out, which keeps a copy
   under Deleted pages or does not happen.
5. **Credentials go to one origin.** The access token is never sent outside Microsoft Graph. Only the application
   itself uses the system keyring; tests and sample notebooks use `Tokens::file_only`.

Each rule has tests; keep it that way.
