<img src="docs/icon.png" width="128" alt="Trellis icon" align="right">

# Trellis

**English** | [简体中文](README.zh-CN.md)

[![CI](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml/badge.svg)](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml)
![macOS 14+](https://img.shields.io/badge/macOS-14%2B-black?logo=apple)
![Linux](https://img.shields.io/badge/Linux-x64-black?logo=linux)
![Windows](https://img.shields.io/badge/Windows-x64-black?logo=windows)
![Rust 2024](https://img.shields.io/badge/Rust-2024_edition-orange?logo=rust)

**A lightweight reference manager for macOS, Linux and Windows, written in Rust on [GPUI](https://www.gpui.rs).**

Trellis keeps your PDFs where they already are and fills in their metadata. Papers open in tabs beside your library, at the page where you stopped. Select text to highlight it or write a note; Trellis also reads the annotations you made in any other PDF reader, and turns papers and annotations into Markdown notes through templates you write.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/library.png">
  <img src="docs/screenshots/library-light.png" alt="The Trellis library: sidebar, paper table with reading progress, and the inspector">
</picture>

> The screenshots use sample data: the papers that `trellis seed-demo` adds, and a made-up paper.

## Overview

- **Your files stay where they are.** Trellis links to PDFs in your own folders. It can organize them into one folder for you, but only when you ask.
- **Metadata fills itself in.** From a PDF, a DOI, an arXiv id or an ISBN, Trellis asks seven open services at once and merges what they know.
- **A reader built in.** PDFs open in tabs, remember your page and show how far you've read.
- **Highlights and notes.** Select text to highlight it in one of eight colours or attach a note. Annotations from Preview, Acrobat, Zotero or any other reader are read too.
- **Notes the way you want them.** Templates turn a paper and its annotations into Markdown or a TextBundle. BibTeX, RIS and a command-line tool cover the rest.
- **Works with your AI assistant.** Claude, ChatGPT/Codex, Cursor and other assistants can search, read, cite and organize your library over MCP, and a Trellis skill teaches your agent how to use it well.
- **In your language.** English, 简体中文, 繁體中文, 日本語, Deutsch, Français and Español, following your system's language or the one you pick.
- **Small and fast.** A native Rust app with no web view and no background service, and a single SQLite file for the library.

## Design principles

### 1. Linked, not locked

A reference manager shouldn't own your files. Trellis stores a path to each PDF, never a copy. You can rename and move them through Trellis, or keep the folder structure you already have. A missing file shows as missing instead of disappearing.

### 2. Read where you manage

Reading happens next to the library, not in a separate app that knows nothing about it. The reader remembers your page, the table shows your progress, and highlights appear in the inspector as soon as you make them.

### 3. Lightweight by design

Trellis does the everyday work of reading and citing, and leaves out what most people never use. There are no accounts, no sync service and no plug-ins.

### 4. Open formats

Your library is one SQLite file in a folder you can back up. Notes are plain Markdown from a template you control. BibTeX and RIS go in and out, and the `trellis` tool reads the library from scripts.

## Features

### 1. A three-column library

- A sidebar with smart views (**All Papers**, **Unfiled**, **Missing DOI**, **Missing PDF**), **collections** nested up to three levels deep, and coloured **tags**.
- A paper table with sortable, resizable columns: Title, Authors, Year, Source, Rating, Reading Progress and IF, plus optional Note and Date Added. Columns fit the window, so none hide under the inspector.
- **IF** is the journal's impact, looked up in the background. The Journal Impact Factor itself is Clarivate's and licensed, so Trellis shows [OpenAlex](https://openalex.org)'s open equivalent, its two-year mean citedness: last year's citations per work the journal published in the two years before. The numbers are close to the official ones but not the same. The inspector adds the journal's h-index.
- An inspector where every field is editable and is saved when you leave it.
- Drag papers onto a collection or tag to file them. Drag collections to nest or reorder them.

### 2. Many ways in

- Drop PDFs, whole folders (searched recursively), `.bib` or `.ris` files on the window, or press <kbd>⌘O</kbd>.
- Add a paper from a DOI, an arXiv id or an ISBN, or type its details in by hand.
- Move from **Zotero** in one step: items, collections, tags and PDF attachments.
- When a paper is already in the library, choose **Skip** or **Replace**, once or for the whole import.

### 3. Automatic metadata

- Trellis reads the PDF's document info and scans its first pages for a DOI, an arXiv id or an ISBN.
- It asks **Crossref, OpenAlex, Semantic Scholar, arXiv and DataCite** at the same time, plus **Open Library and Google Books** for ISBNs, and merges the answers field by field.
- A record whose title doesn't match the PDF's own title is rejected, so a DOI copied from a cited paper isn't mistaken for the paper itself.

### 4. A reader in tabs

![A paper open in a tab, with its outline and two highlights](docs/screenshots/reader.png)

- Press <kbd>Return</kbd> or click a paper's progress bar to open it in a tab beside the library. Open as many as you like; the library tab is named after the collection you're in.
- The PDF opens at the page where you stopped. Its outline sits on the left, and <kbd>⌘F</kbd> searches the text.
- Rendering is done by Google's [PDFium](https://pdfium.googlesource.com/pdfium/), the engine in Chrome, so pages look the same on every platform.

### 5. Highlights and notes

<table>
  <tr>
    <td><img src="docs/screenshots/selection-menu.png" alt="Selecting text shows a menu of highlight colours, Add Note and Copy"></td>
    <td><img src="docs/screenshots/highlight-note.png" alt="A highlight's note being written"></td>
  </tr>
</table>

- Select text, or double-click a word, and a menu appears: pick one of eight colours to highlight it, **Add Note** to highlight it and write a note, or **Copy**.
- Click a highlight to change its colour, edit its note or delete it.
- Highlights are kept in your library, never written into the PDF, so the file stays exactly as it was.

### 6. Annotations from any reader

![The inspector's Annotations tab lists highlights with their notes](docs/screenshots/annotations.png)

- Highlights, underlines, strikethroughs, sticky notes, free text, squares and circles made in any PDF reader are read whenever the PDF changes.
- Square and circle annotations are saved as images, which works well for figures and tables.
- The inspector's **Annotations** tab lists them in reading order next to the highlights you made in Trellis.

### 7. Reading progress

- The page you're on is saved as you read and shown as a bar in the table, under each tab, and in the reader's footer.
- Sort by Reading Progress to see what you've started and what you've finished.

### 8. Templates and export

![The Template settings, with the note template and the annotation template](docs/screenshots/templates.png)

- Two templates you can edit: one for the paper, one for each annotation. `{{var}}` inserts a value, `{{#var}}…{{/var}}` shows only when it's set, and `{{^var}}…{{/var}}` only when it's empty.
- Notes export as Markdown, or as a TextBundle when they include annotation images.
- BibTeX export uses citekey patterns (`{auth}:{year}`, `{Auth}{year}`, `{auth}{title}` and more) and lets you choose which fields to include. RIS export too, and any format can be copied to the clipboard.

### 9. Files on your terms

- Open a PDF in the built-in reader or one you choose, reveal it in Finder or your file manager, or replace it.
- Optionally, copy or move PDFs into one folder (an iCloud Drive or Dropbox folder works), sorted by year, collection or the first author's initial, and rename them from a template.

### 10. Automation and backup

- The `trellis` command-line tool searches, shows, renders and exports papers, and opens them in the app.
- `trellis://paper/<id>` links lead back to a paper, and a paper picker works with Apple Shortcuts.
- Back up the whole library to a zip file and restore it.

### 11. AI assistants

- `trellis mcp` serves the library to AI assistants over the Model Context Protocol. They can search, read PDFs and cite, and, if you allow it, write notes, tag and file papers and add new ones. They can never delete anything.
- A Trellis skill teaches your agent to answer from your library, cite with your citekeys and give page numbers. Settings → AI gives you a prompt to send the agent, which installs it.
- Settings → AI sets both up for Claude Code, Codex, Claude Desktop, Cursor and others. See [AI assistants](#ai-assistants).

### 12. Languages

- The whole interface, the PDF viewer included, is translated into Simplified Chinese, Traditional Chinese, Japanese, German, French and Spanish.
- Trellis follows the system's preferred language. Choose another under Settings → General → Language; the change applies at once, no restart needed.
- Under Settings → General → Font size, use − and + to adjust interface text from 11 to 17. The reset button restores 13. PDF zoom stays independent.
- Papers, notes and exports stay as you wrote them; the help page is in English.

### 13. Sync across your Macs

- Turn on Settings → Sync and the library stays the same on every Mac that does: papers, notes, tags, collections, highlights and reading positions, through iCloud Drive. No account or server beyond iCloud.
- PDFs are copied into the sync folder, so a paper you add on one Mac opens on the others. PDFs you keep elsewhere stay where they are.
- When the same paper is edited on two Macs, the later change wins. Any folder a sync service mirrors (Dropbox, Syncthing, a network share) works instead of iCloud Drive. See [Sync](#sync).

## Typical workflows

### From a PDF to notes

1. Drop the PDF on the window. Trellis finds its DOI and fills in the title, authors, journal and abstract.
2. Press <kbd>Return</kbd> to read it in a tab. Highlight what matters and add notes as you go.
3. Press <kbd>⇧⌘C</kbd> to copy the paper as Markdown (with its annotations, if Settings includes them), or <kbd>⌘E</kbd> to export a note file into your notes folder.

### From a DOI to a citation

1. Press <kbd>⇧⌘D</kbd> and paste a DOI, an arXiv id or an ISBN.
2. File the new paper into a collection by dragging it.
3. Press <kbd>⌥⌘C</kbd> to copy its BibTeX, or export the collection's `.bib` file for LaTeX.

### Picking up where you left off

1. Sort the table by **Reading Progress**.
2. Click a half-read paper's progress bar. It opens at the page where you stopped.

## Getting started

### Download

Get the latest version from the [Releases page](https://github.com/Peng-Rao/trellis/releases/latest):

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ on Apple silicon | `Trellis-<version>-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-<version>-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_<version>_amd64.deb`: `sudo apt install ./trellis_<version>_amd64.deb` | `Trellis-<version>-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-<version>-windows-x64-setup.exe` | `Trellis-<version>-windows-x64.zip` |

The `.deb` installs to `/opt/trellis`, adds Trellis to the application menu and puts `trellis` on your PATH. The Windows installer adds Trellis to the Start menu and can be removed from **Settings → Apps**. With the archives, keep the files together and run `TrellisApp`: it loads PDFium from its own folder.

The builds are not code-signed yet. On macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. Every CI run on `main` also uploads the same packages as [build artifacts](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml).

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

`script/package.sh` downloads the pinned PDFium build for your platform (`script/fetch-pdfium.sh`, with a checksum check), builds in release mode and writes this platform's installer and archive into `dist/` (the Windows installer needs [Inno Setup](https://jrsoftware.org/isinfo.php)). On macOS, `script/bundle.sh` builds just `dist/Trellis.app` (add `--debug` for a faster build).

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

### Sync

Settings → Sync syncs through `Trellis` in iCloud Drive, or a folder you choose. The database itself never goes into that folder: sync services corrupt SQLite files they copy while open. Instead each Mac writes its changes into its own folder, and reads the others':

```text
Trellis/devices/<device>/log-<from>-<to>.json.gz   changes since the last sync
Trellis/devices/<device>/snapshot-<to>.json.gz     the whole library, now and then
Trellis/devices/<device>/device.json               the Mac's name and last sync
Trellis/files/<paper>.pdf                          the PDFs
```

Changes made with the `trellis` tool or by AI assistants sync too. Settings stay on each Mac. On Windows, iCloud for Windows' `iCloudDrive` folder works the same way; on Linux, choose a folder another sync service mirrors.

## Keyboard shortcuts

On Linux and Windows, use <kbd>Ctrl</kbd> where macOS uses <kbd>⌘</kbd>.

| Keys | Action |
| --- | --- |
| <kbd>Return</kbd> | Open the PDF in a tab |
| <kbd>Space</kbd> | Quick Look (a PDF tab on Linux and Windows) |
| <kbd>Delete</kbd> | Delete the selected papers |
| <kbd>⌘F</kbd> | Search the library, or the PDF in a tab |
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

## Command line

The `trellis` tool sits beside the app: inside the bundle at `Trellis.app/Contents/MacOS/trellis` on macOS, and next to `TrellisApp` on Linux and Windows. It reads the library without locking the app out, so it is safe to run while the app is open. Only `trellis mcp` writes, when an assistant asks it to (see [AI assistants](#ai-assistants)).

```sh
trellis search attention                    # citekey, year, authors, title
trellis show vaswani:2017 --json
trellis render vaswani:2017 --annotations   # Markdown from your template
trellis copy vaswani:2017                   # render it to the clipboard
trellis bibtex > library.bib                # whole library, or pass citekeys
trellis export --dir ~/Notes vaswani:2017
trellis open vaswani:2017                   # show it in Trellis
trellis pick --annotations                  # choose a paper in a window, print it
trellis mcp                                 # serve the library to AI assistants
```

`trellis copy` uses `pbcopy` on macOS, `clip` on Windows, and `wl-copy` or `xclip` on Linux. On macOS, add a *Run Shell Script* action that runs `trellis pick --annotations` in **Shortcuts**, then send its output to Obsidian, Bear, Notion or the clipboard. The `trellisurl` template variable links back to the paper in Trellis.

## AI assistants

Trellis works with Claude, ChatGPT/Codex, Cursor and any other assistant that speaks the [Model Context Protocol](https://modelcontextprotocol.io). The `trellis` tool serves the library with `trellis mcp`. It reads the same SQLite file as the app, so the app doesn't need to be running, and the app shows an assistant's changes within a couple of seconds.

**Set it up from the app.** Open **Settings → AI**. It shows the exact command or configuration for this computer, each with a Copy button:

```sh
claude mcp add --scope user trellis -- /Applications/Trellis.app/Contents/MacOS/trellis mcp   # Claude Code
codex mcp add trellis -- /Applications/Trellis.app/Contents/MacOS/trellis mcp                 # Codex
```

For Claude Desktop, Cursor and most other apps, add this to their MCP configuration (in Claude Desktop: Settings → Developer → Edit Config):

```json
{
  "mcpServers": {
    "trellis": {
      "command": "/Applications/Trellis.app/Contents/MacOS/trellis",
      "args": ["mcp"]
    }
  }
}
```

On Linux the command is `/usr/bin/trellis`; on Windows it is `C:\Program Files\Trellis\trellis.exe`.

**Tools.** Assistants get these:

| Tool | What it does |
| --- | --- |
| `search_papers` | Search by words, collection and tag |
| `get_paper` | Metadata, abstract, note, tags, collections, reading progress, highlights and annotations |
| `read_paper` | The PDF's text, a few pages per call |
| `list_collections`, `list_tags` | How the library is organized |
| `export_citations` | BibTeX, RIS, or Markdown from your note template |
| `set_note` | Append to (or replace) a paper's note |
| `tag_papers`, `add_to_collection` | Tag and file papers |
| `add_paper` | Add a paper by DOI, arXiv id or ISBN |

Nothing can be deleted. To let assistants only read, turn off **Let assistants change the library** in Settings → AI, or start the server with `trellis mcp --read-only`.

**The Trellis skill.** A [skill](skills/trellis/SKILL.md) teaches your agent how to work with your library: search before answering, cite with your citekeys and never invent references, give page numbers for claims, and write literature reviews and reading notes. In Settings → AI, **Copy Prompt** copies a message with the skill inside it. Send it to Claude Code, Codex or another agent, and the agent saves the skill where it keeps skills.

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
crates/pdf    trellis-pdf    Text, annotations, region rendering through PDFium; Quick Look on
                             macOS
crates/pdfium trellis-pdfium Loads PDFium once per process and serializes calls into it
crates/cli    trellis-cli    The `trellis` command-line tool and MCP server (`trellis mcp`)
app           trellis-app    The GPUI application (gpui-component widgets)
vendor/gpui-pdf              The PDF viewer in the tabs: gpui-pdf, patched to render with PDFium
skills/trellis               The Trellis skill (the app puts it in the prompt it gives you)
```

- `gpui-kit` and `gpui-component` are pinned to exact versions, because GPUI is pre-1.0 and changes between minor releases.
- Network and PDF work runs on the `blocking` thread pool and never on GPUI's executor.
- PDFium is loaded at runtime: from `Trellis.app/Contents/Frameworks` on macOS, from beside `TrellisApp` on Linux and Windows. `script/fetch-pdfium.sh` downloads the pinned build for your platform into `vendor/pdfium`; the packaging scripts run it, and development builds load the library from there.
- Each change is written to SQLite, and the in-memory library is then rebuilt from the database.
- `unsafe` is forbidden in `trellis-core`, `trellis-cli`, `trellis-pdfium` and the patched viewer, and denied everywhere else but three modules that call APIs no safe binding covers: `app/src/memory.rs` (returning freed memory to the system), `crates/pdf/src/annot_colors.rs` (annotation colours through PDFium's C API) and `crates/pdf/src/quicklook.rs` (Quick Look). Every unsafe block there carries a `SAFETY:` comment, which clippy checks.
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

### Translations

Every interface string is written in English and wrapped in `t!("…")`, or `tf!("… {n} …", n = …)` when it has values in it. The English text is the key in each `app/locales/<code>.toml`. `cargo test -p trellis-app` fails if a language is missing a string the code uses, keeps one it no longer uses, or drops a `{placeholder}`. To add a language, add its file and an entry in `LANGUAGES` in `app/src/i18n.rs`.

CI runs Clippy, the tests and a release package on macOS, Linux and Windows for every push and pull request (plus the formatting check on Linux), and uploads each platform's package as an artifact.
