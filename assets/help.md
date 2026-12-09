# Lattice Help

Lattice is a lightweight reference manager. It links your PDFs where they already live, fills in metadata from academic services, extracts the annotations you made in any PDF reader, and exports notes through your own templates.

## The window

- **Sidebar** — *Library* views (All Papers, Unfiled, Missing DOI, Missing PDF), your **Collections** (up to three levels) and colored **Tags**. Right-click a collection or tag to rename, recolor or delete it. Drag papers onto a collection or tag to file them; drag a collection onto another to nest it, or onto the thin line above a row to reorder.
- **Paper table** — click a column header to sort, drag its edge to resize, and right-click the table to show or hide columns. Shift- and ⌘-click select several papers.
- **Inspector** — *Metadata* (every field is editable; changes save when you leave the field) and *Annotations*.

## Keyboard

| Key | Action |
| --- | --- |
| Return | Open the PDF in your reader |
| Space | Quick Look |
| Delete | Delete the selected papers |
| ⌘F | Search |
| ⌘O | Import files |
| ⇧⌘D | Add via DOI |
| ⌘N | Manual add |
| ⌘R | Refresh metadata |
| ⇧⌘C | Copy as Markdown |
| ⌘, | Settings |

## Adding papers

Use **+** in the toolbar, or drop PDFs, folders (searched recursively), `.bib` or `.ris` files on the window. Papers added while a collection or tag is selected go into it. Lattice reads the PDF's DOI or arXiv id and asks Crossref, OpenAlex, Semantic Scholar, arXiv and DataCite (Open Library and Google Books for ISBNs) for the rest. When a paper is already in your library you choose **Skip** or **Replace**, optionally for the whole import.

## Annotations

Highlights, underlines, strikethroughs, notes, free text, squares and circles are read from the PDF whenever you open or preview it, or when the file changes. Square and circle annotations are exported as images.

## Export

Settings → Template holds two templates. `{{variable}}` substitutes a value and `{{#variable}}…{{/variable}}` renders only when the value is not empty. Notes export as `.md`, or as `.textbundle` when they carry annotation images.

## Automation

The `lattice` command-line tool sits next to the app (`Lattice.app/Contents/MacOS/lattice`):

```
lattice search attention
lattice render --citekey vaswani:2017 --annotations
lattice pick --annotations      # choose a paper in a picker window
lattice bibtex --citekey vaswani:2017
```

In Shortcuts, use *Run Shell Script* with one of these commands and pass the output to Obsidian, Bear, Notion or the clipboard. `lattice://paper/<id>` links (the `latticeurl` template variable) open a paper in Lattice.
