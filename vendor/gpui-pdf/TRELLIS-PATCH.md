# Vendored gpui-pdf 0.8.3

Copied from crates.io (MIT, see LICENSE) and wired in through `[patch.crates-io]`
in the workspace `Cargo.toml`. Search for "Trellis patch" in `src/` to find every
change.

## PDFium instead of hayro

Upstream renders with the pure-Rust `hayro`. This copy reads and renders
documents with Google's PDFium through `pdfium-render` (`src/engine.rs`):
parsing and passwords, page sizes, rasterizing, the outline, link annotations
and the text layer behind search and selection. The viewer itself (scrolling,
zoom, search bar, outline panel, selection) is unchanged.

- `hayro` and `kurbo` are no longer dependencies; `src/outline.rs` and the
  extraction half of `src/text.rs` were rewritten on the engine.
- PDFium is loaded at runtime. `set_pdfium_search_paths` adds directories to
  look in before the executable's own folder and `../Frameworks`.
- PDFium is not thread-safe, so every engine call holds one process-wide lock.
- The `forms` feature (lopdf appearance fixes written for hayro) is left as is
  but unused by Trellis; its hayro-only rendering test was removed.

## Extra API

- `PdfView::page_count()` and `PdfView::current_page()`, for reading progress.
- `impl Focusable for PdfView`, so a newly shown tab takes keyboard focus.
