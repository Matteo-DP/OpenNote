# Sync with OneNote

OneNote notebooks sync through Microsoft Graph. The code is in `sync.rs`, `graph.rs`, `merge.rs` and `html.rs` of `crates/core`. What the
service was seen to do is in [service.md](service.md); what is stored is in [storage.md](storage.md).

The interface never talks to Microsoft. It reads and writes the local store, and background threads do the rest.

| Thread | Work |
|---|---|
| `sync-user` | opens pages, sends edits |
| `sync-back` | looks for changes every 60 seconds |
| `fetch-0` to `fetch-2` | pictures and files, those in view first |
| `copy` | copies notebooks from OneNote to OpenNote |

## Sign-in

Authorization code with PKCE, through your browser and a redirect to `http://localhost`. The scope is `Notes.ReadWrite offline_access`.
Only the refresh token is stored. The access token stays in memory and is sent to Microsoft Graph only.

## Request budget

Microsoft allows 120 requests a minute and 400 an hour. OpenNote stops at 100 and 380, and background work at 240 an hour, so
that opening a page nearly always finds room. The count starts at zero with each start of the app. After an answer 429 or 503,
all requests pause: as long as the service asks, or else 15 seconds, doubling up to 8 minutes.

## Receiving

Each round of `sync-back`:

1. reads the tree of notebooks, section groups and sections;
2. lists the pages of each section whose date changed, or that was not listed for 30 minutes;
3. downloads pages whose date differs from the copy here, newest first.

A page is read from `/beta/…/content?includeIDs=true&includeinkML=true`, which returns HTML and InkML. A page with unsent edits is not
overwritten. If the visible content changed, the earlier state is kept as a version.

## Sending

An edit is stored within about 400 ms. Every 20 seconds at most, `sync-user` sends what is waiting. There are two ways.

### Update: text, tables, pictures between paragraphs

As a diagram: [a text edit](flows/text-edit.md), and [a conflict](flows/conflict.md).

1. Download the page as it is now.
2. Compare three versions: `base` (what Microsoft had), `local` (ours) and the fresh one. Plan the fewest replacements and insertions.
3. Store the page as `pushed` and the fresh copy as `sent_over`, then send a `PATCH`.
4. Read the page until it differs from `sent_over`. Then it becomes the new `base`. Edits made meanwhile are carried over.

If a paragraph changed on both sides, both versions stay. Blocks that OpenNote does not understand are never sent back.
Paragraphs cannot be deleted through this interface, only emptied.

### Replacement: handwriting, moving or adding boxes

As a diagram: [handwriting](flows/handwriting.md).

The service takes ink only with a new page, so the page is written again:

1. Go on only if OpenNote wrote the page itself (`owned`). Other pages have to be copied by the user.
2. Wait for a pause in editing: 45 seconds for each request the page needs, up to 10 minutes.
3. Read the page again. If someone else changed it (see below), leave that page alone and send ours as a second one, "… (OpenNote)".
4. Create the new page with its text, ink, files, and as many pictures as fit. The others get a placeholder.
5. Read back its date and then its content, and replace placeholders until none is left.
6. Check that every stroke, word and attachment is there. If not, keep both pages and try again later.
7. Read the old page again. If anyone changed it, keep both as ordinary pages. Otherwise the old one is
   *replaced*: the first of a day is kept (see below), and later ones are deleted.

The new page has a new id and starts without a history in OneNote. Links lead to the old page.

### Whether someone else changed a page

The date of a page cannot tell. The service was seen to leave `lastModifiedDateTime` as it was when a page changed, see
[service.md](service.md). So before a page is replaced or deleted, `Worker::look` reads its content and compares that with
what Microsoft had last (`seen`, or else `base`): title, text with its formatting, boxes, handwriting, and the number of
pictures and files. Anything that differs, or that cannot be compared, means that the page stays. So does a new date, because
some handwriting made in OneNote's own apps is not shown to other apps.

Two things can therefore be missed if the date does not change: such hidden handwriting, and a picture that took the place of
another of the same size.

For the same reason a page is read again when you open it, unless that was done in the last two minutes. Changes to pages
that are not opened are only noticed by their date.

### Replaced pages

As a diagram: [after 30 days](flows/expiry.md), and [a section of their own](flows/replaced-section.md).

OneNote's version history belongs to a page, so it lasts as long as the page does. The table `kept` therefore remembers one
replaced page for each page and day. OpenNote's own versions cover the states in between.

1. In one transaction, note the page in `kept` and clear `supersedes`. From here on nothing waits to delete it.
2. Change only its title, to "Lecture (replaced 2026-12-31)".
3. Read its date, then its content. If the title is ours and all else is as it was, save both. If anything else changed,
   someone uses the page: it becomes an ordinary one. The same happens if the title does not arrive within a day.
4. After 30 days, read both again. Delete the page only if they are still the same. Otherwise it becomes an ordinary page
   and is never deleted by itself. A title alone never leads to a deletion.

A crash at any point leaves a page too many, never one too few.

With **Copy to a section named Replaced**, OpenNote makes that section once in each notebook and writes a copy there, which
takes over `supersedes`. The original is deleted once the copy is verified, as in step 6 above. The copy has no history. If
the section cannot be made, or the page has content that OpenNote cannot copy, the page stays in its place.

- Other apps, and OpenNote on another computer, show replaced pages as ordinary ones.
- Signing out forgets which pages were replaced. Those still there stay until you delete them.
- Each page kept takes about 7 requests more; a copy takes more, above all with pictures.

Moving a page to another section works in the same way.

For sending, strokes lose points that lie within 0.02 mm and 2% of pressure of a straight line. Checking allows for rounding: a
stroke counts as arrived if its colour matches, its ends are within 0.3 mm and its bounds within 0.4 mm.

A request holds at most 3.6 MB, below Microsoft's 4 MB, and at most 25 added pictures. A page is cut into several only if its
text, ink and files do not fit in one request, or if it has more than 150 pictures.

## When something fails

| Problem | What happens |
|---|---|
| No connection | Edits wait here and are sent later |
| Update sent, answer lost | The page is read to see whether it arrived; if not after 60 seconds, it is sent again |
| Interrupted while creating a page | It is created again. OneNote may then have it twice |
| New version incomplete | Checked for 5 minutes, then hourly. The old page stays |
| Request refused | Tried again after 5 minutes, or an hour if it was too large. The reason is shown |
| Sign-in expired | Edits wait until you sign in again |

## Signing out

Pages with unsent edits are kept first, with their pictures, under Deleted pages for 60 days. Pictures that are not on this
computer are downloaded, for a minute at most. If a page cannot be kept, signing out stops and nothing is removed. After
signing in again, such a page can be restored to its section. It is then a new page, beside the one that OneNote has.

Then the token, the picture cache, all OneNote pages here with their versions, and all page templates are removed.
Notebooks in OpenNote stay.
