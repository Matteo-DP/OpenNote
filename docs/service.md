# What the service does

How we know: **doc** is Microsoft's documentation, **live** was observed on a personal account on 2026-12-26 unless another
day is given.

| Behaviour | Source |
|---|---|
| 120 requests a minute, 400 an hour, 5 at once, per user and app; 429 has no `Retry-After` | doc |
| Paragraphs, headings, lists and tables can be replaced; nothing can be deleted | doc |
| Text keeps font, size, colour, background, bold, italic, underline, strike, sub- and superscript, and alignment | doc |
| Colours can come back as names (`red`), and properties in another order | doc |
| Indentation of text outside lists is not in the documentation, so OpenNote does not offer it | doc |
| 38 kinds of note tags; custom ones are not supported; `definition` comes back as `remember-for-later` | doc |
| Generated ids may change after an update | doc |
| `$expand` works two levels deep; three gives error 400 | live |
| Page content with `includeinkML=true` on `/beta` returns HTML and InkML as a multipart response | live |
| Creating a page with a `presentation-onenote-inkml` part works on `/beta` | live |
| Strokes come back with the same coordinates, also beyond 32767 units (33 cm) | live |
| Adding InkML to an update of an existing page is accepted and **ignored** | live |
| A request may be at most 4 MB (error 413), and a page can hold 150 pictures | doc |
| A request that makes a page may have 6 parts, page and ink included | doc |
| What is placed directly on the page cannot be replaced; paragraphs in a box can, also by a picture | doc; not yet tried live |
| Downloading one picture takes about a second, also a small one | live, 2026-12-27 |
| Pictures in one update: at least 25 | assumed; the code goes down to 5 if fewer arrive |
| Pictures and files on a page are only reachable through that version of the page | assumed; the code copies them every time |
| `lastModifiedDateTime` of a page can stay equal to its date of creation when the page changes, here for over five minutes after an update through the interface | live, 2027-01-02; [reported](https://learn.microsoft.com/en-us/answers/questions/5908957/onenote-graph-api-lastmodifieddatetime-returned-id) in June 2026, also for changes in OneNote's own apps |
| A page made with a `created` date gets that as its `lastModifiedDateTime` too | live, 2027-01-02 |
| The web address of a page changes with its title | live, 2027-01-02 |
| An update that adds something beside a block and replaces that block too gives error 500 (19999) and changes nothing. Each alone works, also together with a new title | live, 2027-01-02 |
| A block can be replaced by several, which is what OpenNote does instead | assumed; checked by the live tests |
| The title in an update is plain text; `&amp;` does not become `&` | the second part live, 2027-01-02; the first assumed |
| Older versions of a page are still there after its title was changed through the interface | live, 2026-12-31, by hand in OneNote |
| Older versions cannot be read or listed through the interface | doc |
| Pages deleted through the interface do not go to the recycle bin | reported by others; not tried |
| Ink from some versions of the Windows app is not returned | doc |

InkML coordinates are in himetric (0.01 mm) from the top left of the page: 96 / 2540 pixels each.

`crates/core/tests/live.rs` checks what OpenNote relies on every week, see [testing.md](testing.md).
To look closer, run `opennote --ink-check` or `opennote --pdf-check` (each creates one test page) or
`cargo run -p opennote-core --example diagnose` (read only; prints counts, never content).

Sources: [update a page](https://learn.microsoft.com/graph/onenote-update-page),
[limits](https://learn.microsoft.com/graph/throttling-limits),
[ink announcement](https://devblogs.microsoft.com/microsoft365dev/onenote-ink-beta-apis/).
