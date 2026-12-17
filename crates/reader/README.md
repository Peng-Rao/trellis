# trellis-reader

The PDF reader in Trellis's tabs. It began as
[gpui-pdf](https://github.com/packetThrower/gpui-pdf) 0.8.3 by packetThrower,
under the MIT licence (see `LICENSE`, which stays with the code), and has since
diverged far enough to live here as a Trellis crate. "Trellis patch" comments in
`src/` mark where it differs from that release; the sections below describe
each difference.

## GPUI through gpui-kit, on GPUI Fast

Upstream depends on `gpui-pre` 0.3.12 directly. This copy depends on GPUI
through `gpui-kit` 1.0 (`package = "gpui-kit"`, no default features, the
`gpui-fast` feature), the way the app does, so the viewer and the app share one
GPUI runtime: GPUI Fast 0.1.23. The viewer's code needed no changes.

Upstream's own CI configuration, its crates.io README and its `API.md` (which
described the hayro 0.9 engine and the removed forms feature) were dropped
when the copy moved here from `vendor/`.

## Documents read through trellis-pdfdoc

Upstream reads documents with `hayro` 0.9 directly. This copy goes through
Trellis's `trellis-pdfdoc` crate (hayro 0.10, shared with the rest of Trellis)
in `src/engine.rs`: parsing and passwords, page sizes, rasterizing, the outline,
link annotations and the text layer behind search and selection. The viewer
itself (scrolling, zoom, search bar, outline panel, selection) is unchanged.

- `src/outline.rs` and the extraction half of `src/text.rs` take their raw
  material from the engine.
- Compared with upstream: the PDF's own annotations are drawn, named
  destinations resolve, links and text line up on rotated pages, and word and
  line breaks are inferred where a PDF draws no spaces.
- A document is `Send + Sync` and needs no lock; the render tasks run side by
  side. A panic inside hayro fails that page or file instead of the app.
- Removed as unused by Trellis: the `forms` feature (fillable-form support,
  with its `lopdf` dependency and `src/forms.rs`) and the example programs.

## Selection menu

Finishing a text selection shows a menu where the mouse was released: the
host's highlight colors, "Add Note" (`PdfView::set_on_create_note`) and "Copy".
It hides on the next click or when the view scrolls.

## Reading niceties

- Double-clicking a word selects it (letters, digits and apostrophes on one
  line) and shows the selection menu.
- The cursor is an I-beam over text and during a text drag.
- An outline wrapped in a single top-level entry (usually the paper's title)
  is unwrapped, so it starts at the first section.

## Fixes

- `PageText::select` counted earlier occurrences of the quote without overlaps
  while `locate` finds them with overlaps, so in repetitive text a highlight was
  drawn over a different occurrence than the one selected.
- `PageText::locate` could slice inside a multi-byte character and panic.

## Extra API

- `PdfView::page_count()` and `PdfView::current_page()`, for reading progress.
- `impl Focusable for PdfView`, so a newly shown tab takes keyboard focus.

## Translations

The viewer's interface text (toolbar tooltips, the find bar, the selection
menu, loading and error messages) is listed in `UI_STRINGS` and shown through
`tr()`, which asks the translator the host installs with `set_translator`.
Without one, or for a string it lacks, the English stays.

## Freeing hidden pages

`PdfView::evict_pages` drops every rendered page and its GPU texture but keeps
the document, zoom and scroll position; the pages in view render again when the
view next paints. Trellis calls it on a tab when another tab is shown, so only
the visible PDF holds page bitmaps (each one is several megabytes, twice over:
in memory and on the GPU).

## No unsafe code

`lib.rs` forbids `unsafe`, and so does `trellis-pdfdoc`, which the engine reads
documents through: there is no C library underneath.

## Remembered zoom

`PdfView::zoom`, `fit_mode` and `set_fit` read and restore the zoom and fit
mode, and `PdfEvent::ZoomChanged` fires when the reader changes either, so
Trellis can open each PDF the way the last one was left.
