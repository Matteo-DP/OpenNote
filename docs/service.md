# What the service does

How we know: **doc** is Microsoft's documentation, **live** was observed on a personal account on 2026-12-26.

| Behaviour | Source |
|---|---|
| 120 requests a minute, 400 an hour, 5 at once, per user and app; 429 has no `Retry-After` | doc |
| Paragraphs, headings, lists and tables can be replaced; nothing can be deleted | doc |
| Text keeps font, size, colour, background, bold, italic, underline, strike, sub- and superscript, and alignment | doc |
| Colours can come back as names (`red`), and properties in another order | doc |
| Indentation of text outside lists is not in the documentation, so Quire does not offer it | doc |
| 38 kinds of note tags; custom ones are not supported; `definition` comes back as `remember-for-later` | doc |
| Generated ids may change after an update | doc |
| `$expand` works two levels deep; three gives error 400 | live |
| Page content with `includeinkML=true` on `/beta` returns HTML and InkML as a multipart response | live |
| Creating a page with a `presentation-onenote-inkml` part works on `/beta` | live |
| Strokes come back with the same coordinates, also beyond 32767 units (33 cm) | live |
| Adding InkML to an update of an existing page is accepted and **ignored** | live |
| A request may be at most 4 MB (error 413), and a page can hold 150 pictures | doc |
| Pictures and files on a page are only reachable through that version of the page | assumed; the code copies them every time |
| Ink from some versions of the Windows app is not returned | doc |

InkML coordinates are in himetric (0.01 mm) from the top left of the page: 96 / 2540 pixels each.

To check again, run `quire --ink-check` (creates one test page) or
`cargo run -p quire-core --example diagnose` (read only; prints counts, never content).

Sources: [update a page](https://learn.microsoft.com/graph/onenote-update-page),
[limits](https://learn.microsoft.com/graph/throttling-limits),
[ink announcement](https://devblogs.microsoft.com/microsoft365dev/onenote-ink-beta-apis/).
