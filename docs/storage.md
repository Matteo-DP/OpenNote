# Storage

Everything the app shows comes from one SQLite database on this computer, whichever backend a notebook uses.

## Files on disk

| Path | Contents |
|---|---|
| `~/.local/share/opennote/notes.db` | All notes, the search index and what still has to be sent |
| `~/.local/share/opennote/files/` | Pictures and attachments, each named by its SHA-256 |
| `~/.config/opennote/pens` | The pen toolbox |
| `~/.config/opennote/preferences` | Settings, as `key=value` lines |
| `~/.config/opennote/client_id`, `tenant` | The Microsoft app registration |
| `~/.config/opennote/server` | Address of the OpenNote server |
| `~/.cache/opennote/resources/` | Pictures downloaded from OneNote; can be downloaded again |

Files that no page, version or template needs are removed when the app starts, and during sync with OneNote.

`XDG_DATA_HOME`, `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` are respected. The folders have mode 0700. Tokens go to the system
keyring through `secret-tool`. If that fails they go to `token` (Microsoft) and `server-token` in the data folder, mode 0600.

The database runs in WAL mode with `synchronous=NORMAL`: a crash of the app loses nothing that was saved, a power cut may lose
the last moments. Copy it only while the app is closed, or together with `notes.db-wal`.

## Backups

`backup.rs` in `crates/core` writes to `~/.local/share/opennote-backups`, or the folder `opennote-backups` in one you choose:

| File | Contents |
|---|---|
| `2026-12-31T141500Z.db.gz` | `notes.db`, written by `VACUUM INTO` while the app runs, then packed. The time is UTC |
| `2026-12-31T141500Z.json` | time, names of the files it needs, `pens` and `preferences` |
| `files/` | pictures and attachments, once for all backups, as hard links where the disk allows |

The `.db.gz` gets its name last, so a backup that has one is complete. Tokens are never copied.

To restore, `backup::prepare` unpacks and checks a backup in `restore/` in the data folder. The next start moves it into place
before it opens anything, and goes on if that was cut off. The notes from before stay as `notes.db.before` until the next
time. Nothing in a restored database waits to be sent to OneNote: pages with unsent edits become rows of `past` with
`deleted` 3, and `supersedes` is emptied, so that nothing is sent twice or deleted by mistake.

To restore by hand while the app is closed, unpack the `.db.gz` as `notes.db`, remove `notes.db-wal` and `notes.db-shm`, and copy
`files/`. Edits that waited then are sent again.

## Tables

| Table | One row for each | Used by |
|---|---|---|
| `nodes` | notebook, section group and section | both |
| `pages` | page: title, place, dates and, for OneNote, its content | both |
| `search` | page: title and text, in an FTS5 index | both |
| `records` | node, page, text box, paragraph and stroke | OpenNote |
| `own_state` | setting of the sync, such as `server` and `cursor`; records that could not be read yet (`unread:`), and the build that last tried (`read-by`) | OpenNote, and copying from OneNote |
| `past` | earlier version, deleted page or template | both, never sent |
| `kept` | page that was replaced and stays in OneNote for 30 days | OneNote |
| `moved` | temporary id that was replaced by one from Microsoft | OneNote |

The start of an id tells where something belongs: `own:` is an OpenNote notebook, `local:` waits to be created in OneNote,
`past:` is an earlier state, and anything else is an id from Microsoft.

### `nodes`

`kind` is 0 for a notebook, 1 for a section group and 2 for a section. `parent` is the id one level up, empty for a notebook.
OneNote rows are sorted by `ord`, OpenNote rows by `place`.

### `pages`

`pk` is the number that `search` and `past` refer to. For a OneNote page these columns hold the state of the sync; the full
story is in [onenote-sync.md](onenote-sync.md):

| Column | Format | Meaning |
|---|---|---|
| `base` | page HTML with InkML after it, or a JSON page | what Microsoft last had |
| `seen` | page HTML | what Microsoft had when last read, if `base` is not exactly that |
| `local` | JSON page | edits that were not sent yet |
| `pushed` | JSON page | what was sent and not yet confirmed |
| `sent_over` | page HTML | Microsoft's copy just before an update |
| `owned` | time | set if OpenNote wrote the whole page, so that it may replace it |
| `supersedes` | page id | old version to keep for a while, or delete, once this one is verified |
| `replaced_at` | time | date of that old version; it is touched only if this is still its date and its content did not change |

The page shown is the first of `local`, `pushed` and `base` that is filled in. For an OpenNote page these columns are empty and
its content is in `records`; its rows in `nodes`, `pages` and `search` are derived from there.

### `kept`

The page itself is in `pages` too, but left out of lists, search and downloads. A page without a row here is never deleted by
itself. Signing out empties this table.

| Column | Meaning |
|---|---|
| `lineage` | `pk` of the page that took its place, which stays the same with every new version; one is kept for each lineage and `day` |
| `section`, `title` | where it was and what it was called, to restore it |
| `day`, `at` | local day, and the time from which 30 days count |
| `state` | 0 its title must be sent, 1 the title was sent, 2 settled, 3 a copy on its way to the "Replaced" section |
| `stamp` | its date at Microsoft once settled; it is deleted only if this is still its date |
| `doc` | how it is there, compressed; it is deleted only if it is still like that |
| `retry_at` | not before this time |

### `records`

An OpenNote page is stored in pieces, so that an edit writes only what it changed.

| Column | Meaning |
|---|---|
| `page`, `kind`, `id` | the name of the record, unique together |
| `ord` | its place among its neighbours, compared as text |
| `value` | its content, as JSON |
| `gone` | 1 if removed. The row stays, so that other devices learn about it |
| `rev`, `at` | number and time the server gave it; 0 if it was never sent |
| `dirty` | edits since this device and the server agreed; 0 means in sync |
| `base` | the record they last agreed on, as JSON |
| `sent` | the version that is on its way, as JSON |

| `kind` | | `value` |
|---|---|---|
| 0 | `node` | `{"name":"North hut","what":2,"parent":"own:…"}`; `what` is as `kind` in `nodes` |
| 1 | `page` | `{"title":"Snow log","section":"own:…","level":0,"created":"2026-12-29T22:42:30Z"}` |
| 2 | `item` | `{"x":48.0,"y":120.0,"w":624.0,"outline":true}` |
| 3 | `unit` | `{"item":"…","body":{…}}`; `item` is the box it is in |
| 4 | `stroke` | a stroke without its `id`, see below |

Removed units and strokes have the value `null`: their content is gone. Removed boxes, pages and sections keep theirs,
because a change from another device can bring them back.

`ord` is eight hexadecimal digits, with a base-36 fraction after them where needed. The first is `40000000`. There is always room
for another between two, so moving one thing changes one record.

### `past`

`doc` is a JSON page compressed with DEFLATE, and `files` lists the attachments it needs. `deleted` is 0 for a version, 1 for a
deleted page, 2 for a template, and 3 for a OneNote page with edits that were not sent when you signed out. OpenNote keeps at most 30 versions of a page, ten minutes or more apart, except that a conflict
always keeps one. All but templates go after 60 days.

## The page format

`Doc` in `crates/core/src/doc.rs`. Positions of boxes are in pixels, 96 to an inch, from the top left of the page.

    {"title": "Snow log",
     "items": [{"id": "new:outline", "x": 48.0, "y": 120.0, "w": 624.0, "outline": true,
                "units": [{"id": "new:1", "body": {"Text": {…}}}]}],
     "has_hidden": false,
     "ink": [{…}]}

An `item` is a text box, or with `outline` false a free picture or file. Its `units` are the smallest parts that are merged and
sent. `has_hidden` means Microsoft reported content that it did not hand over. A `body` is one of:

| Body | Content |
|---|---|
| `Text` | one line: `kind` (`"Para"`, `{"Head":2}`, `"Bullet"`, `"Number"`), `indent`, `tag`, `css`, `data_id`, `runs` |
| `List` | an array of such lines |
| `Table` | `css`, `border`, `data_id`, and `rows` of cells with `css` and `lines` |
| `Opaque` | shown but not edited as text: `Image`, `File`, `Video`, `Table` or `Text` |

A run is text in one style:

    {"text": "roof", "style": {"bold": true, "italic": false, "underline": false, "strike": false,
                               "script": 0, "css": "", "href": ""}}

`script` is 1 for superscript and -1 for subscript. `css` holds other styling as Microsoft wrote it, such as colour and font.
Pictures and files are not in the page: it refers to them as `opennote:<sha256>`, or by their address at Microsoft.

## Strokes

`Stroke` in `crates/core/src/ink.rs`. Both backends use it; for OneNote it is translated to and from InkML.

    {"id": "3ff3ff0b0d427e84f328",
     "pts": [[2540, 5080, 12000], [2561, 5102, 14500]],
     "width": 50, "height": 50, "color": "#1d3f8c",
     "transparency": 0, "highlighter": false, "rect": false}

| Field | Meaning |
|---|---|
| `id` | 20 random hexadecimal digits. Left out for ink from OneNote, which has no lasting ids |
| `pts` | points as `[x, y, pressure]`. x and y are in 0.01 mm from the top left of the page; pressure is 0 to 32767 |
| `width`, `height` | size of the tip in 0.01 mm |
| `color` | `#rrggbb`, as chosen. Dark mode changes it on screen only |
| `transparency` | 0 opaque to 256 invisible; highlighters made here have 128 |
| `highlighter` | drawn see-through, without the effect of pressure |
| `rect` | rectangular tip |

One hundredth of a millimetre is 96 / 2540 of a pixel. A pen line is drawn between 35% and 100% of its width, depending on the
pressure. The order of strokes is the order of drawing. Tilt and time are not stored.

## Pens

The toolbox and the ink are separate. A stroke has its own copy of colour and width, so changing or removing a pen never
changes what was written.

`~/.config/opennote/pens` has one pen on each line, in the order of the toolbox:

    pen #1d3f8c 50
    highlighter #f2c832 420

That is the kind, the colour, and the width in 0.01 mm from 1 to 5000. At most 16 pens are read, and lines that make no sense are
skipped. If none is left, the six default pens return: four pens of 0.5 mm and two highlighters of 4.2 mm. Pens are not
synced; copy this file to have the same ones elsewhere.
