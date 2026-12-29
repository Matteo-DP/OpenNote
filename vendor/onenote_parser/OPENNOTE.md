# Why this copy is here

This is `onenote_parser` 2.1.1 (<https://github.com/msiemens/onenote.rs>, MPL-2.0) with one addition, in
`src/onenote/ink.rs`: `InkStroke::pressure` and `InkStroke::raster_operation`. The published version reads both from
the file and then drops them, so handwriting would lose its pen pressure and highlighters would look like pens.

The programs, examples and settings for its own tests were left out. When a release offers both values, delete this
folder and the `[patch.crates-io]` section in the `Cargo.toml` of the workspace.
