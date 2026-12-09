//! Migration from a Zotero data directory (the folder holding `zotero.sqlite`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::db::{Error, Result};
use crate::import::Incoming;
use crate::model::{Author, MAX_COLLECTION_DEPTH, Paper, PaperType};
use crate::store::{Duplicate, Store};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Summary {
    pub added: usize,
    pub skipped: usize,
    pub collections: usize,
    pub with_pdf: usize,
}

struct ZItem {
    paper: Paper,
    tags: Vec<String>,
    collections: Vec<i64>,
}

struct ZCollection {
    name: String,
    parent: Option<i64>,
}

fn paper_type(zotero: &str) -> Option<PaperType> {
    Some(match zotero {
        "journalArticle" | "magazineArticle" | "newspaperArticle" => PaperType::Article,
        "book" => PaperType::Book,
        "bookSection" => PaperType::InBook,
        "conferencePaper" => PaperType::InProceedings,
        "thesis" => PaperType::Thesis,
        "report" => PaperType::Report,
        "webpage" | "blogPost" | "forumPost" => PaperType::Online,
        "dataset" => PaperType::Dataset,
        "computerProgram" => PaperType::Software,
        "patent" => PaperType::Patent,
        "manuscript" => PaperType::Manuscript,
        "preprint" => PaperType::Preprint,
        "attachment" | "note" | "annotation" => return None,
        _ => PaperType::Misc,
    })
}

/// Reads the library at `dir`. Zotero keeps its database locked while running,
/// so a copy is read instead of the original.
fn read(dir: &Path) -> Result<(Vec<ZItem>, HashMap<i64, ZCollection>)> {
    let src = dir.join("zotero.sqlite");
    if !src.is_file() {
        return Err(Error::Invalid(format!(
            "{} has no zotero.sqlite",
            dir.display()
        )));
    }
    let tmp = tempfile_path();
    std::fs::copy(&src, &tmp)
        .map_err(|e| Error::Invalid(format!("cannot read zotero.sqlite: {e}")))?;
    let conn = Connection::open_with_flags(&tmp, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let result = read_conn(&conn, dir);
    drop(conn);
    let _ = std::fs::remove_file(&tmp);
    result
}

fn tempfile_path() -> PathBuf {
    std::env::temp_dir().join(format!("lattice-zotero-{}.sqlite", uuid::Uuid::new_v4()))
}

fn read_conn(conn: &Connection, dir: &Path) -> Result<(Vec<ZItem>, HashMap<i64, ZCollection>)> {
    let mut items: Vec<(i64, String, String)> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT i.itemID, t.typeName, i.dateAdded FROM items i \
             JOIN itemTypes t ON t.itemTypeID = i.itemTypeID \
             WHERE i.itemID NOT IN (SELECT itemID FROM deletedItems)",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            ))
        })?;
        for r in rows {
            items.push(r?);
        }
    }

    let mut fields: HashMap<i64, HashMap<String, String>> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT d.itemID, f.fieldName, v.value FROM itemData d \
             JOIN fields f ON f.fieldID = d.fieldID \
             JOIN itemDataValues v ON v.valueID = d.valueID",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, rusqlite::types::Value>(2)?,
            ))
        })?;
        for r in rows {
            let (id, name, value) = r?;
            let value = match value {
                rusqlite::types::Value::Text(s) => s,
                rusqlite::types::Value::Integer(i) => i.to_string(),
                rusqlite::types::Value::Real(f) => f.to_string(),
                _ => continue,
            };
            fields.entry(id).or_default().insert(name, value);
        }
    }

    let mut creators: HashMap<i64, Vec<Author>> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT ic.itemID, c.firstName, c.lastName FROM itemCreators ic \
             JOIN creators c ON c.creatorID = ic.creatorID ORDER BY ic.itemID, ic.orderIndex",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        for r in rows {
            let (id, first, last) = r?;
            creators.entry(id).or_default().push(Author::new(
                last.unwrap_or_default(),
                first.unwrap_or_default(),
            ));
        }
    }

    let mut tags: HashMap<i64, Vec<String>> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT it.itemID, t.name FROM itemTags it JOIN tags t ON t.tagID = it.tagID",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for r in rows {
            let (id, name) = r?;
            tags.entry(id).or_default().push(name);
        }
    }

    let mut memberships: HashMap<i64, Vec<i64>> = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT itemID, collectionID FROM collectionItems")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        for r in rows {
            let (item, coll) = r?;
            memberships.entry(item).or_default().push(coll);
        }
    }

    let mut collections = HashMap::new();
    {
        let mut stmt = conn
            .prepare("SELECT collectionID, collectionName, parentCollectionID FROM collections")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<i64>>(2)?,
            ))
        })?;
        for r in rows {
            let (id, name, parent) = r?;
            collections.insert(id, ZCollection { name, parent });
        }
    }

    // The first PDF attachment of each parent item.
    let mut pdfs: HashMap<i64, PathBuf> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT a.parentItemID, a.path, i.key FROM itemAttachments a \
             JOIN items i ON i.itemID = a.itemID \
             WHERE a.parentItemID IS NOT NULL AND a.contentType = 'application/pdf' \
             ORDER BY a.itemID",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for r in rows {
            let (parent, path, key) = r?;
            let Some(path) = path else { continue };
            let resolved = if let Some(name) = path.strip_prefix("storage:") {
                dir.join("storage").join(&key).join(name)
            } else if path.starts_with('/') {
                PathBuf::from(path)
            } else {
                // "attachments:" paths are relative to a base directory that
                // lives in Zotero's preferences, not in the database.
                continue;
            };
            pdfs.entry(parent).or_insert(resolved);
        }
    }

    let mut out = Vec::new();
    for (id, type_name, date_added) in items {
        let Some(paper_type) = paper_type(&type_name) else {
            continue;
        };
        let f = fields.remove(&id).unwrap_or_default();
        let get = |k: &str| f.get(k).cloned().unwrap_or_default();
        let mut p = Paper::new(get("title"));
        if p.title.trim().is_empty() {
            continue;
        }
        p.paper_type = paper_type;
        p.authors = creators.remove(&id).unwrap_or_default();
        p.year = crate::metadata::year_of(&get("date"));
        p.journal = [
            "publicationTitle",
            "proceedingsTitle",
            "bookTitle",
            "university",
            "institution",
            "websiteTitle",
            "repository",
        ]
        .iter()
        .map(|k| get(k))
        .find(|v| !v.is_empty())
        .unwrap_or_default();
        p.publisher = get("publisher");
        if p.journal.is_empty() && paper_type == PaperType::Book {
            p.journal = p.publisher.clone();
        }
        p.volume = get("volume");
        p.issue = get("issue");
        p.pages = get("pages");
        p.doi = crate::identifiers::normalize_doi(&get("DOI"));
        p.abstract_text = get("abstractNote");
        p.isbn = get("ISBN");
        p.url = get("url");
        let extra = get("extra");
        if let Some(id) = crate::identifiers::find_arxiv(&extra)
            .or_else(|| crate::identifiers::find_arxiv(&p.url))
        {
            p.arxiv_id = id;
        }
        if let Some(key) = extra.lines().find_map(|l| l.strip_prefix("Citation Key:")) {
            p.citekey = key.trim().to_string();
        }
        if let Ok(t) = chrono::NaiveDateTime::parse_from_str(&date_added, "%Y-%m-%d %H:%M:%S") {
            p.date_added = t.and_utc().timestamp();
        }
        p.pdf_path = pdfs.remove(&id);
        out.push(ZItem {
            paper: p,
            tags: tags.remove(&id).unwrap_or_default(),
            collections: memberships.remove(&id).unwrap_or_default(),
        });
    }
    Ok((out, collections))
}

/// Imports a Zotero library. Collection trees deeper than Lattice allows are
/// flattened into the deepest allowed level.
pub fn import(store: &mut Store, dir: &Path) -> Result<Summary> {
    let (items, zcollections) = read(dir)?;
    let mut summary = Summary::default();
    store.batch(|s| {
        // Create collections parents-first, mapping Zotero ids to ours.
        let mut mapped: HashMap<i64, crate::model::CollectionId> = HashMap::new();
        let depth_of = |mut id: i64| {
            let mut chain = vec![id];
            while let Some(p) = zcollections.get(&id).and_then(|c| c.parent) {
                chain.push(p);
                id = p;
                if chain.len() > 64 {
                    break;
                }
            }
            chain.reverse();
            chain
        };
        let mut ids: Vec<i64> = zcollections.keys().copied().collect();
        ids.sort_by_key(|id| depth_of(*id).len());
        for zid in ids {
            let chain = depth_of(zid);
            if chain.len() > MAX_COLLECTION_DEPTH {
                // Too deep: papers go to the ancestor at the depth limit.
                continue;
            }
            let parent = zcollections[&zid]
                .parent
                .and_then(|p| mapped.get(&p).copied());
            let id = s.create_collection(&zcollections[&zid].name, parent)?;
            mapped.insert(zid, id);
            summary.collections += 1;
        }
        let target = |zid: i64| {
            let chain = depth_of(zid);
            let at = chain[..chain.len().min(MAX_COLLECTION_DEPTH)]
                .last()
                .copied()?;
            mapped.get(&at).copied()
        };
        for item in items {
            let colls: Vec<_> = item.collections.iter().filter_map(|c| target(*c)).collect();
            if item.paper.pdf_path.is_some() {
                summary.with_pdf += 1;
            }
            let outcome = s.add(
                Incoming {
                    paper: item.paper,
                    tags: item.tags,
                },
                &colls,
                &[],
                Duplicate::Skip,
            )?;
            match outcome {
                crate::store::AddOutcome::Skipped(_) => summary.skipped += 1,
                _ => summary.added += 1,
            }
        }
        Ok(())
    })?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds the subset of Zotero's schema the importer reads.
    fn fixture(dir: &Path) {
        let c = Connection::open(dir.join("zotero.sqlite")).unwrap();
        c.execute_batch(
            "CREATE TABLE itemTypes (itemTypeID INTEGER PRIMARY KEY, typeName TEXT);
             CREATE TABLE items (itemID INTEGER PRIMARY KEY, itemTypeID INT, dateAdded TEXT, key TEXT);
             CREATE TABLE deletedItems (itemID INTEGER PRIMARY KEY);
             CREATE TABLE fields (fieldID INTEGER PRIMARY KEY, fieldName TEXT);
             CREATE TABLE itemDataValues (valueID INTEGER PRIMARY KEY, value);
             CREATE TABLE itemData (itemID INT, fieldID INT, valueID INT);
             CREATE TABLE creators (creatorID INTEGER PRIMARY KEY, firstName TEXT, lastName TEXT, fieldMode INT);
             CREATE TABLE itemCreators (itemID INT, creatorID INT, creatorTypeID INT, orderIndex INT);
             CREATE TABLE tags (tagID INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE itemTags (itemID INT, tagID INT, type INT);
             CREATE TABLE collections (collectionID INTEGER PRIMARY KEY, collectionName TEXT, parentCollectionID INT, key TEXT);
             CREATE TABLE collectionItems (collectionID INT, itemID INT, orderIndex INT);
             CREATE TABLE itemAttachments (itemID INTEGER PRIMARY KEY, parentItemID INT, linkMode INT, contentType TEXT, path TEXT);
             INSERT INTO itemTypes VALUES (1,'journalArticle'),(2,'attachment');
             INSERT INTO items VALUES (10,1,'2024-01-02 03:04:05','AAAA'),(11,2,'2024-01-02 03:04:05','BBBB'),(12,1,'2024-01-02 03:04:05','CCCC');
             INSERT INTO deletedItems VALUES (12);
             INSERT INTO fields VALUES (1,'title'),(2,'date'),(3,'publicationTitle'),(4,'DOI');
             INSERT INTO itemDataValues VALUES (1,'Portfolio Selection'),(2,'1952-03-00 1952-03'),(3,'The Journal of Finance'),(4,'10.2307/2975974'),(5,'Deleted');
             INSERT INTO itemData VALUES (10,1,1),(10,2,2),(10,3,3),(10,4,4),(12,1,5);
             INSERT INTO creators VALUES (1,'Harry','Markowitz',0);
             INSERT INTO itemCreators VALUES (10,1,1,0);
             INSERT INTO tags VALUES (1,'finance');
             INSERT INTO itemTags VALUES (10,1,0);
             INSERT INTO collections VALUES (1,'A',NULL,'k1'),(2,'B',1,'k2'),(3,'C',2,'k3'),(4,'D',3,'k4');
             INSERT INTO collectionItems VALUES (4,10,0);
             INSERT INTO itemAttachments VALUES (11,10,0,'application/pdf','storage:markowitz.pdf');",
        )
        .unwrap();
    }

    #[test]
    fn imports_items_collections_and_attachments() {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path());
        let mut store = Store::in_memory().unwrap();
        let summary = import(&mut store, dir.path()).unwrap();
        assert_eq!(
            summary,
            Summary {
                added: 1,
                skipped: 0,
                collections: 3,
                with_pdf: 1
            }
        );
        let p = &store.lib.papers[0];
        assert_eq!(p.title, "Portfolio Selection");
        assert_eq!(p.year, Some(1952));
        assert_eq!(p.authors[0], Author::new("Markowitz", "Harry"));
        assert_eq!(
            p.pdf_path,
            Some(dir.path().join("storage/BBBB/markowitz.pdf"))
        );
        // D sat four levels deep; its paper lands in C, the third level.
        let colls = store.lib.collections_of(p.id);
        assert_eq!(store.lib.collection_path(colls[0].id), "A/B/C");
        assert_eq!(store.lib.tags_of(p.id)[0].name, "finance");
    }
}
