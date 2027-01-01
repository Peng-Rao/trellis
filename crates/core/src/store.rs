//! The library as the app edits it: every change goes to SQLite and the
//! in-memory snapshot is rebuilt from it.
//!
//! ponytail: a full reload after each change keeps the snapshot trivially
//! consistent. It costs a few milliseconds per thousand papers; batch callers
//! use `batch` so a large import reloads once.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::db::{Database, Error, Result};
use crate::import::{Incoming, find_duplicate};
use crate::library::Library;
use crate::model::{
    Annotation, Collection, CollectionId, Highlight, MAX_COLLECTION_DEPTH, OutlineEntry, Paper,
    PaperId, ReadingPosition, Tag, TagId,
};
use crate::settings::{Settings, database_path};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Duplicate {
    Skip,
    Replace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddOutcome {
    Added(PaperId),
    Replaced(PaperId),
    Skipped(PaperId),
}

impl AddOutcome {
    pub fn id(&self) -> PaperId {
        match self {
            AddOutcome::Added(id) | AddOutcome::Replaced(id) | AddOutcome::Skipped(id) => *id,
        }
    }
}

pub struct Store {
    pub dir: PathBuf,
    db: Database,
    pub lib: Library,
    pub settings: Settings,
    batching: bool,
}

pub const TAG_COLORS: [&str; 8] = [
    "#FF3B30", "#FF9500", "#FFCC00", "#34C759", "#00C7BE", "#007AFF", "#AF52DE", "#8E8E93",
];

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        let db = Database::open(&database_path(dir))?;
        let lib = Library::load(&db)?;
        Ok(Self {
            dir: dir.to_path_buf(),
            db,
            lib,
            settings: Settings::load(dir),
            batching: false,
        })
    }

    /// A throwaway library for tests: an in-memory database, default settings.
    #[cfg(test)]
    pub(crate) fn in_memory() -> Result<Self> {
        let db = Database::open_in_memory()?;
        Ok(Self {
            dir: PathBuf::new(),
            lib: Library::load(&db)?,
            db,
            settings: Settings::default(),
            batching: false,
        })
    }

    pub fn db(&self) -> &Database {
        &self.db
    }

    pub fn reload(&mut self) -> Result<()> {
        if !self.batching {
            let revision = self.lib.highlights_revision;
            self.lib = Library::load(&self.db)?;
            self.lib.highlights_revision = revision + 1;
        }
        Ok(())
    }

    /// Runs `f` in one transaction and reloads once at the end.
    pub fn batch<T>(&mut self, f: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        let was = self.batching;
        self.batching = true;
        self.db.connection().execute_batch("BEGIN")?;
        let out = f(self);
        match &out {
            Ok(_) => self.db.connection().execute_batch("COMMIT")?,
            Err(_) => {
                let _ = self.db.connection().execute_batch("ROLLBACK");
            }
        }
        self.batching = was;
        self.reload()?;
        out
    }

    pub fn save_settings(&self) -> std::io::Result<()> {
        if self.dir.as_os_str().is_empty() {
            return Ok(());
        }
        self.settings.save(&self.dir)
    }

    // Papers

    pub fn save_reading_position(&mut self, id: PaperId, pos: ReadingPosition) -> Result<()> {
        self.db.save_reading_position(id, pos)?;
        self.lib.reading_positions.insert(id, pos);
        Ok(())
    }

    fn assign_citekey(&self, p: &mut Paper) {
        if p.citekey.trim().is_empty() && self.settings.citation.auto_citekey {
            let taken: HashSet<String> = self.lib.citekeys();
            p.citekey = crate::citekey::unique(&self.settings.citation.citekey_pattern, p, &taken);
        }
    }

    /// Adds a paper, or handles it as a duplicate of one already present.
    /// `collections` and `tags` are applied either way, so a duplicate dropped
    /// onto a collection still lands in it.
    pub fn add(
        &mut self,
        incoming: Incoming,
        collections: &[CollectionId],
        tags: &[TagId],
        on_duplicate: Duplicate,
    ) -> Result<AddOutcome> {
        let mut p = incoming.paper;
        let outcome = match find_duplicate(&self.lib, &p).map(|d| d.id) {
            Some(existing) if on_duplicate == Duplicate::Skip => AddOutcome::Skipped(existing),
            Some(existing) => {
                self.replace_with(existing, p)?;
                AddOutcome::Replaced(existing)
            }
            None => {
                self.assign_citekey(&mut p);
                self.db.insert_paper(&p)?;
                // Keep the snapshot's citekeys current inside a batch so the
                // next paper's key is still unique.
                if self.batching {
                    self.lib.papers.push(p.clone());
                }
                AddOutcome::Added(p.id)
            }
        };
        let id = outcome.id();
        for c in collections {
            self.db.add_to_collection(&[id], *c)?;
        }
        for t in tags {
            self.db.add_tag(&[id], *t)?;
        }
        for name in &incoming.tags {
            let tag = self.ensure_tag(name)?;
            self.db.add_tag(&[id], tag)?;
        }
        self.reload()?;
        Ok(outcome)
    }

    /// Replaces a paper's bibliographic data, keeping what the user curated:
    /// rating, note, collections, tags and date added.
    fn replace_with(&mut self, existing: PaperId, incoming: Paper) -> Result<()> {
        let Some(mut old) = self.db.paper(existing)? else {
            return Err(Error::Invalid(
                "the paper to replace no longer exists".into(),
            ));
        };
        // A reference file may name a PDF that is not on this computer.
        let pdf = incoming
            .pdf_path
            .clone()
            .filter(|new| old.pdf_path.as_ref() != Some(new))
            .filter(|new| new.is_file() || !old.pdf_exists());
        let rating = old.rating;
        let note = if incoming.note.is_empty() {
            old.note.clone()
        } else {
            incoming.note.clone()
        };
        let citekey = old.citekey.clone();
        let added = old.date_added;
        old = Paper {
            id: existing,
            rating,
            note,
            citekey: if incoming.citekey.is_empty() {
                citekey
            } else {
                incoming.citekey.clone()
            },
            date_added: added,
            ..incoming
        };
        self.db.update_paper(&old)?;
        match pdf {
            Some(pdf) => self.db.set_pdf(existing, Some(&pdf)),
            None => Ok(()),
        }
    }

    pub fn update(&mut self, p: &Paper) -> Result<()> {
        self.db.update_paper(p)?;
        self.reload()
    }

    pub fn set_rating(&mut self, ids: &[PaperId], rating: u8) -> Result<()> {
        // A second connection (the CLI or sync) may have edited the paper since
        // the last reload. Never write the cached paper back for a rating.
        self.db.transaction(|db| {
            let mut stmt = db
                .connection()
                .prepare("UPDATE papers SET rating = ?1, date_modified = ?2 WHERE id = ?3")?;
            let now = chrono::Utc::now().timestamp();
            for id in ids {
                stmt.execute(rusqlite::params![rating.min(5), now, id.to_string()])?;
            }
            Ok(())
        })?;
        self.reload()
    }

    /// The PDF that can go when `p` is deleted with `ids`: one in Trellis's
    /// folder that no other paper has. Files elsewhere are the user's.
    pub fn own_pdf<'a>(&self, p: &'a Paper, ids: &[PaperId]) -> Option<&'a Path> {
        let path = p.pdf_path.as_deref()?;
        let shared = || {
            let mut papers = self.lib.papers.iter();
            papers.any(|q| !ids.contains(&q.id) && q.pdf_path.as_deref() == Some(path))
        };
        (crate::files::is_stored(&self.dir, path) && path.is_file() && !shared()).then_some(path)
    }

    /// Deletes papers, and Trellis's copies of their PDFs too when asked.
    pub fn delete(&mut self, ids: &[PaperId], delete_pdfs: bool) -> Result<Vec<String>> {
        let mut failures = Vec::new();
        if delete_pdfs {
            for p in ids.iter().filter_map(|id| self.lib.paper(*id)) {
                if let Some(path) = self.own_pdf(p, ids)
                    && let Err(e) = std::fs::remove_file(path)
                {
                    failures.push(format!("{}: {e}", path.display()));
                }
            }
        }
        self.db.delete_papers(ids)?;
        self.reload()?;
        Ok(failures)
    }

    /// Update only the note. The CLI may append while the desktop is editing
    /// another field, so read the previous value inside the same statement.
    pub fn set_note(&mut self, id: PaperId, note: &str, append: bool) -> Result<()> {
        self.db.connection().execute(
            "UPDATE papers SET note = CASE WHEN ?1 AND trim(note, ?2) != ''
             THEN rtrim(note, ?2) || char(10, 10) || ?3 ELSE ?3 END,
             date_modified = ?4 WHERE id = ?5",
            rusqlite::params![
                append,
                " \t\n\r",
                note,
                chrono::Utc::now().timestamp(),
                id.to_string()
            ],
        )?;
        self.reload()
    }

    /// Brings the snapshot up to date with a PDF copied or renamed in the
    /// database, without a reload.
    pub fn pdf_moved(&mut self, id: PaperId, to: &Path) {
        if let Some(p) = self.lib.papers.iter_mut().find(|p| p.id == id) {
            p.pdf_path = Some(to.to_path_buf());
        }
    }

    /// Gives a paper a PDF, or takes it away. One outside Trellis's folder is
    /// for [`crate::files::store_outside`] to copy in.
    pub fn set_pdf(&mut self, id: PaperId, path: Option<PathBuf>) -> Result<()> {
        self.db.set_pdf(id, path.as_deref())?;
        if path.is_none() {
            self.db.replace_annotations(id, &[])?;
        }
        self.reload()
    }

    // Annotations

    /// The PDF's annotations and the highlights made in Trellis, by page.
    pub fn annotations(&self, id: PaperId) -> Vec<Annotation> {
        self.db.paper_annotations(id).unwrap_or_default()
    }

    pub fn highlights(&self, id: PaperId) -> Vec<Highlight> {
        self.db.highlights(id).unwrap_or_default()
    }

    /// Stores a highlight made in the viewer; returns it with its new id.
    pub fn add_highlight(&mut self, mut h: Highlight) -> Result<Highlight> {
        h.id = self.db.insert_highlight(&h)?;
        *self.lib.annotation_counts.entry(h.paper_id).or_default() += 1;
        self.lib.highlights_revision += 1;
        Ok(h)
    }

    pub fn update_highlight(&mut self, h: &Highlight) -> Result<()> {
        self.db.update_highlight(h.id, &h.color, &h.note)?;
        self.lib.highlights_revision += 1;
        Ok(())
    }

    pub fn delete_highlight(&mut self, h: &Highlight) -> Result<()> {
        self.db.delete_highlight(h.id)?;
        if let Some(n) = self.lib.annotation_counts.get_mut(&h.paper_id) {
            *n = n.saturating_sub(1);
        }
        self.lib.highlights_revision += 1;
        Ok(())
    }

    /// The outline a paper was given in Trellis; empty when it has none.
    pub fn outline(&self, id: PaperId) -> Vec<OutlineEntry> {
        self.db.outline(id).unwrap_or_default()
    }

    /// Gives a paper an outline in place of the one it has; an empty one
    /// takes it away. The PDF's own stays in the PDF.
    pub fn set_outline(&mut self, id: PaperId, items: &[OutlineEntry]) -> Result<()> {
        self.db.set_outline(id, items)
    }

    pub fn set_annotations(
        &mut self,
        id: PaperId,
        annotations: &[Annotation],
        mtime: Option<i64>,
    ) -> Result<()> {
        self.db.replace_annotations(id, annotations)?;
        if let Some(mut p) = self.lib.paper(id).cloned() {
            p.pdf_mtime = mtime;
            // Not `update_paper`: reading annotations is not an edit, so the
            // modification date stays.
            self.db.connection().execute(
                "UPDATE papers SET pdf_mtime = ?2 WHERE id = ?1",
                rusqlite::params![p.id.to_string(), mtime],
            )?;
        }
        self.reload()
    }

    // Collections

    pub fn create_collection(
        &mut self,
        name: &str,
        parent: Option<CollectionId>,
    ) -> Result<CollectionId> {
        if let Some(parent) = parent
            && self.lib.collection_depth(parent) >= MAX_COLLECTION_DEPTH
        {
            return Err(Error::Invalid(format!(
                "Collections nest at most {MAX_COLLECTION_DEPTH} levels deep."
            )));
        }
        let sort_order = self
            .lib
            .child_collections(parent)
            .last()
            .map_or(0, |c| c.sort_order + 1);
        let c = Collection {
            id: Uuid::new_v4(),
            name: name.trim().to_string(),
            parent,
            sort_order,
            include_children: true,
        };
        self.db.insert_collection(&c)?;
        self.reload()?;
        Ok(c.id)
    }

    pub fn rename_collection(&mut self, id: CollectionId, name: &str) -> Result<()> {
        if let Some(mut c) = self.lib.collection(id).cloned() {
            c.name = name.trim().to_string();
            self.db.update_collection(&c)?;
        }
        self.reload()
    }

    pub fn set_include_children(&mut self, id: CollectionId, include: bool) -> Result<()> {
        if let Some(mut c) = self.lib.collection(id).cloned() {
            c.include_children = include;
            self.db.update_collection(&c)?;
        }
        self.reload()
    }

    pub fn delete_collection(&mut self, id: CollectionId) -> Result<()> {
        self.db.delete_collection(id)?;
        self.reload()
    }

    /// Moves a collection under `parent` at position `index` among its new
    /// siblings. Refused when it would exceed the depth limit or nest a
    /// collection inside itself.
    pub fn move_collection(
        &mut self,
        id: CollectionId,
        parent: Option<CollectionId>,
        index: usize,
    ) -> Result<()> {
        if let Some(parent) = parent {
            if self.lib.descendants(id).contains(&parent) {
                return Err(Error::Invalid(
                    "A collection cannot go inside itself.".into(),
                ));
            }
            let subtree_height = subtree_height(&self.lib, id);
            if self.lib.collection_depth(parent) + subtree_height > MAX_COLLECTION_DEPTH {
                return Err(Error::Invalid(format!(
                    "Collections nest at most {MAX_COLLECTION_DEPTH} levels deep."
                )));
            }
        }
        let Some(mut moving) = self.lib.collection(id).cloned() else {
            return Ok(());
        };
        let mut siblings: Vec<Collection> = self
            .lib
            .child_collections(parent)
            .into_iter()
            .filter(|c| c.id != id)
            .cloned()
            .collect();
        moving.parent = parent;
        siblings.insert(index.min(siblings.len()), moving);
        self.batch(|s| {
            for (i, mut c) in siblings.into_iter().enumerate() {
                c.sort_order = i as i64;
                s.db.update_collection(&c)?;
            }
            Ok(())
        })
    }

    // Tags

    pub fn ensure_tag(&mut self, name: &str) -> Result<TagId> {
        if let Some(t) = self.lib.tag_by_name(name) {
            return Ok(t.id);
        }
        // Inside a batch the snapshot is stale, so ask the database too.
        if let Some(t) = self
            .db
            .tags()?
            .into_iter()
            .find(|t| t.name.eq_ignore_ascii_case(name.trim()))
        {
            return Ok(t.id);
        }
        self.create_tag(name, None)
    }

    pub fn create_tag(&mut self, name: &str, color: Option<String>) -> Result<TagId> {
        let existing = self.db.tags()?;
        let sort_order = existing.iter().map(|t| t.sort_order + 1).max().unwrap_or(0);
        let color =
            color.or_else(|| Some(TAG_COLORS[existing.len() % TAG_COLORS.len()].to_string()));
        let t = Tag {
            id: Uuid::new_v4(),
            name: name.trim().to_string(),
            color,
            sort_order,
        };
        self.db.insert_tag(&t)?;
        self.reload()?;
        Ok(t.id)
    }

    pub fn rename_tag(&mut self, id: TagId, name: &str) -> Result<()> {
        if let Some(mut t) = self.lib.tag(id).cloned() {
            t.name = name.trim().to_string();
            self.db.update_tag(&t)?;
        }
        self.reload()
    }

    pub fn set_tag_color(&mut self, id: TagId, color: Option<String>) -> Result<()> {
        if let Some(mut t) = self.lib.tag(id).cloned() {
            t.color = color;
            self.db.update_tag(&t)?;
        }
        self.reload()
    }

    pub fn delete_tag(&mut self, id: TagId) -> Result<()> {
        self.db.delete_tag(id)?;
        self.reload()
    }

    pub fn move_tag(&mut self, id: TagId, index: usize) -> Result<()> {
        let mut tags: Vec<Tag> = self
            .lib
            .tags
            .iter()
            .filter(|t| t.id != id)
            .cloned()
            .collect();
        let Some(moving) = self.lib.tag(id).cloned() else {
            return Ok(());
        };
        tags.insert(index.min(tags.len()), moving);
        self.batch(|s| {
            for (i, mut t) in tags.into_iter().enumerate() {
                t.sort_order = i as i64;
                s.db.update_tag(&t)?;
            }
            Ok(())
        })
    }

    // Membership

    pub fn add_to_collection(&mut self, papers: &[PaperId], c: CollectionId) -> Result<()> {
        self.db.add_to_collection(papers, c)?;
        self.reload()
    }

    pub fn remove_from_collection(&mut self, papers: &[PaperId], c: CollectionId) -> Result<()> {
        self.db.remove_from_collection(papers, c)?;
        self.reload()
    }

    pub fn add_tag(&mut self, papers: &[PaperId], t: TagId) -> Result<()> {
        self.db.add_tag(papers, t)?;
        self.reload()
    }

    pub fn remove_tag(&mut self, papers: &[PaperId], t: TagId) -> Result<()> {
        self.db.remove_tag(papers, t)?;
        self.reload()
    }

    /// Remembers journal impacts looked up from OpenAlex.
    pub fn save_journal_metrics(&mut self, found: &[crate::journals::JournalImpact]) -> Result<()> {
        for j in found {
            self.db.save_journal_metric(j)?;
            self.lib.journals.insert(j.key.clone(), j.clone());
        }
        Ok(())
    }

    /// Replaces the database with another file (a restored backup) and reopens.
    pub fn replace_database(&mut self, new_db: &Path) -> Result<()> {
        let path = database_path(&self.dir);
        // Close our handle first so SQLite releases the WAL files.
        self.db = Database::open_in_memory()?;
        for ext in ["sqlite-wal", "sqlite-shm"] {
            let _ = std::fs::remove_file(path.with_extension(ext));
        }
        std::fs::copy(new_db, &path)
            .map_err(|e| Error::Invalid(format!("cannot restore the library: {e}")))?;
        self.db = Database::open(&path)?;
        self.reload()
    }
}

fn subtree_height(lib: &Library, id: CollectionId) -> usize {
    1 + lib
        .child_collections(Some(id))
        .iter()
        .map(|c| subtree_height(lib, c.id))
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Author;

    #[test]
    fn rating_and_pdf_changes_preserve_concurrent_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let mut paper = Paper::new("One");
        store.db().insert_paper(&paper).unwrap();
        store.reload().unwrap();
        let other = Store::open(dir.path()).unwrap();
        paper.note = "New note".into();
        other.db().update_paper(&paper).unwrap();
        store.set_rating(&[paper.id], 9).unwrap();
        let saved = store.lib.paper(paper.id).unwrap();
        assert_eq!(saved.note, "New note");
        assert_eq!(saved.rating, 5);
        let mut paper = other.db().paper(paper.id).unwrap().unwrap();
        paper.title = "New title".into();
        other.db().update_paper(&paper).unwrap();
        store
            .set_pdf(paper.id, Some(dir.path().join("one.pdf")))
            .unwrap();
        assert_eq!(store.lib.paper(paper.id).unwrap().title, "New title");
        store.set_note(paper.id, "More", true).unwrap();
        let saved = store.lib.paper(paper.id).unwrap();
        assert_eq!(saved.note, "New note\n\nMore");
        assert_eq!(saved.rating, 5);
        assert!(saved.pdf_path.is_some());
    }

    #[test]
    fn an_edit_from_before_keeps_where_the_pdf_is_now() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let mut read_before = Paper::new("One");
        read_before.pdf_path = Some(dir.path().join("original.pdf"));
        store.db().insert_paper(&read_before).unwrap();
        let stored = dir.path().join("PDFs/one.pdf");
        store.set_pdf(read_before.id, Some(stored.clone())).unwrap();
        read_before.title = "New title".into();
        store.update(&read_before).unwrap();
        let p = store.lib.paper(read_before.id).unwrap();
        assert_eq!(
            (p.title.as_str(), p.pdf_path.as_ref()),
            ("New title", Some(&stored))
        );
    }

    #[test]
    fn replacing_a_paper_does_not_swap_its_pdf_for_a_missing_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let (kept, other) = (dir.path().join("kept.pdf"), dir.path().join("other.pdf"));
        std::fs::write(&kept, b"kept").unwrap();
        let mut replace = |pdf: &Path| {
            let mut inc = incoming("A Mathematical Theory of Communication");
            inc.paper.pdf_path = Some(pdf.to_path_buf());
            let id = store.add(inc, &[], &[], Duplicate::Replace).unwrap().id();
            store.lib.paper(id).unwrap().pdf_path.clone().unwrap()
        };
        assert_eq!(replace(&kept), kept);
        assert_eq!(replace(&other), kept);
        std::fs::write(&other, b"other").unwrap();
        assert_eq!(replace(&other), other);
    }

    #[test]
    fn only_trellis_own_pdfs_go_with_their_papers() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("lib")).unwrap();
        let stored = crate::files::pdf_dir(&store.dir).join("a.pdf");
        std::fs::create_dir_all(stored.parent().unwrap()).unwrap();
        let users = dir.path().join("b.pdf");
        let ids = [&stored, &stored, &users].map(|pdf| {
            std::fs::write(pdf, b"content").unwrap();
            let p = Paper::new("One");
            store.db().insert_paper(&p).unwrap();
            store.db().set_pdf(p.id, Some(pdf)).unwrap();
            p.id
        });
        store.reload().unwrap();
        store.delete(&[ids[0], ids[2]], true).unwrap();
        assert!(stored.exists(), "another paper has it");
        assert!(users.exists(), "the user's own file");
        store.delete(&[ids[1]], true).unwrap();
        assert!(!stored.exists());
    }

    fn incoming(title: &str) -> Incoming {
        let mut p = Paper::new(title);
        p.authors = vec![Author::new("Shannon", "Claude")];
        p.year = Some(1948);
        Incoming {
            paper: p,
            tags: vec!["theory".into()],
        }
    }

    #[test]
    fn add_assigns_unique_citekeys_and_tags() {
        let mut s = Store::in_memory().unwrap();
        let a = s
            .add(
                incoming("A Mathematical Theory of Communication"),
                &[],
                &[],
                Duplicate::Skip,
            )
            .unwrap();
        let b = s
            .add(
                incoming("Another Shannon Paper Entirely"),
                &[],
                &[],
                Duplicate::Skip,
            )
            .unwrap();
        assert_eq!(s.lib.paper(a.id()).unwrap().citekey, "shannon:1948");
        assert_eq!(s.lib.paper(b.id()).unwrap().citekey, "shannon:1948a");
        assert_eq!(s.lib.tags.len(), 1);
        assert_eq!(s.lib.tags_of(b.id()).len(), 1);
    }

    #[test]
    fn duplicates_skip_or_replace_keeping_curation() {
        let mut s = Store::in_memory().unwrap();
        let a = s
            .add(
                incoming("A Mathematical Theory of Communication"),
                &[],
                &[],
                Duplicate::Skip,
            )
            .unwrap()
            .id();
        s.set_rating(&[a], 5).unwrap();
        let again = s
            .add(
                incoming("A mathematical theory of communication"),
                &[],
                &[],
                Duplicate::Skip,
            )
            .unwrap();
        assert_eq!(again, AddOutcome::Skipped(a));
        let mut inc = incoming("A Mathematical Theory of Communication");
        inc.paper.journal = "Bell System Technical Journal".into();
        let replaced = s.add(inc, &[], &[], Duplicate::Replace).unwrap();
        assert_eq!(replaced, AddOutcome::Replaced(a));
        let p = s.lib.paper(a).unwrap();
        assert_eq!(
            (p.rating, p.journal.as_str()),
            (5, "Bell System Technical Journal")
        );
        assert_eq!(s.lib.papers.len(), 1);
    }

    #[test]
    fn collection_depth_is_limited() {
        let mut s = Store::in_memory().unwrap();
        let a = s.create_collection("A", None).unwrap();
        let b = s.create_collection("B", Some(a)).unwrap();
        let c = s.create_collection("C", Some(b)).unwrap();
        assert!(s.create_collection("D", Some(c)).is_err());
        let x = s.create_collection("X", None).unwrap();
        let _y = s.create_collection("Y", Some(x)).unwrap();
        assert!(s.move_collection(x, Some(b), 0).is_err());
        assert!(s.move_collection(a, Some(c), 0).is_err());
        s.move_collection(x, Some(a), 0).unwrap();
        assert_eq!(s.lib.collection(x).unwrap().parent, Some(a));
        assert_eq!(s.lib.child_collections(Some(a))[0].id, x);
    }
}
