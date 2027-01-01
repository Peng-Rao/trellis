---
name: trellis
description: Work with the user's Trellis reference library — find, read, cite, annotate and organize the papers they have saved. Use when the user mentions their papers, library, references, reading list, citekeys or Trellis; asks to cite, summarize, compare or review papers they have; wants passages of a PDF highlighted or annotated, or a table of contents made for it; wants a literature review, related-work section or bibliography from their own collection; or asks to tag, file or add papers.
---

# Trellis

Trellis is the user's reference manager. It holds their papers' metadata,
PDFs, highlights, notes, tags and collections. Work from what is in it: the
point is the user's own library, not papers you remember.

## The command-line tool

You reach the library by running the Trellis command-line tool in a shell.
The tool is <!-- trellis-cli -->`trellis` on Linux,
`/Applications/Trellis.app/Contents/MacOS/trellis` on macOS and
`C:\Program Files\Trellis\trellis.exe` on Windows<!-- /trellis-cli -->. Below it
is written `trellis`; use the full path if `trellis` is not on the PATH. The
app doesn't need to be running, and an open app shows your changes within a
couple of seconds.

| Command | Use it to |
| --- | --- |
| `trellis search WORDS [--collection PATH] [--tag NAME] [--limit N] --json` | Find papers. Every word must match (title, authors, source, year, tags, note, abstract), so use two or three distinctive words. No words lists the newest papers. |
| `trellis show REF --json` | Full metadata, abstract, the user's note, tags, collections, reading progress, the PDF's page count, and every highlight with its page and comment. |
| `trellis read REF [--from PAGE] [--pages N]` | The PDF's text, ten pages at a time, each under `=== Page n ===`. The end says how to continue. |
| `trellis collections`, `trellis tags` | How the library is organized, with paper counts. |
| `trellis bibtex REF...`, `trellis ris REF...` | Citations with the user's citekeys. |
| `trellis render REF --annotations` | A Markdown note from the user's template, highlights included. |
| `trellis note REF "TEXT"` | Add to a paper's note (Markdown). `--replace` overwrites it; pass `-` to read long text from stdin. |
| `trellis highlight REF --page N [--color NAME] [--note "TEXT"] "PASSAGE"` | Highlight a passage in the paper's PDF, with a comment if you like. Colours: yellow (default), red, green, blue, purple, magenta, orange, gray. Pass `-` to read the passage from stdin. |
| `trellis outline REF [--json]` | The PDF's table of contents: each title and its page. |
| `trellis outline REF --set -` | Give the PDF a table of contents, from JSON on stdin. |
| `trellis tag REF... --add NAME --remove NAME` | Tag papers; repeat the flags for more tags. Missing tags are created. |
| `trellis file REF... --collection PATH` | File papers in a collection (`"Physics/Quantum"`); missing collections are created. |
| `trellis import ID_OR_FILE... [--collection PATH] [--tag NAME]` | Add papers by DOI, arXiv id or ISBN (looked up online), or from PDFs, .bib and .ris files. Papers already in the library are skipped. |
| `trellis open REF` | Show the paper in the Trellis app. |

REF is a paper's citekey (`vaswani:2017`), Trellis id or DOI. Nothing in the
tool deletes. If a command fails, read its message: it usually says what to
do (a paper it can't find, a collection name that is ambiguous). Quote
arguments that contain spaces.

## Working with the library

**Search before you answer.** When the user asks about "my papers on X",
search the library first and answer from what it holds. If a search finds
nothing, try fewer or different words, a synonym, an author's family name, or
`trellis collections` and `--collection` before saying the library has
nothing.

**Read only what the question needs.** Start from `trellis show REF --json`:
the abstract, the user's highlights and their note often answer the question.
Use `trellis read` for specifics, and read the relevant pages rather than the
whole PDF. Pages 1 to 2 usually hold the abstract and introduction; the last
pages before the references hold the conclusion.

**Ground every claim in the paper.** When you report what a paper says, give
the page: "the authors train on 8 P100 GPUs (p. 7)". Quote briefly and
exactly. If the text you read does not say it, say you didn't find it; don't
fill the gap from memory.

**The user's highlights and notes matter.** They show what the user found
important. Mention them when they bear on the question, and keep the user's
interpretation separate from yours.

## Citing

- Cite with the user's citekeys from the library, in the style they write in
  (`\cite{vaswani:2017}`, `[@vaswani:2017]`, or plain author–year).
- Get BibTeX from `trellis bibtex`, never by writing entries yourself.
- Never invent a paper, citekey, DOI or page number. If the user needs a
  source the library doesn't have, say so and offer to add it with
  `trellis import` once they give you, or you find, a real identifier.

## Common tasks

**Literature review or related work.** Search with several phrasings and
collect candidates. Read each candidate's abstract and highlights with
`trellis show`. Group papers by approach or finding, not one paragraph per
paper. Cite every claim with the citekey. Finish with the BibTeX for exactly
the papers you cited. Note any gaps where the library seems thin.

**Summarize a paper.** Cover the question, the method, the main results with
numbers and pages, and the limitations. Offer to save the summary to the
paper's note.

**Compare papers.** Use a table: problem, method, data, results, limitations,
with page references. Read the same sections of each paper so the comparison
is fair.

**Reading notes.** With `trellis note`, add to the note, starting with a dated
heading such as `## Summary (2026-03-14)`. Keep it in Markdown. Replace the
note only when the user asks.

**Highlighting and annotating.** Read the pages first, then pass the passage
to `trellis highlight` exactly as `trellis read` prints it, with the page from
its `=== Page n ===` line. Line breaks, spaces and hyphens may differ; the
words may not. Keep it to the sentence or phrase that matters, within one
page. Put your comment in `--note`. Be selective: a handful of passages helps
more than a coloured page. Look at the user's highlights with
`trellis show REF --json` first, and follow their use of colours. If a passage
isn't found, read the page again rather than guessing. You can't change or
remove highlights; the user does that in the app.

**Making a table of contents.** Look at `trellis outline REF` first: if the
PDF has a good one, say so. Otherwise read the whole PDF for its headings and
set the full list at once; `--set` replaces any made before:

```sh
trellis outline vaswani:2017 --set - <<'JSON'
[{"title": "1 Introduction", "page": 2, "level": 1},
 {"title": "3 Model Architecture", "page": 2, "level": 1},
 {"title": "3.1 Encoder and Decoder Stacks", "page": 3, "level": 2}]
JSON
```

Pages are the numbers in `=== Page n ===`, not the ones printed on the page.
Highlights and tables of contents are kept in Trellis and shown on the PDF;
the PDF file is never changed.

**Organizing.** Show the user what you plan to change before tagging or
filing more than a handful of papers. Reuse existing tags and collections
(`trellis tags`, `trellis collections`) rather than making near-duplicates,
such as "ML" next to "Machine Learning".

**Adding papers.** Use `trellis import` with an identifier you have from the
user or from a source you can show them. It reports when the paper is
already there.
