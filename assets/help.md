# Trellis Help

Trellis is a lightweight reference manager. It keeps a copy of your PDFs in its own folder, fills in metadata from academic services, extracts the annotations you made in any PDF reader, and exports notes through your own templates.

## The window

- **Sidebar** — *Library* views (All Papers, Unfiled, Missing DOI, Missing PDF), your **Collections** (up to three levels) and colored **Tags**. Right-click a collection or tag to rename, recolor or delete it. Drag papers onto a collection or tag to file them; drag a collection onto another to nest it, or onto the thin line above a row to reorder.
- **Paper table** — click a column header to sort, drag its edge to resize, and right-click the table to show or hide columns. Shift- and ⌘-click select several papers.
- **PDF tabs** — open a paper’s PDF (Enter, or click its Progress) and it opens in a tab in the window’s title bar, next to the library tab (which is named after the collection you are viewing), at the page where you stopped. Open as many as you like; middle-click or ⌘W closes a tab. ⌘F searches the PDF, and the outline button under the PDF shows its table of contents.
- **Highlights and notes** — select text in a PDF tab (drag, or double-click a word) and a menu appears: pick a color to highlight it, *Add Note* to highlight it and write a note, or *Copy*. Click a highlight to change its color, edit its note or delete it. Highlights are kept in your Trellis library, never written into the PDF, and appear in the inspector’s *Annotations* and in exported notes alongside the PDF’s own annotations.
- **Reading Progress** — the page shown in a paper’s tab, as a share of its pages. It is saved as you read and shown in the table, along the foot of each tab, and in the bar under the PDF.
- **Inspector** — *Metadata* (every field is editable; changes save when you leave the field) and *Annotations*.

## Keyboard

| Key | Action |
| --- | --- |
| Return | Open the PDF in a tab (or your chosen reader) |
| Delete | Delete the selected papers |
| ⌘Z / ⇧⌘Z | Undo / redo a change to the library |
| ⌘F | Search |
| ⌘O | Import files |
| ⇧⌘D | Add via DOI |
| ⌘N | Manual add |
| ⌘R | Refresh metadata |
| ⇧⌘C | Copy as Markdown |
| ⌘W | Close the PDF tab |
| ⌃Tab / ⇧⌘] | Next tab (⌃⇧Tab / ⇧⌘[ for the previous one) |
| ⌘1 | Show the library |
| ⌘, | Settings |

## Adding papers

Use **+** in the toolbar, or drop PDFs, folders (searched recursively), `.bib` or `.ris` files on the window. Papers added while a collection or tag is selected go into it. Trellis reads the PDF's DOI or arXiv id and asks Crossref, OpenAlex, Semantic Scholar, arXiv and DataCite (Open Library and Google Books for ISBNs) for the rest. When a paper is already in your library you choose **Skip** or **Replace**, optionally for the whole import.

Trellis copies every PDF into the `PDFs` folder in its library folder, and the paper opens that copy. The file you added stays where it is, unchanged, and can be moved or deleted without the paper losing its PDF. Settings → General shows the folder, chooses its subfolders and lists the PDFs that could not be copied, with a button to try them again. Those papers keep referring to the original file.

## Annotations

Highlights, underlines, strikethroughs, notes, free text, squares and circles are read from the PDF whenever you open or preview it, or when the file changes. Square and circle annotations are exported as images.

## Export

Settings → Template holds two templates. `{{variable}}` substitutes a value and `{{#variable}}…{{/variable}}` renders only when the value is not empty. Notes export as `.md`, or as `.textbundle` when they carry annotation images.

## Automation

The `trellis` command-line tool sits next to the app (`Trellis.app/Contents/MacOS/trellis`):

```
trellis search attention
trellis render --citekey vaswani:2017 --annotations
trellis pick --annotations      # choose a paper in a picker window
trellis bibtex --citekey vaswani:2017
trellis import paper.pdf --collection Inbox   # add PDFs, .bib/.ris files or DOIs
trellis read vaswani:2017 --from 3            # a PDF's text, 10 pages at a time
trellis highlight vaswani:2017 --page 2 "words from the PDF"
trellis outline vaswani:2017                  # a PDF's table of contents
```

In Shortcuts, use *Run Shell Script* with one of these commands and pass the output to Obsidian, Bear, Notion or the clipboard. `trellis://paper/<id>` links (the `trellisurl` template variable) open a paper in Trellis.

The assistant panel (⌥⌘A, or the button at the top right) answers questions about the papers you add to it, with your OpenCode Go subscription. It needs the `opencode` command-line tool, signed in with `opencode auth login`; Settings → AI shows whether it is connected. Click a page, table, figure, section or equation in an answer to open the PDF there. Paste a picture into the question to ask about a figure.

The assistant can change things too. Ask it to highlight passages, add notes or make a table of contents, and its answer says what it added; ⌘Z takes it back. A table of contents it made shows in place of the PDF’s own, and the ✕ above it brings that one back. The PDF file itself is never changed. The globe under the question turns web search on and off.

AI agents such as Claude Code and Codex use the same tool. In Settings → AI, **Install Skill** teaches them the commands, or **Copy Prompt** gives you a message that has any other agent install the skill.
