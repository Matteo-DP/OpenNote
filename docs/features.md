# Features of OneNote for the web, and where OpenNote stands

The list the interface work goes through, area by area. Sources: Microsoft's help pages for the web version (shortcuts,
tables, pictures, tags, search, differences from the desktop version), and general knowledge of the current web app for
the parts those pages do not describe, mainly the Draw and View tabs. The second kind is marked °.

| Mark | Meaning |
|---|---|
| ✅ | Works, with tests |
| 🔲 | To do |
| 🏠 | Works on this computer only: the service has no way to store it |
| ⛔ | Not possible for other apps, or deliberately left out; the reason is given |

"New version" means the page is written again and checked before the old one goes (see `architecture.md`). It works for
pages made in OpenNote; for pages made in OneNote, OpenNote offers a copy first.

This list is about notebooks in OneNote. In notebooks of OpenNote's own, nothing needs a new version, and what is marked
"own ✅" works too.

## 1. Window

| # | Feature | State | Notes |
|---|---|---|---|
| 1.1 | Dark mode for tools, lists and page° | ✅ | Colours adapt on screen only; what is stored stays the same |
| 1.2 | Tabs: File, Home, Insert, Draw, View | ✅ | In the title bar, to save a row |
| 1.3 | Single-line toolbar° | ✅ | |
| 1.4 | Hide the toolbar° | ✅ | Click the open tab, or Ctrl+F1 |
| 1.5 | Outline icons in one style° | ✅ | Drawn for OpenNote |
| 1.6 | Full page | ✅ | F11 |
| 1.7 | Status without a bar | ✅ | A note in the corner that goes away |
| 1.8 | Keyboard shortcut overview | ✅ | F1, together with the command search |
| 1.9 | Autosave, undo, redo | ✅ | |
| 1.10 | "Tell me" command search° | ✅ | F1 or Alt+Q |
| 1.11 | Sizes, hidden tools, bars that hide by themselves | ✅ | File › Customise; not in OneNote |
| 1.12 | Colour schemes | ✅ | Nine given, and your own; always dark |

## 2. Navigation

| # | Feature | State | Notes |
|---|---|---|---|
| 2.1 | Notebooks, section groups, sections, pages, subpages | ✅ | |
| 2.2 | Show or hide the lists | ✅ | Also slides out at the left edge |
| 2.3 | New page | ✅ | |
| 2.4 | New section, section group, notebook | ✅ | Needs a connection |
| 2.5 | Rename a page | ✅ | By its title |
| 2.6 | Rename, delete or move a section or notebook | own ✅ | The service has no such call |
| 2.7 | Delete a page | ✅ | |
| 2.8 | Menus on pages and sections (right click) | ✅ | |
| 2.9 | Copy or move a page to another section | ✅ | Moving works for pages made in OpenNote; pages from OneNote can be copied |
| 2.10 | Copy a link to a page | ✅ | The address that OneNote gives a page. Such links open here too |
| 2.11 | Open the page in OneNote or the browser | ✅ | In the browser |
| 2.12 | Sort pages by name or date° | 🏠 ✅ | Subpages stay with their page |
| 2.13 | Reorder pages, make a subpage | own ✅ | The service only reports order and level |
| 2.14 | Section colours | 🏠 ✅ | Choose your own; OneNote's are not shared |
| 2.15 | Recent pages° | 🏠 ✅ | Ctrl+Shift+E |
| 2.16 | Search in all notes, this notebook, this section, this page | ✅ | Choose with the arrow beside the search box |
| 2.17 | Exact phrases in search | ✅ | In quotes: "ridge hut" |
| 2.18 | Mark what was found on the page | ✅ | |
| 2.19 | Next and previous page by keyboard | ✅ | Ctrl+Page Up and Page Down |
| 2.20 | Password-protected sections | ⛔ | The service does not hand them out |
| 2.21 | Deleted notes° | 🏠 ✅ | Pages deleted here, or not sent before signing out, can be brought back for 60 days, pictures included |
| 2.22 | Page versions | 🏠 ✅ | States seen on this computer, at most one every ten minutes, 30 for each page. In OneNote the first page replaced on a day stays for 30 days, with its own versions |
| 2.23 | Reopen where you left off | 🏠 ✅ | |

## 3. Home: text

| # | Feature | State | Notes |
|---|---|---|---|
| 3.1 | Bold, italic, underline, strikethrough | ✅ | |
| 3.2 | Subscript, superscript | ✅ | |
| 3.3 | Font and size | ✅ | |
| 3.4 | Text colour, highlight | ✅ | |
| 3.5 | Clear formatting | ✅ | |
| 3.6 | Styles: headings 1–6, title, quote, citation, code | ✅ | |
| 3.7 | Bulleted and numbered lists | ✅ | |
| 3.8 | Indent, outdent | ✅ | In lists; the service has no indentation for other text |
| 3.9 | Align left, centre, right | ✅ | |
| 3.10 | Cut, copy, paste, paste as plain text | ✅ | Text, lists, tables and pictures |
| 3.11 | Format painter° | ✅ | |
| 3.12 | Tags, with Ctrl+1 to Ctrl+9, and removing them | ✅ | |
| 3.13 | Find tags | ✅ | Tags › Find tagged notes, or search for `tag:question` |
| 3.14 | Spelling check | ✅ | View › Spelling. With hunspell, on this computer; needs a dictionary such as hunspell-en_us |
| 3.15 | Find and replace on the page | ✅ | |
| 3.16 | Word count | ✅ | |
| 3.17 | Move a paragraph up or down | ✅ | Alt+Shift+Up and Down |
| 3.18 | Select paragraph, outline, page with Ctrl+A | ✅ | |
| 3.19 | Right-to-left text | ✅ | Follows the text |
| 3.20 | Dictation, transcription | ⛔ | Microsoft's cloud speech service |
| 3.21 | Copilot | ⛔ | Microsoft's service; not open to other apps |

## 4. The page

| # | Feature | State | Notes |
|---|---|---|---|
| 4.1 | Click anywhere and type | ✅ | New version |
| 4.2 | Move and resize text boxes | ✅ | New version; drag the bar above or the right edge |
| 4.3 | Delete a text box | ✅ | New version; an emptied box goes away |
| 4.4 | Page date under the title | ✅ | Hidden for pages whose date is not known yet |
| 4.5 | Page grows as needed | ✅ | |
| 4.6 | Several authors at once | ✅ | Changes are merged by paragraph |

## 5. Insert

| # | Feature | State | Notes |
|---|---|---|---|
| 5.1 | Table | ✅ | |
| 5.2 | Edit tables: cells, rows, columns, shading, borders, Tab key | ✅ | Tables with merged cells, lists or pictures inside are shown only |
| 5.3 | Picture from a file, by paste or by dropping | ✅ | A dropped PDF is imported to write on. Large pictures are made small enough to send |
| 5.4 | Resize, crop, rotate, describe or save a picture | ✅ | Pull the corner, or right-click |
| 5.5 | Attach a file; save an attachment | ✅ | Up to about 4 MB, the limit for other apps |
| 5.6 | PDF as pictures to write on | ✅ | One page, however long; shown one slide at a time, which OneNote does not do |
| 5.7 | Links: insert, edit, remove, open | ✅ | Ctrl+K |
| 5.8 | Link to another page | ✅ | Type the title of the page as the address, or copy the link to a page |
| 5.9 | Date and time | ✅ | Alt+Shift+D, T and F |
| 5.10 | Symbols and emoji | ✅ | |
| 5.11 | Audio recording | ✅ | As an attachment that plays in place. Needs ffmpeg |
| 5.12 | Online video | ✅ | Plays in the browser |
| 5.13 | Equations | ⛔ | The service leaves them out of what it hands over and has no way to send them |
| 5.14 | Forms, meeting details, Loop, stickers | ⛔ | Other Microsoft services |

## 6. Draw

| # | Feature | State | Notes |
|---|---|---|---|
| 6.1 | Pens and highlighters with colour and thickness | ✅ | |
| 6.2 | Add, change and remove pens | ✅ | |
| 6.3 | Eraser: whole strokes | ✅ | The other end of a pen erases too |
| 6.4 | Eraser: parts of strokes, with sizes° | ✅ | |
| 6.5 | Lasso: select, move, delete° | ✅ | A tap selects one stroke |
| 6.6 | Copy, paste, recolour, resize selected ink° | ✅ | Copies arrive in other programs as a picture |
| 6.7 | Shapes: line, arrow, rectangle, ellipse, triangle, axes° | ✅ | Also a diamond, a double arrow and three axes. Drawn with the pen in hand |
| 6.8 | Ink to shape° | ✅ | While drawing (wand), or for a selection |
| 6.9 | Ruler or straight lines° | ✅ | Level, upright and diagonal lines snap |
| 6.10 | Insert or remove space° | ✅ | Text and pictures move along |
| 6.11 | Draw with mouse or touch | ✅ | |
| 6.12 | Pen pressure | ✅ | |
| 6.13 | Ink to text, ink to maths° | ⛔ | Needs a recogniser; none good enough runs offline on Linux |
| 6.14 | Ink replay° | ✅ | In the order the strokes are stored |

## 7. View

| # | Feature | State | Notes |
|---|---|---|---|
| 7.1 | Zoom, fit to width | ✅ | |
| 7.2 | Page colour° | 🏠 ✅ | Kept on this computer; OneNote does not share it |
| 7.3 | Rule lines and grid° | 🏠 ✅ | Three line and three grid sizes, per page or for all pages. Kept on this computer |
| 7.4 | Immersive reader° | ✅ | Text size, spacing, one line at a time, three papers. Typed text only |
| 7.5 | Show authors | ⛔ | The service does not report who wrote what |
| 7.6 | Switch the page between dark and light° | ✅ | |

## 8. File

| # | Feature | State | Notes |
|---|---|---|---|
| 8.1 | Print, export as PDF | ✅ | Text and ink stay sharp; sheets are cut between lines |
| 8.2 | Export as HTML or text | ✅ | The web page is one file, with pictures and handwriting |
| 8.3 | Page templates | 🏠 ✅ | Five given, and your own |
| 8.4 | Share a notebook | ⛔ | Needs rights to all your files; open it in the browser instead (2.11) |
| 8.5 | Sync now | ✅ | |
| 8.6 | Settings: default font | 🏠 ✅ | Font and size for new pages; lines for all pages are 7.3 |
| 8.7 | Import notebooks from files | ✅ | `.onepkg`, `.onetoc2` and `.one` |
| 8.8 | Notebooks of your own, synced through your own server | ✅ | Not in OneNote. See `server.md` |
| 8.9 | Copy a notebook or section from OneNote to OpenNote | ✅ | The original stays as it is |
| 8.10 | App for iPad | 🔲 | Needs a plan of its own; `sync.md` describes what it has to speak |
| 8.11 | See whether a notebook is in OpenNote or OneNote | ✅ | A sign beside its name and in results from all notes: OneNote, only on this computer, or none when synced |
| 8.12 | Daily backups, and restoring one | 🏠 ✅ | Kept on this computer or in a folder you choose |
