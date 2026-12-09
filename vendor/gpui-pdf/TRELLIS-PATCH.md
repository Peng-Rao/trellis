# Vendored gpui-pdf 0.8.3

Copied from crates.io (MIT, see LICENSE) and wired in through `[patch.crates-io]`
in the workspace `Cargo.toml`. The only change is two read-only getters on
`PdfView` that the reading-progress bar needs and upstream does not expose,
plus a `Focusable` impl so a newly shown tab takes keyboard focus:

- `PdfView::page_count()`
- `PdfView::current_page()`
- `impl Focusable for PdfView`

Search for "Trellis patch" in `src/lib.rs`. Drop this directory and the
`[patch.crates-io]` entry once upstream offers equivalent getters.
