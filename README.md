<img src="docs/icon.png" width="128" alt="Trellis icon" align="right">

# Trellis

**English** | [简体中文](README.zh-CN.md)

[![CI](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml/badge.svg)](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml)
![macOS 14+](https://img.shields.io/badge/macOS-14%2B-black?logo=apple)
![Linux](https://img.shields.io/badge/Linux-x64-black?logo=linux)
![Windows](https://img.shields.io/badge/Windows-x64-black?logo=windows)
![Rust 2024](https://img.shields.io/badge/Rust-2024_edition-orange?logo=rust)

**A lightweight reference manager for macOS, Linux and Windows, written in Rust on [Rune](https://github.com/anomalyco/rune).**

Trellis keeps a copy of your PDFs in its own folder and fills in their metadata. Papers open in tabs beside your library, at the page where you stopped. Select text to highlight it or write a note; Trellis also reads the annotations you made in any other PDF reader, and turns papers and annotations into Markdown notes through templates you write.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/library.png">
  <img src="docs/screenshots/library-light.png" alt="The Trellis library: sidebar, paper table with reading progress, and the inspector">
</picture>

> The screenshots use sample data: the papers that `trellis seed-demo` adds, and a made-up paper.

## Overview

- **Your PDFs in one place.** Trellis copies every PDF you add into its own folder, so a paper keeps its PDF when you tidy up your downloads. The files you add are never moved, changed or deleted.
- **Metadata fills itself in.** From a PDF, a DOI, an arXiv id or an ISBN, Trellis asks seven open services at once and merges what they know.
- **A reader built in.** PDFs open in tabs, remember your page and show how far you've read.
- **Highlights and notes.** Select text to highlight it in one of eight colours or attach a note. Annotations from Preview, Acrobat, Zotero or any other reader are read too.
- **Notes the way you want them.** Templates turn a paper and its annotations into Markdown or a TextBundle. BibTeX, RIS and a command-line tool cover the rest.
- **Ask about your papers.** An assistant beside the library and the reader answers from the PDFs you add to the chat and from the web, and highlights and outlines them when you ask, with your OpenCode Go subscription.
- **Works with your AI agent.** A Trellis skill teaches Claude Code, Codex and other agents to search, read, highlight, cite and organize your library through the `trellis` command-line tool.
- **In your language.** English, 简体中文, 繁體中文, 日本語, Deutsch, Français and Español, following your system's language or the one you pick.
- **Small and fast.** A native Rust app with no web view and no background service, and a single SQLite file for the library.

## Design principles

### 1. Kept, not locked in

A paper's PDF shouldn't vanish because a folder was tidied up. Trellis keeps its own copy of each one, as an ordinary PDF with a readable name, in plain folders you can browse, search and back up. Your originals stay as they were. A PDF that can't be copied is listed with the reason, and its paper keeps referring to the original.

### 2. Read where you manage

Reading happens next to the library, not in a separate app that knows nothing about it. The reader remembers your page, the table shows your progress, and highlights appear in the inspector as soon as you make them.

### 3. Lightweight by design

Trellis does the everyday work of reading and citing, and leaves out what most people never use. There are no accounts, no sync service and no plug-ins.

### 4. Open formats

Your library is one SQLite file and a folder of PDFs, side by side in a folder you can back up. Notes are plain Markdown from a template you control. BibTeX and RIS go in and out, and the `trellis` tool reads the library from scripts.

## Features

### 1. A three-column library

- A sidebar with smart views (**All Papers**, **Unfiled**, **Missing DOI**, **Missing PDF**), **collections** nested up to three levels deep, and coloured **tags**.
- A paper table with sortable, resizable columns: Title, Authors, Year, Source, Rating, Progress and IF, plus optional Note and Date Added. Columns fit the window, so none hide under the inspector.
- Trellis reopens on the collection, tag or smart view you had selected.
- **IF** is the journal's impact, looked up in the background. The Journal Impact Factor itself is Clarivate's and licensed, so Trellis shows [OpenAlex](https://openalex.org)'s open equivalent, its two-year mean citedness: last year's citations per work the journal published in the two years before. The numbers are close to the official ones but not the same. The inspector adds the journal's h-index.
- An inspector where every field is editable and is saved when you leave it. It opens with a preview of the PDF's first page; click it to read the paper. It also shows when the paper was added and last modified.
- Drag papers onto a collection or tag to file them. Dragged out of the collection you are in, they move; hold <kbd>⌥</kbd> to keep them in both. Drag collections to nest or reorder them.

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

![A paper open in a tab, with its outline, two highlights and the Notes panel](docs/screenshots/reader.png)

- Press <kbd>Return</kbd> or click a paper's progress to open it in a tab beside the library. Open as many as you like; the **Library** tab takes you back.
- The PDF opens at the page where you stopped. Its outline sits on the left, and <kbd>⌘F</kbd> searches the text.
- Pages are drawn by macOS itself (CoreGraphics, through Rune) on a Mac, and by [hayro](https://github.com/LaurenzV/hayro), a PDF renderer written in Rust, on Linux and Windows. Nothing extra ships with the app.

### 5. Highlights and notes

<table>
  <tr>
    <td><img src="docs/screenshots/selection-menu.png" alt="Selecting text shows highlight colours, Add Note and Copy in a bar floating over it"></td>
    <td><img src="docs/screenshots/highlight-note.png" alt="A highlight's note being written"></td>
  </tr>
</table>

- Select text, or double-click a word, and a bar floats over it with eight colours to highlight it, **Add Note** to highlight it and write a note, and **Copy**.
- A highlight lights up under the pointer; click it to change its colour, edit its note or delete it.
- The **Notes** panel beside the pages lists your highlights and notes in reading order. Click one to jump to it, or its pencil to edit it. It opens by itself when a paper has highlights; the toolbar's notes button shows or hides it.
- The assistant or your own agent can highlight passages, add notes and make a table of contents for you; one it made shows in place of the PDF's own until you remove it. See [AI assistants](#ai-assistants).
- All of this is kept in your library, never written into the PDF, so the file stays exactly as it was.

### 6. Annotations from any reader

![The inspector's Annotations tab lists highlights with their notes](docs/screenshots/annotations.png)

- Highlights, underlines, strikethroughs, sticky notes, free text, squares and circles made in any PDF reader are read whenever the PDF changes.
- Square and circle annotations are saved as images, which works well for figures and tables.
- The inspector's **Annotations** tab lists them in reading order next to the highlights you made in Trellis.

### 7. Reading progress

- The page you're on is saved as you read, shown as a percentage in the table and a page number in the reader's toolbar, and a PDF reopens there.
- Sort by Progress to see what you've started and what you've finished.

### 8. Templates and export

![The Template settings, with the note template and the annotation template](docs/screenshots/templates.png)

- Two templates you can edit: one for the paper, one for each annotation. `{{var}}` inserts a value, `{{#var}}…{{/var}}` shows only when it's set, and `{{^var}}…{{/var}}` only when it's empty.
- Notes export as Markdown, or as a TextBundle when they include annotation images.
- BibTeX export uses citekey patterns (`{auth}:{year}`, `{Auth}{year}`, `{auth}{title}` and more) and lets you choose which fields to include. RIS export too, and any format can be copied to the clipboard.

### 9. Files on your terms

- Open a PDF in the built-in reader or one you choose, reveal it in Finder or your file manager, or replace it.
- Every PDF is copied into the `PDFs` folder in Trellis's library folder, and sorted into subfolders by year, collection or the first author's initial if you like. Copies can be named from a template, when they are added or later. See [Where the library lives](#where-the-library-lives).

### 10. Automation and backup

- The `trellis` command-line tool searches, shows, reads, renders and exports papers, imports, tags and files them, writes their notes, highlights and outlines their PDFs, and opens them in the app.
- `trellis://paper/<id>` links lead back to a paper, and a paper picker works with Apple Shortcuts.
- Back up the library's database and settings to a zip file and restore them. The PDFs are not in it; copy the `PDFs` folder to keep those too.

### 11. AI assistants

- The assistant panel (the button at the top right, or ⌥⌘A) answers questions about the papers you add to a chat, from their PDFs' text and with page numbers. You can paste pictures into a question, and formulas in the answers are drawn as mathematics. It can search the web, and highlight passages or make a table of contents when you ask. It uses your OpenCode Go subscription, and your chats are kept. See [The assistant panel](#the-assistant-panel).
- A Trellis skill teaches your agent to answer from your library, cite with your citekeys and give page numbers. The agent works through the `trellis` command-line tool: it can search, read, highlight and outline PDFs, cite, write notes, tag and file papers and add new ones, and never delete anything.
- Settings → AI installs the skill for Claude Code and Codex in one click, and gives you a prompt that has any other agent install it. See [AI assistants](#ai-assistants).

### 12. Languages

- The whole interface, the PDF viewer included, is translated into Simplified Chinese, Traditional Chinese, Japanese, German, French and Spanish.
- Trellis follows the system's preferred language. Choose another under Settings → General → Language; the change applies at once, no restart needed.
- Under Settings → General → Font size, use − and + to adjust interface text from 11 to 17. The reset button restores 13. PDF zoom stays independent.
- Papers, notes and exports stay as you wrote them; the help page is in English.

### 13. Sync across your Macs

- Turn on Settings → Sync and the library stays the same on every Mac that does: papers, notes, tags, collections, highlights, tables of contents made in Trellis and reading positions, through iCloud Drive. No account or server beyond iCloud.
- Changes sync by themselves within seconds. The button at the top right of the window syncs right away.
- PDFs sync too, so a paper you add on one Mac opens on the others. Each Mac keeps its own copy, which opens without waiting for iCloud.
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

1. Sort the table by **Progress**.
2. Click a half-read paper's progress. It opens at the page where you stopped.

## Getting started

### Download

Get the latest version from the [Releases page](https://github.com/Peng-Rao/trellis/releases/latest):

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ on Apple silicon | `Trellis-<version>-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-<version>-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_<version>_amd64.deb`: `sudo apt install ./trellis_<version>_amd64.deb` | `Trellis-<version>-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-<version>-windows-x64-setup.exe` | `Trellis-<version>-windows-x64.zip` |

The `.deb` installs to `/opt/trellis`, adds Trellis to the application menu and puts `trellis` on your PATH. The Windows installer adds Trellis to the Start menu and can be removed from **Settings → Apps**. With the archives, keep `TrellisApp` and `trellis` together.

The builds are not code-signed yet. On macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. Every CI run on `main` also uploads the same packages as [build artifacts](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml).

### Build from source

Requires **Rust 1.100** or later. On Linux, install the system libraries Rune needs first (Debian and Ubuntu package names):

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

`script/package.sh` builds in release mode and writes this platform's installer and archive into `dist/` (the Windows installer needs [Inno Setup](https://jrsoftware.org/isinfo.php)). On macOS, `script/bundle.sh` builds just `dist/Trellis.app` (add `--debug` for a faster build).

For development, `cargo run -p trellis-app` works on every platform.

### Where the library lives

| Platform | Library folder |
| --- | --- |
| macOS | `~/Library/Application Support/Trellis` |
| Linux | `~/.local/share/Trellis` (or `$XDG_DATA_HOME/Trellis`) |
| Windows | `%APPDATA%\Trellis` |

It holds the database, the settings and the `PDFs` folder with a copy of every PDF. PDFs that a library from an earlier version refers to elsewhere are copied in when you open it; the originals stay as they are. On a Mac, a copy on the same disk as its original takes almost no extra space.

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
| <kbd>Delete</kbd> | Delete the selected papers |
| <kbd>⌘Z</kbd> / <kbd>⇧⌘Z</kbd> | Undo / redo a change to the library |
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

The `trellis` tool sits beside the app: inside the bundle at `Trellis.app/Contents/MacOS/trellis` on macOS, and next to `TrellisApp` on Linux and Windows. It reads the library without locking the app out, so it is safe to run while the app is open. Only `import`, `note`, `tag`, `file`, `highlight` and `outline --set` write, and nothing deletes; the open app shows their changes within a couple of seconds.

```sh
trellis search attention                    # citekey, year, authors, title
trellis search --collection Thesis --tag to-read
trellis show vaswani:2017 --json            # with abstract, note and highlights
trellis read vaswani:2017 --from 3          # the PDF's text, 10 pages at a time
trellis render vaswani:2017 --annotations   # Markdown from your template
trellis copy vaswani:2017                   # render it to the clipboard
trellis bibtex > library.bib                # whole library, or pass citekeys
trellis export --dir ~/Notes vaswani:2017
trellis import ~/Downloads/paper.pdf refs.bib 10.1038/nature14539 \
    --collection "Thesis/Background" --tag to-read
trellis note vaswani:2017 "Read for the related work."   # adds to the note
trellis tag vaswani:2017 devlin:2018 --add transformers
trellis file vaswani:2017 --collection "Thesis/Background"
trellis highlight vaswani:2017 --page 2 --color green --note "Key claim" \
    "the words as they are in the PDF"
trellis outline vaswani:2017                # the PDF's table of contents
trellis outline vaswani:2017 --set < outline.json        # give it another
trellis collections                         # and trellis tags
trellis open vaswani:2017                   # show it in Trellis
trellis pick --annotations                  # choose a paper in a window, print it
```

`trellis import` takes PDFs, folders of PDFs, .bib and .ris files, and DOIs, arXiv ids or ISBNs, and adds them as the app's Import does: PDFs are looked up online (`--offline` skips that) and their annotations read, papers already in the library are skipped (`--replace` updates them), and PDFs are copied into the library folder, sorted and renamed as Settings say. It prints one line per paper, or JSON with `--json`.

`trellis highlight` finds the passage in the PDF's text, whatever its line breaks and hyphens, and highlights it in yellow or the `--color` you name. `trellis outline --set` takes a JSON list such as `[{"title": "1 Introduction", "page": 1, "level": 1}]`, where pages count from 1 and level 2 sits under level 1. Both keep what they make in your library; the PDF is not changed.

`trellis copy` uses `pbcopy` on macOS, `clip` on Windows, and `wl-copy` or `xclip` on Linux. On macOS, add a *Run Shell Script* action that runs `trellis pick --annotations` in **Shortcuts**, then send its output to Obsidian, Bear, Notion or the clipboard. The `trellisurl` template variable links back to the paper in Trellis.

## AI assistants

### The assistant panel

The panel on the right of the window asks a model from your [OpenCode Go](https://opencode.ai/go) subscription about your papers. It works through the `opencode` command-line tool on your computer, so there is no key to paste into Trellis:

1. Install [OpenCode](https://opencode.ai) and sign in with `opencode auth login`.
2. Open the panel with the button at the top right (⌥⌘A). **Settings → AI** shows whether it is connected, and lets you choose the tool if Trellis doesn't find it.
3. Add papers with the suggestion or paperclip in the panel, by dragging them in from the table, or with **Ask Assistant** in a paper's menu. Then ask.
4. Click a page, table, figure, section or equation named in an answer, like "Table 1" or "p. 4", to open the PDF there.
5. Ask for changes too: "highlight the main claims in green", "note the limitations", "make a table of contents". The answer says what was added and what couldn't be found, and <kbd>⌘Z</kbd> takes it back.

Paste a picture into the question, such as a screenshot of a figure, a copied image or an image file, to ask about what a PDF's text leaves out. A question can have up to 10. GLM-5.3 and DeepSeek V4 Pro can't see pictures; the other models can. Formulas in answers are drawn as mathematics, and **Copy** gives you their LaTeX.

The globe under the question lets the model search the web, and is on until you turn it off. It looks things up when you ask, or when the papers don't hold the answer, and links the pages it used.

A paper's details and the text of its PDF go along with your next question; scanned PDFs without text send only the details. Very long papers may lose their last pages, and Trellis says so. Chats are kept in your library, and are not synced; each one continues as a session of OpenCode's, and deleting a chat deletes that session too.

Your questions, the pictures in them and the papers' text are sent to OpenCode and the provider of the model you pick. Trellis doesn't list the models marked as contributor models, whose providers train on what they are sent. When it searches the web, its searches go to the search service OpenCode uses; if you haven't chosen one in OpenCode, OpenCode picks one.

Web search is the model's only tool: it can't read files, run commands or open web addresses. Highlights and tables of contents are written in its answer, and Trellis checks them against the text of the papers in the chat before adding them to your library. The model can't change or delete the highlights you have.

### Your own agent

Claude Code, Codex and other AI agents that can run commands work with your library through the Trellis [skill](skills/trellis/SKILL.md). It teaches the agent the `trellis` commands above and how to use them well: search before answering, cite with your citekeys and never invent references, give page numbers for claims, and write literature reviews and reading notes. The tool reads the same SQLite file as the app, so the app doesn't need to be running, and the app shows an agent's changes within a couple of seconds.

**Set it up from the app.** Open **Settings → AI**:

- **Install Skill** next to Claude Code or Codex saves the skill to `~/.claude/skills/trellis/SKILL.md` or `~/.codex/skills/trellis/SKILL.md`, with the path of this computer's `trellis` tool filled in. Press it again after updating Trellis to update the skill.
- For any other agent, **Copy Prompt** copies a message with the skill inside it. Send it to the agent, and it saves the skill where it keeps skills.

An agent can search, read, highlight and outline PDFs, cite, write paper notes, tag and file papers, and add papers by DOI, arXiv id or ISBN. Nothing it runs can delete anything.

## Configuration

| Variable | Purpose |
| --- | --- |
| `TRELLIS_DATA_DIR` | Library folder; defaults to the platform's folder above |
| `TRELLIS_APP` | Path of the app executable that `trellis pick` and `trellis open` start |
| `TRELLIS_LOG` | Log filter for the app, e.g. `debug` |

All other preferences live in the Settings window and are saved to `settings.toml` in the library folder.

## Architecture

```
crates/core   trellis-core   Model, SQLite store, search/sort, BibTeX & RIS, metadata services,
                             templates, export, PDF storage, Zotero import, backup, the
                             assistant's chats and its link to `opencode` (no UI)
crates/pdf    trellis-pdf    PDF metadata, page text, annotations and region images
crates/pdfdoc trellis-pdfdoc Opens, reads and renders PDFs with hayro, for trellis-pdf and the
                             reader
crates/cli    trellis-cli    The `trellis` command-line tool, which the skill has agents run
crates/reader trellis-reader The PDF reader in the tabs, on Rune
app           trellis-app    The Rune application (rune-kit components)
skills/trellis               The Trellis skill (the app puts it in the prompt it gives you)
```

- The interface is built with [Rune](https://github.com/anomalyco/rune), a GPU-rendered Rust UI framework, and its rune-kit components. Rune is pre-release, so it is pinned to one git revision.
- Network and PDF work runs on Rune's task pool and never blocks the interface.
- PDFs are read in pure Rust by hayro (pinned exactly, as it is pre-1.0). The reader draws pages with CoreGraphics on macOS and hayro elsewhere, keeps only the pages near the view, and lays a selectable text layer from hayro over each.
- Trellis is under the MIT licence, in [`LICENSE`](LICENSE), which every package includes.
- The binaries have third-party parts built in: fonts, icons, the data hayro and Rune carry, and about 160 Rust crates. Their licences are in [`assets/THIRD_PARTY_NOTICES.txt`](assets/THIRD_PARTY_NOTICES.txt), which every package includes. Run [`script/notices.py`](script/notices.py) after `Cargo.lock` changes to bring its list of crates up to date. The sections above that list are written by hand: check them when you update Rune, hayro or the icons.
- Each change is written to SQLite, and the in-memory library is then rebuilt from the database.
- All of Trellis’s own Rust code is written in Safe Rust. Every workspace crate and the app’s build script enforce `#![forbid(unsafe_code)]`. Third-party dependencies may use `unsafe`.
- The app executable is `TrellisApp` rather than `Trellis`. macOS file systems are case-insensitive, so `Trellis` and the `trellis` CLI can't sit in the same folder.

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                          # unit tests; no network needed
cargo test -p trellis-core -- --ignored         # live metadata lookups
script/icon.sh                                  # re-render AppIcon.icns from assets/icon.svg
```

### Translations

Every interface string is written in English and wrapped in `t!("…")`, or `tf!("… {n} …", n = …)` when it has values in it. The English text is the key in each `app/locales/<code>.toml`. `cargo test -p trellis-app` fails if a language is missing a string the code uses, keeps one it no longer uses, or drops a `{placeholder}`. To add a language, add its file and an entry in `LANGUAGES` in `app/src/i18n.rs`.

CI runs Clippy, the tests and a release package on macOS, Linux and Windows for every push and pull request (plus the formatting check on Linux), and uploads each platform's package as an artifact.
