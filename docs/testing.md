# Testing

    scripts/check.sh      formatting, lints and every test; run it before each commit

| Subject | Where |
|---|---|
| HTML, InkML, merging, store, search, sign-in, token files, request budget | unit tests in `crates/core/src` |
| Sync end to end: edits, conflicts, handwriting, pictures, failures, paging, sign-out, threads | `crates/core/tests/sync.rs`, against an imitation of the service (`crates/testkit`) |
| Replaced pages: kept, renamed, copied, deleted after 30 days, and every way that can be cut off | `crates/core/tests/kept.rs` |
| The diagrams in `docs/flows` | `crates/core/tests/flows.rs` |
| What OpenNote relies on at Microsoft | `crates/core/tests/contract.rs` on the imitation, `live.rs` on the real service |
| Records, places in a list, conflicts, own notebooks in the store | unit tests in `crates/core/src` |
| Backups: thinning, damage, writing meanwhile, restoring after being cut off | unit tests in `crates/core/src/backup.rs` |
| Own notebooks and OneNote stay apart; copying between them | `crates/core/tests/sync.rs` |
| Several devices with the real server: random edits, lost replies, tokens, files, backup, delay | `crates/server/tests/devices.rs` |
| Editor, handwriting layer, window | `opennote --self-test`, run headless by `crates/app/tests/ui.rs` |
| Speed | `cargo run --release -p opennote-core --example bench`, and `opennote --bulk 5000 --timing` |

To see a change, run actions on the sample notebook and look at the result:

    opennote --demo --tab Insert --do insert-table::3x4 --do table::row-below --screenshot out.png

Two actions exist only for this: `sample-pdf::30` imports a PDF of 30 pages, and with `--timing`, `measure-slides`
fills a slide with 6000 strokes and prints how long turning and saving take.

`import-notebook-file::PATH` imports a OneNote file. `crates/core/tests/files/sample.one` has a bit of everything.

The PDF tests need `poppler`. The interface tests use GTK's Broadway backend, so `gtk4-broadwayd` must be installed (it is part of GTK 4).
Tests never use the network, the system keyring or your notes. The one exception is `live.rs`, which runs only when asked.

## The testkit

`crates/testkit` is what tests share, and never part of a program. A test needs few lines of its own:

| To have | Use |
|---|---|
| A folder that goes away, strokes, lines, an edit as the editor makes it | `fixture` |
| A store that syncs with an imitation of OneNote | `onenote::rig(name, BODY)`; `r.w` is the worker, `r.srv` the imitation |
| Something that goes wrong there, once or until `r.mend()` | `r.fault(On::Update, Fault::Status(500))`, `r.fault_once(…)` |
| A behaviour of OneNote that OpenNote relies on | a function in `contract.rs`, and a line in `CHECKS` |

The imitation is in `onenote/`: `state.rs` is what it remembers, `routes.rs` what it answers, `http.rs` the web server.
A new kind of trouble is a value in `faults.rs` and the route that it changes.
What it does was seen on the real service. Do not make it do what you only expect.

## Diagrams of what happened

A test that fails prints the path of a sequence diagram in `target/test-diagrams`, in a folder for each test program, such as `live`: every request, what was answered, what
the sync waited for, and what the test did as another app. `OPENNOTE_DIAGRAMS=all` writes one for every test, also for
those that pass:

    OPENNOTE_DIAGRAMS=all cargo test -p opennote-core --test sync a_page_moves

Tests that use `Rig`, the devices of `devices.rs` or a contract check need no code for it. The drawing is
[Mermaid](https://mermaid.js.org) in Markdown, which GitHub and most editors show. The `.json` next to it has all steps with
their full addresses. Neither has tokens, headers or text from notes.

The parts know nothing of each other but the data between them:

| Part | Does |
|---|---|
| `core/src/observe.rs` | tells observers about requests and notes, after taking out ids and secrets; the log is one observer |
| `testkit/src/trace.rs` | an observer that collects them as a `Trace`, and writes it when a test ends |
| `testkit/src/tidy.rs` | gives ids names such as `page 1`, and makes one loop of what repeats |
| `testkit/src/diagram.rs` | draws a `Trace`; another format is one more `Renderer` |

Something else that makes requests needs `observers.add(recorder.between("Its name", "Whom it asks"))`.

### Diagrams in the documentation

`docs/flows` has diagrams of the most important flows. They are made by tests (`crates/core/tests/flows.rs`, and the last one
of `devices.rs`), which fail when the code does something else than the file shows. If the change is meant, renew the files
and look at the difference:

    UPDATE_EXPECT=1 cargo test -p opennote-core --test flows
    UPDATE_EXPECT=1 cargo test -p opennote-server --test devices two_devices

For another one, write a test that ends with `compare(&recorder, "name", title, text)`, run it with
`UPDATE_EXPECT=1`, and link to the file. Times are left out, and polling is one loop, so the files stay the same on every
computer.

## Tests on Microsoft's service

The checks in `crates/testkit/src/contract.rs` run on the imitation with every `scripts/check.sh`, and on the real
service every Monday (`.github/workflows/live.yml`). If one fails on the service only, the imitation is wrong: teach it
the same behaviour, then fix the code, and correct `service.md`.

They need a Microsoft account made for this, not your own. To set it up:

1. Make a folder, such as `~/opennote-live` (not named `opennote`), with a file `client_id` that holds the id of the
   registered app. An app for one organisation also needs a file `tenant`.
2. Sign in with the test account. The sign-in is stored in the file `token` in that folder, not in the keyring:

       OPENNOTE_LIVE_DIR=~/opennote-live cargo run -p opennote-core --example live_sign_in

3. Run the checks here. They take some minutes and stay under the hourly request limit:

       OPENNOTE_LIVE_DIR=~/opennote-live cargo test -p opennote-core --test live -- --ignored

   If one fails, look closer with `OPENNOTE_LOG`, which goes to the error output and also works for the application itself:

   | `OPENNOTE_LOG` | Shows |
   |---|---|
   | `error` | requests that failed, with the code and reason from Microsoft, and pauses |
   | `info` | also each page that is made, what it still waits for, and how it differs from what was sent |
   | `debug` | also every request: method, address, status, time and size |

   It never shows tokens or text from notes, and ids are replaced by short names such as `<3fa2>`. Part of a name
   runs only the checks that have it, and `--list` shows all names:

       OPENNOTE_LOG=debug OPENNOTE_LIVE_DIR=~/opennote-live \
           cargo test -p opennote-core --test live -- --ignored "text and titles"

4. For the weekly run, open the repository on GitHub, then **Settings › Secrets and variables › Actions**, and add
   `LIVE_CLIENT_ID` and `LIVE_TOKEN` with the contents of `client_id` and `token`. Start it once by hand under **Actions**.

They make the notebook `OpenNote live tests`, which stays, because it cannot be deleted through the interface. Pages in its
sections are deleted before and after each run; nothing else in the account is changed.

- `SIGN IN AGAIN` means that the sign-in expired. Microsoft documents 90 days; repeat steps 2 and 4.
- GitHub stops scheduled runs of a public repository after 60 days without activity. Start them again under **Actions**.

## Not covered automatically

- A physical pen: tests call the layer that the pen events feed into.
- OneNote's own version history, which the service does not show to other apps. The tests check what it depends on: the page
  stays the same page (id and date of creation), and only its title changes. Look at the history itself by hand, after a
  change to `Worker::retire` or `name_one`:
  1. In OpenNote, make a page and write on it. Wait until it is sent.
  2. Change its text twice, some minutes apart, and let each change be sent.
  3. Write on it again and wait until that is sent.
  4. In OneNote, open the page named "… (replaced …)" and its page versions. The earlier texts must be there.

  Changing a title was checked in this way on 2026-12-31.
- Anything that depends on several frames, such as text boxes growing with a table when a page opens. The headless
  display draws one. Take a screenshot as above.
- File and message dialogs. The actions behind them are tested where they can lose data.
