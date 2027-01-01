//! The library's SQLite store. Everything Trellis knows about a paper lives
//! here; its PDF is a file, known by its path (see `files.rs`).

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use uuid::Uuid;

use crate::model::{
    Annotation, AnnotationKind, Author, Collection, CollectionId, Highlight, OutlineEntry, Paper,
    PaperId, PaperType, ReadingPosition, Tag, TagId,
};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    Json(serde_json::Error),
    Invalid(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Sqlite(e) => write!(f, "database error: {e}"),
            Error::Json(e) => write!(f, "stored data is malformed: {e}"),
            Error::Invalid(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sqlite(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

pub const SCHEMA_VERSION: i64 = 4;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS papers (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL DEFAULT '',
    authors TEXT NOT NULL DEFAULT '[]',
    year INTEGER,
    journal TEXT NOT NULL DEFAULT '',
    doi TEXT NOT NULL DEFAULT '',
    volume TEXT NOT NULL DEFAULT '',
    issue TEXT NOT NULL DEFAULT '',
    pages TEXT NOT NULL DEFAULT '',
    abstract TEXT NOT NULL DEFAULT '',
    isbn TEXT NOT NULL DEFAULT '',
    url TEXT NOT NULL DEFAULT '',
    arxiv_id TEXT NOT NULL DEFAULT '',
    publisher TEXT NOT NULL DEFAULT '',
    paper_type TEXT NOT NULL DEFAULT 'article',
    citekey TEXT NOT NULL DEFAULT '',
    rating INTEGER NOT NULL DEFAULT 0,
    note TEXT NOT NULL DEFAULT '',
    pdf_path TEXT,
    pdf_mtime INTEGER,
    date_added INTEGER NOT NULL,
    date_modified INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS papers_doi ON papers(doi);
CREATE INDEX IF NOT EXISTS papers_citekey ON papers(citekey);

CREATE TABLE IF NOT EXISTS reading_positions (
    paper_id TEXT PRIMARY KEY REFERENCES papers(id) ON DELETE CASCADE,
    page INTEGER NOT NULL CHECK (page BETWEEN 1 AND total),
    total INTEGER NOT NULL CHECK (total > 0)
);

CREATE TABLE IF NOT EXISTS collections (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    parent_id TEXT REFERENCES collections(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL DEFAULT 0,
    include_children INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS tags (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    color TEXT,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS paper_collections (
    paper_id TEXT NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    PRIMARY KEY (paper_id, collection_id)
);

CREATE TABLE IF NOT EXISTS paper_tags (
    paper_id TEXT NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    tag_id TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (paper_id, tag_id)
);

CREATE TABLE IF NOT EXISTS annotations (
    id INTEGER PRIMARY KEY,
    paper_id TEXT NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL,
    page_index INTEGER NOT NULL,
    page_label TEXT NOT NULL DEFAULT '',
    rect TEXT NOT NULL DEFAULT '[0,0,0,0]',
    text TEXT NOT NULL DEFAULT '',
    comment TEXT NOT NULL DEFAULT '',
    color TEXT NOT NULL DEFAULT '',
    image_png BLOB
);
CREATE INDEX IF NOT EXISTS annotations_paper ON annotations(paper_id, seq);

CREATE TABLE IF NOT EXISTS highlights (
    id INTEGER PRIMARY KEY,
    paper_id TEXT NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    page_index INTEGER NOT NULL,
    quote TEXT NOT NULL,
    occurrence INTEGER NOT NULL DEFAULT 0,
    color TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    created INTEGER NOT NULL,
    -- Names the highlight across computers; `id` is only this database's.
    uid TEXT
);
CREATE INDEX IF NOT EXISTS highlights_paper ON highlights(paper_id, page_index);

-- Outlines given to papers in Trellis, shown in place of their PDF's own: a
-- JSON list of `OutlineEntry`.
CREATE TABLE IF NOT EXISTS outlines (
    paper_id TEXT PRIMARY KEY REFERENCES papers(id) ON DELETE CASCADE,
    items TEXT NOT NULL,
    created INTEGER NOT NULL
);

-- Journal impact looked up from OpenAlex (see journals.rs). A cache on each
-- computer: not synced, and not part of the schema version.
CREATE TABLE IF NOT EXISTS journal_metrics (
    key TEXT PRIMARY KEY,
    name TEXT NOT NULL DEFAULT '',
    impact REAL,
    h_index INTEGER,
    source TEXT NOT NULL DEFAULT '',
    fetched INTEGER NOT NULL
);
"#;

const PAPER_COLUMNS: &str = "id, title, authors, year, journal, doi, volume, issue, pages, abstract, \
    isbn, url, arxiv_id, publisher, paper_type, citekey, rating, note, pdf_path, pdf_mtime, \
    date_added, date_modified";

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| Error::Invalid(format!("cannot create {}: {e}", dir.display())))?;
        }
        let conn = Connection::open(path)?;
        Self::configure(conn)
    }

    /// For the CLI and the picker: they read while the app may be writing,
    /// which WAL allows without either side blocking.
    pub fn open_read_only(path: &Path) -> Result<Self> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::configure(Connection::open_in_memory()?)
    }

    fn configure(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(Error::Invalid(format!(
                "this library was written by a newer Trellis (schema {version})"
            )));
        }
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(crate::chat::SCHEMA)?;
        crate::sync::install(&conn)?;
        // Only when it changes: a write would make the app reload the library
        // whenever the background sync opens the database.
        if version != SCHEMA_VERSION {
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok(Self { conn })
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// A consistent copy of the whole database, for backups.
    pub fn snapshot_to(&self, path: &Path) -> Result<()> {
        let _ = std::fs::remove_file(path);
        self.conn
            .execute("VACUUM INTO ?1", params![path.to_string_lossy()])?;
        Ok(())
    }

    pub fn transaction<T>(&mut self, f: impl FnOnce(&Database) -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN")?;
        match f(self) {
            Ok(v) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Runs `f` with the database locked for writing, by the app and the
    /// `trellis` tool alike. What `f` finds out stays true until it is done.
    pub fn exclusively<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let out = f().and_then(|v| {
            self.conn.execute_batch("COMMIT")?;
            Ok(v)
        });
        if out.is_err() {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        out
    }

    // Papers

    /// The schema version on disk. The read-only CLI can open a library the
    /// desktop app has not upgraded yet, so newer tables may be missing.
    /// Changes whenever another connection — the `trellis` CLI, an AI agent running it — commits
    /// to the database, so the app can tell when to reload.
    pub fn data_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .pragma_query_value(None, "data_version", |r| r.get::<_, i64>(0))?)
    }

    fn version(&self) -> Result<i64> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?)
    }

    /// Every cached journal impact. Empty for a database the app has not
    /// opened since the table was added (the read-only CLI may see one).
    pub fn journal_metrics(&self) -> Result<Vec<crate::journals::JournalImpact>> {
        let Ok(mut stmt) = self
            .conn
            .prepare("SELECT key, name, impact, h_index, source, fetched FROM journal_metrics")
        else {
            return Ok(Vec::new());
        };
        let rows = stmt.query_map([], |r| {
            Ok(crate::journals::JournalImpact {
                key: r.get(0)?,
                name: r.get(1)?,
                impact: r.get(2)?,
                h_index: r.get(3)?,
                source: r.get(4)?,
                fetched: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save_journal_metric(&self, j: &crate::journals::JournalImpact) -> Result<()> {
        self.conn.execute(
            "INSERT INTO journal_metrics (key, name, impact, h_index, source, fetched)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(key) DO UPDATE SET name = excluded.name, impact = excluded.impact,
             h_index = excluded.h_index, source = excluded.source, fetched = excluded.fetched",
            params![j.key, j.name, j.impact, j.h_index, j.source, j.fetched],
        )?;
        Ok(())
    }

    pub fn reading_positions(&self) -> Result<std::collections::HashMap<PaperId, ReadingPosition>> {
        if self.version()? < 2 {
            return Ok(Default::default());
        }
        let mut stmt = self
            .conn
            .prepare("SELECT paper_id, page, total FROM reading_positions")?;
        let positions = stmt
            .query_map([], |r| {
                Ok((
                    uuid_col(r, 0)?,
                    ReadingPosition {
                        page: r.get(1)?,
                        total: r.get(2)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(positions)
    }

    pub fn save_reading_position(&self, id: PaperId, pos: ReadingPosition) -> Result<()> {
        self.conn.execute(
            "INSERT INTO reading_positions (paper_id, page, total) VALUES (?1, ?2, ?3)
             ON CONFLICT(paper_id) DO UPDATE SET page=excluded.page, total=excluded.total",
            params![id.to_string(), pos.page, pos.total],
        )?;
        Ok(())
    }

    pub fn papers(&self) -> Result<Vec<Paper>> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {PAPER_COLUMNS} FROM papers"))?;
        let rows = stmt.query_map([], paper_from_row)?;
        rows.map(|r| r.map_err(Error::from)?).collect()
    }

    pub fn paper(&self, id: PaperId) -> Result<Option<Paper>> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {PAPER_COLUMNS} FROM papers WHERE id = ?1"))?;
        let found = stmt
            .query_row(params![id.to_string()], paper_from_row)
            .optional()?;
        found.transpose()
    }

    pub fn insert_paper(&self, p: &Paper) -> Result<()> {
        self.conn.execute(
            &format!(
                "INSERT INTO papers ({PAPER_COLUMNS}) VALUES \
                 (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)"
            ),
            params![
                p.id.to_string(),
                p.title,
                serde_json::to_string(&p.authors)?,
                p.year,
                p.journal,
                p.doi,
                p.volume,
                p.issue,
                p.pages,
                p.abstract_text,
                p.isbn,
                p.url,
                p.arxiv_id,
                p.publisher,
                p.paper_type.key(),
                p.citekey,
                p.rating,
                p.note,
                p.pdf_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned()),
                p.pdf_mtime,
                p.date_added,
                p.date_modified,
            ],
        )?;
        Ok(())
    }

    /// Writes a paper's fields, all but where its PDF is: `p` may have been
    /// read a while ago, and the file copied or renamed since.
    pub fn update_paper(&self, p: &Paper) -> Result<()> {
        self.conn.execute(
            "UPDATE papers SET title=?2, authors=?3, year=?4, journal=?5, doi=?6, volume=?7, \
             issue=?8, pages=?9, abstract=?10, isbn=?11, url=?12, arxiv_id=?13, publisher=?14, \
             paper_type=?15, citekey=?16, rating=?17, note=?18, date_modified=?19 WHERE id=?1",
            params![
                p.id.to_string(),
                p.title,
                serde_json::to_string(&p.authors)?,
                p.year,
                p.journal,
                p.doi,
                p.volume,
                p.issue,
                p.pages,
                p.abstract_text,
                p.isbn,
                p.url,
                p.arxiv_id,
                p.publisher,
                p.paper_type.key(),
                p.citekey,
                p.rating,
                p.note,
                chrono::Utc::now().timestamp(),
            ],
        )?;
        Ok(())
    }

    /// Gives a paper another PDF, or none.
    pub fn set_pdf(&self, id: PaperId, path: Option<&Path>) -> Result<()> {
        self.conn.execute(
            "UPDATE papers SET pdf_path = ?1, pdf_mtime = NULL, date_modified = ?2 WHERE id = ?3",
            params![
                path.map(Path::to_string_lossy),
                chrono::Utc::now().timestamp(),
                id.to_string()
            ],
        )?;
        Ok(())
    }

    /// Points a paper at a copy of its PDF, unless it has another PDF than
    /// `from` by now. The same PDF elsewhere is not an edit: the paper's
    /// modification date and what was read from the file stay.
    pub fn repoint_pdf(&self, id: PaperId, from: &Path, to: &Path) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE papers SET pdf_path = ?3 WHERE id = ?1 AND pdf_path = ?2",
            params![id.to_string(), from.to_string_lossy(), to.to_string_lossy()],
        )?;
        Ok(n > 0)
    }

    /// Follows a PDF that was renamed, for every paper that has it.
    pub fn move_pdf(&self, from: &Path, to: &Path) -> Result<()> {
        self.conn.execute(
            "UPDATE papers SET pdf_path = ?2 WHERE pdf_path = ?1",
            params![from.to_string_lossy(), to.to_string_lossy()],
        )?;
        Ok(())
    }

    /// Whether any paper has this PDF.
    pub fn pdf_in_use(&self, path: &Path) -> Result<bool> {
        Ok(self
            .conn
            .prepare("SELECT 1 FROM papers WHERE pdf_path = ?1")?
            .exists(params![path.to_string_lossy()])?)
    }

    pub fn delete_papers(&self, ids: &[PaperId]) -> Result<()> {
        let mut stmt = self.conn.prepare("DELETE FROM papers WHERE id = ?1")?;
        for id in ids {
            stmt.execute(params![id.to_string()])?;
        }
        Ok(())
    }

    // Collections

    pub fn collections(&self) -> Result<Vec<Collection>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, parent_id, sort_order, include_children FROM collections \
             ORDER BY sort_order, name",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Collection {
                id: uuid_col(r, 0)?,
                name: r.get(1)?,
                parent: r
                    .get::<_, Option<String>>(2)?
                    .and_then(|s| Uuid::parse_str(&s).ok()),
                sort_order: r.get(3)?,
                include_children: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn insert_collection(&self, c: &Collection) -> Result<()> {
        self.conn.execute(
            "INSERT INTO collections (id, name, parent_id, sort_order, include_children) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                c.id.to_string(),
                c.name,
                c.parent.map(|p| p.to_string()),
                c.sort_order,
                c.include_children
            ],
        )?;
        Ok(())
    }

    pub fn update_collection(&self, c: &Collection) -> Result<()> {
        self.conn.execute(
            "UPDATE collections SET name=?2, parent_id=?3, sort_order=?4, include_children=?5 \
             WHERE id=?1",
            params![
                c.id.to_string(),
                c.name,
                c.parent.map(|p| p.to_string()),
                c.sort_order,
                c.include_children
            ],
        )?;
        Ok(())
    }

    pub fn delete_collection(&self, id: CollectionId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM collections WHERE id = ?1",
            params![id.to_string()],
        )?;
        Ok(())
    }

    // Tags

    pub fn tags(&self) -> Result<Vec<Tag>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, color, sort_order FROM tags ORDER BY sort_order, name")?;
        let rows = stmt.query_map([], |r| {
            Ok(Tag {
                id: uuid_col(r, 0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                sort_order: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn insert_tag(&self, t: &Tag) -> Result<()> {
        self.conn.execute(
            "INSERT INTO tags (id, name, color, sort_order) VALUES (?1, ?2, ?3, ?4)",
            params![t.id.to_string(), t.name, t.color, t.sort_order],
        )?;
        Ok(())
    }

    pub fn update_tag(&self, t: &Tag) -> Result<()> {
        self.conn.execute(
            "UPDATE tags SET name=?2, color=?3, sort_order=?4 WHERE id=?1",
            params![t.id.to_string(), t.name, t.color, t.sort_order],
        )?;
        Ok(())
    }

    pub fn delete_tag(&self, id: TagId) -> Result<()> {
        self.conn
            .execute("DELETE FROM tags WHERE id = ?1", params![id.to_string()])?;
        Ok(())
    }

    // Membership

    pub fn paper_collections(&self) -> Result<Vec<(PaperId, CollectionId)>> {
        pairs(
            &self.conn,
            "SELECT paper_id, collection_id FROM paper_collections",
        )
    }

    pub fn paper_tags(&self) -> Result<Vec<(PaperId, TagId)>> {
        pairs(&self.conn, "SELECT paper_id, tag_id FROM paper_tags")
    }

    pub fn add_to_collection(&self, papers: &[PaperId], collection: CollectionId) -> Result<()> {
        let mut stmt = self.conn.prepare(
            "INSERT OR IGNORE INTO paper_collections (paper_id, collection_id) VALUES (?1, ?2)",
        )?;
        for p in papers {
            stmt.execute(params![p.to_string(), collection.to_string()])?;
        }
        Ok(())
    }

    pub fn remove_from_collection(
        &self,
        papers: &[PaperId],
        collection: CollectionId,
    ) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare("DELETE FROM paper_collections WHERE paper_id = ?1 AND collection_id = ?2")?;
        for p in papers {
            stmt.execute(params![p.to_string(), collection.to_string()])?;
        }
        Ok(())
    }

    pub fn add_tag(&self, papers: &[PaperId], tag: TagId) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare("INSERT OR IGNORE INTO paper_tags (paper_id, tag_id) VALUES (?1, ?2)")?;
        for p in papers {
            stmt.execute(params![p.to_string(), tag.to_string()])?;
        }
        Ok(())
    }

    pub fn remove_tag(&self, papers: &[PaperId], tag: TagId) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare("DELETE FROM paper_tags WHERE paper_id = ?1 AND tag_id = ?2")?;
        for p in papers {
            stmt.execute(params![p.to_string(), tag.to_string()])?;
        }
        Ok(())
    }

    // Annotations

    pub fn annotations(&self, paper: PaperId) -> Result<Vec<Annotation>> {
        let mut stmt = self.conn.prepare(
            "SELECT kind, page_index, page_label, rect, text, comment, color, image_png \
             FROM annotations WHERE paper_id = ?1 ORDER BY seq",
        )?;
        let rows = stmt.query_map(params![paper.to_string()], |r| {
            let kind: String = r.get(0)?;
            let rect: String = r.get(3)?;
            Ok(Annotation {
                kind: AnnotationKind::from_key(&kind).unwrap_or(AnnotationKind::Text),
                page_index: r.get(1)?,
                page_label: r.get(2)?,
                rect: serde_json::from_str(&rect).unwrap_or_default(),
                text: r.get(4)?,
                comment: r.get(5)?,
                color: r.get(6)?,
                image_png: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The PDF's annotations followed, page by page, by the highlights made in
    /// Trellis: what the inspector shows and notes export.
    pub fn paper_annotations(&self, paper: PaperId) -> Result<Vec<Annotation>> {
        let mut all = self.annotations(paper)?;
        all.extend(self.highlights(paper)?.iter().map(Highlight::to_annotation));
        all.sort_by_key(|a| a.page_index);
        Ok(all)
    }

    pub fn highlights(&self, paper: PaperId) -> Result<Vec<Highlight>> {
        if self.version()? < 3 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, paper_id, page_index, quote, occurrence, color, note, created \
             FROM highlights WHERE paper_id = ?1 ORDER BY page_index, id",
        )?;
        let rows = stmt.query_map(params![paper.to_string()], |r| {
            Ok(Highlight {
                id: r.get(0)?,
                paper_id: uuid_col(r, 1)?,
                page_index: r.get(2)?,
                quote: r.get(3)?,
                occurrence: r.get(4)?,
                color: r.get(5)?,
                note: r.get(6)?,
                created: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Stores a new highlight and returns its id.
    pub fn insert_highlight(&self, h: &Highlight) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO highlights \
             (paper_id, page_index, quote, occurrence, color, note, created, uid) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                h.paper_id.to_string(),
                h.page_index,
                h.quote,
                h.occurrence,
                h.color,
                h.note,
                h.created,
                Uuid::new_v4().to_string()
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Every highlight in the library, by the `uid` that names it across
    /// computers.
    pub fn all_highlights(&self) -> Result<Vec<(String, Highlight)>> {
        if self.version()? < 3 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, paper_id, page_index, quote, occurrence, color, note, created, \
             COALESCE(uid, CAST(id AS TEXT)) FROM highlights",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(8)?,
                Highlight {
                    id: r.get(0)?,
                    paper_id: uuid_col(r, 1)?,
                    page_index: r.get(2)?,
                    quote: r.get(3)?,
                    occurrence: r.get(4)?,
                    color: r.get(5)?,
                    note: r.get(6)?,
                    created: r.get(7)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Puts back a highlight as it was, with its id and `uid`.
    pub fn restore_highlight(&self, uid: &str, h: &Highlight) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO highlights \
             (id, paper_id, page_index, quote, occurrence, color, note, created, uid) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                h.id,
                h.paper_id.to_string(),
                h.page_index,
                h.quote,
                h.occurrence,
                h.color,
                h.note,
                h.created,
                uid
            ],
        )?;
        Ok(())
    }

    pub fn delete_reading_position(&self, id: PaperId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM reading_positions WHERE paper_id = ?1",
            params![id.to_string()],
        )?;
        Ok(())
    }

    pub fn update_highlight(&self, id: i64, color: &str, note: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE highlights SET color = ?2, note = ?3 WHERE id = ?1",
            params![id, color, note],
        )?;
        Ok(())
    }

    pub fn delete_highlight(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM highlights WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// The outline a paper was given in Trellis; empty when it has none.
    pub fn outline(&self, paper: PaperId) -> Result<Vec<OutlineEntry>> {
        Ok(self
            .read_outlines("WHERE paper_id = ?1", &[&paper.to_string()])?
            .pop()
            .map(|(_, items)| items)
            .unwrap_or_default())
    }

    pub fn all_outlines(&self) -> Result<Vec<(PaperId, Vec<OutlineEntry>)>> {
        self.read_outlines("", &[])
    }

    fn read_outlines(
        &self,
        filter: &str,
        values: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<(PaperId, Vec<OutlineEntry>)>> {
        // The read-only CLI may see a library from before there were any.
        let Ok(mut stmt) = self
            .conn
            .prepare(&format!("SELECT paper_id, items FROM outlines {filter}"))
        else {
            return Ok(Vec::new());
        };
        let rows = stmt.query_map(values, |r| Ok((uuid_col(r, 0)?, r.get::<_, String>(1)?)))?;
        rows.map(|row| {
            let (id, items) = row?;
            Ok((id, serde_json::from_str(&items)?))
        })
        .collect()
    }

    /// Gives a paper an outline in place of the one it has; an empty one
    /// takes it away.
    pub fn set_outline(&self, paper: PaperId, items: &[OutlineEntry]) -> Result<()> {
        if items.is_empty() {
            self.conn.execute(
                "DELETE FROM outlines WHERE paper_id = ?1",
                params![paper.to_string()],
            )?;
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO outlines (paper_id, items, created) VALUES (?1, ?2, ?3)
             ON CONFLICT(paper_id) DO UPDATE SET items = excluded.items, created = excluded.created",
            params![
                paper.to_string(),
                serde_json::to_string(items)?,
                chrono::Utc::now().timestamp()
            ],
        )?;
        Ok(())
    }

    /// Annotations per paper, counting the PDF's and Trellis's highlights.
    pub fn annotation_counts(&self) -> Result<Vec<(PaperId, usize)>> {
        let sql = if self.version()? < 3 {
            "SELECT paper_id, COUNT(*) FROM annotations GROUP BY paper_id"
        } else {
            "SELECT paper_id, COUNT(*) FROM \
             (SELECT paper_id FROM annotations UNION ALL SELECT paper_id FROM highlights) \
             GROUP BY paper_id"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok((uuid_col(r, 0)?, r.get::<_, i64>(1)? as usize)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn replace_annotations(&self, paper: PaperId, annotations: &[Annotation]) -> Result<()> {
        self.conn.execute(
            "DELETE FROM annotations WHERE paper_id = ?1",
            params![paper.to_string()],
        )?;
        let mut stmt = self.conn.prepare(
            "INSERT INTO annotations (paper_id, seq, kind, page_index, page_label, rect, text, \
             comment, color, image_png) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        )?;
        for (seq, a) in annotations.iter().enumerate() {
            stmt.execute(params![
                paper.to_string(),
                seq as i64,
                a.kind.key(),
                a.page_index,
                a.page_label,
                serde_json::to_string(&a.rect)?,
                a.text,
                a.comment,
                a.color,
                a.image_png,
            ])?;
        }
        Ok(())
    }
}

fn pairs(conn: &Connection, sql: &str) -> Result<Vec<(Uuid, Uuid)>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| Ok((uuid_col(r, 0)?, uuid_col(r, 1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn uuid_col(r: &Row, i: usize) -> rusqlite::Result<Uuid> {
    let s: String = r.get(i)?;
    Uuid::parse_str(&s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn paper_from_row(r: &Row) -> rusqlite::Result<Result<Paper>> {
    let authors: String = r.get(2)?;
    let authors: Vec<Author> = match serde_json::from_str(&authors) {
        Ok(a) => a,
        Err(e) => return Ok(Err(e.into())),
    };
    let paper_type: String = r.get(14)?;
    Ok(Ok(Paper {
        id: uuid_col(r, 0)?,
        title: r.get(1)?,
        authors,
        year: r.get(3)?,
        journal: r.get(4)?,
        doi: r.get(5)?,
        volume: r.get(6)?,
        issue: r.get(7)?,
        pages: r.get(8)?,
        abstract_text: r.get(9)?,
        isbn: r.get(10)?,
        url: r.get(11)?,
        arxiv_id: r.get(12)?,
        publisher: r.get(13)?,
        paper_type: PaperType::from_key(&paper_type),
        citekey: r.get(15)?,
        rating: r.get(16)?,
        note: r.get(17)?,
        pdf_path: r.get::<_, Option<String>>(18)?.map(PathBuf::from),
        pdf_mtime: r.get(19)?,
        date_added: r.get(20)?,
        date_modified: r.get(21)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_join_annotations_and_go_with_their_paper() {
        let db = Database::open_in_memory().unwrap();
        let paper = Paper::new("Highlighted");
        db.insert_paper(&paper).unwrap();
        let pdf_note = Annotation {
            kind: AnnotationKind::Text,
            page_index: 2,
            page_label: String::new(),
            rect: [0.0; 4],
            text: String::new(),
            comment: "from the PDF".into(),
            color: String::new(),
            image_png: None,
        };
        db.replace_annotations(paper.id, std::slice::from_ref(&pdf_note))
            .unwrap();
        let mut h = Highlight {
            id: 0,
            paper_id: paper.id,
            page_index: 0,
            quote: "the quoted words".into(),
            occurrence: 1,
            color: "#ffd400".into(),
            note: String::new(),
            created: 1,
        };
        h.id = db.insert_highlight(&h).unwrap();
        db.update_highlight(h.id, "#5fb236", "my note").unwrap();
        h.color = "#5fb236".into();
        h.note = "my note".into();
        assert_eq!(db.highlights(paper.id).unwrap(), [h.clone()]);

        // Highlights sort in by page, and re-reading the PDF keeps them.
        let all = db.paper_annotations(paper.id).unwrap();
        assert_eq!(all, [h.to_annotation(), pdf_note.clone()]);
        db.replace_annotations(paper.id, std::slice::from_ref(&pdf_note))
            .unwrap();
        assert_eq!(db.paper_annotations(paper.id).unwrap().len(), 2);
        assert_eq!(db.annotation_counts().unwrap(), [(paper.id, 2)]);

        db.delete_highlight(h.id).unwrap();
        assert!(db.highlights(paper.id).unwrap().is_empty());
        h.id = db.insert_highlight(&h).unwrap();
        db.delete_papers(&[paper.id]).unwrap();
        assert!(db.highlights(paper.id).unwrap().is_empty());
    }

    #[test]
    fn reading_position_survives_reopen_and_v1_libraries_start_unread() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite");
        let paper = Paper::new("A paper with a bookmark");
        let db = Database::open(&path).unwrap();
        db.insert_paper(&paper).unwrap();
        db.conn
            .execute_batch("DROP TABLE reading_positions; PRAGMA user_version=1")
            .unwrap();
        drop(db);
        assert!(
            Database::open_read_only(&path)
                .unwrap()
                .reading_positions()
                .unwrap()
                .is_empty()
        );

        let db = Database::open(&path).unwrap();
        let pos = ReadingPosition { page: 3, total: 8 };
        db.save_reading_position(paper.id, pos).unwrap();
        db.update_paper(&paper).unwrap();
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(db.reading_positions().unwrap()[&paper.id], pos);
        db.delete_papers(&[paper.id]).unwrap();
        assert!(db.reading_positions().unwrap().is_empty());
    }

    #[test]
    fn paper_round_trip_and_cascade() {
        let db = Database::open_in_memory().unwrap();
        let mut p = Paper::new("Attention Is All You Need");
        p.authors = vec![Author::new("Vaswani", "Ashish")];
        p.year = Some(2017);
        db.insert_paper(&p).unwrap();
        let c = Collection {
            id: Uuid::new_v4(),
            name: "ML".into(),
            parent: None,
            sort_order: 0,
            include_children: true,
        };
        db.insert_collection(&c).unwrap();
        db.add_to_collection(&[p.id], c.id).unwrap();
        assert_eq!(db.papers().unwrap()[0].authors, p.authors);
        assert_eq!(db.paper_collections().unwrap().len(), 1);
        db.delete_papers(&[p.id]).unwrap();
        assert!(db.paper_collections().unwrap().is_empty());
    }
}
