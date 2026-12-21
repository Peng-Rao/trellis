//! Turning files on disk into incoming papers.

use std::path::{Path, PathBuf};

use crate::identifiers::{find_arxiv, find_doi, find_isbn};
use crate::metadata::Lookup;
use crate::model::Paper;
use crate::text_clean::{clean_title, normalize_for_match};
use crate::{bibtex, ris};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Pdf(PathBuf),
    Bib(PathBuf),
    Ris(PathBuf),
}

/// Files and folders as dropped or picked: folders are walked recursively,
/// and anything that is not a PDF, .bib or .ris is ignored.
pub fn expand(paths: &[PathBuf]) -> Vec<Source> {
    let mut out = Vec::new();
    for path in paths {
        if path.is_dir() {
            let mut files: Vec<PathBuf> = walkdir::WalkDir::new(path)
                .follow_links(true)
                .into_iter()
                .filter_map(Result::ok)
                .filter(|e| e.file_type().is_file())
                .map(|e| e.into_path())
                .filter(|p| {
                    !p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with('.'))
                })
                .collect();
            files.sort();
            out.extend(
                files
                    .into_iter()
                    .filter_map(classify)
                    .filter(|s| matches!(s, Source::Pdf(_))),
            );
        } else if let Some(s) = classify(path.clone()) {
            out.push(s);
        }
    }
    out
}

fn classify(path: PathBuf) -> Option<Source> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => Some(Source::Pdf(path)),
        "bib" | "bibtex" => Some(Source::Bib(path)),
        "ris" => Some(Source::Ris(path)),
        _ => None,
    }
}

/// A paper about to be added, with the tag names it should carry.
#[derive(Debug, Clone)]
pub struct Incoming {
    pub paper: Paper,
    pub tags: Vec<String>,
}

pub fn read_reference_file(source: &Source) -> std::io::Result<Vec<Incoming>> {
    let (path, is_bib) = match source {
        Source::Bib(p) => (p, true),
        Source::Ris(p) => (p, false),
        Source::Pdf(_) => return Ok(Vec::new()),
    };
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(if is_bib {
        bibtex::parse(&text)
            .iter()
            .map(bibtex::to_paper)
            .map(|(paper, tags)| Incoming { paper, tags })
            .collect()
    } else {
        ris::parse(&text)
            .iter()
            .map(ris::to_paper)
            .map(|(paper, tags)| Incoming { paper, tags })
            .collect()
    })
}

/// What could be read from a PDF itself before any network lookup.
#[derive(Debug, Clone, Default)]
pub struct PdfProbe {
    pub title: String,
    pub author: String,
    /// Text of the first pages.
    pub text: String,
}

/// A document-info title is often junk left by the authoring tool.
fn plausible_title(title: &str) -> bool {
    let t = title.trim();
    let lower = t.to_lowercase();
    t.split_whitespace().count() >= 2
        && t.len() < 400
        && !lower.starts_with("microsoft word")
        && !lower.ends_with(".pdf")
        && !lower.ends_with(".dvi")
        && !lower.ends_with(".doc")
        && !lower.ends_with(".docx")
        && !lower.contains("untitled")
}

pub fn lookup_from_probe(probe: &PdfProbe) -> Lookup {
    let title = plausible_title(&probe.title).then(|| clean_title(&probe.title));
    Lookup {
        doi: find_doi(&probe.text),
        arxiv: find_arxiv(&probe.text),
        isbn: find_isbn(&probe.text),
        title,
        author: probe
            .author
            .split([',', ';'])
            .next()
            .and_then(|a| a.split_whitespace().last())
            .map(str::to_string)
            .filter(|a| !a.is_empty()),
        text: Some(probe.text.clone()),
    }
}

/// The record Trellis can make from a PDF alone, before enrichment.
pub fn baseline_paper(path: &Path, probe: &PdfProbe) -> Paper {
    let title = if plausible_title(&probe.title) {
        clean_title(&probe.title)
    } else {
        path.file_stem()
            .map(|s| s.to_string_lossy().replace(['_', '-'], " "))
            .unwrap_or_else(|| "Untitled".into())
    };
    let mut p = Paper::new(title);
    if !probe.author.trim().is_empty() {
        p.authors = crate::model::Author::parse_list(&probe.author);
    }
    let lookup = lookup_from_probe(probe);
    if let Some(doi) = lookup.doi {
        p.doi = crate::identifiers::normalize_doi(&doi);
    }
    if let Some(id) = lookup.arxiv {
        p.arxiv_id = id;
    }
    if let Some(isbn) = lookup.isbn {
        p.isbn = isbn;
    }
    p.pdf_path = Some(path.to_path_buf());
    p
}

/// The library paper this one duplicates: same PDF file, same DOI, or same
/// title and year.
pub fn find_duplicate<'a>(lib: &'a crate::library::Library, p: &Paper) -> Option<&'a Paper> {
    if let Some(pdf) = &p.pdf_path {
        let canonical = pdf.canonicalize().unwrap_or_else(|_| pdf.clone());
        let same = |q: &Path| q == pdf || q == canonical;
        if let Some(found) = lib
            .papers
            .iter()
            .find(|q| q.id != p.id && q.pdf_path.as_deref().is_some_and(same))
        {
            return Some(found);
        }
    }
    let doi = crate::identifiers::normalize_doi(&p.doi);
    if !doi.is_empty()
        && let Some(found) = lib
            .papers
            .iter()
            .find(|q| q.id != p.id && crate::identifiers::normalize_doi(&q.doi) == doi)
    {
        return Some(found);
    }
    let title = normalize_for_match(&p.title);
    if title.len() < 8 {
        return None;
    }
    lib.papers.iter().find(|q| {
        q.id != p.id
            && normalize_for_match(&q.title) == title
            && (q.year.is_none() || p.year.is_none() || q.year == p.year)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::library::Library;

    #[test]
    fn expands_folders_recursively() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("a/b/x.pdf"), b"").unwrap();
        std::fs::write(dir.path().join("a/y.PDF"), b"").unwrap();
        std::fs::write(dir.path().join("a/z.txt"), b"").unwrap();
        std::fs::write(dir.path().join("lib.bib"), b"").unwrap();
        let found = expand(&[dir.path().join("a"), dir.path().join("lib.bib")]);
        assert_eq!(found.len(), 3);
        assert!(matches!(found[2], Source::Bib(_)));
    }

    #[test]
    fn probe_lookup_and_duplicates() {
        let probe = PdfProbe {
            title: "Microsoft Word - draft.docx".into(),
            author: "".into(),
            text: "arXiv:1706.03762v7 [cs.CL] 6 Dec 2017\nAttention Is All You Need".into(),
        };
        let l = lookup_from_probe(&probe);
        assert_eq!(l.arxiv.as_deref(), Some("1706.03762"));
        assert!(l.title.is_none());

        let db = Database::open_in_memory().unwrap();
        let mut a = Paper::new("Attention Is All You Need");
        a.doi = "10.48550/arXiv.1706.03762".into();
        db.insert_paper(&a).unwrap();
        let lib = Library::load(&db).unwrap();
        let mut b = Paper::new("attention is all you need!");
        assert!(find_duplicate(&lib, &b).is_some());
        b.title = "Something else entirely".into();
        b.doi = "https://doi.org/10.48550/ARXIV.1706.03762".into();
        assert!(find_duplicate(&lib, &b).is_some());

        // The same file, though its title is too short to match on.
        let mut c = Paper::new("x");
        c.pdf_path = Some("/papers/x.pdf".into());
        db.insert_paper(&c).unwrap();
        let lib = Library::load(&db).unwrap();
        let mut d = Paper::new("x");
        assert!(find_duplicate(&lib, &d).is_none());
        d.pdf_path = Some("/papers/x.pdf".into());
        assert_eq!(find_duplicate(&lib, &d).map(|p| p.id), Some(c.id));
    }
}
