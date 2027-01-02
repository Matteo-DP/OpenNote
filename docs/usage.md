# Using OpenNote

## Notebooks in OpenNote

When you make a notebook, choose where it lives: in OneNote, or in OpenNote. Beside its name above the sections, a
notebook in OneNote has the logo of OneNote. One in OpenNote has a laptop while it is on this computer only, and
nothing once it is synced with your server. Rest the pointer on it for an explanation. Results of a search in all
notes have the same signs, and the list of notebooks has a group for each. A notebook in OpenNote needs no Microsoft
account, and Microsoft's limits do not apply to it:

- Each pen stroke and paragraph is saved and sent by itself, at once. There is no waiting for a new version of the page.
- Any page can be written on, whatever its size, and there is no limit on requests.
- Notebooks and sections can be renamed, moved and deleted; pages can be reordered and made subpages.

To have these notebooks on several devices, run [your own server](server.md) and choose **Connect OpenNote server…** in the
menu. Without one they work on this computer, and have a laptop beside their name: the only other copy is
in [your backups](#backups). OneNote's own apps cannot show them.

**Copy to OpenNote**, when you right-click a notebook or section of OneNote, makes a copy that you can write on. The original is
not touched, and later changes to either do not reach the other. Pages that are not on this computer yet come through
Microsoft's request limit, so a large notebook can take hours; it goes on after a restart. At the end OpenNote tells how much
it copied and what was missing. **Import notebook into OpenNote…** reads an exported file instead, without that limit.

There is no app for iPad yet.

## Replaced pages in OneNote

Handwriting can only be sent to OneNote with a new page. The page before it is not lost: the first one replaced on a day stays
in OneNote for 30 days, named like "Lecture (replaced 2026-12-31)", with all versions OneNote has of it. To see those, open
that page in OneNote and look at its page versions.

OpenNote hides these pages. **File › OneNote pages…** has two settings:

- **Show replaced pages** lists them in grey below the others. They can be read, and **Restore** makes a new page of one.
- **Replaced pages** can go to a section named "Replaced" instead of staying where they are. That keeps your sections tidy in
  OneNote's own apps, but the copy there most likely has no older versions.

Deleting a page does not delete its replaced versions; show them and delete them too if they must go at once. A replaced page
that anyone changes stays for good. After signing out of Microsoft, OpenNote no longer knows which pages were
replaced, so delete those that are left yourself.

## Backups

OpenNote makes a backup every day that it runs, a few seconds after it starts or when the last is a day old. It holds all notes
on this computer, those from OneNote included, their versions, deleted pages, attached files, pens and settings. It never
holds a sign-in. Pictures that were only downloaded from OneNote are left out; your account has them. The last backup of each of
7 days and of 4 weeks is kept, and all of the last two days.

They are in `~/.local/share/opennote-backups`. **File › Backups…** makes one at once, turns them off, or chooses another
folder. Do choose one on another disk if you can: a backup does not survive the disk it is on. The notes in it are not
encrypted.

**Restore…** in the same window puts all notes back to how they were. How they are now goes in a backup first. OpenNote
closes when it is ready; start it again to see the result.

- OneNote pages catch up with your account. Changes that waited to be sent at the time of the backup go to **Deleted
  pages**, because they may have been sent since. Restore them there if they are missing.
- Notebooks on your own server catch up with the server, so what was deleted on it is deleted here again. To get such a
  page back, look in **Deleted pages** first. Otherwise disconnect the server before you restore, and copy what you need.
- After signing out of Microsoft, earlier backups still contain notes from OneNote. Delete the folder if they must not
  stay on this computer.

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

Handwriting in OneNote notebooks has serious limits; read [the caveats](../README.md#the-onenote-backend) first.

## Slides and PDFs

A PDF, or a printout made in OneNote, opens one page at a time, fitted to the window. All drawing and typing tools
work on it. Move with the arrow keys, Page Up and Page Down, Space, the wheel or a touchpad, or type a page number in the
corner. The arrow keys work wherever the focus is, except while you type and in lists, where up and down move in the list.
On a slide that is zoomed in, up and down scroll first. Ctrl+Alt+G shows all pages, and Ctrl+F searches the whole document. **View › Slides** turns this off.
Elsewhere, such as in OneNote itself, it is a normal page with a printout and your writing on it.

**Import PDF…** (Ctrl+O) turns a PDF into one page you can write on, however long it is. Only the slides near the one you
see are kept in memory. Those of a PDF from another computer are downloaded as you go, a few ahead. The text of the slides can be searched. This needs the `poppler` tools. PDFs that
an earlier version cut into pages of 12 slides are still shown as one document; import them again to make them one page.

## Notebooks from files

**File › Import notebook…** reads the files of OneNote for Windows: a notebook exported as one file (`.onepkg`), the
`.onetoc2` file in the folder of a notebook, or a single section (`.one`). You can also drop them on the page. Text, tables,
pictures, files and handwriting with its pressure are kept, and so is the date of each page. An archive (`.zip`) must be
unpacked first.

When an account is connected, an import is sent to OneNote by itself, like everything you make here. OpenNote cannot delete
notebooks, so an import that was not meant has to be deleted in OneNote.

- Files over about 4 MB, and tags you made yourself, become a line of text.
- Subpages lose their indent once sent, because the service has no way to set it.
- Words that OneNote had laid out like text, instead of as a drawing, are placed approximately.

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
