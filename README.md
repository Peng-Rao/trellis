# Lattice (Rust + GPUI)

A lightweight macOS reference manager, rebuilt in Rust on [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) and [gpui-component](https://github.com/longbridge/gpui-component). It follows the features and three-column UI of [Lattice](https://github.com/stringer07/Lattice_release).

- **Library**: All Papers, Unfiled, Missing DOI and Missing PDF views; collections nested up to three levels deep, with a "show papers from subcollections" toggle; colored tags. Collections and tags can be created, renamed, deleted and reordered by dragging, and papers are filed by dragging them onto one.
- **Paper table**: sortable and resizable columns (Title, Authors, Year, Source, Rating, plus optional Note and Date Added); multi-select with ⌘/⇧; search over title, author, source, year and citekey. Return opens the PDF, Space shows Quick Look, Delete deletes. Right-click for batch actions.
- **Import**: PDFs, folders (searched recursively), `.bib` and `.ris` files by drag and drop or ⌘O; DOI, arXiv id or ISBN; manual entry. Duplicates prompt Skip or Replace, optionally for the whole import. New papers inherit the selected collection or tag.
- **Metadata**: the PDF's document info and first pages are scanned for DOI, arXiv id and ISBN. Crossref, OpenAlex, Semantic Scholar, arXiv and DataCite are queried in parallel (Open Library and Google Books for ISBNs), and their answers are merged. A title check rejects records that don't match the PDF.
- **Annotations**: highlight, underline, strikethrough, text, free text, square and circle annotations are read through PDFKit. Square and circle regions are rendered as images. Annotations are re-read when the PDF changes.
- **Export**: Markdown or TextBundle notes from two editable templates (`{{var}}`, `{{#var}}…{{/var}}`, `{{^var}}…{{/var}}`); BibTeX with citekey patterns and per-field toggles; RIS; clipboard copies.
- **Files**: PDFs stay linked where they are. They can be opened in a chosen reader, revealed in Finder or replaced. Optionally they are copied or moved into a folder with subfolders by year, collection or author initial, and renamed from a template.
- **Automation**: the `lattice` CLI, a `pick` window for Shortcuts, and `lattice://paper/<id>` links.
- **Backup**: zip backup and restore, and Zotero migration from a `zotero.sqlite` folder.

## Build and run

Requires macOS 14+ and Rust 1.88+ (edition 2024).

```sh
cargo test --workspace
script/bundle.sh            # dist/Lattice.app (release); --debug for a faster build
open dist/Lattice.app
```

The library lives in `~/Library/Application Support/Lattice`. To try things without touching it, point `LATTICE_DATA_DIR` somewhere else and seed sample papers:

```sh
export LATTICE_DATA_DIR=/tmp/lattice-dev
cargo run -p lattice-cli -- seed-demo
dist/Lattice.app/Contents/MacOS/LatticeApp
```

## Layout

| Crate | What it holds |
| --- | --- |
| `crates/core` | Model, SQLite store, search and sort, BibTeX/RIS, metadata services, templates, export, file organizing, Zotero, backup. No GPUI; unit-tested. |
| `crates/pdf` | PDFKit through objc2: text, annotations, region rendering; Quick Look panel. |
| `crates/cli` | `lattice` command-line tool (read-only apart from `seed-demo`). |
| `app` | The GPUI app: window, sidebar, table, inspector, dialogs, settings, picker. |

The app executable is `LatticeApp`, not `Lattice`: macOS file systems are case-insensitive, so `Lattice` and the `lattice` CLI cannot share a folder.

## Shortcuts

In a *Run Shell Script* action:

```sh
/Applications/Lattice.app/Contents/MacOS/lattice pick --annotations
```

This shows a search window and prints the chosen paper rendered with your template, ready to pass to Obsidian, Bear, Notion or the clipboard.
