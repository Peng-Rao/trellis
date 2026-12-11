//! `trellis mcp`: the library as a Model Context Protocol server on stdin and
//! stdout, so AI assistants (Claude, Codex, Cursor, …) can search, read and
//! cite your papers and, unless Settings → AI turns it off, take notes on them,
//! tag and file them, and add new ones. Nothing here deletes.
//!
//! The server speaks both MCP generations: the 2026-07-28 revision, where each
//! request carries its protocol version in `_meta` and clients may probe with
//! `server/discover`, and the earlier ones that start with `initialize`.
//!
//! Every call opens the library afresh, so it sees what the app just did; the
//! app in turn notices our writes through SQLite's `data_version` and reloads.

use std::collections::HashSet;
use std::io::{BufRead, Write};

use serde_json::{Value, json};
use trellis_core::db::Database;
use trellis_core::export::{self, Images};
use trellis_core::identifiers::{find_arxiv, find_doi, normalize_doi, valid_isbn};
use trellis_core::import::Incoming;
use trellis_core::library::{Filter, Library, Sort, SortKey};
use trellis_core::metadata;
use trellis_core::model::{CollectionId, Paper, TagId};
use trellis_core::settings::{Settings, data_dir, database_path};
use trellis_core::store::{AddOutcome, Duplicate, Store};

const MODERN: &[&str] = &["2026-07-28"];
const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";

/// Pages `read_paper` returns per call, by default and at most.
const PAGES_DEFAULT: usize = 10;
const PAGES_MAX: usize = 40;
/// Characters `read_paper` returns per call before stopping at a page break.
const TEXT_BUDGET: usize = 120_000;

const INSTRUCTIONS: &str = "\
Trellis is the user's reference manager. Use these tools to find papers in \
their library, read them, cite them and organize them.

- A paper is named by its Trellis id (UUID), its citekey or its DOI; \
search_papers gives all three.
- search_papers matches every word of the query against titles, authors, \
sources, years, tags, notes and abstracts: use a few distinctive words.
- read_paper returns the PDF's text a few pages at a time; it tells you where \
to continue.
- Cite with export_citations (BibTeX by default), using the citekeys the user \
already has.
- The tools that change the library (set_note, tag_papers, add_to_collection, \
add_paper) never delete anything. The user may have turned them off in \
Trellis → Settings → AI.";

pub struct Options {
    /// `--read-only`: list and allow only the tools that read.
    pub read_only: bool,
}

pub fn serve(opts: Options) -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> =
                    batch.into_iter().filter_map(|m| handle(&opts, m)).collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            Ok(message) => handle(&opts, message),
            Err(e) => Some(failure(Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(reply) = reply {
            // serde_json never puts a raw newline inside a message.
            let text = serde_json::to_string(&reply).map_err(|e| e.to_string())?;
            writeln!(out, "{text}").map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn server_info() -> Value {
    json!({
        "name": "trellis",
        "title": "Trellis",
        "version": env!("CARGO_PKG_VERSION"),
    })
}

fn failure(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// The reply to one message, or `None` for notifications and responses.
fn handle(opts: &Options, message: Value) -> Option<Value> {
    let method = message.get("method")?.as_str()?.to_string();
    let id = message.get("id")?.clone();
    let params = message.get("params").cloned().unwrap_or(json!({}));
    let modern = params
        .pointer("/_meta")
        .and_then(|m| m.get(META_VERSION))
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(v) = &modern
        && !MODERN.contains(&v.as_str())
    {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32022,
                "message": "Unsupported protocol version",
                "data": {"supported": MODERN, "requested": v},
            },
        }));
    }
    let result = match method.as_str() {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked.filter(|v| LEGACY.contains(v)).unwrap_or(LEGACY[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": server_info(),
                "instructions": INSTRUCTIONS,
            }))
        }
        "server/discover" => Ok(json!({
            "supportedVersions": MODERN,
            "capabilities": {"tools": {"listChanged": false}},
            "instructions": INSTRUCTIONS,
            "ttlMs": 3_600_000,
            "cacheScope": "private",
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools(may_change(opts))})),
        "tools/call" => call(opts, &params),
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(mut result) => {
            if modern.is_some() || method == "server/discover" {
                result["resultType"] = json!("complete");
                result["_meta"] = json!({ META_SERVER: server_info() });
            }
            json!({"jsonrpc": "2.0", "id": id, "result": result})
        }
        Err((code, message)) => failure(id, code, &message),
    })
}

/// Whether the tools that change the library are offered.
fn may_change(opts: &Options) -> bool {
    !opts.read_only && Settings::load(&data_dir()).ai.allow_changes
}

// Tool definitions

const WRITE_TOOLS: &[&str] = &["set_note", "tag_papers", "add_to_collection", "add_paper"];

fn refs_schema(what: &str) -> Value {
    json!({
        "type": "array",
        "items": {"type": "string"},
        "minItems": 1,
        "description": what,
    })
}

fn tools(may_change: bool) -> Vec<Value> {
    let paper = json!({
        "type": "string",
        "description": "The paper's Trellis id, citekey or DOI.",
    });
    let read = json!({"readOnlyHint": true, "openWorldHint": false});
    let mut tools = vec![
        json!({
            "name": "search_papers",
            "title": "Search papers",
            "description": "Search the Trellis library. Every word of the query must appear in the paper's title, authors, source, year, tags, note or abstract. With no query, lists the most recently added papers. Returns each paper's id, citekey, title, authors, year, source, type, DOI, tags, collections and whether it has a PDF.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Words to search for, e.g. \"attention transformer\" or \"Shannon 1948\"."},
                    "collection": {"type": "string", "description": "Only papers in this collection (and its subcollections), by name or path like \"Physics/Quantum\"."},
                    "tag": {"type": "string", "description": "Only papers with this tag."},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 200, "default": 25},
                },
                "additionalProperties": false,
            },
            "annotations": read,
        }),
        json!({
            "name": "get_paper",
            "title": "Get paper details",
            "description": "Everything Trellis knows about one paper: full metadata, abstract, the user's note, tags, collections, reading progress, the PDF's location and page count, and every highlight and annotation with its page and comment.",
            "inputSchema": {
                "type": "object",
                "properties": {"paper": paper},
                "required": ["paper"],
                "additionalProperties": false,
            },
            "annotations": read,
        }),
        json!({
            "name": "read_paper",
            "title": "Read a paper's PDF",
            "description": "The text of a paper's PDF, page by page, a few pages per call. The reply says how many pages there are and where to continue. Read the pages you need rather than the whole document when the question is narrow.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "paper": paper,
                    "start_page": {"type": "integer", "minimum": 1, "default": 1, "description": "First page to read, counting from 1."},
                    "pages": {"type": "integer", "minimum": 1, "maximum": PAGES_MAX, "default": PAGES_DEFAULT, "description": "How many pages to read."},
                },
                "required": ["paper"],
                "additionalProperties": false,
            },
            "annotations": read,
        }),
        json!({
            "name": "list_collections",
            "title": "List collections",
            "description": "The library's collections as paths (\"Parent/Child\") with how many papers each holds.",
            "inputSchema": {"type": "object", "additionalProperties": false},
            "annotations": read,
        }),
        json!({
            "name": "list_tags",
            "title": "List tags",
            "description": "The library's tags with how many papers carry each.",
            "inputSchema": {"type": "object", "additionalProperties": false},
            "annotations": read,
        }),
        json!({
            "name": "export_citations",
            "title": "Export citations",
            "description": "Citations for papers: BibTeX (with the user's citekeys), RIS, or a Markdown note rendered with the user's Trellis note template, annotations included.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "papers": refs_schema("Ids, citekeys or DOIs of the papers."),
                    "format": {"type": "string", "enum": ["bibtex", "ris", "markdown"], "default": "bibtex"},
                },
                "required": ["papers"],
                "additionalProperties": false,
            },
            "annotations": read,
        }),
    ];
    if may_change {
        let change = |idempotent: bool, open_world: bool| {
            json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": idempotent,
                "openWorldHint": open_world,
            })
        };
        tools.extend([
            json!({
                "name": "set_note",
                "title": "Write a paper's note",
                "description": "Writes the paper's note in Trellis (Markdown). Appends to the existing note by default; \"replace\" overwrites it, so only replace when the user asked to.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "paper": paper,
                        "note": {"type": "string"},
                        "mode": {"type": "string", "enum": ["append", "replace"], "default": "append"},
                    },
                    "required": ["paper", "note"],
                    "additionalProperties": false,
                },
                "annotations": change(false, false),
            }),
            json!({
                "name": "tag_papers",
                "title": "Tag papers",
                "description": "Adds tags to papers and removes tags from them. Tags that don't exist yet are created; removing a tag a paper doesn't have does nothing.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "papers": refs_schema("Ids, citekeys or DOIs of the papers."),
                        "add": {"type": "array", "items": {"type": "string"}},
                        "remove": {"type": "array", "items": {"type": "string"}},
                    },
                    "required": ["papers"],
                    "additionalProperties": false,
                },
                "annotations": change(true, false),
            }),
            json!({
                "name": "add_to_collection",
                "title": "Add papers to a collection",
                "description": "Adds papers to a collection, named by name or by path like \"Physics/Quantum\". Missing collections along the path are created unless create is false.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "papers": refs_schema("Ids, citekeys or DOIs of the papers."),
                        "collection": {"type": "string"},
                        "create": {"type": "boolean", "default": true},
                    },
                    "required": ["papers", "collection"],
                    "additionalProperties": false,
                },
                "annotations": change(true, false),
            }),
            json!({
                "name": "add_paper",
                "title": "Add a paper by identifier",
                "description": "Looks up a DOI, arXiv id or ISBN online (Crossref, arXiv, OpenAlex and others) and adds the paper to the library, optionally into a collection and with tags. A paper already in the library is left as it is and returned.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "identifier": {"type": "string", "description": "A DOI (10.xxxx/…), arXiv id (2401.01234) or ISBN."},
                        "collection": {"type": "string", "description": "Collection name or path; created if missing."},
                        "tags": {"type": "array", "items": {"type": "string"}},
                    },
                    "required": ["identifier"],
                    "additionalProperties": false,
                },
                "annotations": change(true, true),
            }),
        ]);
    }
    tools
}

// Calls

type CallResult = Result<Value, (i64, String)>;

fn call(opts: &Options, params: &Value) -> CallResult {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "tools/call needs a tool name".to_string()))?;
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    let known = tools(true).iter().any(|t| t["name"].as_str() == Some(name));
    if !known {
        return Err((-32602, format!("Unknown tool: {name}")));
    }
    let outcome = if WRITE_TOOLS.contains(&name) && !may_change(opts) {
        Err(if opts.read_only {
            "Trellis's MCP server was started with --read-only, so it cannot change the library."
                .to_string()
        } else {
            "Changes by AI assistants are turned off in Trellis → Settings → AI.".to_string()
        })
    } else {
        run_tool(name, &args)
    };
    Ok(match outcome {
        Ok(text) => json!({"content": [{"type": "text", "text": text}], "isError": false}),
        Err(text) => json!({"content": [{"type": "text", "text": text}], "isError": true}),
    })
}

fn run_tool(name: &str, args: &Value) -> Result<String, String> {
    match name {
        "search_papers" => search_papers(args),
        "get_paper" => get_paper(args),
        "read_paper" => read_paper(args),
        "list_collections" => list_collections(),
        "list_tags" => list_tags(),
        "export_citations" => export_citations(args),
        "set_note" => set_note(args),
        "tag_papers" => tag_papers(args),
        "add_to_collection" => add_to_collection(args),
        "add_paper" => add_paper(args),
        _ => Err(format!("unknown tool {name}")),
    }
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn string_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("“{key}” is required"))
}

fn opt_string<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn strings(args: &Value, key: &str) -> Vec<String> {
    args.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn number(args: &Value, key: &str, default: usize, max: usize) -> usize {
    args.get(key)
        .and_then(Value::as_u64)
        .map_or(default, |n| n as usize)
        .clamp(1, max)
}

struct Reader {
    db: Database,
    lib: Library,
    settings: Settings,
}

/// The library for reading, without locking the app out.
fn reader() -> Result<Reader, String> {
    let dir = data_dir();
    let path = database_path(&dir);
    if !path.exists() {
        return Err(format!(
            "There is no Trellis library at {} yet. Open Trellis once to create it.",
            dir.display()
        ));
    }
    let db = Database::open_read_only(&path).map_err(|e| e.to_string())?;
    let lib = Library::load(&db).map_err(|e| e.to_string())?;
    Ok(Reader {
        db,
        lib,
        settings: Settings::load(&dir),
    })
}

fn writer() -> Result<Store, String> {
    let dir = data_dir();
    if !database_path(&dir).exists() {
        return Err(format!(
            "There is no Trellis library at {} yet. Open Trellis once to create it.",
            dir.display()
        ));
    }
    Store::open(&dir).map_err(|e| e.to_string())
}

/// A paper by id, citekey or DOI.
fn resolve<'a>(lib: &'a Library, reference: &str) -> Result<&'a Paper, String> {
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
        "No paper with the id, citekey or DOI “{r}”. Use search_papers to find it."
    ))
}

fn resolve_all<'a>(lib: &'a Library, args: &Value) -> Result<Vec<&'a Paper>, String> {
    let refs = strings(args, "papers");
    if refs.is_empty() {
        return Err("“papers” needs at least one id, citekey or DOI".into());
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for r in refs {
        let p = resolve(lib, &r)?;
        if seen.insert(p.id) {
            out.push(p);
        }
    }
    Ok(out)
}

/// A collection by path ("A/B") or, when unambiguous, by name alone.
fn find_collection(lib: &Library, name: &str) -> Result<Option<CollectionId>, String> {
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
            "More than one collection is called “{wanted}”: {}. Give the full path.",
            many.iter()
                .map(|c| format!("“{}”", lib.collection_path(c.id)))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Finds the collection at `path`, creating the missing ones along it.
fn ensure_collection(store: &mut Store, path: &str) -> Result<CollectionId, String> {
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

fn summary(p: &Paper, lib: &Library) -> Value {
    json!({
        "id": p.id,
        "citekey": p.citekey,
        "title": p.title,
        "authors": p.authors.iter().map(|a| a.display()).collect::<Vec<_>>(),
        "year": p.year,
        "source": p.journal,
        "type": p.paper_type.label(),
        "doi": p.doi,
        "hasPdf": p.pdf_path.as_ref().is_some_and(|f| f.exists()),
        "tags": lib.tags_of(p.id).iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
        "collections": lib.collections_of(p.id).iter().map(|c| lib.collection_path(c.id)).collect::<Vec<_>>(),
    })
}

fn search_papers(args: &Value) -> Result<String, String> {
    let r = reader()?;
    let lib = &r.lib;
    let query = opt_string(args, "query").unwrap_or("");
    let limit = number(args, "limit", 25, 200);
    let filter = match opt_string(args, "collection") {
        Some(name) => Filter::Collection(
            find_collection(lib, name)?
                .ok_or_else(|| format!("No collection called “{name}”. See list_collections."))?,
        ),
        None => Filter::All,
    };
    let tag: Option<TagId> = match opt_string(args, "tag") {
        Some(name) => Some(
            lib.tag_by_name(name)
                .map(|t| t.id)
                .ok_or_else(|| format!("No tag called “{name}”. See list_tags."))?,
        ),
        None => None,
    };
    let sort = if query.is_empty() {
        Sort {
            key: SortKey::DateAdded,
            ascending: false,
        }
    } else {
        Sort::default()
    };
    let ids: Vec<_> = lib
        .view(filter, query, sort)
        .into_iter()
        .filter(|id| {
            tag.is_none_or(|t| {
                lib.paper(*id)
                    .is_some_and(|p| lib.matches(p, Filter::Tag(t)))
            })
        })
        .collect();
    let papers: Vec<Value> = ids
        .iter()
        .take(limit)
        .filter_map(|id| lib.paper(*id))
        .map(|p| summary(p, lib))
        .collect();
    Ok(pretty(&json!({
        "matches": ids.len(),
        "shown": papers.len(),
        "papers": papers,
    })))
}

fn get_paper(args: &Value) -> Result<String, String> {
    let r = reader()?;
    let p = resolve(&r.lib, string_arg(args, "paper")?)?;
    let annotations = r.db.paper_annotations(p.id).map_err(|e| e.to_string())?;
    let pdf = p.pdf_path.as_ref().map(|path| {
        let exists = path.exists();
        let pages = exists
            .then(|| trellis_pdf::text(path, 0, 0).ok().map(|t| t.page_count))
            .flatten();
        json!({"path": path, "exists": exists, "pages": pages})
    });
    let progress = r
        .lib
        .reading_positions
        .get(&p.id)
        .map(|pos| json!({"page": pos.page, "of": pos.total, "percent": pos.percent()}));
    let mut v = summary(p, &r.lib);
    v["authors"] = json!(p.authors.iter().map(|a| a.display()).collect::<Vec<_>>());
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
    Ok(pretty(&v))
}

fn read_paper(args: &Value) -> Result<String, String> {
    let r = reader()?;
    let p = resolve(&r.lib, string_arg(args, "paper")?)?;
    let path = p
        .pdf_path
        .as_ref()
        .ok_or_else(|| format!("“{}” has no PDF in Trellis.", p.title))?;
    if !path.exists() {
        return Err(format!(
            "The PDF of “{}” is missing: {}",
            p.title,
            path.display()
        ));
    }
    let first = number(args, "start_page", 1, usize::MAX) - 1;
    let count = number(args, "pages", PAGES_DEFAULT, PAGES_MAX);
    let doc = trellis_pdf::text(path, first, count)?;
    if first >= doc.page_count {
        return Err(format!(
            "“{}” has {} pages; start_page {} is past the end.",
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
            "\n[Pages {}–{} remain: call read_paper with start_page {}.]\n",
            n + 1,
            doc.page_count,
            n + 1
        ));
    }
    Ok(out)
}

fn list_collections() -> Result<String, String> {
    let r = reader()?;
    let lib = &r.lib;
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
    Ok(pretty(&json!(
        rows.into_iter()
            .map(|(path, n)| json!({"collection": path, "papers": n}))
            .collect::<Vec<_>>()
    )))
}

fn list_tags() -> Result<String, String> {
    let r = reader()?;
    let lib = &r.lib;
    let mut tags: Vec<_> = lib.tags.iter().collect();
    tags.sort_by_key(|t| t.sort_order);
    Ok(pretty(&json!(
        tags.into_iter()
            .map(|t| json!({"tag": t.name, "papers": lib.count(Filter::Tag(t.id))}))
            .collect::<Vec<_>>()
    )))
}

fn export_citations(args: &Value) -> Result<String, String> {
    let r = reader()?;
    let papers = resolve_all(&r.lib, args)?;
    match opt_string(args, "format").unwrap_or("bibtex") {
        "bibtex" => Ok(export::bibtex(&papers, &r.lib, &r.settings)),
        "ris" => Ok(export::ris(&papers, &r.lib)),
        "markdown" => {
            let mut out = Vec::new();
            for p in papers {
                let anns = r.db.paper_annotations(p.id).map_err(|e| e.to_string())?;
                let rendered = export::render(p, &r.lib, &anns, &r.settings, true, Images::Omit)
                    .map_err(|e| format!("Your Trellis note template has an error: {e}"))?;
                out.push(rendered.markdown);
            }
            Ok(out.join("\n\n---\n\n"))
        }
        other => Err(format!(
            "Unknown format “{other}”: use bibtex, ris or markdown."
        )),
    }
}

fn set_note(args: &Value) -> Result<String, String> {
    let mut store = writer()?;
    let mut p = resolve(&store.lib, string_arg(args, "paper")?)?.clone();
    let note = args
        .get("note")
        .and_then(Value::as_str)
        .ok_or("“note” is required")?
        .trim();
    let replace = opt_string(args, "mode") == Some("replace");
    p.note = if replace || p.note.trim().is_empty() {
        note.to_string()
    } else {
        format!("{}\n\n{note}", p.note.trim_end())
    };
    store.update(&p).map_err(|e| e.to_string())?;
    Ok(format!(
        "{} the note on “{}”.",
        if replace { "Replaced" } else { "Saved" },
        p.title
    ))
}

fn tag_papers(args: &Value) -> Result<String, String> {
    let mut store = writer()?;
    let ids: Vec<_> = resolve_all(&store.lib, args)?
        .iter()
        .map(|p| p.id)
        .collect();
    let add = strings(args, "add");
    let remove = strings(args, "remove");
    if add.is_empty() && remove.is_empty() {
        return Err("Give tags to “add” or “remove”.".into());
    }
    store
        .batch(|s| {
            for name in &add {
                let tag = s.ensure_tag(name)?;
                s.add_tag(&ids, tag)?;
            }
            for name in &remove {
                if let Some(tag) = s.lib.tag_by_name(name).map(|t| t.id) {
                    s.remove_tag(&ids, tag)?;
                }
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    if !add.is_empty() {
        done.push(format!("added {}", quoted(&add)));
    }
    if !remove.is_empty() {
        done.push(format!("removed {}", quoted(&remove)));
    }
    Ok(format!(
        "On {} paper{}: {}.",
        ids.len(),
        if ids.len() == 1 { "" } else { "s" },
        done.join("; ")
    ))
}

fn quoted(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("“{n}”"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn add_to_collection(args: &Value) -> Result<String, String> {
    let mut store = writer()?;
    let ids: Vec<_> = resolve_all(&store.lib, args)?
        .iter()
        .map(|p| p.id)
        .collect();
    let name = string_arg(args, "collection")?;
    let create = args.get("create").and_then(Value::as_bool).unwrap_or(true);
    let collection = if create {
        ensure_collection(&mut store, name)?
    } else {
        find_collection(&store.lib, name)?
            .ok_or_else(|| format!("No collection called “{name}”. See list_collections."))?
    };
    store
        .add_to_collection(&ids, collection)
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "Added {} paper{} to “{}”.",
        ids.len(),
        if ids.len() == 1 { "" } else { "s" },
        store.lib.collection_path(collection)
    ))
}

/// What to ask the metadata services for, from a DOI, arXiv id or ISBN.
fn lookup_for(text: &str) -> metadata::Lookup {
    let doi = find_doi(text).or_else(|| {
        let d = normalize_doi(text);
        d.starts_with("10.").then_some(d)
    });
    let arxiv = find_arxiv(&format!("arXiv:{text}"))
        .or_else(|| find_arxiv(text))
        .filter(|_| doi.is_none());
    let isbn =
        valid_isbn(text).then(|| text.chars().filter(|c| c.is_ascii_alphanumeric()).collect());
    metadata::Lookup {
        doi,
        arxiv,
        isbn,
        title: None,
        author: None,
    }
}

fn add_paper(args: &Value) -> Result<String, String> {
    let identifier = string_arg(args, "identifier")?;
    let lookup = lookup_for(identifier);
    if lookup.is_empty() {
        return Err(format!(
            "“{identifier}” is not a DOI (10.xxxx/…), an arXiv id or an ISBN."
        ));
    }
    let record = metadata::resolve(&lookup)
        .ok_or_else(|| format!("No metadata found online for “{identifier}”."))?;
    let mut paper = Paper::new(record.title.clone());
    record.apply(&mut paper, true);

    let mut store = writer()?;
    let collections = match opt_string(args, "collection") {
        Some(name) => vec![ensure_collection(&mut store, name)?],
        None => Vec::new(),
    };
    let outcome = store
        .add(
            Incoming {
                paper,
                tags: strings(args, "tags"),
            },
            &collections,
            &[],
            Duplicate::Skip,
        )
        .map_err(|e| e.to_string())?;
    let p = store
        .lib
        .paper(outcome.id())
        .ok_or("the paper vanished after adding it")?;
    let verb = match outcome {
        AddOutcome::Skipped(_) => "Already in the library",
        _ => "Added",
    };
    Ok(format!("{verb}:\n{}", pretty(&summary(p, &store.lib))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(opts: &Options, message: Value) -> Value {
        handle(opts, message).expect("a reply")
    }

    #[test]
    fn negotiates_legacy_and_modern_versions() {
        let opts = Options { read_only: true };
        let init = ask(
            &opts,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                   "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                              "clientInfo": {"name": "t", "version": "1"}}}),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(init["result"]["serverInfo"]["name"], "trellis");
        assert!(init["result"].get("resultType").is_none());

        let newer = ask(
            &opts,
            json!({"jsonrpc": "2.0", "id": 2, "method": "initialize",
                   "params": {"protocolVersion": "2099-01-01"}}),
        );
        assert_eq!(newer["result"]["protocolVersion"], LEGACY[0]);

        let discover = ask(
            &opts,
            json!({"jsonrpc": "2.0", "id": 3, "method": "server/discover",
                   "params": {"_meta": {META_VERSION: "2026-07-28",
                                        "io.modelcontextprotocol/clientCapabilities": {}}}}),
        );
        assert_eq!(discover["result"]["resultType"], "complete");
        assert_eq!(discover["result"]["supportedVersions"], json!(MODERN));
        assert_eq!(discover["result"]["_meta"][META_SERVER]["name"], "trellis");

        let unsupported = ask(
            &opts,
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/list",
                   "params": {"_meta": {META_VERSION: "2030-01-01"}}}),
        );
        assert_eq!(unsupported["error"]["code"], -32022);

        assert!(
            handle(
                &opts,
                json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
            )
            .is_none()
        );
        assert_eq!(
            ask(&opts, json!({"jsonrpc": "2.0", "id": 5, "method": "ping"}))["result"],
            json!({})
        );
        assert_eq!(
            ask(&opts, json!({"jsonrpc": "2.0", "id": 6, "method": "nope"}))["error"]["code"],
            -32601
        );
    }

    #[test]
    fn read_only_hides_and_refuses_the_tools_that_change() {
        let opts = Options { read_only: true };
        let list = ask(
            &opts,
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
        );
        let names: Vec<_> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert!(names.contains(&"read_paper".to_string()));
        assert!(!names.iter().any(|n| WRITE_TOOLS.contains(&n.as_str())));

        let refused = ask(
            &opts,
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                   "params": {"name": "set_note", "arguments": {"paper": "x", "note": "y"}}}),
        );
        assert_eq!(refused["result"]["isError"], true);
        let unknown = ask(
            &opts,
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                   "params": {"name": "drop_tables", "arguments": {}}}),
        );
        assert_eq!(unknown["error"]["code"], -32602);
    }

    #[test]
    fn every_tool_has_an_object_schema() {
        for tool in tools(true) {
            assert_eq!(tool["inputSchema"]["type"], "object", "{}", tool["name"]);
            assert!(tool["description"].as_str().unwrap().len() > 20);
        }
    }

    #[test]
    fn reads_identifiers() {
        assert_eq!(
            lookup_for("https://doi.org/10.1145/359340.359342")
                .doi
                .as_deref(),
            Some("10.1145/359340.359342")
        );
        assert_eq!(
            lookup_for("1706.03762").arxiv.as_deref(),
            Some("1706.03762")
        );
        assert!(lookup_for("978-0-262-03384-8").isbn.is_some());
        assert!(lookup_for("hello").is_empty());
    }
}
