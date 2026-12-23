//! What the commands that look into papers and organize them do, apart from
//! parsing arguments: finding papers by id, citekey or DOI, reading their
//! PDFs' text, and writing notes, tags and collections. Nothing here deletes.
//!
//! The Trellis skill teaches AI agents these commands, so their messages say
//! what to do next.

use std::collections::HashSet;

use serde_json::{Value, json};
use trellis_core::db::Database;
use trellis_core::export;
use trellis_core::identifiers::normalize_doi;
use trellis_core::library::{Filter, Library, Sort, SortKey};
use trellis_core::model::{CollectionId, Paper, PaperId, TagId};
use trellis_core::store::Store;

/// Pages `trellis read` prints by default, and at most.
pub const PAGES_DEFAULT: usize = 10;
pub const PAGES_MAX: usize = 40;
/// Characters `trellis read` prints before stopping at a page break.
const TEXT_BUDGET: usize = 120_000;

/// A paper by id, citekey or DOI.
pub fn resolve<'a>(lib: &'a Library, reference: &str) -> Result<&'a Paper, String> {
    let r = reference.trim();
    if let Ok(id) = uuid::Uuid::parse_str(r)
        && let Some(p) = lib.paper(id)
    {
        return Ok(p);
    }
    if let Some(p) = lib.find_by_citekey(r) {
        return Ok(p);
    }
    let doi = normalize_doi(r).to_lowercase();
    if doi.starts_with("10.")
        && let Some(p) = lib
            .papers
            .iter()
            .find(|p| !p.doi.is_empty() && normalize_doi(&p.doi).to_lowercase() == doi)
    {
        return Ok(p);
    }
    Err(format!(
        "no paper with the id, citekey or DOI “{r}”; find it with trellis search"
    ))
}

/// Several papers, each once, in the order given.
pub fn resolve_all<'a>(lib: &'a Library, refs: &[String]) -> Result<Vec<&'a Paper>, String> {
    if refs.is_empty() {
        return Err("name at least one paper by id, citekey or DOI".into());
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for r in refs {
        let p = resolve(lib, r)?;
        if seen.insert(p.id) {
            out.push(p);
        }
    }
    Ok(out)
}

/// A collection by path ("A/B") or, when unambiguous, by name alone.
pub fn find_collection(lib: &Library, name: &str) -> Result<Option<CollectionId>, String> {
    let wanted = name.trim().trim_matches('/');
    if let Some(c) = lib
        .collections
        .iter()
        .find(|c| lib.collection_path(c.id).eq_ignore_ascii_case(wanted))
    {
        return Ok(Some(c.id));
    }
    let by_name: Vec<_> = lib
        .collections
        .iter()
        .filter(|c| c.name.eq_ignore_ascii_case(wanted))
        .collect();
    match by_name.as_slice() {
        [] => Ok(None),
        [c] => Ok(Some(c.id)),
        many => Err(format!(
            "more than one collection is called “{wanted}”: {}; give the full path",
            many.iter()
                .map(|c| format!("“{}”", lib.collection_path(c.id)))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Finds the collection at `path`, creating the missing ones along it.
pub fn ensure_collection(store: &mut Store, path: &str) -> Result<CollectionId, String> {
    if let Some(id) = find_collection(&store.lib, path)? {
        return Ok(id);
    }
    let mut parent: Option<CollectionId> = None;
    for part in path.split('/').map(str::trim).filter(|s| !s.is_empty()) {
        let existing = store
            .lib
            .child_collections(parent)
            .into_iter()
            .find(|c| c.name.eq_ignore_ascii_case(part))
            .map(|c| c.id);
        parent = Some(match existing {
            Some(id) => id,
            None => store
                .create_collection(part, parent)
                .map_err(|e| e.to_string())?,
        });
    }
    parent.ok_or_else(|| "the collection needs a name".to_string())
}

/// The papers matching `query`, in `collection` and with `tag` when given:
/// by relevance, or newest first without a query.
pub fn search(
    lib: &Library,
    query: &str,
    collection: Option<&str>,
    tag: Option<&str>,
) -> Result<Vec<PaperId>, String> {
    let filter = match collection {
        Some(name) => Filter::Collection(
            find_collection(lib, name)?
                .ok_or_else(|| format!("no collection called “{name}”; see trellis collections"))?,
        ),
        None => Filter::All,
    };
    let tag: Option<TagId> = match tag {
        Some(name) => Some(
            lib.tag_by_name(name)
                .map(|t| t.id)
                .ok_or_else(|| format!("no tag called “{name}”; see trellis tags"))?,
        ),
        None => None,
    };
    let sort = if query.trim().is_empty() {
        Sort {
            key: SortKey::DateAdded,
            ascending: false,
        }
    } else {
        Sort::default()
    };
    Ok(lib
        .view(filter, query, sort)
        .into_iter()
        .filter(|id| {
            tag.is_none_or(|t| {
                lib.paper(*id)
                    .is_some_and(|p| lib.matches(p, Filter::Tag(t)))
            })
        })
        .collect())
}

/// One line of a list of papers, as JSON.
pub fn summary(p: &Paper, lib: &Library) -> Value {
    json!({
        "id": p.id,
        "citekey": p.citekey,
        "title": p.title,
        "authors": p.authors.iter().map(|a| a.display()).collect::<Vec<_>>(),
        "year": p.year,
        "source": p.journal,
        "type": p.paper_type.key(),
        "doi": p.doi,
        "hasPdf": p.pdf_path.as_ref().is_some_and(|f| f.exists()),
        "tags": lib.tags_of(p.id).iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
        "collections": lib.collections_of(p.id).iter().map(|c| lib.collection_path(c.id)).collect::<Vec<_>>(),
    })
}

/// Everything Trellis knows about a paper: metadata, abstract, the user's
/// note, reading progress, the PDF and its page count, and every highlight
/// and annotation with its page and comment.
pub fn details(db: &Database, lib: &Library, p: &Paper) -> Result<Value, String> {
    let annotations = db.paper_annotations(p.id).map_err(|e| e.to_string())?;
    let pdf = p.pdf_path.as_ref().map(|path| {
        let exists = path.exists();
        let pages = exists
            .then(|| trellis_pdf::text(path, 0, 0).ok().map(|t| t.page_count))
            .flatten();
        json!({"path": path, "exists": exists, "pages": pages})
    });
    let progress = lib
        .reading_positions
        .get(&p.id)
        .map(|pos| json!({"page": pos.page, "of": pos.total, "percent": pos.percent()}));
    let mut v = summary(p, lib);
    for (key, value) in [
        ("volume", &p.volume),
        ("issue", &p.issue),
        ("pages", &p.pages),
        ("publisher", &p.publisher),
        ("isbn", &p.isbn),
        ("arxiv", &p.arxiv_id),
        ("url", &p.url),
        ("abstract", &p.abstract_text),
        ("note", &p.note),
    ] {
        v[key] = json!(value);
    }
    v["rating"] = json!(p.rating);
    v["readingProgress"] = json!(progress);
    v["pdf"] = json!(pdf);
    v["trellisUrl"] = json!(export::trellis_url(p.id));
    v["annotations"] = json!(
        annotations
            .iter()
            .map(|a| json!({
                "page": a.page_display(),
                "kind": a.kind.label(),
                "text": a.text,
                "comment": a.comment,
                "color": a.color,
            }))
            .collect::<Vec<_>>()
    );
    Ok(v)
}

/// The text of `pages` pages of a paper's PDF from page `from` (counting from
/// 1), each under a `=== Page n ===` line, and where to go on.
pub fn read(p: &Paper, from: usize, pages: usize) -> Result<String, String> {
    let path = p
        .pdf_path
        .as_ref()
        .ok_or_else(|| format!("“{}” has no PDF in Trellis", p.title))?;
    if !path.exists() {
        return Err(format!(
            "the PDF of “{}” is missing: {}",
            p.title,
            path.display()
        ));
    }
    let first = from.max(1) - 1;
    let count = pages.clamp(1, PAGES_MAX);
    let doc = trellis_pdf::text(path, first, count)?;
    if first >= doc.page_count {
        return Err(format!(
            "“{}” has {} pages; page {} is past the end",
            p.title,
            doc.page_count,
            first + 1
        ));
    }
    let mut body = String::new();
    let mut next = None;
    let mut last = first;
    for page in &doc.pages {
        let header = if page.label.is_empty() {
            format!("\n=== Page {} ===\n", page.index + 1)
        } else {
            format!(
                "\n=== Page {} (printed “{}”) ===\n",
                page.index + 1,
                page.label
            )
        };
        if !body.is_empty() && body.len() + header.len() + page.text.len() > TEXT_BUDGET {
            next = Some(page.index);
            break;
        }
        body.push_str(&header);
        body.push_str(page.text.trim());
        body.push('\n');
        last = page.index;
    }
    let next = next.or_else(|| (last + 1 < doc.page_count).then_some(last + 1));
    let mut out = format!(
        "“{}” ({}), pages {}–{} of {}.\n",
        p.title,
        p.citekey,
        first + 1,
        last + 1,
        doc.page_count
    );
    if doc.pages.iter().all(|pg| pg.text.trim().is_empty()) {
        out.push_str("\nThese pages have no text layer; the PDF may be a scan without OCR.\n");
    } else {
        out.push_str(&body);
    }
    if let Some(n) = next {
        out.push_str(&format!(
            "\n[Pages {}–{} remain: trellis read {} --from {}]\n",
            n + 1,
            doc.page_count,
            p.citekey,
            n + 1
        ));
    }
    Ok(out)
}

/// Every collection's path and how many papers it holds, sorted by path.
pub fn collections(lib: &Library) -> Vec<(String, usize)> {
    let mut rows: Vec<(String, usize)> = lib
        .collections
        .iter()
        .map(|c| {
            (
                lib.collection_path(c.id),
                lib.count(Filter::Collection(c.id)),
            )
        })
        .collect();
    rows.sort();
    rows
}

/// Every tag and how many papers carry it, in the sidebar's order.
pub fn tags(lib: &Library) -> Vec<(String, usize)> {
    let mut tags: Vec<_> = lib.tags.iter().collect();
    tags.sort_by_key(|t| t.sort_order);
    tags.into_iter()
        .map(|t| (t.name.clone(), lib.count(Filter::Tag(t.id))))
        .collect()
}

/// Appends to a paper's note, or replaces it.
pub fn set_note(
    store: &mut Store,
    reference: &str,
    note: &str,
    replace: bool,
) -> Result<String, String> {
    let p = resolve(&store.lib, reference)?.clone();
    let note = note.trim();
    if note.is_empty() && !replace {
        return Err("the note is empty".into());
    }
    store
        .set_note(p.id, note, !replace)
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "{} the note on “{}”.",
        if replace { "Replaced" } else { "Added to" },
        p.title
    ))
}

/// Adds and removes tags on papers; missing tags are created.
pub fn tag(
    store: &mut Store,
    refs: &[String],
    add: &[String],
    remove: &[String],
) -> Result<String, String> {
    let ids: Vec<_> = resolve_all(&store.lib, refs)?
        .iter()
        .map(|p| p.id)
        .collect();
    if add.is_empty() && remove.is_empty() {
        return Err("give tags to --add or --remove".into());
    }
    store
        .batch(|s| {
            for name in add {
                let tag = s.ensure_tag(name)?;
                s.add_tag(&ids, tag)?;
            }
            for name in remove {
                if let Some(tag) = s.lib.tag_by_name(name).map(|t| t.id) {
                    s.remove_tag(&ids, tag)?;
                }
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    if !add.is_empty() {
        done.push(format!("added {}", quoted(add)));
    }
    if !remove.is_empty() {
        done.push(format!("removed {}", quoted(remove)));
    }
    Ok(format!("On {}: {}.", papers(ids.len()), done.join("; ")))
}

/// Files papers in a collection, creating it (and its parents) unless
/// `create` is false.
pub fn file(
    store: &mut Store,
    refs: &[String],
    collection: &str,
    create: bool,
) -> Result<String, String> {
    let ids: Vec<_> = resolve_all(&store.lib, refs)?
        .iter()
        .map(|p| p.id)
        .collect();
    let id = if create {
        ensure_collection(store, collection)?
    } else {
        find_collection(&store.lib, collection)?.ok_or_else(|| {
            format!("no collection called “{collection}”; see trellis collections")
        })?
    };
    store
        .add_to_collection(&ids, id)
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "Filed {} in “{}”.",
        papers(ids.len()),
        store.lib.collection_path(id)
    ))
}

fn papers(n: usize) -> String {
    if n == 1 {
        "1 paper".into()
    } else {
        format!("{n} papers")
    }
}

fn quoted(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("“{n}”"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use trellis_core::import::Incoming;
    use trellis_core::store::Duplicate;

    fn library() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let mut p = Paper::new("Attention Is All You Need");
        p.doi = "10.48550/arXiv.1706.03762".into();
        p.citekey = "vaswani:2017".into();
        store
            .add(
                Incoming {
                    paper: p,
                    tags: Vec::new(),
                },
                &[],
                &[],
                Duplicate::Skip,
            )
            .unwrap();
        (dir, store)
    }

    #[test]
    fn finds_papers_by_citekey_and_doi() {
        let (_dir, store) = library();
        assert!(resolve(&store.lib, "vaswani:2017").is_ok());
        assert!(resolve(&store.lib, "https://doi.org/10.48550/ARXIV.1706.03762").is_ok());
        assert!(resolve(&store.lib, "nobody:1900").is_err());
    }

    #[test]
    fn notes_tags_and_collections() {
        let (_dir, mut store) = library();
        let refs = vec!["vaswani:2017".to_string()];
        set_note(&mut store, "vaswani:2017", "First.", false).unwrap();
        set_note(&mut store, "vaswani:2017", "Second.", false).unwrap();
        let note = &resolve(&store.lib, "vaswani:2017").unwrap().note;
        assert!(note.contains("First.") && note.contains("Second."));

        tag(&mut store, &refs, &["to-read".into()], &[]).unwrap();
        assert_eq!(tags(&store.lib), vec![("to-read".to_string(), 1)]);
        assert!(tag(&mut store, &refs, &[], &[]).is_err());

        file(&mut store, &refs, "ML/Transformers", true).unwrap();
        assert_eq!(
            collections(&store.lib),
            vec![("ML".to_string(), 1), ("ML/Transformers".to_string(), 1)]
        );
        assert!(file(&mut store, &refs, "Nowhere", false).is_err());

        let found = search(
            &store.lib,
            "attention",
            Some("Transformers"),
            Some("to-read"),
        )
        .unwrap();
        assert_eq!(found.len(), 1);
    }
}
