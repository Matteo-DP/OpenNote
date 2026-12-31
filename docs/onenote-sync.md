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

1. Download the page as it is now.
2. Compare three versions: `base` (what Microsoft had), `local` (ours) and the fresh one. Plan the fewest replacements and insertions.
3. Store the page as `pushed` and the fresh copy as `sent_over`, then send a `PATCH`.
4. Read the page until it differs from `sent_over`. Then it becomes the new `base`. Edits made meanwhile are carried over.

If a paragraph changed on both sides, both versions stay. Blocks that OpenNote does not understand are never sent back.
Paragraphs cannot be deleted through this interface, only emptied.

### Replacement: handwriting, moving or adding boxes

The service takes ink only with a new page, so the page is written again:

1. Go on only if OpenNote wrote the page itself (`owned`). Other pages have to be copied by the user.
2. Wait for a pause in editing: 45 seconds for each request the page needs, up to 10 minutes.
3. Read the page's date. If someone else changed it, leave that page alone and send ours as a second one, "… (OpenNote)".
4. Create the new page with its text, ink, files, and as many pictures as fit. The others get a placeholder.
5. Read back its date and then its content, and replace placeholders until none is left.
6. Check that every stroke, word and attachment is there. If not, keep both pages and try again later.
7. Read the date of the old page again. Delete it if it is still the same; otherwise keep both.

The new page has a new id, so links to the old one stop working, and its history in OneNote is gone.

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
