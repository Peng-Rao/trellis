---
name: trellis
description: Work with the user's Trellis reference library — find, read, cite, annotate and organize the papers they have saved. Use when the user mentions their papers, library, references, reading list, citekeys or Trellis; asks to cite, summarize, compare or review papers they have; wants a literature review, related-work section or bibliography from their own collection; or asks to tag, file or add papers.
---

# Trellis

Trellis is the user's reference manager. It holds their papers' metadata,
PDFs, highlights, notes, tags and collections. Work from what is in it: the
point is the user's own library, not papers you remember.

## Tools

When Trellis is connected as an MCP server you have these tools:

| Tool | Use it to |
| --- | --- |
| `search_papers` | Find papers. Every word must match (title, authors, source, year, tags, note, abstract), so use two or three distinctive words, and filter by `collection` or `tag`. No query lists the newest papers. |
| `get_paper` | Full metadata, abstract, the user's note, tags, collections, reading progress, page count, and every highlight with its page and comment. |
| `read_paper` | The PDF's text, ten pages per call by default. It says where to continue. |
| `list_collections`, `list_tags` | How the library is organized. |
| `export_citations` | BibTeX (default), RIS, or Markdown rendered with the user's note template. |
| `set_note` | Write to a paper's note. Appends unless `mode` is `replace`. |
| `tag_papers`, `add_to_collection` | Organize papers; missing tags and collections are created. |
| `add_paper` | Add a paper by DOI, arXiv id or ISBN; metadata is looked up online. |

Name a paper by its citekey (`vaswani:2017`), Trellis id or DOI. The change
tools never delete anything, but the user can turn them off in Trellis →
Settings → AI; if a change is refused, tell the user rather than retrying.

## Working with the library

**Search before you answer.** When the user asks about "my papers on X",
search the library first and answer from what it holds. If a search finds
nothing, try fewer or different words, a synonym, an author's family name, or
`list_collections` and a collection filter before saying the library has
nothing.

**Read only what the question needs.** Start from `get_paper`: the abstract,
the user's highlights and their note often answer the question. Use
`read_paper` for specifics, and read the relevant pages rather than the whole
PDF. Page 1 to 2 usually hold the abstract and introduction; the last pages
before the references hold the conclusion.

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
- Get BibTeX from `export_citations`, never by writing entries yourself.
- Never invent a paper, citekey, DOI or page number. If the user needs a
  source the library doesn't have, say so and offer to add it with
  `add_paper` once they give you, or you find, a real identifier.

## Common tasks

**Literature review or related work.** Search with several phrasings and
collect candidates. Read each candidate's abstract and highlights through
`get_paper`. Group papers by approach or finding, not one paragraph per
paper. Cite every claim with the citekey. Finish with the BibTeX for exactly
the papers you cited. Note any gaps where the library seems thin.

**Summarize a paper.** Cover the question, the method, the main results with
numbers and pages, and the limitations. Offer to save the summary to the
paper's note.

**Compare papers.** Use a table: problem, method, data, results, limitations,
with page references. Read the same sections of each paper so the comparison
is fair.

**Reading notes.** With `set_note`, append, and start with a dated heading
such as `## Summary (2026-03-14)`. Keep it in Markdown. Replace the note only
when the user asks.

**Organizing.** Show the user what you plan to change before tagging or
filing more than a handful of papers. Reuse existing tags and collections
(`list_tags`, `list_collections`) rather than making near-duplicates, such as
"ML" next to "Machine Learning".

**Adding papers.** Use `add_paper` with an identifier you have from the user
or from a source you can show them. It reports when the paper is already
there.

## Without the MCP server

If the tools above are not available but you can run shell commands, the
Trellis command-line tool reads the same library:

```bash
trellis search attention transformer --json   # find papers
trellis show vaswani:2017 --json               # one paper
trellis bibtex vaswani:2017 devlin:2018        # BibTeX
trellis render vaswani:2017 --annotations      # Markdown note with highlights
trellis open vaswani:2017                      # show it in the app
trellis import paper.pdf 10.1038/nature14539 --collection Inbox --tag to-read
```

The tool is <!-- trellis-cli -->`trellis` on Linux,
`/Applications/Trellis.app/Contents/MacOS/trellis` on macOS and
`C:\Program Files\Trellis\trellis.exe` on Windows<!-- /trellis-cli -->. It only
reads, except for `open` and `import`, which adds PDFs, .bib/.ris files and
DOIs, arXiv ids or ISBNs to the library. To connect the MCP server, the user can open
Trellis → Settings → AI.
