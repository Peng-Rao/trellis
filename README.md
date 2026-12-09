<img src="docs/icon.png" width="128" alt="Trellis icon" align="right">

# Trellis

[![CI](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml/badge.svg)](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml)
![macOS 14+](https://img.shields.io/badge/macOS-14%2B-black?logo=apple)
![Linux](https://img.shields.io/badge/Linux-x64-black?logo=linux)
![Windows](https://img.shields.io/badge/Windows-x64-black?logo=windows)
![Rust 2024](https://img.shields.io/badge/Rust-2024_edition-orange?logo=rust)

**A lightweight reference manager for macOS, Linux and Windows, written in Rust on [GPUI](https://www.gpui.rs).**

Trellis keeps your PDFs where they already are and fills in their metadata. Its built-in reader opens PDFs in tabs beside your library, remembers your page, shows your reading progress beside Rating, and lets you highlight text and add notes, kept in your library rather than written into the PDF. It reads annotations you made in any PDF reader and turns papers into notes through templates you write.

![Trellis main window](docs/screenshot.jpg)

## Features

### Library
- Three-column window: sidebar, paper table and inspector.
- Smart views: **All Papers**, **Unfiled**, **Missing DOI** and **Missing PDF**.
- **Collections** nest up to three levels deep. Each collection can show or hide papers from its subcollections.
- **Tags** have colors. Collections and tags can be created, renamed, recolored, deleted and reordered by dragging.
- To file papers, drag them onto a collection or tag, or use the right-click menu.

### Paper table
- Sortable, resizable columns: Title, Authors, Year, Source and Rating, plus optional Note and Date Added.
- Select several papers with ⌘-click (Ctrl-click on Linux and Windows) and ⇧-click. Batch actions are in the right-click menu.
- Search matches title, author, source, year and citekey, and ignores accents.
- <kbd>Return</kbd> opens the PDF, <kbd>Space</kbd> shows Quick Look (on Linux and Windows, it opens the PDF in a tab), <kbd>Delete</kbd> deletes the selected papers.

### Adding papers
- Drop PDFs, folders (searched recursively), `.bib` or `.ris` files on the window, or press <kbd>⌘O</kbd> (<kbd>Ctrl+O</kbd>).
- Add a paper from a DOI, arXiv id or ISBN, or type its details in by hand.
- When a paper is already in the library, you choose **Skip** or **Replace**, optionally for the whole import.
- Papers added while a collection or tag is selected go into it.

### Metadata
- Trellis reads the PDF's document info and scans its first pages for a DOI, arXiv id or ISBN.
- It then asks **Crossref, OpenAlex, Semantic Scholar, arXiv and DataCite** at the same time, plus **Open Library and Google Books** for ISBNs, and merges the answers field by field.
- If the record found doesn't match the PDF's own title, it is rejected, so a DOI from a cited paper is not taken for the paper itself.

### Annotations
- Reads highlights, underlines, strikethroughs, sticky notes, free text, squares and circles, through PDFKit on macOS and PDFium on Linux and Windows.
- Square and circle annotations are rendered as images, which works well for figures and tables.
- Annotations are read again whenever the PDF changes on disk.

### Export
- Two editable templates, one for the paper and one for each annotation. `{{var}}` substitutes a value, `{{#var}}…{{/var}}` renders only when the value is set, and `{{^var}}…{{/var}}` only when it is empty.
- Notes export as `.md`, or as `.textbundle` when they include annotation images.
- BibTeX export uses citekey patterns (`{auth}:{year}`, `{Auth}{year}`, `{auth}{title}`, …) and lets you choose which fields to include.
- Also RIS export, and copying any of these formats to the clipboard.

### Files
- PDFs stay linked where they are. You can open them in the built-in reader or one you choose, reveal them in Finder or your file manager, or replace them.
- Optionally, Trellis copies or moves PDFs into one folder (an iCloud Drive or Dropbox folder works), sorted into subfolders by year, collection or author initial, and renames them from a template.

### Automation, backup and migration
- The `trellis` command-line tool, a paper picker for Shortcuts, and `trellis://paper/<id>` links (opened by the app on macOS, or by `trellis open` everywhere).
- Back up the library to a zip file and restore it.
- One-step migration from **Zotero**: items, collections, tags and PDF attachments.

## Getting started

### Download

Every CI run on `main` builds Trellis for each platform. Open the latest [CI run](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml) and download its artifact:

| Platform | Artifact | Contents |
| --- | --- | --- |
| macOS 14+ on Apple silicon | `Trellis-macOS` | `Trellis.app` |
| Linux x64 (X11 or Wayland) | `Trellis-Linux` | `Trellis/` with `TrellisApp`, `trellis` and `libpdfium.so` |
| Windows 10/11 x64 | `Trellis-Windows` | `Trellis\` with `TrellisApp.exe`, `trellis.exe` and `pdfium.dll` |

On Linux and Windows, keep the files together and run `TrellisApp`: it loads PDFium from its own folder. The builds are unsigned, so macOS Gatekeeper and Windows SmartScreen ask before the first launch.

### Build from source

Requires **Rust 1.88** or later. On Linux, install GPUI's system libraries first (Debian and Ubuntu package names):

```sh
sudo apt-get install pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libx11-xcb-dev libxcb1-dev libfontconfig-dev libfreetype-dev libvulkan1
```

Then, on any platform (from Git Bash on Windows):

```sh
git clone https://github.com/Peng-Rao/trellis.git
cd trellis
script/package.sh         # release build into dist/ for this system
```

`script/package.sh` downloads the pinned PDFium build for your platform (`script/fetch-pdfium.sh`, with a checksum check), builds in release mode and writes `dist/Trellis-macos-arm64.zip`, `dist/Trellis-linux-x64.tar.gz` or `dist/Trellis-windows-x64.zip`. On macOS, `script/bundle.sh` builds just `dist/Trellis.app` (add `--debug` for a faster build).

For development, `cargo run -p trellis-app` works on every platform once `script/fetch-pdfium.sh` has run.

### Where the library lives

| Platform | Library folder |
| --- | --- |
| macOS | `~/Library/Application Support/Trellis` |
| Linux | `~/.local/share/Trellis` (or `$XDG_DATA_HOME/Trellis`) |
| Windows | `%APPDATA%\Trellis` |

To experiment without touching it, point `TRELLIS_DATA_DIR` at another folder and fill it with sample papers:

```sh
export TRELLIS_DATA_DIR=/tmp/trellis-dev
cargo run -p trellis-cli -- seed-demo
cargo run -p trellis-app
```

## Keyboard shortcuts

On Linux and Windows, use <kbd>Ctrl</kbd> where macOS uses <kbd>⌘</kbd>.

| Keys | Action |
| --- | --- |
| <kbd>Return</kbd> | Open the PDF in a tab |
| <kbd>Space</kbd> | Quick Look (a PDF tab on Linux and Windows) |
| <kbd>Delete</kbd> | Delete the selected papers |
| <kbd>⌘F</kbd> | Search |
| <kbd>⌘O</kbd> | Import files |
| <kbd>⇧⌘D</kbd> | Add by DOI, arXiv id or ISBN |
| <kbd>⌘N</kbd> | Add manually |
| <kbd>⌘R</kbd> | Refresh metadata |
| <kbd>⇧⌘C</kbd> | Copy as Markdown |
| <kbd>⌥⌘C</kbd> | Copy BibTeX |
| <kbd>⌘E</kbd> | Export notes |
| <kbd>⌥⌘S</kbd> / <kbd>⌥⌘I</kbd> | Toggle the sidebar / inspector |
| <kbd>⌘W</kbd> | Close the PDF tab |
| <kbd>⌃Tab</kbd> / <kbd>⌃⇧Tab</kbd> | Next / previous tab |
| <kbd>⌘1</kbd> | Show the library |
| <kbd>⌘,</kbd> | Settings |

## Command line and Shortcuts

The `trellis` tool sits beside the app: inside the bundle at `Trellis.app/Contents/MacOS/trellis` on macOS, and next to `TrellisApp` on Linux and Windows. It only reads the library, so it is safe to run while the app is open. `trellis copy` uses `pbcopy` on macOS, `clip` on Windows, and `wl-copy` or `xclip` on Linux.

```sh
trellis search attention                    # citekey, year, authors, title
trellis show vaswani:2017 --json
trellis render vaswani:2017 --annotations   # Markdown from your template
trellis copy vaswani:2017                   # render it to the clipboard
trellis bibtex > library.bib                # whole library, or pass citekeys
trellis export --dir ~/Notes vaswani:2017
trellis open vaswani:2017                   # show it in Trellis
trellis pick --annotations                  # choose a paper in a window, print it
```

On macOS, in **Shortcuts**, add a *Run Shell Script* action that runs `trellis pick --annotations`, then send its output to Obsidian, Bear, Notion or the clipboard. The `trellisurl` template variable links back to the paper in Trellis. Templates written for Lattice can keep using `latticeurl`.

## Configuration

| Variable | Purpose |
| --- | --- |
| `TRELLIS_DATA_DIR` | Library folder; defaults to the platform's folder above |
| `TRELLIS_APP` | Path of the app executable that `trellis pick` and `trellis open` start |
| `TRELLIS_PDFIUM` | PDFium library, or the folder holding it, if not beside the app |
| `TRELLIS_LOG` | Log filter for the app, e.g. `debug` |

All other preferences live in the Settings window and are saved to `settings.toml` in the library folder.

## Architecture

```
crates/core   trellis-core   Model, SQLite store, search/sort, BibTeX & RIS, metadata services,
                             templates, export, file organizing, Zotero import, backup (no GPUI)
crates/pdf    trellis-pdf    Text, annotations, region rendering: PDFKit on macOS (plus Quick
                             Look), PDFium on Linux and Windows
crates/pdfium trellis-pdfium Loads PDFium once per process and serializes calls into it
crates/cli    trellis-cli    The `trellis` command-line tool
app           trellis-app    The GPUI application (gpui-component widgets)
vendor/gpui-pdf              The PDF viewer in the tabs: gpui-pdf, patched to render with PDFium
```

- `gpui-kit` and `gpui-component` are pinned to exact versions, because GPUI is pre-1.0 and changes between minor releases.
- Network and PDF work runs on the `blocking` thread pool and never on GPUI's executor.
- The PDF viewer renders with Google's [PDFium](https://pdfium.googlesource.com/pdfium/) on every platform, and on Linux and Windows Trellis also reads text and annotations through it. PDFium is loaded at runtime: from `Trellis.app/Contents/Frameworks` on macOS, from beside `TrellisApp` on Linux and Windows. `script/fetch-pdfium.sh` downloads the pinned build for your platform (with a checksum check) into `vendor/pdfium`; the packaging scripts run it, and development builds load the library from there.
- Each change is written to SQLite, and the in-memory library is then rebuilt from the database.
- The app executable is `TrellisApp` rather than `Trellis`. macOS file systems are case-insensitive, so `Trellis` and the `trellis` CLI can't sit in the same folder.

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
script/fetch-pdfium.sh                          # once: PDFium for the PDF tests
cargo test --workspace                          # unit tests; no network needed
cargo test -p trellis-core -- --ignored         # live metadata lookups
script/icon.sh                                  # re-render AppIcon.icns from assets/icon.svg
```

CI runs Clippy, the tests and a release package on macOS, Linux and Windows for every push and pull request (plus the formatting check on Linux), and uploads each platform's package as an artifact. The PDF tests need PDFium, so run `script/fetch-pdfium.sh` before `cargo test`.

## Acknowledgements

Trellis is an independent reimplementation inspired by [Lattice](https://github.com/stringer07/Lattice_release), a native Swift reference manager for macOS. Its feature set and three-column design follow Lattice. Trellis shares no code with it.
