# Testing

    scripts/check.sh      formatting, lints and every test; run it before each commit

| Subject | Where |
|---|---|
| HTML, InkML, merging, store, search, sign-in, token files, request budget | unit tests in `crates/core/src` |
| Sync end to end: edits, conflicts, handwriting, pictures, failures, paging, sign-out, threads | `crates/core/tests/sync.rs`, against an imitation of the service (`tests/common/mod.rs`) |
| Records, places in a list, conflicts, own notebooks in the store | unit tests in `crates/core/src` |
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
Tests never use the network, the system keyring or your notes.

## Not covered automatically

- A physical pen: tests call the layer that the pen events feed into.
- The real service. The imitation follows `service.md`; when the service surprises us, first teach the imitation
  the same behaviour, then fix the code.
- Anything that depends on several frames, such as text boxes growing with a table when a page opens. The headless
  display draws one. Take a screenshot as above.
- File and message dialogs. The actions behind them are tested where they can lose data.
