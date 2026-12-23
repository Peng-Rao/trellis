//! Metadata lookup across academic services, merged into one record.

mod arxiv;
mod books;
mod crossref;
mod datacite;
mod openalex;
mod semantic_scholar;

use std::time::Duration;

use serde_json::Value;

use crate::identifiers::{arxiv_from_doi, normalize_doi};
use crate::model::{Author, Paper, PaperType};
use crate::text_clean::{clean_title, normalize_for_match, strip_markup, title_similarity};

/// What is known about a paper before asking the services.
#[derive(Debug, Clone, Default)]
pub struct Lookup {
    pub doi: Option<String>,
    pub arxiv: Option<String>,
    pub isbn: Option<String>,
    pub title: Option<String>,
    /// The first author's family name, when known, to confirm a title match.
    pub author: Option<String>,
    /// Text from the PDF's first pages, where a matched work's authors should
    /// appear.
    pub text: Option<String>,
}

impl Lookup {
    pub fn is_empty(&self) -> bool {
        self.doi.is_none() && self.arxiv.is_none() && self.isbn.is_none() && self.title.is_none()
    }

    /// What to ask for, given a DOI (bare, `doi:` or a doi.org link), an
    /// arXiv id or an ISBN. Empty when `text` is none of these.
    pub fn from_identifier(text: &str) -> Lookup {
        use crate::identifiers::{find_arxiv, find_doi, valid_isbn};
        let text = text.trim();
        let doi = find_doi(text).or_else(|| {
            let d = normalize_doi(text);
            d.starts_with("10.").then_some(d)
        });
        let arxiv = find_arxiv(&format!("arXiv:{text}"))
            .or_else(|| find_arxiv(text))
            .filter(|_| doi.is_none());
        let isbn =
            valid_isbn(text).then(|| text.chars().filter(|c| c.is_ascii_alphanumeric()).collect());
        Lookup {
            doi,
            arxiv,
            isbn,
            ..Lookup::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Record {
    pub source: &'static str,
    pub title: String,
    pub authors: Vec<Author>,
    pub year: Option<i32>,
    pub journal: String,
    pub doi: String,
    pub abstract_text: String,
    pub volume: String,
    pub issue: String,
    pub pages: String,
    pub isbn: String,
    pub url: String,
    pub arxiv_id: String,
    pub publisher: String,
    pub paper_type: Option<PaperType>,
}

impl Record {
    fn is_useful(&self) -> bool {
        !self.title.trim().is_empty()
    }

    /// Fills this record's empty fields from `other`.
    fn fill_from(&mut self, other: &Record) {
        fn fill(a: &mut String, b: &str) {
            if a.trim().is_empty() && !b.trim().is_empty() {
                *a = b.to_string();
            }
        }
        if self.source.is_empty() {
            self.source = other.source;
        }
        fill(&mut self.title, &other.title);
        if self.authors.is_empty() {
            self.authors = other.authors.clone();
        }
        if self.year.is_none() {
            self.year = other.year;
        }
        fill(&mut self.journal, &other.journal);
        fill(&mut self.doi, &other.doi);
        fill(&mut self.abstract_text, &other.abstract_text);
        fill(&mut self.volume, &other.volume);
        fill(&mut self.issue, &other.issue);
        fill(&mut self.pages, &other.pages);
        fill(&mut self.isbn, &other.isbn);
        fill(&mut self.url, &other.url);
        fill(&mut self.arxiv_id, &other.arxiv_id);
        fill(&mut self.publisher, &other.publisher);
        if self.paper_type.is_none() {
            self.paper_type = other.paper_type;
        }
    }

    /// Writes the record into a paper. With `overwrite`, every non-empty field
    /// replaces the paper's; without, only empty fields are filled.
    pub fn apply(&self, p: &mut Paper, overwrite: bool) {
        fn set(dst: &mut String, src: &str, overwrite: bool) {
            if !src.trim().is_empty() && (overwrite || dst.trim().is_empty()) {
                *dst = src.trim().to_string();
            }
        }
        set(&mut p.title, &self.title, overwrite);
        if !self.authors.is_empty() && (overwrite || p.authors.is_empty()) {
            p.authors = self.authors.clone();
        }
        if self.year.is_some() && (overwrite || p.year.is_none()) {
            p.year = self.year;
        }
        set(&mut p.journal, &self.journal, overwrite);
        set(&mut p.doi, &self.doi, overwrite);
        set(&mut p.abstract_text, &self.abstract_text, overwrite);
        set(&mut p.volume, &self.volume, overwrite);
        set(&mut p.issue, &self.issue, overwrite);
        set(&mut p.pages, &self.pages, overwrite);
        set(&mut p.isbn, &self.isbn, overwrite);
        set(&mut p.url, &self.url, overwrite);
        set(&mut p.arxiv_id, &self.arxiv_id, overwrite);
        set(&mut p.publisher, &self.publisher, overwrite);
        if let Some(t) = self.paper_type {
            p.paper_type = t;
        }
    }
}

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent("Trellis/0.1 (reference manager)")
        .build()
        .into()
}

pub(crate) fn get_json(agent: &ureq::Agent, url: &str) -> Option<Value> {
    match agent.get(url).call() {
        Ok(mut resp) => resp.body_mut().read_json::<Value>().ok(),
        Err(e) => {
            tracing::debug!("metadata request failed: {e}");
            None
        }
    }
}

pub(crate) fn get_text(agent: &ureq::Agent, url: &str) -> Option<String> {
    agent
        .get(url)
        .call()
        .ok()
        .and_then(|mut r| r.body_mut().read_to_string().ok())
}

pub(crate) fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub(crate) fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Array(a) => a.first().map(s).unwrap_or_default(),
        _ => String::new(),
    }
}

pub(crate) fn year_of(text: &str) -> Option<i32> {
    let digits: String = text
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take(4)
        .collect();
    digits.parse().ok().filter(|y| (1000..=2100).contains(y))
}

pub(crate) fn finish(mut r: Record) -> Record {
    r.title = clean_title(&r.title);
    r.abstract_text = strip_markup(&r.abstract_text);
    r.journal = strip_markup(&r.journal);
    r.doi = normalize_doi(&r.doi);
    r
}

/// Below this, a title found by search is not trusted to be the same paper.
const TITLE_MATCH: f64 = 0.9;
/// An identifier read from a PDF's text may belong to a cited work; when the
/// PDF also has a real title, the identifier's record must resemble it.
const IDENTIFIER_TITLE_GUARD: f64 = 0.5;

/// Looks a paper up. Services are queried in parallel; the most authoritative
/// answer fills the record first and the others fill what it lacks.
pub fn resolve(lookup: &Lookup) -> Option<Record> {
    resolve_checked(lookup).0
}

/// The identifiers a lookup carried whose records turned out to be another
/// work, so a refresh can drop them and what they brought.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rejected {
    pub doi: bool,
    pub arxiv: bool,
    pub isbn: bool,
}

/// [`resolve`], also saying which of the lookup's identifiers named another
/// work.
pub fn resolve_checked(lookup: &Lookup) -> (Option<Record>, Rejected) {
    let mut rejected = Rejected::default();
    let agent = agent();
    let mut lookup = lookup.clone();
    if let Some(doi) = lookup.doi.as_deref().map(normalize_doi) {
        if let Some(id) = arxiv_from_doi(&doi) {
            lookup.arxiv.get_or_insert(id);
        }
        lookup.doi = Some(doi);
    }

    let hint_title = lookup
        .title
        .as_deref()
        .filter(|t| t.split_whitespace().count() >= 3);
    // Checking an identifier's record against the title takes less: two
    // words are enough to tell a book on English conversation from a
    // magazine column.
    let guard_title = lookup
        .title
        .as_deref()
        .filter(|t| t.split_whitespace().count() >= 2);
    // An identifier read from the PDF's text can belong to a cited work, so
    // its record must fit the PDF's own title; the next identifier gets a turn.
    let mut identifiers = Vec::new();
    if let Some(id) = lookup.arxiv.clone() {
        identifiers.push(Identifier::Arxiv(id));
    } else if let Some(doi) = lookup.doi.clone() {
        identifiers.push(Identifier::Doi(doi));
    }
    if let Some(isbn) = lookup.isbn.clone() {
        identifiers.push(Identifier::Isbn(isbn));
    }
    for id in identifiers {
        let record = match &id {
            Identifier::Arxiv(id) => resolve_arxiv(&agent, id),
            Identifier::Doi(doi) => resolve_doi(&agent, doi),
            Identifier::Isbn(isbn) => resolve_isbn(&agent, isbn),
        };
        let Some(r) = record else { continue };
        let Some(t) = guard_title else {
            return (Some(r), rejected);
        };
        // A book's ISBN on its copyright page is its own, even when the
        // title on record differs from the one it was saved under, once its
        // authors are on the pages.
        let book_by_authors = matches!(id, Identifier::Isbn(_))
            && lookup.text.as_deref().is_some_and(|t| !t.trim().is_empty())
            && corroborated(&r, t, &lookup);
        if titles_fit(&r.title, t) || book_by_authors {
            return (Some(r), rejected);
        }
        tracing::debug!("{id:?}: its record's title does not fit the paper's");
        match id {
            Identifier::Arxiv(_) => rejected.arxiv = true,
            Identifier::Doi(_) => rejected.doi = true,
            Identifier::Isbn(_) => rejected.isbn = true,
        }
    }
    (
        hint_title.and_then(|t| resolve_title(&agent, t, &lookup)),
        rejected,
    )
}

#[derive(Debug)]
enum Identifier {
    Arxiv(String),
    Doi(String),
    Isbn(String),
}

/// Whether a record's title can be the PDF's: alike, or extending it, as a
/// book's full title extends the short one on its cover.
fn titles_fit(record: &str, pdf: &str) -> bool {
    if title_similarity(record, pdf) >= IDENTIFIER_TITLE_GUARD {
        return true;
    }
    let (record, pdf) = (words(record), words(pdf));
    pdf.split_whitespace().count() >= 2 && format!(" {record} ").contains(&format!(" {pdf} "))
}

/// Lowercase words without accents or punctuation, one space apart.
fn words(text: &str) -> String {
    deunicode::deunicode(text)
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn merge(records: Vec<Option<Record>>) -> Option<Record> {
    let mut out: Option<Record> = None;
    for r in records.into_iter().flatten().filter(Record::is_useful) {
        match out.as_mut() {
            None => out = Some(r),
            Some(o) => o.fill_from(&r),
        }
    }
    out.map(finish)
}

fn resolve_doi(agent: &ureq::Agent, doi: &str) -> Option<Record> {
    let (cr, oa, s2) = std::thread::scope(|sc| {
        let cr = sc.spawn(|| crossref::by_doi(agent, doi));
        let oa = sc.spawn(|| openalex::by_doi(agent, doi));
        let s2 = sc.spawn(|| semantic_scholar::by_id(agent, &format!("DOI:{doi}")));
        (
            cr.join().ok().flatten(),
            oa.join().ok().flatten(),
            s2.join().ok().flatten(),
        )
    });
    let dc = if cr.is_none() {
        datacite::by_doi(agent, doi)
    } else {
        None
    };
    merge(vec![cr, dc, oa, s2])
}

fn resolve_arxiv(agent: &ureq::Agent, id: &str) -> Option<Record> {
    let (ax, s2) = std::thread::scope(|sc| {
        let ax = sc.spawn(|| arxiv::by_id(agent, id));
        let s2 = sc.spawn(|| semantic_scholar::by_id(agent, &format!("arXiv:{id}")));
        (ax.join().ok().flatten(), s2.join().ok().flatten())
    });
    let mut merged = merge(vec![ax, s2])?;
    merged.arxiv_id = id.to_string();
    if merged.doi.is_empty() {
        merged.doi = format!("10.48550/arXiv.{id}");
    }
    if merged.journal.is_empty() {
        merged.journal = "arXiv".into();
    }
    Some(merged)
}

fn resolve_isbn(agent: &ureq::Agent, isbn: &str) -> Option<Record> {
    let (ol, gb) = std::thread::scope(|sc| {
        let ol = sc.spawn(|| books::open_library(agent, isbn));
        let gb = sc.spawn(|| books::google_books(agent, isbn));
        (ol.join().ok().flatten(), gb.join().ok().flatten())
    });
    let mut r = merge(vec![ol, gb])?;
    r.isbn = isbn.to_string();
    r.paper_type = Some(PaperType::Book);
    Some(r)
}

/// Whether something besides the title says a record found by title is this
/// work: its author is the PDF's, or is named on the PDF's first pages. A
/// short title alone is shared by too many works: "Practice Makes Perfect" is
/// a book series and a magazine column.
fn corroborated(r: &Record, title: &str, lookup: &Lookup) -> bool {
    let families: Vec<String> = r
        .authors
        .iter()
        .map(|a| words(&a.family))
        .filter(|f| f.len() >= 2)
        .collect();
    let author = lookup
        .author
        .as_deref()
        .map(normalize_for_match)
        .filter(|a| !a.is_empty());
    if let Some(author) = &author
        && families.iter().any(|f| normalize_for_match(f) == *author)
    {
        return true;
    }
    if let Some(text) = lookup.text.as_deref().filter(|t| !t.trim().is_empty()) {
        let text = format!(" {} ", words(text));
        return families.iter().any(|f| text.contains(&format!(" {f} ")));
    }
    // Nothing to check against: trust only a long title, and never one whose
    // authors contradict the paper's.
    author.is_none() && title.split_whitespace().count() >= 6
}

fn resolve_title(agent: &ureq::Agent, title: &str, lookup: &Lookup) -> Option<Record> {
    let (cr, oa) = std::thread::scope(|sc| {
        let cr = sc.spawn(|| crossref::search(agent, title));
        let oa = sc.spawn(|| openalex::search(agent, title));
        (
            cr.join().ok().unwrap_or_default(),
            oa.join().ok().unwrap_or_default(),
        )
    });
    let best = cr
        .into_iter()
        .chain(oa)
        .map(|r| (title_similarity(&r.title, title), r))
        .filter(|(score, r)| *score >= TITLE_MATCH && corroborated(r, title, lookup))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, r)| r)?;
    // A matched DOI gets the full treatment, which also finds the abstract.
    if !best.doi.is_empty() {
        let doi = normalize_doi(&best.doi);
        if let Some(full) = match arxiv_from_doi(&doi) {
            Some(id) => resolve_arxiv(agent, &id),
            None => resolve_doi(agent, &doi),
        } {
            return Some(full);
        }
    }
    Some(finish(best))
}

impl Rejected {
    pub fn any(self) -> bool {
        self.doi || self.arxiv || self.isbn
    }

    /// Clears from `p` the identifiers that named another work and what their
    /// records filled in: a DOI's journal, issue, pages and abstract.
    pub fn clear(self, p: &mut Paper) {
        if self.doi {
            let doi = p.doi.to_lowercase();
            if !doi.is_empty() && p.url.to_lowercase().contains(&doi) {
                p.url.clear();
            }
            p.doi.clear();
            p.journal.clear();
            p.volume.clear();
            p.issue.clear();
            p.pages.clear();
            p.abstract_text.clear();
            p.publisher.clear();
        }
        if self.arxiv {
            if p.doi.to_lowercase().starts_with("10.48550/arxiv.") {
                p.doi.clear();
            }
            p.arxiv_id.clear();
        }
        if self.isbn {
            p.isbn.clear();
        }
    }
}

/// The lookup hints a paper already carries, for a metadata refresh.
pub fn lookup_for(p: &Paper) -> Lookup {
    let some = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
    Lookup {
        doi: some(&p.doi),
        arxiv: some(&p.arxiv_id),
        isbn: some(&p.isbn),
        title: some(&p.title),
        author: p.authors.first().map(|a| a.family.clone()),
        text: None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_identifiers() {
        assert_eq!(
            Lookup::from_identifier("https://doi.org/10.1145/359340.359342")
                .doi
                .as_deref(),
            Some("10.1145/359340.359342")
        );
        assert_eq!(
            Lookup::from_identifier("1706.03762").arxiv.as_deref(),
            Some("1706.03762")
        );
        assert!(Lookup::from_identifier("978-0-262-03384-8").isbn.is_some());
        assert!(Lookup::from_identifier("hello").is_empty());
    }

    use super::*;

    #[test]
    fn merge_fills_in_priority_order() {
        let a = Record {
            source: "crossref",
            title: "T".into(),
            journal: "J".into(),
            ..Default::default()
        };
        let b = Record {
            source: "openalex",
            title: "Other".into(),
            journal: "K".into(),
            abstract_text: "<p>Abs</p>".into(),
            ..Default::default()
        };
        let m = merge(vec![Some(a), None, Some(b)]).unwrap();
        assert_eq!(
            (
                m.title.as_str(),
                m.journal.as_str(),
                m.abstract_text.as_str()
            ),
            ("T", "J", "Abs")
        );
    }

    #[test]
    fn apply_respects_overwrite() {
        let r = Record {
            title: "New".into(),
            year: Some(2020),
            ..Default::default()
        };
        let mut p = Paper::new("Old");
        r.apply(&mut p, false);
        assert_eq!((p.title.as_str(), p.year), ("Old", Some(2020)));
        r.apply(&mut p, true);
        assert_eq!(p.title, "New");
    }

    #[test]
    fn a_book_title_fits_its_short_cover_title() {
        assert!(titles_fit(
            "Practice Makes Perfect: English Conversation, Premium Third Edition",
            "Practice Makes Perfect"
        ));
        assert!(titles_fit(
            "Attention is all you need",
            "Attention Is All You Need."
        ));
        assert!(!titles_fit(
            "Practice Makes Perfect",
            "Attention Is All You Need"
        ));
        // One shared word is not a fit.
        assert!(!titles_fit("Perfect", "Practice Makes Perfect"));
    }

    #[test]
    fn a_title_match_needs_its_authors_on_the_page() {
        let column = Record {
            title: "Practice Makes Perfect".into(),
            ..Default::default()
        };
        let book = Record {
            title: "Practice Makes Perfect".into(),
            authors: vec![Author::new("Yates", "Jean")],
            ..Default::default()
        };
        let pdf = Lookup {
            title: Some("Practice Makes Perfect".into()),
            text: Some("Practice Makes Perfect\nEnglish Conversation\nJean Yates\nNew York".into()),
            ..Default::default()
        };
        let title = "Practice Makes Perfect";
        assert!(!corroborated(&column, title, &pdf), "no authors to confirm");
        assert!(corroborated(&book, title, &pdf));
        let elsewhere = Lookup {
            text: Some("A column by someone else".into()),
            ..pdf.clone()
        };
        assert!(!corroborated(&book, title, &elsewhere));

        // A refresh has the paper's author but no text.
        let refresh = Lookup {
            author: Some("Yates".into()),
            ..Default::default()
        };
        assert!(corroborated(&book, title, &refresh));
        // With nothing to check, only a long title is trusted.
        let bare = Lookup::default();
        assert!(!corroborated(&book, title, &bare));
        assert!(corroborated(
            &book,
            "A Mathematical Theory of Communication in Noisy Channels",
            &bare
        ));
    }

    #[test]
    fn a_rejected_doi_takes_what_it_brought() {
        let mut p = Paper::new("English Conversation");
        p.doi = "10.1287/lytx.2008.06.07".into();
        p.url = "https://doi.org/10.1287/LYTX.2008.06.07".into();
        p.journal = "Winter 2008".into();
        p.abstract_text = "Someone else's abstract".into();
        p.isbn = "9781259642180".into();
        Rejected {
            doi: true,
            ..Default::default()
        }
        .clear(&mut p);
        assert!(p.doi.is_empty() && p.url.is_empty() && p.journal.is_empty());
        assert!(p.abstract_text.is_empty());
        assert_eq!(p.isbn, "9781259642180", "the ISBN was not rejected");
        assert!(!Rejected::default().any());
    }

    #[test]
    #[ignore = "live network"]
    fn live_rejects_a_doi_for_another_work() {
        let (_, rejected) = resolve_checked(&Lookup {
            doi: Some("10.1287/lytx.2008.06.07".into()),
            title: Some("English Coversation".into()),
            ..Default::default()
        });
        assert!(rejected.doi);
    }

    #[test]
    #[ignore = "live network"]
    fn live_resolves_attention_paper() {
        let r = resolve(&Lookup {
            arxiv: Some("1706.03762".into()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(r.title, "Attention Is All You Need");
        assert!(!r.abstract_text.is_empty());
        let r = resolve(&Lookup {
            doi: Some("10.1145/359340.359342".into()),
            ..Default::default()
        })
        .unwrap();
        assert!(r.title.to_lowercase().contains("digital signatures"));
    }
}
