# Changelog

All notable changes to Trellis are recorded here. Versions follow
[Semantic Versioning](https://semver.org).

## [0.4.1] - 2027-01-01

### Added
- **Paste pictures** into a question to the assistant: a screenshot of a figure, a copied image, or copied PNG, JPEG, WebP and GIF files. They show above your question, where ✕ takes one out again, and are kept with the chat. GLM-5.3 and DeepSeek V4 Pro can't see pictures; the other models can.
- **Formulas** in the assistant's answers are drawn as mathematics instead of LaTeX code. One that is wider than the panel scrolls sideways, and **Copy** still gives you the LaTeX.
- Trellis reopens with the PDF tabs you had open, each at the page where you stopped.
- The assistant can **search the web**. It looks things up when you ask or when the papers don't hold the answer, and links the pages it used. The globe under the question turns this off and on. Searches go through OpenCode to the search service it uses.
- The assistant can **highlight passages and add notes** in the PDFs you add to a chat, and **make a table of contents** for a PDF that lacks a good one. Just ask: "highlight the main claims" or "make an outline". Its answer says what it added and what it couldn't find in the PDF, ⌘Z takes all of it back in one step, and it can't change or delete the highlights you have.
- A table of contents made this way shows in the reader in place of the PDF's own; the ✕ above it brings the PDF's own back. Like highlights, it is kept in your library and syncs, and the PDF file is never changed.
- `trellis highlight` and `trellis outline` do the same from the command line, and the Trellis skill teaches them to Claude Code, Codex and other agents. If you installed the skill before, press **Update Skill** in Settings → AI.
- Trellis's own licence, MIT, and those of the fonts, icons and open-source code built into it come with every package, in `LICENSE.txt` and `THIRD_PARTY_NOTICES.txt`: beside the program on Linux and Windows, and in `Contents/Resources` inside Trellis.app on macOS.

### Changed
- Trellis now **keeps a copy of every PDF in its own folder**, `PDFs` in the library folder, however you add it: dropped on the window, chosen, moved from Zotero, synced from another Mac, or imported with `trellis import`. Moving or deleting the file you added no longer leaves the paper without its PDF.
- The PDFs your library already refers to are **copied in when you first open this version**. The originals stay where they are, unchanged, and highlights, notes, tables of contents and reading positions stay with their papers. If a file is missing or can't be copied, its paper is left as it was; Trellis tells you which ones and why, and Settings → General lists them with a **Try Again** button. On a Mac, copies on the same disk take almost no extra space.
- Papers open Trellis's copy from now on, in the built-in reader and in the one you choose. Annotations you add to the original file in another app no longer show in Trellis.
- Settings → General has a **PDFs** group in place of Organize PDFs, with the folder and how new PDFs are sorted into subfolders. Choosing another folder, moving files instead of copying them, and organizing on import are gone, as every PDF is copied. **Rename PDF** and **Organize PDF** in a paper's menu change Trellis's copy, never your original.
- Deleting papers together with their PDFs moves only Trellis's copies to the Trash, never your originals, and never a PDF another paper uses.
- With sync on, each Mac keeps its own copies of the PDFs, so papers open without waiting for iCloud Drive.

### Fixed
- Replacing a paper you already have with an import whose PDF is missing keeps the PDF the paper had.
- Syncing a PDF from a Linux computer keeps the time the file was last changed, so an older version no longer passes for the newer one.

### Download

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ (Apple silicon) | `Trellis-0.4.1-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-0.4.1-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_0.4.1_amd64.deb`: `sudo apt install ./trellis_0.4.1_amd64.deb` | `Trellis-0.4.1-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-0.4.1-windows-x64-setup.exe` | `Trellis-0.4.1-windows-x64.zip` |

The builds are not code-signed yet: on macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. `SHA256SUMS.txt` lists every file's checksum.

## [0.4.0] - 2026-12-24

### Added
- An **assistant** in a panel on the right of the window answers questions about your papers with your OpenCode Go subscription. Add papers from the selection, by dragging them in, or with **Ask Assistant** in a paper's menu, and it reads their PDFs' text and names the pages its answers rest on. The button at the top right (⌥⌘A) opens and closes the panel, in the library and beside a PDF. Your chats are kept, so you can go back to one and carry on.
- The assistant uses the `opencode` command-line tool on your computer, with its sign-in and models; Trellis has no key or password of its own. Settings → AI shows whether it is connected. Your questions and the text of the papers in a chat go to OpenCode and the model's provider. The model can read what you add and answer, nothing else: it has no access to your files or library.
- Pages, tables, figures, sections and equations named in the assistant's answers are **links**: click "Table 1" or "p. 4" and the PDF opens there, with the caption, heading or equation outlined.

### Fixed
- Trellis reopens with the layout you left. Closing the sidebar with its button or ⇧⌘B was forgotten; the inspector's tab, folded collections, and whether PDFs show their table of contents and notes are now remembered too.

### Download

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ (Apple silicon) | `Trellis-0.4.0-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-0.4.0-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_0.4.0_amd64.deb`: `sudo apt install ./trellis_0.4.0_amd64.deb` | `Trellis-0.4.0-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-0.4.0-windows-x64-setup.exe` | `Trellis-0.4.0-windows-x64.zip` |

The builds are not code-signed yet: on macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. `SHA256SUMS.txt` lists every file's checksum.

## [0.3.1] - 2026-12-23

### Added
- A sync button at the top right of the window, in the library and beside PDF tabs: click it to sync right away and see how it went. It turns red when syncing fails, and opens Settings → Sync while sync is off.
- The inspector shows when a paper was added and when its details were last modified, under **Date Added** and **Modified**.
- **Undo and redo** (⌘Z, ⇧⌘Z, also in the Edit menu) for what you change in the library: edits to a paper's details and notes, ratings, collections and tags, highlights, filing and dragging, and deleting papers, collections or tags, which come back with their highlights, tags and reading position. In a text field the keys still undo your typing. Imports, metadata refreshes, renaming or moving PDFs, and changes from sync are not undone.
- The reader shows your highlights and notes in a **Notes** panel beside the pages, in reading order. Click one to jump to it; its pencil edits it. The panel opens by itself when a paper has highlights, and the toolbar's notes button shows or hides it.
- `trellis read`, `note`, `tag`, `file`, `collections` and `tags`: read a PDF's text, write paper notes, tag and file papers, and list how the library is organized, from the command line. `trellis search` takes `--collection` and `--tag`, `trellis show --json` adds the abstract, note, reading progress and highlights, and papers can be named by DOI too.
- Settings → AI installs the Trellis skill for Claude Code or Codex in one click.
- The inspector shows a preview of the paper's first page at the top; click it to open the PDF.
- `trellis import` adds papers from the command line: PDFs, folders of PDFs, .bib and .ris files, and DOIs, arXiv ids or ISBNs, into a collection and with tags if you like. It works like Import in the app: PDFs are looked up online and their annotations read, papers already in the library are skipped (or updated with `--replace`), and PDFs are organized or renamed as Settings say.

### Changed
- Trellis reopens on the collection, tag or smart view you had selected, instead of All Papers.
- The table's **Reading Progress** column is now **Progress** and shows just the percentage, in a narrower column; click it to open the PDF, as before.
- Refreshing metadata reads the paper's PDF again, as importing it does: identifiers the paper lacks, a book's ISBN from its copyright page, and the names on its first pages, which confirm a book whose saved title differs from its catalogue title.
- AI agents work with the library through the Trellis skill and the `trellis` command-line tool instead of an MCP server. The skill teaches them the commands; they can do everything they could before and still never delete anything. Update the skill from Settings → AI, and remove `trellis` from your agents' MCP servers (for Claude Code: `claude mcp remove trellis`).
- The inspector labels the journal's impact **IF**, as the table does, so the label no longer runs into the number.

### Fixed
- The first-page preview in the inspector no longer turns blank after you open a PDF and go back to the library.
- Refreshing a paper's metadata checks the DOI, arXiv id or ISBN it was saved with against its title, even a two-word one. An identifier that names another work is dropped, with the journal, issue, pages and abstract it brought in, so a wrong record no longer comes back on every refresh.
- Papers can be dragged from the table onto a collection or tag in the sidebar again, to file or tag them; drag a selection to move all of it. Dragged out of the collection you are viewing into another, papers move rather than staying in both; hold ⌥ to keep them in both. Collections can be dragged again too: onto another collection to nest them, between two to reorder them, or onto the Collections heading to bring one back to the top level.
- With a PDF open, the library no longer spends a row on the sidebar button under the tabs: the button sits in the tab bar.
- On macOS the window buttons line up with the sidebar button when no PDF is open; they sat a few points higher. The tab bar is now as tall as the library's title bar.
- Importing a PDF that is already in the library skips it, even when its title is too short to recognize it by.

### Removed
- `trellis mcp`, the MCP server, and the **Let assistants change the library** switch in Settings → AI.

### Download

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ (Apple silicon) | `Trellis-0.3.1-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-0.3.1-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_0.3.1_amd64.deb`: `sudo apt install ./trellis_0.3.1_amd64.deb` | `Trellis-0.3.1-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-0.3.1-windows-x64-setup.exe` | `Trellis-0.3.1-windows-x64.zip` |

The builds are not code-signed yet: on macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. `SHA256SUMS.txt` lists every file's checksum.

## [0.3.0] - 2026-12-20

### Changed
- PDFs are read and rendered by [hayro](https://github.com/LaurenzV/hayro), a PDF engine written in Rust, instead of Google's PDFium. Trellis no longer ships a PDF library beside the app, and the reader draws several pages at once instead of one after another.
- The interface runs on [Rune](https://github.com/anomalyco/rune), a GPU-rendered Rust UI framework. Menus and context menus are the system's own, and the Settings and Help windows share the library window's state, so a change in one shows at once in the other. Building Trellis now needs Rust 1.100 or later.
- The PDF reader is rebuilt on Rune. On macOS pages are drawn by the system (CoreGraphics); text selects and copies like any text in the app; selecting text offers highlight colours, Add Note and Copy in a bar floating just above it; a highlight under the pointer lights up before you click it. The reader keeps only the pages near the view and holds each PDF in memory once, so long PDFs use much less memory.
- Trellis is safe Rust throughout: every part of it forbids `unsafe` code.

### Removed
- Dragging papers onto collections and tags, and reordering collections and tags by dragging, for now. Use a paper's context menu or the inspector to file it.
- Quick Look. Press <kbd>Return</kbd> to read a paper in a tab instead; the Space key no longer does anything in the paper list.
- Returning memory to the system right after a PDF tab closes. macOS and Linux now keep freed memory cached for reuse, so Activity Monitor may show Trellis using more memory after closing large PDFs; the system reclaims it when it needs it.

### Download

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ (Apple silicon) | `Trellis-0.3.0-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-0.3.0-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_0.3.0_amd64.deb`: `sudo apt install ./trellis_0.3.0_amd64.deb` | `Trellis-0.3.0-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-0.3.0-windows-x64-setup.exe` | `Trellis-0.3.0-windows-x64.zip` |

The builds are not code-signed yet: on macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. `SHA256SUMS.txt` lists every file's checksum.

## [0.2.3] - 2026-12-14

### Added
- An IF column shows each paper's journal impact, sortable like the others: OpenAlex's two-year mean citedness, an open equivalent of the (licensed) Journal Impact Factor. Trellis looks journals up in the background and keeps the numbers for a month. The inspector shows the impact and the journal's h-index.

### Changed
- PDF tabs open zoomed the way you last left one: fit width, fit page, or the same zoom, also after Trellis restarts.
- macOS reads PDFs through PDFium, as Linux and Windows do, instead of Apple's PDFKit. PDFKit sometimes read no title, author or highlighted text where PDFium does.
- Trellis's code is safe Rust but for three small modules that call operating-system and PDFium APIs no safe binding covers; the compiler refuses `unsafe` anywhere else.

### Fixed
- Highlights imported on Linux and Windows keep their colour. Most came in black: PDFium reports an annotation's own colour only once its appearance stream is set aside.

### Download

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ (Apple silicon) | `Trellis-0.2.3-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-0.2.3-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_0.2.3_amd64.deb`: `sudo apt install ./trellis_0.2.3_amd64.deb` | `Trellis-0.2.3-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-0.2.3-windows-x64-setup.exe` | `Trellis-0.2.3-windows-x64.zip` |

The builds are not code-signed yet: on macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. `SHA256SUMS.txt` lists every file's checksum.

## [0.2.2] - 2026-12-12

### Added
- Adjust the interface font size in Settings → General. Changes take effect immediately and persist across launches.
- Books are recognised by their ISBN. Importing a long PDF reads the ISBN from its copyright page and looks the book up in Open Library and Google Books. Books and chapters show an ISBN field in the inspector.
- Sync through iCloud Drive. Turn it on in Settings → Sync and every Mac that does keeps the same library: papers, notes, tags, collections, highlights and reading positions. PDFs are copied into the sync folder so every Mac can open them. When the same paper changes on two Macs, the later change wins. Any folder a sync service mirrors works instead of iCloud Drive.

### Changed
- Trellis opens where you left it: the window's size and position, whether it was maximized or full screen, and the widths of the sidebar and inspector. If its display is no longer connected, the window opens centred on the main one.

### Fixed
- Changing a rating, editing a note or linking a PDF preserves other fields edited concurrently by another process.
- Restoring a backup pauses sync. When you turn sync back on, earlier deletions no longer remove restored records.
- Deleting a paper no longer makes background sync erase its PDF copy. The Trash option still moves the linked file to the Trash.
- A PDF is no longer matched to an unrelated work that only shares its title. A match found by title alone now needs one of its authors to be the PDF's author or to appear on the PDF's first pages; a book whose cover said "Practice Makes Perfect" had been given a magazine column's record.
- Pressing Space to preview a paper with Quick Look no longer crashes Trellis.

### Upgrading
- 0.2.2 updates the library's format when it first opens it, and earlier versions of Trellis can no longer open the library afterwards; their `trellis` command-line tool can still read it. Install 0.2.2 on every Mac that syncs.

### Download

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ (Apple silicon) | `Trellis-0.2.2-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-0.2.2-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_0.2.2_amd64.deb`: `sudo apt install ./trellis_0.2.2_amd64.deb` | `Trellis-0.2.2-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-0.2.2-windows-x64-setup.exe` | `Trellis-0.2.2-windows-x64.zip` |

The builds are not code-signed yet: on macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. `SHA256SUMS.txt` lists every file's checksum.

## [0.2.1] - 2026-12-11

### Fixed
- Open PDF tabs use far less memory. Only the tab on screen keeps its pages rendered; a hidden tab frees them and draws them again, at the same page, when shown. With five long PDFs open, Trellis used 738 MB and now uses 283 MB, about what one tab used before.
- Memory freed by closing PDF tabs goes back to the system right away on macOS and Linux, rather than staying counted against Trellis.

### Download

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ (Apple silicon) | `Trellis-0.2.1-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-0.2.1-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_0.2.1_amd64.deb`: `sudo apt install ./trellis_0.2.1_amd64.deb` | `Trellis-0.2.1-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-0.2.1-windows-x64-setup.exe` | `Trellis-0.2.1-windows-x64.zip` |

The builds are not code-signed yet: on macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. `SHA256SUMS.txt` lists every file's checksum.

## [0.2.0] - 2026-12-11

Trellis now works with AI assistants and speaks seven languages.

### Added
- AI assistants can use your library. `trellis mcp` is a Model Context Protocol server for Claude, ChatGPT/Codex, Cursor and others. Assistants can search papers, read their PDFs page by page, see highlights and notes, and export BibTeX, RIS or Markdown. If you allow it, they can also write notes, tag and file papers, and add papers by DOI, arXiv id or ISBN. They can never delete anything.
- A Trellis skill teaches your agent to answer from your library, cite with your citekeys and give page numbers.
- Settings → AI sets up the MCP server for Claude Code, Codex, Claude Desktop and Cursor. It gives you a prompt to send your agent, which installs the skill, and has a switch to make assistants read-only.
- The app shows changes made by assistants or scripts within a couple of seconds.
- Each paper type has its own coloured icon in the table and the inspector.
- The interface is available in Simplified Chinese, Traditional Chinese, Japanese, German, French and Spanish, besides English. Trellis follows the system language; Settings → General → Language picks another, and the switch is immediate. The PDF viewer is translated too.

### Fixed
- Table headers are padded, and Volume, Issue and Pages each get their own row in the inspector.

### Download

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ (Apple silicon) | `Trellis-0.2.0-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-0.2.0-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_0.2.0_amd64.deb`: `sudo apt install ./trellis_0.2.0_amd64.deb` | `Trellis-0.2.0-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-0.2.0-windows-x64-setup.exe` | `Trellis-0.2.0-windows-x64.zip` |

The builds are not code-signed yet: on macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. `SHA256SUMS.txt` lists every file's checksum.

## [0.1.1] - 2026-12-10

### Fixed
- The inspector no longer clips a long title or abstract the first time a paper is selected.

### Download

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ (Apple silicon) | `Trellis-0.1.1-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-0.1.1-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_0.1.1_amd64.deb`: `sudo apt install ./trellis_0.1.1_amd64.deb` | `Trellis-0.1.1-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-0.1.1-windows-x64-setup.exe` | `Trellis-0.1.1-windows-x64.zip` |

The builds are not code-signed yet: on macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. `SHA256SUMS.txt` lists every file's checksum.

## [0.1.0] - 2026-12-10

The first release of Trellis, a lightweight reference manager for macOS, Linux and Windows.

### Download

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 14+ (Apple silicon) | `Trellis-0.1.0-macos-arm64.dmg`: open it and drag Trellis to Applications | `Trellis-0.1.0-macos-arm64.zip` |
| Linux x64 (Debian, Ubuntu) | `trellis_0.1.0_amd64.deb`: `sudo apt install ./trellis_0.1.0_amd64.deb` | `Trellis-0.1.0-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-0.1.0-windows-x64-setup.exe` | `Trellis-0.1.0-windows-x64.zip` |

The builds are not code-signed yet: on macOS, right-click Trellis and choose **Open** the first time; on Windows, choose **More info → Run anyway** in SmartScreen. `SHA256SUMS.txt` lists every file's checksum.

### Library
- Three-column window: sidebar, paper table and inspector.
- Smart views (All Papers, Unfiled, Missing DOI, Missing PDF), collections nested up to three levels, and coloured tags; file papers by dragging.
- Sortable, resizable columns, including Rating and Reading Progress; columns fit the window.
- Search by title, author, source, year or citekey, ignoring accents.

### Adding papers
- Import PDFs, folders, BibTeX and RIS files by dropping them on the window.
- Add papers from a DOI, an arXiv id or an ISBN, or by hand.
- Metadata from Crossref, OpenAlex, Semantic Scholar, arXiv and DataCite (plus Open Library and Google Books for ISBNs), merged field by field and checked against the PDF's own title.
- One-step migration from Zotero.

### Reading
- PDFs open in tabs beside the library, at the page where you stopped, rendered with PDFium.
- The PDF's outline, find-in-PDF, and reading progress in the table, under each tab and in the reader.
- Select text or double-click a word to highlight it in one of eight colours or attach a note; click a highlight to edit or delete it. Highlights are kept in the library, never written into the PDF.
- Annotations made in any other PDF reader are read too: highlights, underlines, strikethroughs, notes, free text, squares and circles (as images).

### Notes and export
- Templates turn papers and annotations into Markdown or TextBundle notes.
- BibTeX export with citekey patterns and selectable fields, RIS export, and copying any format to the clipboard.
- Optional organizing of PDFs into one folder, renamed from a template.
- The `trellis` command-line tool, `trellis://` links, and a paper picker for Apple Shortcuts.
- Library backup to a zip file and restore.
