//! An in-memory snapshot of the library, which the table filters, searches and
//! sorts.
//!
//! ponytail: the whole library is held in memory and searched with substring
//! matching. Fine for tens of thousands of papers; past that, move search into
//! SQLite FTS5 and page the table.

use std::collections::{HashMap, HashSet};

use crate::db::{Database, Result};
use crate::model::{Collection, CollectionId, Paper, PaperId, ReadingPosition, Tag, TagId};
use crate::text_clean::normalize_for_match;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    All,
    Unfiled,
    MissingDoi,
    MissingPdf,
    Collection(CollectionId),
    Tag(TagId),
}

impl Filter {
    /// Its name in the settings file.
    pub fn key(self) -> String {
        match self {
            Filter::All => "all".into(),
            Filter::Unfiled => "unfiled".into(),
            Filter::MissingDoi => "missing_doi".into(),
            Filter::MissingPdf => "missing_pdf".into(),
            Filter::Collection(id) => format!("collection:{id}"),
            Filter::Tag(id) => format!("tag:{id}"),
        }
    }

    pub fn from_key(key: &str) -> Option<Filter> {
        Some(match key {
            "all" => Filter::All,
            "unfiled" => Filter::Unfiled,
            "missing_doi" => Filter::MissingDoi,
            "missing_pdf" => Filter::MissingPdf,
            _ => match key.split_once(':')? {
                ("collection", id) => Filter::Collection(id.parse().ok()?),
                ("tag", id) => Filter::Tag(id.parse().ok()?),
                _ => return None,
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SortKey {
    Title,
    Authors,
    Year,
    Source,
    Rating,
    ReadingProgress,
    Note,
    DateAdded,
    Impact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub key: SortKey,
    pub ascending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            key: SortKey::Title,
            ascending: true,
        }
    }
}

#[derive(Default, Clone)]
pub struct Library {
    pub papers: Vec<Paper>,
    index: HashMap<PaperId, usize>,
    pub collections: Vec<Collection>,
    pub tags: Vec<Tag>,
    pub paper_collections: HashMap<PaperId, Vec<CollectionId>>,
    pub paper_tags: HashMap<PaperId, Vec<TagId>>,
    pub annotation_counts: HashMap<PaperId, usize>,
    /// Bumped whenever a Trellis highlight is added, edited or deleted, so views
    /// caching a paper's annotations know to re-read them.
    pub highlights_revision: u64,
    pub reading_positions: HashMap<PaperId, ReadingPosition>,
    /// Journal impact by [`crate::journals::key`].
    pub journals: HashMap<String, crate::journals::JournalImpact>,
    /// Precomputed lowercase haystack per paper, so typing in search stays cheap.
    search_text: HashMap<PaperId, String>,
}

impl Library {
    pub fn load(db: &Database) -> Result<Self> {
        let papers = db.papers()?;
        let mut paper_collections: HashMap<PaperId, Vec<CollectionId>> = HashMap::new();
        for (p, c) in db.paper_collections()? {
            paper_collections.entry(p).or_default().push(c);
        }
        let mut paper_tags: HashMap<PaperId, Vec<TagId>> = HashMap::new();
        for (p, t) in db.paper_tags()? {
            paper_tags.entry(p).or_default().push(t);
        }
        let annotation_counts = db.annotation_counts()?.into_iter().collect();
        let mut lib = Library {
            papers,
            collections: db.collections()?,
            tags: db.tags()?,
            paper_collections,
            paper_tags,
            annotation_counts,
            reading_positions: db.reading_positions()?,
            journals: db
                .journal_metrics()?
                .into_iter()
                .map(|j| (j.key.clone(), j))
                .collect(),
            ..Default::default()
        };
        lib.reindex();
        Ok(lib)
    }

    fn reindex(&mut self) {
        self.index = self
            .papers
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id, i))
            .collect();
        self.search_text = self
            .papers
            .iter()
            .map(|p| {
                let mut hay = String::new();
                hay.push_str(&p.title);
                hay.push('\n');
                for a in &p.authors {
                    hay.push_str(&a.display());
                    hay.push('\n');
                }
                hay.push_str(&p.journal);
                hay.push('\n');
                if let Some(y) = p.year {
                    hay.push_str(&y.to_string());
                }
                hay.push('\n');
                hay.push_str(&p.citekey);
                (p.id, fold(&hay))
            })
            .collect();
    }

    pub fn paper(&self, id: PaperId) -> Option<&Paper> {
        self.index.get(&id).map(|&i| &self.papers[i])
    }

    pub fn collection(&self, id: CollectionId) -> Option<&Collection> {
        self.collections.iter().find(|c| c.id == id)
    }

    pub fn tag(&self, id: TagId) -> Option<&Tag> {
        self.tags.iter().find(|t| t.id == id)
    }

    pub fn tag_by_name(&self, name: &str) -> Option<&Tag> {
        self.tags
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name.trim()))
    }

    /// Children of `parent` (roots when `None`), in display order.
    pub fn child_collections(&self, parent: Option<CollectionId>) -> Vec<&Collection> {
        let mut out: Vec<&Collection> = self
            .collections
            .iter()
            .filter(|c| c.parent == parent)
            .collect();
        out.sort_by(|a, b| a.sort_order.cmp(&b.sort_order).then(a.name.cmp(&b.name)));
        out
    }

    /// 1 for a root collection.
    pub fn collection_depth(&self, id: CollectionId) -> usize {
        let mut depth = 0;
        let mut cur = Some(id);
        while let Some(c) = cur.and_then(|id| self.collection(id)) {
            depth += 1;
            cur = c.parent;
            if depth > 16 {
                break;
            }
        }
        depth
    }

    /// The id itself plus every collection below it.
    pub fn descendants(&self, id: CollectionId) -> HashSet<CollectionId> {
        let mut out = HashSet::from([id]);
        let mut frontier = vec![id];
        while let Some(cur) = frontier.pop() {
            for c in self.collections.iter().filter(|c| c.parent == Some(cur)) {
                if out.insert(c.id) {
                    frontier.push(c.id);
                }
            }
        }
        out
    }

    /// "Parent/Child" path, as the CLI and Zotero import name collections.
    pub fn collection_path(&self, id: CollectionId) -> String {
        let mut parts = Vec::new();
        let mut cur = Some(id);
        while let Some(c) = cur.and_then(|id| self.collection(id)) {
            parts.push(c.name.clone());
            cur = c.parent;
            if parts.len() > 16 {
                break;
            }
        }
        parts.reverse();
        parts.join("/")
    }

    pub fn collections_of(&self, paper: PaperId) -> Vec<&Collection> {
        self.paper_collections
            .get(&paper)
            .into_iter()
            .flatten()
            .filter_map(|id| self.collection(*id))
            .collect()
    }

    pub fn tags_of(&self, paper: PaperId) -> Vec<&Tag> {
        let mut tags: Vec<&Tag> = self
            .paper_tags
            .get(&paper)
            .into_iter()
            .flatten()
            .filter_map(|id| self.tag(*id))
            .collect();
        tags.sort_by_key(|t| t.sort_order);
        tags
    }

    pub fn matches(&self, paper: &Paper, filter: Filter) -> bool {
        match filter {
            Filter::All => true,
            Filter::Unfiled => self
                .paper_collections
                .get(&paper.id)
                .is_none_or(|c| c.is_empty()),
            Filter::MissingDoi => paper.doi.trim().is_empty(),
            Filter::MissingPdf => paper.pdf_path.is_none(),
            Filter::Collection(id) => {
                let Some(mine) = self.paper_collections.get(&paper.id) else {
                    return false;
                };
                let include_children = self.collection(id).is_some_and(|c| c.include_children);
                if include_children {
                    let set = self.descendants(id);
                    mine.iter().any(|c| set.contains(c))
                } else {
                    mine.contains(&id)
                }
            }
            Filter::Tag(id) => self
                .paper_tags
                .get(&paper.id)
                .is_some_and(|t| t.contains(&id)),
        }
    }

    pub fn count(&self, filter: Filter) -> usize {
        // Collection filters resolve their subtree once rather than per paper.
        if let Filter::Collection(id) = filter {
            let include_children = self.collection(id).is_some_and(|c| c.include_children);
            let set = if include_children {
                self.descendants(id)
            } else {
                HashSet::from([id])
            };
            return self
                .paper_collections
                .values()
                .filter(|cs| cs.iter().any(|c| set.contains(c)))
                .count();
        }
        self.papers
            .iter()
            .filter(|p| self.matches(p, filter))
            .count()
    }

    /// Ids of the papers shown for a sidebar selection and search query, sorted.
    pub fn view(&self, filter: Filter, query: &str, sort: Sort) -> Vec<PaperId> {
        let terms: Vec<String> = fold(query).split_whitespace().map(str::to_string).collect();
        let subtree = match filter {
            Filter::Collection(id) if self.collection(id).is_some_and(|c| c.include_children) => {
                Some(self.descendants(id))
            }
            _ => None,
        };
        let mut out: Vec<&Paper> = self
            .papers
            .iter()
            .filter(|p| match (&subtree, filter) {
                (Some(set), Filter::Collection(_)) => self
                    .paper_collections
                    .get(&p.id)
                    .is_some_and(|cs| cs.iter().any(|c| set.contains(c))),
                _ => self.matches(p, filter),
            })
            .filter(|p| {
                terms.is_empty() || {
                    let hay = &self.search_text[&p.id];
                    terms.iter().all(|t| hay.contains(t.as_str()))
                }
            })
            .collect();
        sort_papers(&mut out, sort, self);
        out.into_iter().map(|p| p.id).collect()
    }

    /// The impact of the journal a paper appeared in, when known.
    pub fn impact(&self, p: &Paper) -> Option<f64> {
        if !crate::journals::has_impact(p) {
            return None;
        }
        self.journals
            .get(&crate::journals::key(&p.journal))
            .and_then(|j| j.impact)
    }

    /// Journals of papers in the library whose impact is unknown or stale,
    /// each with a paper's DOI to find it by, most papers first.
    pub fn journals_to_look_up(&self, now: i64) -> Vec<(String, String)> {
        let mut wanted: HashMap<String, (String, String, usize)> = HashMap::new();
        for p in self
            .papers
            .iter()
            .filter(|p| crate::journals::has_impact(p))
        {
            let key = crate::journals::key(&p.journal);
            if self.journals.get(&key).is_some_and(|j| !j.is_stale(now)) {
                continue;
            }
            let entry = wanted
                .entry(key)
                .or_insert_with(|| (p.journal.clone(), String::new(), 0));
            entry.2 += 1;
            if entry.1.is_empty() && !p.doi.trim().is_empty() {
                entry.1 = p.doi.clone();
            }
        }
        let mut out: Vec<_> = wanted.into_values().collect();
        out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        out.into_iter()
            .map(|(journal, doi, _)| (journal, doi))
            .collect()
    }

    pub fn citekeys(&self) -> HashSet<String> {
        self.papers
            .iter()
            .filter(|p| !p.citekey.is_empty())
            .map(|p| p.citekey.clone())
            .collect()
    }

    pub fn find_by_citekey(&self, key: &str) -> Option<&Paper> {
        let key = key.trim();
        self.papers
            .iter()
            .find(|p| p.citekey.eq_ignore_ascii_case(key))
    }
}

fn fold(text: &str) -> String {
    deunicode::deunicode(text).to_lowercase()
}

fn sort_papers(papers: &mut [&Paper], sort: Sort, lib: &Library) {
    let positions = &lib.reading_positions;
    use std::cmp::Ordering;
    let title_key = |p: &Paper| normalize_for_match(&p.title);
    papers.sort_by(|a, b| {
        let ord = match sort.key {
            SortKey::Title => title_key(a).cmp(&title_key(b)),
            SortKey::Authors => {
                let fa = a
                    .authors
                    .first()
                    .map(|x| fold(&x.family))
                    .unwrap_or_default();
                let fb = b
                    .authors
                    .first()
                    .map(|x| fold(&x.family))
                    .unwrap_or_default();
                fa.cmp(&fb)
            }
            SortKey::Year => a.year.cmp(&b.year),
            SortKey::Source => fold(&a.journal).cmp(&fold(&b.journal)),
            SortKey::Rating => a.rating.cmp(&b.rating),
            SortKey::ReadingProgress => {
                let percent =
                    |p: &Paper| positions.get(&p.id).copied().unwrap_or_default().percent();
                percent(a).cmp(&percent(b))
            }
            SortKey::Note => fold(&a.note).cmp(&fold(&b.note)),
            SortKey::DateAdded => a.date_added.cmp(&b.date_added),
            // Unknown impact sorts below every known one.
            SortKey::Impact => {
                let impact = |p: &Paper| lib.impact(p).unwrap_or(f64::NEG_INFINITY);
                impact(a).total_cmp(&impact(b))
            }
        };
        let ord = if ord == Ordering::Equal {
            title_key(a).cmp(&title_key(b))
        } else {
            ord
        };
        if sort.ascending { ord } else { ord.reverse() }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Author;
    use uuid::Uuid;

    fn lib() -> (Database, CollectionId, CollectionId) {
        let db = Database::open_in_memory().unwrap();
        let root = Collection {
            id: Uuid::new_v4(),
            name: "Math".into(),
            parent: None,
            sort_order: 0,
            include_children: true,
        };
        let child = Collection {
            id: Uuid::new_v4(),
            name: "Algebra".into(),
            parent: Some(root.id),
            sort_order: 0,
            include_children: true,
        };
        db.insert_collection(&root).unwrap();
        db.insert_collection(&child).unwrap();
        let mut a = Paper::new("Modular Elliptic Curves");
        a.authors = vec![Author::new("Wiles", "Andrew")];
        a.year = Some(1995);
        a.doi = "10.2307/2118559".into();
        let mut b = Paper::new("Über formal unentscheidbare Sätze");
        b.authors = vec![Author::new("Gödel", "Kurt")];
        b.year = Some(1931);
        db.insert_paper(&a).unwrap();
        db.insert_paper(&b).unwrap();
        db.add_to_collection(&[a.id], child.id).unwrap();
        (db, root.id, child.id)
    }

    #[test]
    fn filters_are_read_back_from_their_keys() {
        let id = uuid::Uuid::new_v4();
        for f in [
            Filter::All,
            Filter::Unfiled,
            Filter::MissingDoi,
            Filter::MissingPdf,
            Filter::Collection(id),
            Filter::Tag(id),
        ] {
            assert_eq!(Filter::from_key(&f.key()), Some(f));
        }
        for bad in ["", "collection:", "tag:nope", "shelf:1"] {
            assert_eq!(Filter::from_key(bad), None);
        }
    }

    #[test]
    fn filters_and_counts() {
        let (db, root, child) = lib();
        let lib = Library::load(&db).unwrap();
        assert_eq!(lib.count(Filter::All), 2);
        assert_eq!(lib.count(Filter::Unfiled), 1);
        assert_eq!(lib.count(Filter::MissingDoi), 1);
        assert_eq!(lib.count(Filter::MissingPdf), 2);
        assert_eq!(lib.count(Filter::Collection(root)), 1);
        assert_eq!(lib.count(Filter::Collection(child)), 1);
        assert_eq!(lib.collection_depth(child), 2);
        assert_eq!(lib.collection_path(child), "Math/Algebra");
    }

    #[test]
    fn subcollection_toggle_hides_child_papers() {
        let (db, root, _) = lib();
        let mut c = db
            .collections()
            .unwrap()
            .into_iter()
            .find(|c| c.id == root)
            .unwrap();
        c.include_children = false;
        db.update_collection(&c).unwrap();
        let lib = Library::load(&db).unwrap();
        assert_eq!(lib.count(Filter::Collection(root)), 0);
        assert!(
            lib.view(Filter::Collection(root), "", Sort::default())
                .is_empty()
        );
    }

    #[test]
    fn search_folds_accents_and_sorts() {
        let (db, ..) = lib();
        let lib = Library::load(&db).unwrap();
        assert_eq!(lib.view(Filter::All, "godel", Sort::default()).len(), 1);
        assert_eq!(
            lib.view(Filter::All, "wiles 1995", Sort::default()).len(),
            1
        );
        let by_year = lib.view(
            Filter::All,
            "",
            Sort {
                key: SortKey::Year,
                ascending: true,
            },
        );
        assert_eq!(lib.paper(by_year[0]).unwrap().year, Some(1931));
    }
}
