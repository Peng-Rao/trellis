//! Keeping one library on several computers through a shared folder: by
//! default `Trellis` in iCloud Drive, but any folder a sync service mirrors
//! works.
//!
//! The database never goes into the folder: SQLite files that a sync service
//! copies while they are open get corrupted. Instead every computer records
//! its changes and writes them into a folder only it writes to, and reads the
//! other computers' folders:
//!
//! ```text
//! devices/<device>/device.json                 the computer's name, last sync
//! devices/<device>/log-<from>-<to>.json.gz     changes numbered from+1 ..= to
//! devices/<device>/snapshot-<to>.json.gz       every record, as of change `to`
//! files/<paper>.pdf                            the PDFs
//! ```
//!
//! Every computer keeps its own copies of the PDFs in its library's folder
//! (see `files.rs`); those in `files/` carry them from one to another.
//!
//! A record is one paper, collection, tag, highlight, outline, reading position,
//! or membership of a paper in a collection or tag. Triggers keep `sync_meta`:
//! for each record, when it last changed, on which computer, whether it was
//! deleted, and a local change number. A record changed on two computers keeps
//! the later change.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};

use crate::db::{Database, Error, Result};

/// The version of the files written into the folder.
const FORMAT: u32 = 1;

/// After this many logs a computer writes one snapshot instead.
const MAX_LOGS: usize = 32;

/// Milliseconds since 1970, in SQL.
const NOW: &str = "CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)";

/// What syncs, in the order records are applied (parents first).
struct Kind {
    name: &'static str,
    table: &'static str,
    /// Columns naming the record; joined with `|` they are its key.
    keys: &'static [&'static str],
    /// Columns that stay on each computer.
    local: &'static [&'static str],
    /// Columns whose change counts as a change of the record.
    watched: &'static [&'static str],
}

const KINDS: [Kind; 8] = [
    Kind {
        name: "tag",
        table: "tags",
        keys: &["id"],
        local: &[],
        watched: &["name", "color", "sort_order"],
    },
    Kind {
        name: "collection",
        table: "collections",
        keys: &["id"],
        local: &[],
        watched: &["name", "parent_id", "sort_order", "include_children"],
    },
    Kind {
        name: "paper",
        table: "papers",
        keys: &["id"],
        // Each computer keeps its own path to the PDF; `files/` carries the file.
        local: &["pdf_path", "pdf_mtime"],
        watched: &[
            "title",
            "authors",
            "year",
            "journal",
            "doi",
            "volume",
            "issue",
            "pages",
            "abstract",
            "isbn",
            "url",
            "arxiv_id",
            "publisher",
            "paper_type",
            "citekey",
            "rating",
            "note",
        ],
    },
    Kind {
        name: "position",
        table: "reading_positions",
        keys: &["paper_id"],
        local: &[],
        watched: &["page", "total"],
    },
    Kind {
        name: "paper_collection",
        table: "paper_collections",
        keys: &["paper_id", "collection_id"],
        local: &[],
        watched: &[],
    },
    Kind {
        name: "paper_tag",
        table: "paper_tags",
        keys: &["paper_id", "tag_id"],
        local: &[],
        watched: &[],
    },
    Kind {
        name: "highlight",
        table: "highlights",
        keys: &["uid"],
        local: &["id"],
        watched: &["page_index", "quote", "occurrence", "color", "note"],
    },
    Kind {
        name: "outline",
        table: "outlines",
        keys: &["paper_id"],
        local: &[],
        watched: &["items"],
    },
];

fn kind(name: &str) -> Option<(usize, &'static Kind)> {
    KINDS.iter().enumerate().find(|(_, k)| k.name == name)
}

const TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS sync_meta (
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    updated INTEGER NOT NULL,
    origin TEXT NOT NULL DEFAULT '',
    deleted INTEGER NOT NULL DEFAULT 0,
    seq INTEGER NOT NULL,
    PRIMARY KEY (kind, key)
);
CREATE INDEX IF NOT EXISTS sync_meta_seq ON sync_meta(seq);
CREATE TABLE IF NOT EXISTS sync_state (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
-- Records from other computers that wait for a record they depend on.
CREATE TABLE IF NOT EXISTS sync_pending (
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    record TEXT NOT NULL,
    PRIMARY KEY (kind, key)
);
CREATE UNIQUE INDEX IF NOT EXISTS highlights_uid ON highlights(uid);
"#;

/// Sets up change tracking. Called whenever the database opens.
pub(crate) fn install(conn: &Connection) -> Result<()> {
    let has_uid = conn
        .prepare("SELECT 1 FROM pragma_table_info('highlights') WHERE name = 'uid'")?
        .exists([])?;
    if !has_uid {
        conn.execute_batch(
            "ALTER TABLE highlights ADD COLUMN uid TEXT;
             UPDATE highlights SET uid = lower(hex(randomblob(16))) WHERE uid IS NULL;",
        )?;
    }
    let fresh = !conn
        .prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'sync_meta'")?
        .exists([])?;
    conn.execute_batch(TABLES)?;
    for k in &KINDS {
        conn.execute_batch(&triggers(k))?;
    }
    if fresh {
        backfill(conn)?;
    }
    Ok(())
}

fn key_sql(k: &Kind, row: &str) -> String {
    k.keys
        .iter()
        .map(|c| format!("{row}.{c}"))
        .collect::<Vec<_>>()
        .join(" || '|' || ")
}

fn triggers(k: &Kind) -> String {
    let touch = |row: &str, deleted: u8| {
        format!(
            "INSERT INTO sync_meta (kind, key, updated, origin, deleted, seq) VALUES ('{name}', {key}, {NOW}, \
             COALESCE((SELECT value FROM sync_state WHERE key = 'device'), ''), {deleted}, \
             (SELECT COALESCE(MAX(seq), 0) + 1 FROM sync_meta)) \
             ON CONFLICT(kind, key) DO UPDATE SET updated = max(excluded.updated, sync_meta.updated + 1), \
             origin = excluded.origin, deleted = excluded.deleted, seq = excluded.seq;",
            name = k.name,
            key = key_sql(k, row),
        )
    };
    let not_null = |row: &str| {
        k.keys
            .iter()
            .map(|c| format!("{row}.{c} IS NOT NULL"))
            .collect::<Vec<_>>()
            .join(" AND ")
    };
    let (name, table) = (k.name, k.table);
    let mut sql = format!(
        "CREATE TRIGGER IF NOT EXISTS sync_{name}_insert AFTER INSERT ON {table} WHEN {when} BEGIN {body} END;\n\
         CREATE TRIGGER IF NOT EXISTS sync_{name}_delete AFTER DELETE ON {table} WHEN {old_when} BEGIN {old_body} END;\n",
        when = not_null("NEW"),
        body = touch("NEW", 0),
        old_when = not_null("OLD"),
        old_body = touch("OLD", 1),
    );
    if !k.watched.is_empty() {
        let changed = k
            .watched
            .iter()
            .map(|c| format!("OLD.{c} IS NOT NEW.{c}"))
            .collect::<Vec<_>>()
            .join(" OR ");
        sql += &format!(
            "CREATE TRIGGER IF NOT EXISTS sync_{name}_update AFTER UPDATE ON {table} \
             WHEN {nn} AND ({changed}) BEGIN {body} END;\n",
            nn = not_null("NEW"),
            body = touch("NEW", 0),
        );
    }
    sql
}

/// Records what a library held before change tracking existed. Papers keep
/// their modification time so the newer of two copies wins.
fn backfill(conn: &Connection) -> Result<()> {
    for k in &KINDS {
        let updated = if k.name == "paper" {
            "date_modified * 1000"
        } else {
            "0"
        };
        conn.execute(
            &format!(
                "INSERT OR IGNORE INTO sync_meta (kind, key, updated, origin, deleted, seq) \
                 SELECT '{}', {}, {updated}, '', 0, 0 FROM {} WHERE {}",
                k.name,
                key_sql(k, k.table),
                k.table,
                k.keys
                    .iter()
                    .map(|c| format!("{c} IS NOT NULL"))
                    .collect::<Vec<_>>()
                    .join(" AND "),
            ),
            [],
        )?;
    }
    conn.execute("UPDATE sync_meta SET seq = rowid", [])?;
    Ok(())
}

// Sync state

fn state(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value FROM sync_state WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?)
}

/// Writes only a change, so a sync that changes nothing commits nothing (the
/// app reloads the library on every commit).
fn set_state(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_state (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE value IS NOT excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Makes this database a new computer to the others: after restoring a
/// backup, or when the library was copied from another computer. Everything
/// is written out again and every other computer's changes are read again.
pub fn forget_device(db: &Database) -> Result<()> {
    db.connection().execute(
        "DELETE FROM sync_state WHERE key IN ('device', 'exported', 'machine') OR key LIKE 'cursor:%'",
        [],
    )?;
    Ok(())
}

/// A restored library rejoins as a new device. Remember when the user
/// restored it, including for logs that arrive after the first sync.
pub(crate) fn prepare_restore(db: &Database) -> Result<()> {
    forget_device(db)?;
    // Only rows present in the backup are being restored. Older edits
    // first received from peers later must still accept their deletions.
    let last: i64 =
        db.connection()
            .query_row("SELECT COALESCE(MAX(seq), 0) FROM sync_meta", [], |r| {
                r.get(0)
            })?;
    set_state(db.connection(), "restored_seq", &last.to_string())?;
    set_state(
        db.connection(),
        "restored_at",
        &chrono::Utc::now().timestamp_millis().to_string(),
    )
}

/// This database's name in the sync folder, made on first use.
fn device_id(conn: &Connection) -> Result<String> {
    let machine = machine_id();
    if state(conn, "machine")?.is_some_and(|m| m != machine) {
        // The library came from another computer (Migration Assistant, a
        // copied folder): sharing its device folder would mix two histories.
        conn.execute(
            "DELETE FROM sync_state WHERE key IN ('device', 'exported') OR key LIKE 'cursor:%'",
            [],
        )?;
    }
    set_state(conn, "machine", &machine)?;
    if let Some(id) = state(conn, "device")? {
        return Ok(id);
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    set_state(conn, "device", &id)?;
    Ok(id)
}

// Records

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Record {
    kind: String,
    key: String,
    updated: i64,
    origin: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    data: Option<Map<String, Json>>,
}

impl Record {
    fn stamp(&self) -> (i64, &str) {
        (self.updated, &self.origin)
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Batch {
    format: u32,
    device: String,
    from: i64,
    to: i64,
    records: Vec<Record>,
}

#[derive(Debug, Serialize, Deserialize)]
struct DeviceFile {
    name: String,
    version: String,
    synced: i64,
}

fn to_json(v: ValueRef) -> Option<Json> {
    Some(match v {
        ValueRef::Null => Json::Null,
        ValueRef::Integer(i) => Json::from(i),
        ValueRef::Real(f) => serde_json::Number::from_f64(f).map_or(Json::Null, Json::Number),
        ValueRef::Text(t) => Json::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(_) => return None,
    })
}

fn to_sql(v: &Json) -> Value {
    match v {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Integer(*b as i64),
        Json::Number(n) => n
            .as_i64()
            .map(Value::Integer)
            .or_else(|| n.as_f64().map(Value::Real))
            .unwrap_or(Value::Null),
        Json::String(s) => Value::Text(s.clone()),
        other => Value::Text(other.to_string()),
    }
}

/// Records whose change number is in `from+1 ..= to`.
fn records(conn: &Connection, from: i64, to: i64) -> Result<Vec<Record>> {
    let mut out = Vec::new();
    for k in &KINDS {
        // Link tables hold nothing but their key; the others are read whole.
        let single = k.keys.len() == 1;
        let sql = if single {
            format!(
                "SELECT m.key, m.updated, m.origin, m.deleted, t.* FROM sync_meta m \
                 LEFT JOIN {} t ON t.{} = m.key \
                 WHERE m.kind = ?1 AND m.seq > ?2 AND m.seq <= ?3 ORDER BY m.seq",
                k.table, k.keys[0]
            )
        } else {
            "SELECT key, updated, origin, deleted FROM sync_meta \
             WHERE kind = ?1 AND seq > ?2 AND seq <= ?3 ORDER BY seq"
                .to_string()
        };
        let mut stmt = conn.prepare(&sql)?;
        let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
        let mut rows = stmt.query(params![k.name, from, to])?;
        while let Some(r) = rows.next()? {
            let deleted: bool = r.get::<_, i64>(3)? != 0;
            let mut data = None;
            if !deleted && single {
                // A row the triggers missed (deleted without them) is skipped.
                if r.get_ref(4)?.data_type() == rusqlite::types::Type::Null {
                    continue;
                }
                let mut map = Map::new();
                for (i, name) in names.iter().enumerate().skip(4) {
                    if k.local.contains(&name.as_str()) {
                        continue;
                    }
                    if let Some(v) = to_json(r.get_ref(i)?) {
                        map.insert(name.clone(), v);
                    }
                }
                data = Some(map);
            }
            out.push(Record {
                kind: k.name.to_string(),
                key: r.get(0)?,
                updated: r.get(1)?,
                origin: r.get(2)?,
                deleted,
                data: if deleted {
                    None
                } else {
                    data.or(Some(Map::new()))
                },
            });
        }
    }
    Ok(out)
}

// Applying other computers' records

enum Outcome {
    Applied,
    /// Superseded by a newer change here, or no longer applicable.
    Skipped,
    /// Waits for a record it depends on.
    Waiting,
}

fn local_stamp(conn: &Connection, kind: &str, key: &str) -> Result<Option<(i64, String, bool)>> {
    Ok(conn
        .query_row(
            "SELECT updated, origin, deleted FROM sync_meta WHERE kind = ?1 AND key = ?2",
            params![kind, key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)),
        )
        .optional()?)
}

fn exists(conn: &Connection, table: &str, column: &str, value: &str) -> Result<bool> {
    Ok(conn
        .prepare(&format!("SELECT 1 FROM {table} WHERE {column} = ?1"))?
        .exists(params![value])?)
}

fn was_deleted(conn: &Connection, kind: &str, key: &str) -> Result<bool> {
    Ok(local_stamp(conn, kind, key)?.is_some_and(|(_, _, d)| d))
}

/// A tag another computer made under a name a tag here already has was merged
/// into the tag whose id sorts first; links to the other one follow it.
fn tag_alias(conn: &Connection, id: &str) -> Result<Option<String>> {
    state(conn, &format!("alias:tag:{id}"))
}

struct Columns(HashMap<&'static str, Vec<String>>);

impl Columns {
    fn of(&mut self, conn: &Connection, table: &'static str) -> Result<&Vec<String>> {
        if !self.0.contains_key(table) {
            let mut stmt =
                conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))?;
            let cols = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            self.0.insert(table, cols);
        }
        Ok(&self.0[table])
    }
}

fn apply(conn: &Connection, cols: &mut Columns, rec: &Record) -> Result<Outcome> {
    let Some((_, k)) = kind(&rec.kind) else {
        // From a newer Trellis: nothing here to put it in.
        return Ok(Outcome::Skipped);
    };
    if let Some((updated, origin, deleted)) = local_stamp(conn, k.name, &rec.key)? {
        if (updated, origin.as_str()) >= rec.stamp() {
            return Ok(Outcome::Skipped);
        }
        // Re-publish a restored row only when an older deletion conflicts
        // with it. Unrelated newer edits still merge normally.
        if rec.deleted
            && !deleted
            && let Some(at) = state(conn, "restored_at")?.and_then(|v| v.parse::<i64>().ok())
            && rec.updated <= at
        {
            let restored = conn.execute(
                "UPDATE sync_meta SET updated = ?1, origin = (SELECT value FROM sync_state WHERE key = 'device'),
                 seq = (SELECT MAX(seq) + 1 FROM sync_meta) WHERE kind = ?2 AND key = ?3
                 AND seq <= (SELECT CAST(value AS INTEGER) FROM sync_state WHERE key = 'restored_seq')",
                params![at + 1, k.name, rec.key],
            )?;
            if restored > 0 {
                return Ok(Outcome::Skipped);
            }
        }
    }
    let mut parts: Vec<String> = rec.key.split('|').map(str::to_string).collect();
    if parts.len() != k.keys.len() {
        return Ok(Outcome::Skipped);
    }

    if rec.deleted {
        let filter = k
            .keys
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{c} = ?{}", i + 1))
            .collect::<Vec<_>>()
            .join(" AND ");
        conn.execute(
            &format!("DELETE FROM {} WHERE {filter}", k.table),
            params_from_iter(parts.iter()),
        )?;
        record_stamp(conn, k.name, &rec.key, rec)?;
        return Ok(Outcome::Applied);
    }

    let data = rec.data.clone().unwrap_or_default();
    // What the record needs to exist first.
    let mut needs: Vec<(&str, &str, String)> = Vec::new();
    let paper_id = match k.name {
        "position" | "outline" | "paper_collection" | "paper_tag" => Some(parts[0].clone()),
        "highlight" => data
            .get("paper_id")
            .and_then(Json::as_str)
            .map(str::to_string),
        _ => None,
    };
    if let Some(p) = paper_id {
        needs.push(("paper", "papers", p));
    }
    match k.name {
        "paper_collection" => needs.push(("collection", "collections", parts[1].clone())),
        "paper_tag" => {
            if !exists(conn, "tags", "id", &parts[1])?
                && let Some(to) = tag_alias(conn, &parts[1])?
            {
                parts[1] = to;
            }
            needs.push(("tag", "tags", parts[1].clone()));
        }
        "collection" => {
            if let Some(parent) = data.get("parent_id").and_then(Json::as_str) {
                needs.push(("collection", "collections", parent.to_string()));
            }
        }
        _ => {}
    }
    for (need_kind, table, id) in &needs {
        if !exists(conn, table, "id", id)? {
            return Ok(if was_deleted(conn, need_kind, id)? {
                Outcome::Skipped
            } else {
                Outcome::Waiting
            });
        }
    }

    if k.name == "tag"
        && let Some(name) = data.get("name").and_then(Json::as_str)
        && let Some(mine) = conn
            .query_row(
                "SELECT id FROM tags WHERE name = ?1 AND id != ?2",
                params![name, rec.key],
                |r| r.get::<_, String>(0),
            )
            .optional()?
    {
        if mine < rec.key {
            set_state(conn, &format!("alias:tag:{}", rec.key), &mine)?;
            return Ok(Outcome::Skipped);
        }
        // The other computer's tag wins: free the name, then move links over
        // once it exists.
        conn.execute(
            "UPDATE tags SET name = name || ' ' || id WHERE id = ?1",
            params![mine],
        )?;
        upsert(conn, cols, k, &parts, &data)?;
        conn.execute(
            "INSERT OR IGNORE INTO paper_tags (paper_id, tag_id) \
             SELECT paper_id, ?2 FROM paper_tags WHERE tag_id = ?1",
            params![mine, rec.key],
        )?;
        conn.execute("DELETE FROM tags WHERE id = ?1", params![mine])?;
        set_state(conn, &format!("alias:tag:{mine}"), &rec.key)?;
        record_stamp(conn, k.name, &rec.key, rec)?;
        return Ok(Outcome::Applied);
    }

    upsert(conn, cols, k, &parts, &data)?;
    record_stamp(conn, k.name, &parts.join("|"), rec)?;
    Ok(Outcome::Applied)
}

fn upsert(
    conn: &Connection,
    cols: &mut Columns,
    k: &Kind,
    parts: &[String],
    data: &Map<String, Json>,
) -> Result<()> {
    let known = cols.of(conn, k.table)?;
    let mut names: Vec<&str> = k.keys.to_vec();
    let mut values: Vec<Value> = parts.iter().map(|p| Value::Text(p.clone())).collect();
    for (name, v) in data {
        if known.contains(name)
            && !k.keys.contains(&name.as_str())
            && !k.local.contains(&name.as_str())
        {
            names.push(name);
            values.push(to_sql(v));
        }
    }
    let placeholders = (1..=names.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let update = names[k.keys.len()..]
        .iter()
        .map(|c| format!("{c} = excluded.{c}"))
        .collect::<Vec<_>>()
        .join(", ");
    let conflict = if update.is_empty() {
        "DO NOTHING".to_string()
    } else {
        format!("DO UPDATE SET {update}")
    };
    conn.execute(
        &format!(
            "INSERT INTO {} ({}) VALUES ({placeholders}) ON CONFLICT({}) {conflict}",
            k.table,
            names.join(", "),
            k.keys.join(", "),
        ),
        params_from_iter(values),
    )?;
    Ok(())
}

/// Gives the record here the other computer's time, so neither side sends it
/// back as newer. It still gets a new change number: computers that join
/// later learn it from this one too.
fn record_stamp(conn: &Connection, kind: &str, key: &str, rec: &Record) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_meta (kind, key, updated, origin, deleted, seq) \
         VALUES (?1, ?2, ?3, ?4, ?5, (SELECT COALESCE(MAX(seq), 0) + 1 FROM sync_meta)) \
         ON CONFLICT(kind, key) DO UPDATE SET updated = excluded.updated, \
         origin = excluded.origin, deleted = excluded.deleted, seq = excluded.seq",
        params![kind, key, rec.updated, rec.origin, rec.deleted as i64],
    )?;
    Ok(())
}

/// Applies records, parents before children, and keeps the ones still
/// waiting for a parent for the next sync.
fn apply_all(conn: &Connection, mut incoming: Vec<Record>) -> Result<usize> {
    // Waiting records from earlier syncs go first; a newer copy replaces them.
    let mut stmt = conn.prepare("SELECT record FROM sync_pending")?;
    let pending: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    drop(stmt);
    conn.execute("DELETE FROM sync_pending", [])?;
    incoming.extend(pending.iter().filter_map(|s| serde_json::from_str(s).ok()));

    let mut newest: HashMap<(String, String), Record> = HashMap::new();
    for rec in incoming {
        let slot = (rec.kind.clone(), rec.key.clone());
        match newest.get(&slot) {
            Some(have) if have.stamp() >= rec.stamp() => {}
            _ => {
                newest.insert(slot, rec);
            }
        }
    }
    let mut todo: Vec<Record> = newest.into_values().collect();
    todo.sort_by_key(|r| kind(&r.kind).map_or(usize::MAX, |(i, _)| i));

    let mut cols = Columns(HashMap::new());
    let mut applied = 0;
    loop {
        let mut waiting = Vec::new();
        let before = todo.len();
        for rec in todo {
            match apply(conn, &mut cols, &rec)? {
                Outcome::Applied => applied += 1,
                Outcome::Skipped => {}
                Outcome::Waiting => waiting.push(rec),
            }
        }
        // A collection can arrive before its parent: go round while that helps.
        if waiting.is_empty() || waiting.len() == before {
            for rec in &waiting {
                conn.execute(
                    "INSERT OR REPLACE INTO sync_pending (kind, key, record) VALUES (?1, ?2, ?3)",
                    params![rec.kind, rec.key, serde_json::to_string(rec)?],
                )?;
            }
            break;
        }
        todo = waiting;
    }
    Ok(applied)
}

// Files in the folder

fn io_err(what: &str, path: &Path, e: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("cannot {what} {}: {e}", path.display()))
}

fn write_gz(path: &Path, value: &impl Serialize) -> Result<()> {
    let tmp = path.with_file_name(format!(
        ".{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("sync")
    ));
    let file = std::fs::File::create(&tmp).map_err(|e| io_err("write", &tmp, e))?;
    let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    serde_json::to_writer(&mut gz, value)?;
    gz.finish()
        .and_then(|mut f| f.flush())
        .map_err(|e| io_err("write", &tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| io_err("write", path, e))
}

fn read_gz<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let file = std::fs::File::open(path).map_err(|e| io_err("read", path, e))?;
    let mut text = String::new();
    flate2::read::GzDecoder::new(file)
        .read_to_string(&mut text)
        .map_err(|e| io_err("read", path, e))?;
    Ok(serde_json::from_str(&text)?)
}

/// iCloud Drive leaves files it has not downloaded as `.name.icloud` on older
/// macOS; asks for them and reports their real names.
fn real_name(name: &str) -> (&str, bool) {
    match name
        .strip_prefix('.')
        .and_then(|n| n.strip_suffix(".icloud"))
    {
        Some(real) => (real, true),
        None => (name, false),
    }
}

fn request_download(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("/usr/bin/brctl")
            .arg("download")
            .arg(path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = path;
}

#[derive(Debug, Default)]
struct Listing {
    /// (from, to) of each log.
    logs: Vec<(i64, i64)>,
    snapshots: Vec<i64>,
    /// Files the sync service has not downloaded yet.
    missing: HashSet<String>,
}

fn list(dir: &Path) -> Listing {
    let mut out = Listing::default();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let raw = e.file_name().to_string_lossy().into_owned();
        let (name, placeholder) = real_name(&raw);
        let Some(stem) = name.strip_suffix(".json.gz") else {
            continue;
        };
        if placeholder {
            out.missing.insert(name.to_string());
        }
        if let Some(range) = stem.strip_prefix("log-")
            && let Some((a, b)) = range.split_once('-')
            && let (Ok(a), Ok(b)) = (a.parse(), b.parse())
        {
            out.logs.push((a, b));
        } else if let Some(to) = stem.strip_prefix("snapshot-")
            && let Ok(to) = to.parse()
        {
            out.snapshots.push(to);
        }
    }
    out.logs.sort();
    out.snapshots.sort();
    out
}

fn log_name(from: i64, to: i64) -> String {
    format!("log-{from}-{to}.json.gz")
}

fn snapshot_name(to: i64) -> String {
    format!("snapshot-{to}.json.gz")
}

/// Another computer's changes since `cursor`, and the cursor after them.
/// Stops at a file that has not arrived yet.
fn read_device(dir: &Path, mut cursor: i64) -> Result<(Vec<Record>, i64)> {
    let listing = list(dir);
    let mut out = Vec::new();
    loop {
        let next_log = listing.logs.iter().find(|(from, _)| *from == cursor);
        let (name, to) = match next_log {
            Some(&(from, to)) => (log_name(from, to), to),
            None => match listing.snapshots.iter().rev().find(|&&to| to > cursor) {
                // The logs we need were folded into a snapshot.
                Some(&to) => (snapshot_name(to), to),
                None => break,
            },
        };
        if listing.missing.contains(&name) {
            request_download(&dir.join(format!(".{name}.icloud")));
            break;
        }
        let path = dir.join(&name);
        let batch: Batch = match read_gz(&path) {
            Ok(b) => b,
            // Half-arrived: try again next time.
            Err(e) => {
                tracing::debug!("sync: {e}");
                break;
            }
        };
        if batch.format > FORMAT {
            return Err(Error::Invalid(
                "Another computer syncs with a newer Trellis. Update Trellis to keep syncing."
                    .into(),
            ));
        }
        out.extend(batch.records);
        cursor = to;
    }
    Ok((out, cursor))
}

// The run

/// What one sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Changes from other computers applied here.
    pub received: usize,
    /// Changes written for the other computers.
    pub sent: usize,
    pub pdfs_sent: usize,
    pub pdfs_received: usize,
    pub devices: Vec<Device>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    /// Milliseconds since 1970.
    pub last_sync: i64,
    pub this: bool,
}

/// `~/Library/Mobile Documents/com~apple~CloudDocs` on a Mac, `iCloudDrive`
/// in the home folder on Windows, when iCloud Drive is on.
pub fn icloud_drive() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    let dir = if cfg!(target_os = "macos") {
        home.join("Library/Mobile Documents/com~apple~CloudDocs")
    } else if cfg!(windows) {
        home.join("iCloudDrive")
    } else {
        return None;
    };
    dir.is_dir().then_some(dir)
}

/// `Trellis` in iCloud Drive.
pub fn default_folder() -> Option<PathBuf> {
    icloud_drive().map(|d| d.join("Trellis"))
}

/// Exchanges changes with the other computers syncing through `folder`:
/// applies theirs, writes ours, and copies PDFs both ways.
pub fn run(db: &mut Database, folder: &Path) -> Result<Report> {
    let devices_dir = folder.join("devices");
    let files_dir = folder.join("files");
    for d in [&devices_dir, &files_dir] {
        std::fs::create_dir_all(d).map_err(|e| io_err("create", d, e))?;
    }
    let me = db.transaction(|db| device_id(db.connection()))?;
    let my_dir = devices_dir.join(&me);
    std::fs::create_dir_all(&my_dir).map_err(|e| io_err("create", &my_dir, e))?;
    let mut report = Report::default();

    // Theirs.
    let mut cursors = Vec::new();
    let mut incoming = Vec::new();
    for entry in std::fs::read_dir(&devices_dir)
        .map_err(|e| io_err("read", &devices_dir, e))?
        .flatten()
    {
        let id = entry.file_name().to_string_lossy().into_owned();
        if id == me || id.starts_with('.') || !entry.path().is_dir() {
            continue;
        }
        let key = format!("cursor:{id}");
        let cursor = state(db.connection(), &key)?
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        let (records, next) = read_device(&entry.path(), cursor)?;
        if next != cursor {
            cursors.push((key, next));
        }
        incoming.extend(records);
    }
    // Records waiting for a parent are retried when something new arrives,
    // the only time their parent can have come.
    if !incoming.is_empty() || !cursors.is_empty() {
        report.received = db.transaction(|db| {
            let n = apply_all(db.connection(), incoming)?;
            for (key, cursor) in &cursors {
                set_state(db.connection(), key, &cursor.to_string())?;
            }
            Ok(n)
        })?;
    }

    // Ours.
    let conn = db.connection();
    let exported: i64 = state(conn, "exported")?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let latest: i64 = conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM sync_meta", [], |r| {
        r.get(0)
    })?;
    let mine = list(&my_dir);
    if latest > exported {
        if exported == 0 || mine.logs.len() >= MAX_LOGS {
            let records = records(conn, 0, latest)?;
            report.sent = records.len();
            let batch = Batch {
                format: FORMAT,
                device: me.clone(),
                from: 0,
                to: latest,
                records,
            };
            write_gz(&my_dir.join(snapshot_name(latest)), &batch)?;
            for (from, to) in &mine.logs {
                let _ = std::fs::remove_file(my_dir.join(log_name(*from, *to)));
            }
            for to in &mine.snapshots {
                let _ = std::fs::remove_file(my_dir.join(snapshot_name(*to)));
            }
        } else {
            let records = records(conn, exported, latest)?;
            report.sent = records.len();
            let batch = Batch {
                format: FORMAT,
                device: me.clone(),
                from: exported,
                to: latest,
                records,
            };
            write_gz(&my_dir.join(log_name(exported, latest)), &batch)?;
        }
        set_state(conn, "exported", &latest.to_string())?;
    }

    let (sent, received) = sync_pdfs(conn, &files_dir)?;
    report.pdfs_sent = sent;
    report.pdfs_received = received;

    let now = chrono::Utc::now().timestamp_millis();
    let device_file = my_dir.join("device.json");
    let stale = std::fs::metadata(&device_file)
        .and_then(|m| m.modified())
        .map(|t| t.elapsed().unwrap_or_default().as_secs() > 3600)
        .unwrap_or(true);
    if stale || report.received + report.sent + sent + received > 0 {
        let info = DeviceFile {
            name: computer_name(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            synced: now,
        };
        let text = serde_json::to_vec_pretty(&info)?;
        let tmp = my_dir.join(".device.json.tmp");
        std::fs::write(&tmp, text)
            .and_then(|_| std::fs::rename(&tmp, &device_file))
            .map_err(|e| io_err("write", &device_file, e))?;
    }
    report.devices = devices(folder, &me);
    Ok(report)
}

/// The name of a paper's PDF in `files/`.
pub(crate) fn pdf_name(id: &str) -> String {
    format!("{id}.pdf")
}

/// What tells whether a PDF changed: its size and when it was last written.
fn stamp(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let written = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH);
    Some(format!("{}:{}", meta.len(), written.ok()?.as_nanos()))
}

/// Remembers that `path`, in the library's folder, is a copy of the paper's
/// PDF in `files/`: when that one changes, so does this, unless it was
/// changed here.
pub(crate) fn follow(conn: &Connection, id: &str, path: &Path) -> Result<()> {
    set_state(conn, &format!("pdf:{id}"), &stamp(path).unwrap_or_default())
}

/// The copies [`follow`] remembers, by paper, as they were then.
fn followed(conn: &Connection) -> Result<HashMap<String, String>> {
    let mut stmt =
        conn.prepare("SELECT substr(key, 5), value FROM sync_state WHERE key LIKE 'pdf:%'")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether `path` is among the PDFs of the library's folder, whatever links
/// lead there. Never write to one that is not: it is the user's.
fn in_library(conn: &Connection, path: &Path) -> bool {
    let root = conn
        .path()
        .and_then(|db| Path::new(db).parent())
        .and_then(|dir| crate::files::pdf_dir(dir).canonicalize().ok());
    root.zip(path.canonicalize().ok())
        .is_some_and(|(root, path)| path.starts_with(root))
}

/// Copies PDFs into `files/`, points papers without a PDF here at the copies
/// other computers put there, and brings copies made from those up to date.
fn sync_pdfs(conn: &Connection, files_dir: &Path) -> Result<(usize, usize)> {
    let mut have: HashSet<String> = HashSet::new();
    let mut placeholders: HashSet<String> = HashSet::new();
    if let Ok(entries) = std::fs::read_dir(files_dir) {
        for e in entries.flatten() {
            let raw = e.file_name().to_string_lossy().into_owned();
            let (name, placeholder) = real_name(&raw);
            if placeholder {
                placeholders.insert(name.to_string());
            }
            have.insert(name.to_string());
        }
    }
    let mut stmt = conn.prepare("SELECT id, pdf_path FROM papers")?;
    let papers: Vec<(String, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    drop(stmt);
    let followed = followed(conn)?;
    let (mut sent, mut received) = (0, 0);
    for (id, path) in papers {
        let name = pdf_name(&id);
        let dest = files_dir.join(&name);
        let local = path.map(PathBuf::from).filter(|p| p.is_file());
        match local {
            Some(src) if src == dest => {}
            Some(src) => {
                // `theirs` is `None` too while it waits to be downloaded.
                let ours = std::fs::metadata(&src).ok();
                let theirs = std::fs::metadata(&dest).ok();
                let both = ours.as_ref().zip(theirs.as_ref());
                let differ = both.is_some_and(|(a, b)| a.len() != b.len() && b.len() > 0);
                let written =
                    both.and_then(|(a, b)| Some((a.modified().ok()?, b.modified().ok()?)));
                let later = written.is_some_and(|(a, b)| a > b + std::time::Duration::from_secs(2));
                let newer_there = written.is_some_and(|(a, b)| b > a);
                let follows = followed.get(&id);
                let unchanged = follows.is_some() && follows == stamp(&src).as_ref();
                if differ && newer_there && unchanged && in_library(conn, &src) {
                    // Another computer changed it, and this one did not.
                    match crate::files::refresh_copy(&dest, &src) {
                        Ok(()) => {
                            received += conn.execute(
                                "UPDATE papers SET pdf_mtime = NULL WHERE id = ?1",
                                params![id],
                            )?;
                            follow(conn, &id, &src)?;
                        }
                        Err(e) => tracing::warn!("sync: cannot update {}: {e}", src.display()),
                    }
                } else if !have.contains(&name) || (differ && later) {
                    let tmp = files_dir.join(format!(".{name}.tmp"));
                    // With its modification time, which tells the others
                    // whether this version is newer than theirs.
                    let copied = crate::files::complete_copy(&src, &tmp)
                        .and_then(|()| std::fs::rename(&tmp, &dest));
                    match copied {
                        Ok(()) => {
                            sent += 1;
                            if follows.is_some() {
                                follow(conn, &id, &src)?;
                            }
                        }
                        Err(e) => {
                            let _ = std::fs::remove_file(&tmp);
                            tracing::warn!("sync: cannot copy {}: {e}", src.display());
                        }
                    }
                }
            }
            None if have.contains(&name) => {
                if placeholders.contains(&name) {
                    request_download(&files_dir.join(format!(".{name}.icloud")));
                }
                received += conn.execute(
                    "UPDATE papers SET pdf_path = ?2, pdf_mtime = NULL \
                     WHERE id = ?1 AND pdf_path IS NOT ?2",
                    params![id, dest.to_string_lossy()],
                )?;
            }
            None => {}
        }
    }
    // A paper deletion carries no permission to delete files. A synced
    // copy may itself be the linked PDF on another computer. Only the
    // explicit Trash action on the deleting computer removes files.
    Ok((sent, received))
}

/// The computers syncing through `folder`, most recently synced first.
pub fn devices(folder: &Path, me: &str) -> Vec<Device> {
    let mut out: Vec<Device> = std::fs::read_dir(folder.join("devices"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            let text = std::fs::read(e.path().join("device.json")).ok()?;
            let info: DeviceFile = serde_json::from_slice(&text).ok()?;
            Some(Device {
                name: info.name,
                last_sync: info.synced,
                this: id == me,
            })
        })
        .collect();
    out.sort_by_key(|d| (!d.this, -d.last_sync));
    out
}

fn command_output(cmd: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(cmd).args(args).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

/// The name people know this computer by, such as "Ada's MacBook Air".
pub fn computer_name() -> String {
    #[cfg(target_os = "macos")]
    if let Some(name) = command_output("/usr/sbin/scutil", &["--get", "ComputerName"]) {
        return name;
    }
    std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| command_output("hostname", &[]))
        .unwrap_or_else(|| "Computer".to_string())
}

/// Tells this computer apart from one the library was copied from.
fn machine_id() -> String {
    #[cfg(target_os = "macos")]
    if let Some(out) = command_output("/usr/sbin/ioreg", &["-rd1", "-c", "IOPlatformExpertDevice"])
        && let Some(line) = out.lines().find(|l| l.contains("IOPlatformUUID"))
        && let Some(id) = line.rsplit('"').nth(1)
    {
        return id.to_string();
    }
    #[cfg(target_os = "linux")]
    if let Ok(id) = std::fs::read_to_string("/etc/machine-id") {
        return id.trim().to_string();
    }
    #[cfg(windows)]
    if let Some(out) = command_output(
        "reg",
        &[
            "query",
            r"HKLM\SOFTWARE\Microsoft\Cryptography",
            "/v",
            "MachineGuid",
        ],
    ) && let Some(id) = out.split_whitespace().last()
    {
        return id.to_string();
    }
    computer_name()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Highlight, Paper, ReadingPosition};
    use crate::store::Store;

    fn store(dir: &Path) -> Store {
        Store::open(dir).unwrap()
    }

    fn sync(s: &mut Store, folder: &Path) -> Report {
        let mut db = Database::open(&crate::settings::database_path(&s.dir)).unwrap();
        let r = run(&mut db, folder).unwrap();
        s.reload().unwrap();
        r
    }

    /// Two computers' libraries and the folder they share.
    fn pair() -> (tempfile::TempDir, Store, Store, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("cloud");
        let a = store(&root.path().join("a"));
        let b = store(&root.path().join("b"));
        (root, a, b, folder)
    }

    fn add(s: &mut Store, title: &str) -> crate::model::PaperId {
        let p = Paper::new(title);
        let id = p.id;
        s.db().insert_paper(&p).unwrap();
        s.reload().unwrap();
        id
    }

    #[test]
    fn papers_tags_collections_and_highlights_reach_the_other_computer() {
        let (_root, mut a, mut b, folder) = pair();
        let id = add(&mut a, "Attention Is All You Need");
        let tag = a.ensure_tag("transformers").unwrap();
        a.add_tag(&[id], tag).unwrap();
        let ml = a.create_collection("ML", None).unwrap();
        let deep = a.create_collection("Deep", Some(ml)).unwrap();
        a.add_to_collection(&[id], deep).unwrap();
        a.add_highlight(Highlight {
            id: 0,
            paper_id: id,
            page_index: 2,
            quote: "scaled dot-product".into(),
            occurrence: 0,
            color: "#FFCC00".into(),
            note: "key idea".into(),
            created: 1,
        })
        .unwrap();
        a.save_reading_position(id, ReadingPosition { page: 4, total: 11 })
            .unwrap();
        let outline = vec![crate::model::OutlineEntry {
            title: "1 Introduction".into(),
            level: 0,
            page: 1,
        }];
        a.set_outline(id, &outline).unwrap();

        assert!(sync(&mut a, &folder).sent > 0);
        assert!(sync(&mut b, &folder).received > 0);

        let p = b.lib.paper(id).expect("paper arrived");
        assert_eq!(p.title, "Attention Is All You Need");
        assert_eq!(
            b.lib
                .tags_of(id)
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            ["transformers"]
        );
        assert_eq!(b.lib.collection_path(deep), "ML/Deep");
        assert!(b.lib.collections_of(id).iter().any(|c| c.id == deep));
        let h = b.highlights(id);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].note, "key idea");
        assert_eq!(b.db().reading_positions().unwrap()[&id].page, 4);
        assert_eq!(b.outline(id), outline);

        // Nothing new: nothing written, nothing applied.
        assert_eq!(sync(&mut a, &folder).received, 0);
        let again = sync(&mut b, &folder);
        assert_eq!(again.received, 0);

        // An outline taken away goes from the other computer too.
        b.set_outline(id, &[]).unwrap();
        sync(&mut b, &folder);
        sync(&mut a, &folder);
        assert!(a.outline(id).is_empty());
    }

    #[test]
    fn the_later_change_wins_and_deletions_travel() {
        let (_root, mut a, mut b, folder) = pair();
        let id = add(&mut a, "Draft");
        sync(&mut a, &folder);
        sync(&mut b, &folder);

        let mut p = b.lib.paper(id).unwrap().clone();
        p.note = "from b".into();
        b.update(&p).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let mut p = a.lib.paper(id).unwrap().clone();
        p.note = "from a, later".into();
        a.update(&p).unwrap();

        sync(&mut b, &folder);
        sync(&mut a, &folder);
        sync(&mut b, &folder);
        assert_eq!(a.lib.paper(id).unwrap().note, "from a, later");
        assert_eq!(b.lib.paper(id).unwrap().note, "from a, later");

        b.delete(&[id], false).unwrap();
        sync(&mut b, &folder);
        sync(&mut a, &folder);
        assert!(a.lib.paper(id).is_none());
    }

    #[test]
    fn tags_with_the_same_name_merge() {
        let (_root, mut a, mut b, folder) = pair();
        let pa = add(&mut a, "A");
        let pb = add(&mut b, "B");
        let ta = a.ensure_tag("ML").unwrap();
        a.add_tag(&[pa], ta).unwrap();
        let tb = b.ensure_tag("ML").unwrap();
        b.add_tag(&[pb], tb).unwrap();

        for _ in 0..3 {
            sync(&mut a, &folder);
            sync(&mut b, &folder);
        }
        for s in [&a, &b] {
            let tags: Vec<_> = s.lib.tags.iter().filter(|t| t.name == "ML").collect();
            assert_eq!(tags.len(), 1, "one ML tag");
            let winner = tags[0].id;
            assert_eq!(winner, ta.min(tb));
            for p in [pa, pb] {
                assert!(s.lib.tags_of(p).iter().any(|t| t.id == winner));
            }
        }
    }

    #[test]
    fn pdfs_are_copied_and_found() {
        let (root, mut a, mut b, folder) = pair();
        let id = add(&mut a, "With PDF");
        let pdf = root.path().join("paper.pdf");
        std::fs::write(&pdf, b"%PDF-1.4 test").unwrap();
        let written = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
        let file = std::fs::File::options().write(true).open(&pdf).unwrap();
        file.set_modified(written).unwrap();
        a.set_pdf(id, Some(pdf)).unwrap();

        assert_eq!(sync(&mut a, &folder).pdfs_sent, 1);
        let shared = folder.join("files").join(pdf_name(&id.to_string()));
        let shared = std::fs::metadata(shared).unwrap();
        assert_eq!(shared.modified().unwrap(), written, "not when it was sent");
        let r = sync(&mut b, &folder);
        assert_eq!(r.pdfs_received, 1);
        let path = b.lib.paper(id).unwrap().pdf_path.clone().unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"%PDF-1.4 test");
        // A's own path is untouched, and B's path change is not a change.
        assert_eq!(sync(&mut a, &folder).received, 0);
        assert_eq!(r.devices.len(), 2);
    }

    /// Brings the PDFs outside a library's folder into it, as the app does
    /// after a sync. The path of the paper's own.
    fn store_pdfs(s: &mut Store, id: crate::model::PaperId) -> PathBuf {
        s.settings.sync.enabled = true;
        let failed =
            crate::files::store_outside(s.db(), &s.lib, &s.dir, &s.settings, &[id], |_| {});
        assert_eq!(failed, []);
        s.reload().unwrap();
        s.lib.paper(id).unwrap().pdf_path.clone().unwrap()
    }

    #[test]
    fn each_computer_keeps_a_copy_that_follows_changes() {
        let (root, mut a, mut b, folder) = pair();
        let id = add(&mut a, "Shared");
        let original = root.path().join("original.pdf");
        std::fs::write(&original, b"one").unwrap();
        a.set_pdf(id, Some(original.clone())).unwrap();
        let at_a = store_pdfs(&mut a, id);
        assert_eq!(sync(&mut a, &folder).pdfs_sent, 1);
        assert_eq!(sync(&mut b, &folder).pdfs_received, 1);
        let at_b = store_pdfs(&mut b, id);
        // Named after the paper, not after the file in the sync folder.
        assert_eq!(
            at_b,
            crate::files::pdf_dir(&b.dir).join("Unknown Year/Unknown_Shared.pdf")
        );
        assert_eq!(
            sync(&mut b, &folder),
            Report {
                devices: sync(&mut b, &folder).devices,
                ..Default::default()
            }
        );

        // Written on A, such as with an annotation: B gets it, by itself.
        let write = |path: &Path, text: &str, later: u64| {
            std::fs::write(path, text).unwrap();
            let at = std::time::SystemTime::now() + std::time::Duration::from_secs(later);
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_modified(at).unwrap();
        };
        write(&at_a, "one, annotated", 10);
        assert_eq!(sync(&mut a, &folder).pdfs_sent, 1);
        assert_eq!(sync(&mut b, &folder).pdfs_received, 1);
        assert_eq!(std::fs::read(&at_b).unwrap(), b"one, annotated");

        // A file of the user's is never written to, even one just like the
        // copy; nor is a copy by an older version.
        let (users, theirs) = (root.path().join("users.pdf"), folder.join("files"));
        let theirs = theirs.join(pdf_name(&id.to_string()));
        std::fs::copy(&at_b, &users).unwrap();
        let same = std::fs::metadata(&at_b).unwrap().modified().unwrap();
        let file = std::fs::File::options().write(true).open(&users).unwrap();
        file.set_modified(same).unwrap();
        let now = std::fs::read(&theirs).unwrap();
        write(&theirs, "one, annotated, again", 15);
        b.set_pdf(id, Some(users.clone())).unwrap();
        assert_eq!(sync(&mut b, &folder).pdfs_received, 0);
        assert_eq!(std::fs::read(&users).unwrap(), b"one, annotated");
        b.set_pdf(id, Some(at_b.clone())).unwrap();
        write(&theirs, "older", 5);
        assert_eq!(sync(&mut b, &folder).pdfs_received, 0);
        assert_eq!(std::fs::read(&at_b).unwrap(), b"one, annotated");
        std::fs::write(&theirs, now).unwrap();

        // Written on both: neither loses its own.
        write(&at_b, "B's", 20);
        write(&at_a, "A's own version", 30);
        assert_eq!(sync(&mut a, &folder).pdfs_sent, 1);
        sync(&mut b, &folder);
        sync(&mut a, &folder);
        assert_eq!(std::fs::read(&at_b).unwrap(), b"B's");
        assert_eq!(std::fs::read(&at_a).unwrap(), b"A's own version");
        assert_eq!(std::fs::read(&original).unwrap(), b"one");
    }

    #[test]
    fn a_pdf_still_downloading_is_waited_for() {
        let (root, mut a, mut b, folder) = pair();
        let id = add(&mut a, "Later");
        let original = root.path().join("original.pdf");
        std::fs::write(&original, b"content").unwrap();
        a.set_pdf(id, Some(original)).unwrap();
        sync(&mut a, &folder);
        sync(&mut b, &folder);
        // As iCloud Drive leaves a file it took off the disk.
        let (file, away) = (
            folder.join("files").join(pdf_name(&id.to_string())),
            folder.join("files").join(format!(".{id}.pdf.icloud")),
        );
        std::fs::rename(&file, &away).unwrap();
        assert_eq!(store_pdfs(&mut b, id), file, "no failure, nothing changed");
        std::fs::rename(&away, &file).unwrap();
        let stored = store_pdfs(&mut b, id);
        assert!(crate::files::is_stored(&b.dir, &stored));
    }

    #[test]
    fn deleting_a_paper_keeps_its_synced_pdf_on_both_devices() {
        let (root, mut a, mut b, folder) = pair();
        let id = add(&mut a, "Keep PDF");
        let original = root.path().join("original.pdf");
        std::fs::write(&original, b"content").unwrap();
        a.set_pdf(id, Some(original.clone())).unwrap();
        sync(&mut a, &folder);
        sync(&mut b, &folder);
        let copy = b.lib.paper(id).unwrap().pdf_path.clone().unwrap();
        b.delete(&[id], false).unwrap();
        sync(&mut b, &folder);
        sync(&mut a, &folder);
        assert!(a.lib.paper(id).is_none());
        assert_eq!(std::fs::read(original).unwrap(), b"content");
        assert_eq!(std::fs::read(copy).unwrap(), b"content");
    }

    #[test]
    fn logs_fold_into_a_snapshot_that_late_computers_read() {
        let (_root, mut a, mut b, folder) = pair();
        let mut ids = Vec::new();
        for i in 0..(MAX_LOGS + 3) {
            ids.push(add(&mut a, &format!("Paper {i}")));
            sync(&mut a, &folder);
        }
        let dir = std::fs::read_dir(folder.join("devices"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert!(list(&dir).logs.len() < MAX_LOGS);
        sync(&mut b, &folder);
        for id in ids {
            assert!(b.lib.paper(id).is_some());
        }
    }

    #[test]
    fn a_sync_with_nothing_new_writes_nothing() {
        // The app reloads the library whenever another connection commits.
        let (_root, mut a, mut b, folder) = pair();
        add(&mut a, "One");
        for _ in 0..2 {
            sync(&mut a, &folder);
            sync(&mut b, &folder);
        }
        let before = (
            a.db().data_version().unwrap(),
            b.db().data_version().unwrap(),
        );
        sync(&mut a, &folder);
        sync(&mut b, &folder);
        let after = (
            a.db().data_version().unwrap(),
            b.db().data_version().unwrap(),
        );
        assert_eq!(before, after);
    }

    #[test]
    fn restore_pauses_sync_and_survives_old_deletions_when_resumed() {
        let (root, mut a, mut b, folder) = pair();
        let id = add(&mut a, "Restored");
        let kept = add(&mut a, "Also kept");
        let tag = a.ensure_tag("tag").unwrap();
        a.add_tag(&[id], tag).unwrap();
        a.settings.sync.enabled = true;
        a.settings.sync.folder = Some(folder.clone());
        a.save_settings().unwrap();
        sync(&mut a, &folder);
        sync(&mut b, &folder);
        let zip = root.path().join("backup.zip");
        crate::backup::create(&a, &zip).unwrap();
        b.delete(&[id], false).unwrap();
        b.set_note(kept, "Later edit", false).unwrap();
        sync(&mut b, &folder);
        sync(&mut a, &folder);
        assert!(a.lib.paper(id).is_none());
        crate::backup::restore(&mut a, &zip).unwrap();
        assert!(!a.settings.sync.enabled);
        let mut a = store(&a.dir);
        assert!(!a.settings.sync.enabled);
        assert_eq!(a.settings.sync.folder.as_ref(), Some(&folder));
        assert!(a.lib.paper(id).is_some());
        a.settings.sync.enabled = true;
        sync(&mut a, &folder);
        sync(&mut b, &folder);
        assert!(a.lib.paper(id).is_some());
        assert_eq!(a.lib.paper(kept).unwrap().note, "Later edit");
        assert!(b.lib.paper(id).is_some());
        assert!(b.lib.paper_tags[&id].contains(&tag));
        // A subsequent deletion is still a normal synced edit.
        b.delete(&[id], false).unwrap();
        sync(&mut b, &folder);
        sync(&mut a, &folder);
        assert!(a.lib.paper(id).is_none());
    }

    #[test]
    fn a_restored_library_is_a_new_device() {
        let (_root, mut a, _b, folder) = pair();
        add(&mut a, "One");
        sync(&mut a, &folder);
        let before = state(a.db().connection(), "device").unwrap();
        forget_device(a.db()).unwrap();
        sync(&mut a, &folder);
        let after = state(a.db().connection(), "device").unwrap();
        assert_ne!(before, after);
    }

    #[test]
    fn records_older_libraries_on_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite");
        {
            let db = Database::open(&path).unwrap();
            db.insert_paper(&Paper::new("Old")).unwrap();
            // Back to schema 3: no triggers, tables or highlight uids.
            for k in &KINDS {
                for t in ["insert", "update", "delete"] {
                    db.connection()
                        .execute_batch(&format!("DROP TRIGGER IF EXISTS sync_{}_{t}", k.name))
                        .unwrap();
                }
            }
            db.connection()
                .execute_batch(
                    "DROP TABLE sync_meta; DROP TABLE sync_state; DROP TABLE sync_pending;
                     DROP INDEX highlights_uid; ALTER TABLE highlights DROP COLUMN uid;
                     PRAGMA user_version = 3;",
                )
                .unwrap();
        }
        let db = Database::open(&path).unwrap();
        let n: i64 = db
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM sync_meta WHERE kind = 'paper'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
    }
}
