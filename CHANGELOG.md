# Changelog

## Unreleased

- Adding a paragraph next to one that you changed reaches OneNote again. Microsoft refused the two together, over and over.
- Titles with `&`, `<` or `>` are sent as they are when you change them.
- A change that Microsoft refuses says so, and no longer holds up other pages.
- A OneNote page is read again before it is replaced or deleted. Microsoft's date of the last change can stay the same when a
  page changes, so a change from another device could be lost.
- Opening a OneNote page checks for changes, even if its date is the same.
- `OPENNOTE_LOG=error`, `info` or `debug` shows what the sync with OneNote and with our own server does, without tokens, ids or text from notes.
- A OneNote page that is replaced, as every change to handwriting does, is no longer lost with its version history. The first
  of each day stays in OneNote for 30 days. **File › OneNote pages…** shows these pages, in grey, or has them copied to a
  section named "Replaced".
- Backups by themselves, once a day, in `~/.local/share/opennote-backups` or a folder you choose, and restoring one. See
  **File › Backups…**
- Signing out no longer loses changes that were not sent: those pages are kept for 60 days under Deleted pages.
- Notebooks of your own, beside those in OneNote: no request limit, every stroke saved and sent at once, and sections
  and pages that can be renamed, reordered and deleted.
- `opennote-server`, to sync them between your devices through your own machine. Strokes from another device appear while
  you write.
- Files that no page uses any more are removed: here when OpenNote starts, on the server after 90 days.
- Security: an OpenNote server, or a device with a token for it, can no longer change or delete pages in OneNote.
- One damaged record, or one from a newer version, no longer stops the sync with an OpenNote server on all devices.
- OpenNote no longer hangs on a place in a list that no version of it makes, sent by a damaged server or device.
- Copy notebooks and sections from OneNote to OpenNote, or import exported files there. The originals stay.
- A sign beside a notebook's name and in search results: the logo of OneNote, or a laptop for what is on this computer
  only. Notebooks synced with your own server have none.
- A logo of its own, in the menu, the README and on the first screen.
- The boxes for font, size and style are no longer blank when no page is open.
- Browse, search and edit notebooks offline; edits are merged and sent in the background.
- Read handwriting, and write it with a pen or the mouse on pages made in OpenNote.
- Create, copy and delete pages; view pictures and tables; save attachments.
- All 29 note tags, several to a line, with Ctrl+1 to Ctrl+9. Search `tag:` for tagged lines in all notes.
- Search in all notes, one notebook, one section or the open page, with "exact phrases"; matches are marked on the page.
- Find and replace on a page (Ctrl+F, Ctrl+H). Searching all notes is now Ctrl+E only.
- Copy and paste keep formatting, lists and tables, also from other programs. Paste as plain text with Ctrl+Shift+V.
- Move paragraphs (Alt+Shift+Up/Down), select in steps (Ctrl+A), count words, and page through a section.
- Spelling check with hunspell and any installed dictionary; right-click a word for corrections.
- Draw: lasso with move, resize, recolour, copy and paste; shapes; rough shapes made neat; straight lines; an eraser that rubs out parts; insert space; replay.
- Insert: pictures and files (also by dropping), links, date and time, symbols and emoji, sound recordings, online video.
- Pictures can be resized, turned, cropped, described and saved.
- Right-click menus for pages and sections; move and copy pages; new sections, groups and notebooks; section colours; sorting.
- Versions of a page and deleted pages, kept on this computer and restorable.
- Recent pages, links to pages, and OpenNote opens where you left off.
- F1 lists and searches every command, with its shortcut.
- Lines, grids and colours for pages; the date under the title. Lines can be set for all pages at once, and a page can differ.
- File › Customise: sizes, hiding any tool, tab or list, and switches for animations and for bars that hide by themselves.
- Import notebooks and sections from OneNote files (`.onepkg`, `.onetoc2`, `.one`), with pen pressure.
- Colour schemes: nine given, and your own.
- Print, and export as PDF, web page or text.
- Page templates, a reader, and settings for new pages.
- Pages over about 4 MB are sent in steps. Only with more than 150 pictures or very much handwriting they become two.
- PDFs and printouts open one page at a time: fitted to the window, with page numbers, an overview, search in the whole
  document, and paging by arrow keys, wheel, touchpad or swipe. View › Slides turns it off.
- An imported PDF is one page, however long. Only slides near the one in view are downloaded and loaded.
- Pictures download side by side, the slide in view first, and no longer wait for a page that is being sent.
- Large pages stay quick while you write: saving happens aside, and only what is near the view is loaded.
- New look: dark, compact, with tabs in the title bar and OpenNote's own icons.
- Fonts, sizes, colours, highlighting, sub- and superscript, alignment, more styles, clear formatting, and a painter
  that copies a look. The toolbar shows the style at the cursor.
- Insert and edit tables: rows, columns, shading, borders; Tab moves through the cells.
- Click anywhere on a page to type there; move and resize text boxes. Undo covers this too.
- One undo history for text, formatting, layout and handwriting, in the order you made the changes.
- Pages with a handwritten title no longer show a row of “OBJ” boxes as their title.
- Black pens with coloured tips.
- Hidden lists slide out when the pointer rests at the left edge.
- One notebook at a time, with a switcher, coloured sections, and lists that can be hidden.
- Tabs for the tools (Home, Insert, Draw, View), and a toolbox with your own pens. Full page view.
- Zoom, and redo for text and handwriting. Strikethrough moved from Ctrl+minus to Ctrl+Shift+X.
- Import a PDF as searchable pages to write on.
- Copies and new versions of a page keep its pictures, files and tables.
- Sample notebook (`--demo`) that never touches a real account.
