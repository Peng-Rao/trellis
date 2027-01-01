//! `trellis`: the library from scripts, Shortcuts and AI agents (the Trellis
//! skill teaches agents these commands).
//!
//! Reading commands open the database without locking the app out. `import`,
//! `note`, `tag`, `file`, `highlight`, `outline --set` and `seed-demo` (for
//! development) change it as the app does, and an open app picks the changes
//! up. Nothing here deletes.
#![forbid(unsafe_code)]

mod ops;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use trellis_core::db::Database;
use trellis_core::export::{self, Images};
use trellis_core::files;
use trellis_core::library::{Filter, Library, Sort};
use trellis_core::model::Paper;
use trellis_core::settings::{Settings, data_dir, database_path};

const USAGE: &str = "\
trellis — command-line access to your Trellis library

USAGE:
    trellis search [QUERY] [--collection PATH] [--tag NAME] [--limit N] [--json]
    trellis show REF [--json]              Metadata; --json adds the abstract, note,
                                           reading progress and every highlight
    trellis read REF [--from PAGE] [--pages N]   The PDF's text, 10 pages at a time
    trellis collections [--json]           Collections and how many papers each holds
    trellis tags [--json]                  Tags and how many papers carry each
    trellis render REF [--annotations]     Render with your metadata template
    trellis copy REF [--annotations]       Render and copy to the clipboard
    trellis bibtex [REF...]                BibTeX for REFs, or the whole library
    trellis ris [REF...]                   RIS for REFs, or the whole library
    trellis export --dir DIR [REF...]      Write .md / .textbundle notes
    trellis import SOURCE... [OPTIONS]     Add papers to the library
    trellis note REF [--replace] [TEXT]    Add TEXT (or stdin) to the paper's note
    trellis tag REF... [--add NAME]... [--remove NAME]...
    trellis file REF... --collection PATH [--no-create]   File papers in a collection
    trellis highlight REF [--page N] [--color NAME] [--note NOTE] [TEXT]
                                           Highlight TEXT (or stdin) in the paper's PDF
    trellis outline REF [--json]           The PDF's table of contents
    trellis outline REF --set [JSON]       Give it another: JSON (or stdin) like
                                           [{\"title\": \"1 Introduction\", \"page\": 1, \"level\": 1}]
    trellis open REF                       Show the paper in Trellis
    trellis pick [--annotations]           Choose a paper in a window; prints it
    trellis seed-demo                      Fill an empty library with sample papers

REF is a paper id (UUID), citekey or DOI.

IMPORT:
    SOURCE is a PDF, a folder (searched for PDFs), a .bib or .ris file, or a
    DOI, arXiv id or ISBN to look up. PDFs are looked up online from the DOI,
    arXiv id or title they contain, and their annotations are read. Trellis
    keeps a copy of each PDF; the file you give stays as it is.
    --collection PATH    File the papers in PATH (\"Physics/Optics\"), made if missing
    --tag NAME           Tag the papers; repeat for more tags
    --replace            Update papers already in the library instead of skipping them
    --offline            Don't look PDFs up online; use what the file says
    --json               Print each result as a JSON line

Set TRELLIS_DATA_DIR to use a library other than the default.";

struct Ctx {
    db: Database,
    lib: Library,
    settings: Settings,
}

fn open() -> Result<Ctx, String> {
    let dir = data_dir();
    let path = database_path(&dir);
    if !path.exists() {
        return Err(format!("no Trellis library at {}", dir.display()));
    }
    let db = Database::open_read_only(&path).map_err(|e| e.to_string())?;
    let lib = Library::load(&db).map_err(|e| e.to_string())?;
    Ok(Ctx {
        db,
        lib,
        settings: Settings::load(&dir),
    })
}

/// The library for changing, as the app opens it.
fn writer() -> Result<trellis_core::store::Store, String> {
    let dir = data_dir();
    if !database_path(&dir).exists() {
        return Err(format!(
            "no Trellis library at {}: open Trellis once to create it",
            dir.display()
        ));
    }
    trellis_core::store::Store::open(&dir).map_err(|e| e.to_string())
}

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

/// Positional arguments: everything that is not a flag or a flag's value.
fn positional(args: &[String], valued: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if valued.contains(&a.as_str()) {
            skip = true;
            continue;
        }
        if !a.starts_with("--") {
            out.push(a.clone());
        }
    }
    out
}

fn json_of(p: &Paper, lib: &Library) -> serde_json::Value {
    serde_json::json!({
        "id": p.id,
        "title": p.title,
        "authors": p.authors.iter().map(|a| a.display()).collect::<Vec<_>>(),
        "year": p.year,
        "journal": p.journal,
        "doi": p.doi,
        "volume": p.volume,
        "issue": p.issue,
        "pages": p.pages,
        "abstract": p.abstract_text,
        "citekey": p.citekey,
        "type": p.paper_type.key(),
        "rating": p.rating,
        "note": p.note,
        "pdfPath": p.pdf_path,
        "collections": lib.collections_of(p.id).iter().map(|c| lib.collection_path(c.id)).collect::<Vec<_>>(),
        "tags": lib.tags_of(p.id).iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
        "trellisUrl": export::trellis_url(p.id),
    })
}

fn render(ctx: &Ctx, p: &Paper, annotations: bool) -> Result<String, String> {
    let anns = if annotations {
        ctx.db.paper_annotations(p.id).map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };
    export::render(p, &ctx.lib, &anns, &ctx.settings, annotations, Images::Omit)
        .map(|r| r.markdown)
        .map_err(|e| format!("template error: {e}"))
}

fn papers_for<'a>(ctx: &'a Ctx, refs: &[String]) -> Result<Vec<&'a Paper>, String> {
    if refs.is_empty() {
        return Ok(ctx
            .lib
            .view(Filter::All, "", Sort::default())
            .into_iter()
            .filter_map(|id| ctx.lib.paper(id))
            .collect());
    }
    refs.iter().map(|r| ops::resolve(&ctx.lib, r)).collect()
}

/// The system's clipboard commands, tried in order: `pbcopy` on macOS, `clip`
/// on Windows, and on Linux `wl-copy` (Wayland) or `xclip` (X11).
fn clipboard_commands() -> &'static [&'static [&'static str]] {
    if cfg!(target_os = "macos") {
        &[&["pbcopy"]]
    } else if cfg!(windows) {
        &[&["clip"]]
    } else {
        &[&["wl-copy"], &["xclip", "-selection", "clipboard"]]
    }
}

fn copy_to_clipboard(text: &str) -> Result<(), String> {
    use std::io::Write;
    let mut last = String::from("no clipboard command");
    for argv in clipboard_commands() {
        let mut child = match Command::new(argv[0])
            .args(&argv[1..])
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            Ok(child) => child,
            Err(e) => {
                last = format!("{}: {e}", argv[0]);
                continue;
            }
        };
        child
            .stdin
            .take()
            .ok_or("clipboard: no stdin")?
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string())?;
        child.wait().map_err(|e| e.to_string())?;
        return Ok(());
    }
    Err(last)
}

/// The app binary beside this one (inside Trellis.app on macOS), or
/// `$TRELLIS_APP`.
fn app_binary() -> PathBuf {
    if let Some(p) = std::env::var_os("TRELLIS_APP") {
        return PathBuf::from(p);
    }
    let name = format!("TrellisApp{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join(&name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn run(args: Vec<String>) -> Result<(), String> {
    let Some(cmd) = args.first().cloned() else {
        println!("{USAGE}");
        return Ok(());
    };
    let rest = &args[1..];
    match cmd.as_str() {
        "-h" | "--help" | "help" => println!("{USAGE}"),
        "--version" | "version" => println!("{}", env!("CARGO_PKG_VERSION")),
        "search" => {
            let ctx = open()?;
            let valued = ["--limit", "--collection", "--tag"];
            let query = positional(rest, &valued).join(" ");
            let limit: usize = value(rest, "--limit")
                .and_then(|v| v.parse().ok())
                .unwrap_or(20);
            let ids = ops::search(
                &ctx.lib,
                &query,
                value(rest, "--collection").as_deref(),
                value(rest, "--tag").as_deref(),
            )?;
            let papers: Vec<&Paper> = ids
                .iter()
                .take(limit)
                .filter_map(|id| ctx.lib.paper(*id))
                .collect();
            if flag(rest, "--json") {
                let v: Vec<_> = papers.iter().map(|p| json_of(p, &ctx.lib)).collect();
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
            } else {
                for p in papers {
                    println!(
                        "{}\t{}\t{}\t{}",
                        p.citekey,
                        p.year.map(|y| y.to_string()).unwrap_or_default(),
                        p.authors_short(),
                        p.title
                    );
                }
            }
            if ids.len() > limit {
                eprintln!("{} more; raise --limit to see them", ids.len() - limit);
            }
        }
        "show" => {
            let ctx = open()?;
            let r = positional(rest, &[])
                .into_iter()
                .next()
                .ok_or("show needs a REF")?;
            let p = ops::resolve(&ctx.lib, &r)?;
            if flag(rest, "--json") {
                let v = ops::details(&ctx.db, &ctx.lib, p)?;
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
            } else {
                println!("{}\n{}", p.title, p.authors_full());
                if let Some(y) = p.year {
                    println!("{} ({y})", p.journal);
                }
                println!("citekey: {}\ndoi: {}\nid: {}", p.citekey, p.doi, p.id);
                if let Some(path) = &p.pdf_path {
                    println!("pdf: {}", path.display());
                }
            }
        }
        "render" | "copy" => {
            let ctx = open()?;
            let r = value(rest, "--citekey")
                .or_else(|| value(rest, "--id"))
                .or_else(|| positional(rest, &["--citekey", "--id"]).into_iter().next())
                .ok_or("render needs a REF")?;
            let p = ops::resolve(&ctx.lib, &r)?;
            let text = render(&ctx, p, flag(rest, "--annotations"))?;
            if cmd == "copy" {
                copy_to_clipboard(&text)?;
                eprintln!("Copied “{}”", p.title);
            } else {
                print!("{text}");
            }
        }
        "bibtex" => {
            let ctx = open()?;
            let papers = papers_for(&ctx, &positional(rest, &[]))?;
            print!("{}", export::bibtex(&papers, &ctx.lib, &ctx.settings));
        }
        "ris" => {
            let ctx = open()?;
            let papers = papers_for(&ctx, &positional(rest, &[]))?;
            print!("{}", export::ris(&papers, &ctx.lib));
        }
        "export" => {
            let ctx = open()?;
            let dir = PathBuf::from(value(rest, "--dir").ok_or("export needs --dir DIR")?);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let papers = papers_for(&ctx, &positional(rest, &["--dir"]))?;
            for p in papers {
                let anns = ctx.db.paper_annotations(p.id).map_err(|e| e.to_string())?;
                let path = export::export_note(&dir, p, &ctx.lib, &anns, &ctx.settings)
                    .map_err(|e| e.to_string())?;
                println!("{}", path.display());
            }
        }
        "open" => {
            let ctx = open()?;
            let r = positional(rest, &[])
                .into_iter()
                .next()
                .ok_or("open needs a REF")?;
            let p = ops::resolve(&ctx.lib, &r)?;
            let url = export::trellis_url(p.id);
            // macOS routes trellis:// links to the app; elsewhere the app is
            // started with the link.
            let mut cmd = if cfg!(target_os = "macos") {
                Command::new("open")
            } else {
                Command::new(app_binary())
            };
            cmd.arg(url).spawn().map_err(|e| e.to_string())?;
        }
        "pick" => {
            let mut cmd = Command::new(app_binary());
            cmd.arg("--pick");
            if flag(rest, "--annotations") {
                cmd.arg("--annotations");
            }
            let status = cmd
                .status()
                .map_err(|e| format!("cannot start the picker: {e}"))?;
            if !status.success() {
                return Err("no paper chosen".into());
            }
        }
        "read" => {
            let ctx = open()?;
            let valued = ["--from", "--pages"];
            let r = positional(rest, &valued)
                .into_iter()
                .next()
                .ok_or("read needs a REF")?;
            let p = ops::resolve(&ctx.lib, &r)?;
            let number = |name: &str, default: usize| -> Result<usize, String> {
                match value(rest, name) {
                    Some(v) => v
                        .parse()
                        .map_err(|_| format!("{name} needs a number, not “{v}”")),
                    None => Ok(default),
                }
            };
            print!(
                "{}",
                ops::read(
                    p,
                    number("--from", 1)?,
                    number("--pages", ops::PAGES_DEFAULT)?
                )?
            );
        }
        "collections" | "tags" => {
            let ctx = open()?;
            let (rows, key) = if cmd == "collections" {
                (ops::collections(&ctx.lib), "collection")
            } else {
                (ops::tags(&ctx.lib), "tag")
            };
            if flag(rest, "--json") {
                let v: Vec<_> = rows
                    .iter()
                    .map(|(name, n)| serde_json::json!({key: name, "papers": n}))
                    .collect();
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
            } else {
                for (name, n) in rows {
                    println!("{name}\t{n}");
                }
            }
        }
        "note" => {
            let words = positional(rest, &[]);
            let (r, text) = words.split_first().ok_or("note needs a REF")?;
            let text = text_or_stdin(text)?;
            let mut store = writer()?;
            println!(
                "{}",
                ops::set_note(&mut store, r, &text, flag(rest, "--replace"))?
            );
        }
        "highlight" => {
            let words = positional(rest, &["--page", "--color", "--note"]);
            let (r, text) = words.split_first().ok_or("highlight needs a REF")?;
            let page = match value(rest, "--page") {
                Some(v) => Some(
                    v.parse()
                        .map_err(|_| format!("--page needs a number, not “{v}”"))?,
                ),
                None => None,
            };
            let text = text_or_stdin(text)?;
            let mut store = writer()?;
            println!(
                "{}",
                ops::highlight(
                    &mut store,
                    r,
                    &text,
                    page,
                    value(rest, "--color").as_deref(),
                    &value(rest, "--note").unwrap_or_default(),
                )?
            );
        }
        "outline" => {
            let words = positional(rest, &[]);
            let (r, text) = words.split_first().ok_or("outline needs a REF")?;
            if flag(rest, "--set") {
                let text = text_or_stdin(text)?;
                let mut store = writer()?;
                println!("{}", ops::set_outline(&mut store, r, &text)?);
                return Ok(());
            }
            let ctx = open()?;
            let p = ops::resolve(&ctx.lib, r)?;
            let (items, made) = ops::outline(&ctx.db, p)?;
            if flag(rest, "--json") {
                let v = ops::outline_json(&items);
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
            } else {
                for i in &items {
                    let indent = "  ".repeat(i.level as usize);
                    println!("{indent}{}\t{}", i.title, i.page + 1);
                }
            }
            eprintln!(
                "{}",
                match (items.is_empty(), made) {
                    (true, _) => "The PDF has no outline; give it one with --set.",
                    (_, true) => "Made in Trellis.",
                    (_, false) => "The PDF's own.",
                }
            );
        }
        "tag" => {
            let valued = ["--add", "--remove"];
            let mut store = writer()?;
            println!(
                "{}",
                ops::tag(
                    &mut store,
                    &positional(rest, &valued),
                    &values(rest, "--add"),
                    &values(rest, "--remove"),
                )?
            );
        }
        "file" => {
            let collection = value(rest, "--collection").ok_or("file needs --collection PATH")?;
            let mut store = writer()?;
            println!(
                "{}",
                ops::file(
                    &mut store,
                    &positional(rest, &["--collection"]),
                    &collection,
                    !flag(rest, "--no-create"),
                )?
            );
        }
        "import" => import(rest)?,
        "seed-demo" => seed_demo(&data_dir())?,
        other => return Err(format!("unknown command “{other}”\n\n{USAGE}")),
    }
    Ok(())
}

/// The words given, or all of stdin for none or `-`.
fn text_or_stdin(words: &[String]) -> Result<String, String> {
    if !words.is_empty() && words != ["-"] {
        return Ok(words.join(" "));
    }
    let mut s = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut s)
        .map_err(|e| format!("cannot read from stdin: {e}"))?;
    Ok(s)
}

/// Every value given for a flag that may repeat.
fn values(args: &[String], name: &str) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == name)
        .map(|w| w[1].clone())
        .collect()
}

/// What one source of `trellis import` becomes, before it is added.
struct ToAdd {
    incoming: trellis_core::import::Incoming,
    annotations: Option<(Vec<trellis_core::model::Annotation>, Option<i64>)>,
}

/// The papers in one SOURCE argument. A PDF with the content of one of the
/// `known` ones, in the library, is taken for that one.
fn read_source(source: &str, online: bool, known: &[PathBuf]) -> Result<Vec<ToAdd>, String> {
    use trellis_core::import::{self, Incoming, Source};
    use trellis_core::metadata::{self, Lookup};

    let path = Path::new(source);
    if !path.exists() {
        let lookup = Lookup::from_identifier(source);
        if lookup.is_empty() {
            return Err(format!(
                "“{source}” is not a file, a folder, a DOI, an arXiv id or an ISBN"
            ));
        }
        let record = metadata::resolve(&lookup)
            .ok_or_else(|| format!("no metadata found online for “{source}”"))?;
        let mut paper = Paper::new(record.title.clone());
        record.apply(&mut paper, true);
        return Ok(vec![ToAdd {
            incoming: Incoming {
                paper,
                tags: Vec::new(),
            },
            annotations: None,
        }]);
    }
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let sources = import::expand(std::slice::from_ref(&path));
    if sources.is_empty() {
        return Err(format!(
            "nothing to import in {}: give PDFs, folders of PDFs, .bib or .ris files",
            path.display()
        ));
    }
    let mut out = Vec::new();
    for s in sources {
        match &s {
            Source::Pdf(pdf) => {
                eprintln!("Reading {}", pdf.display());
                let mut paper = trellis_pdf::paper_for_import(pdf, online, || {});
                if let Some(same) = files::same_pdf(known, pdf) {
                    paper.pdf_path = Some(same.clone());
                }
                let annotations = trellis_pdf::annotations(pdf).unwrap_or_else(|e| {
                    eprintln!("  annotations not read: {e}");
                    Vec::new()
                });
                out.push(ToAdd {
                    incoming: Incoming {
                        paper,
                        tags: Vec::new(),
                    },
                    annotations: Some((annotations, trellis_pdf::mtime(pdf))),
                });
            }
            _ => {
                let items = import::read_reference_file(&s)
                    .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
                out.extend(items.into_iter().map(|incoming| ToAdd {
                    incoming,
                    annotations: None,
                }));
            }
        }
    }
    Ok(out)
}

/// `trellis import`: adds papers the way the app's Import does: the same
/// duplicate check, annotations, and copies of the PDFs in Trellis's folder.
fn import(args: &[String]) -> Result<(), String> {
    use trellis_core::store::{AddOutcome, Duplicate};

    let valued = ["--collection", "--tag"];
    let sources = positional(args, &valued);
    if sources.is_empty() {
        return Err(
            "import needs a SOURCE: a PDF, folder, .bib or .ris file, DOI, arXiv id or ISBN".into(),
        );
    }
    let mut store = writer()?;
    let collections = match value(args, "--collection") {
        Some(path) => vec![ops::ensure_collection(&mut store, &path)?],
        None => Vec::new(),
    };
    let tags = values(args, "--tag")
        .iter()
        .map(|t| store.ensure_tag(t.trim()).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let policy = if flag(args, "--replace") {
        Duplicate::Replace
    } else {
        Duplicate::Skip
    };
    let (online, json) = (!flag(args, "--offline"), flag(args, "--json"));

    let (mut added, mut replaced, mut skipped, mut failed) = (0, 0, 0, 0);
    for source in &sources {
        let papers = store.lib.papers.iter();
        let known: Vec<PathBuf> = papers.filter_map(|p| p.pdf_path.clone()).collect();
        let items = match read_source(source, online, &known) {
            Ok(items) => items,
            Err(e) => {
                eprintln!("error: {e}");
                failed += 1;
                continue;
            }
        };
        for item in items {
            let outcome = store
                .add(item.incoming, &collections, &tags, policy)
                .map_err(|e| e.to_string())?;
            let id = outcome.id();
            if let Some((anns, mtime)) = &item.annotations
                && !matches!(outcome, AddOutcome::Skipped(_))
            {
                store
                    .set_annotations(id, anns, *mtime)
                    .map_err(|e| e.to_string())?;
            }
            if !matches!(outcome, AddOutcome::Skipped(_)) {
                store_pdf(&mut store, id)?;
            }
            let status = match outcome {
                AddOutcome::Added(_) => {
                    added += 1;
                    "added"
                }
                AddOutcome::Replaced(_) => {
                    replaced += 1;
                    "replaced"
                }
                AddOutcome::Skipped(_) => {
                    skipped += 1;
                    "skipped"
                }
            };
            let Some(p) = store.lib.paper(id) else {
                continue;
            };
            if json {
                let mut v = json_of(p, &store.lib);
                v["status"] = status.into();
                println!("{v}");
            } else {
                println!("{status}\t{}\t{}", p.citekey, p.title);
            }
        }
    }
    let mut summary = format!("{added} added");
    if replaced > 0 {
        summary += &format!(", {replaced} replaced");
    }
    if skipped > 0 {
        summary += &format!(", {skipped} already in the library");
    }
    if failed > 0 {
        summary += &format!(", {failed} failed");
    }
    eprintln!("{summary}");
    if failed > 0 {
        return Err(format!("{failed} source(s) could not be imported"));
    }
    Ok(())
}

/// Copies a newly imported paper's PDF into Trellis's folder.
fn store_pdf(
    store: &mut trellis_core::store::Store,
    id: trellis_core::model::PaperId,
) -> Result<(), String> {
    let (lib, dir, settings) = (&store.lib, &store.dir, &store.settings);
    if !files::outside(lib, dir).any(|p| p.id == id) {
        return Ok(());
    }
    for f in files::store_outside(store.db(), lib, dir, settings, &[id], |_| {}) {
        eprintln!(
            "  the PDF was not copied into Trellis's folder: {}: {}",
            f.path.display(),
            f.why
        );
    }
    store.reload().map_err(|e| e.to_string())
}

fn seed_demo(dir: &Path) -> Result<(), String> {
    use trellis_core::import::Incoming;
    use trellis_core::model::{Author, PaperType};
    use trellis_core::store::{Duplicate, Store};

    let mut store = Store::open(dir).map_err(|e| e.to_string())?;
    if !store.lib.papers.is_empty() {
        return Err("the library is not empty; seed-demo only fills an empty one".into());
    }
    let math = store
        .create_collection("Mathematics", None)
        .map_err(|e| e.to_string())?;
    let physics = store
        .create_collection("Physics", None)
        .map_err(|e| e.to_string())?;
    let cs = store
        .create_collection("Computer Science", None)
        .map_err(|e| e.to_string())?;
    let ml = store
        .create_collection("Machine Learning", Some(cs))
        .map_err(|e| e.to_string())?;
    let finance = store
        .create_collection("Finance", None)
        .map_err(|e| e.to_string())?;
    let others = store
        .create_collection("Others", None)
        .map_err(|e| e.to_string())?;
    let p1 = store
        .create_tag("Project1", Some("#FF3B30".into()))
        .map_err(|e| e.to_string())?;
    let p2 = store
        .create_tag("Project2", Some("#34C759".into()))
        .map_err(|e| e.to_string())?;
    let p3 = store
        .create_tag("Project3", Some("#007AFF".into()))
        .map_err(|e| e.to_string())?;

    type Row = (
        &'static str,
        &'static [(&'static str, &'static str)],
        i32,
        &'static str,
        &'static str,
        u8,
    );
    let rows: &[(
        Row,
        Option<trellis_core::model::CollectionId>,
        &[trellis_core::model::TagId],
    )] = &[
        (
            (
                "A Mathematical Theory of Communication",
                &[("Shannon", "C. E.")],
                1948,
                "Bell System Technical Journal",
                "10.1002/j.1538-7305.1948.tb01338.x",
                5,
            ),
            Some(cs),
            &[p1],
        ),
        (
            (
                "A method for obtaining digital signatures and public-key cryptosystems",
                &[("Rivest", "R. L."), ("Shamir", "A."), ("Adleman", "L.")],
                1978,
                "Communications of the ACM",
                "10.1145/359340.359342",
                5,
            ),
            Some(cs),
            &[p1],
        ),
        (
            (
                "A note on two problems in connexion with graphs",
                &[("Dijkstra", "E. W.")],
                1959,
                "Numerische Mathematik",
                "10.1007/BF01386390",
                5,
            ),
            Some(math),
            &[],
        ),
        (
            (
                "A relational model of data for large shared data banks",
                &[("Codd", "E. F.")],
                1970,
                "Communications of the ACM",
                "10.1145/362384.362685",
                5,
            ),
            Some(cs),
            &[p2],
        ),
        (
            (
                "Attention Is All You Need",
                &[
                    ("Vaswani", "Ashish"),
                    ("Shazeer", "Noam"),
                    ("Parmar", "Niki"),
                    ("Uszkoreit", "Jakob"),
                    ("Jones", "Llion"),
                    ("Gomez", "Aidan N."),
                    ("Kaiser", "Lukasz"),
                    ("Polosukhin", "Illia"),
                ],
                2017,
                "arXiv",
                "10.48550/arXiv.1706.03762",
                5,
            ),
            Some(ml),
            &[p1, p3],
        ),
        (
            (
                "Broken Symmetries and the Masses of Gauge Bosons",
                &[("Higgs", "Peter W.")],
                1964,
                "Physical Review Letters",
                "10.1103/PhysRevLett.13.508",
                0,
            ),
            Some(physics),
            &[],
        ),
        (
            (
                "Capital Asset Prices: A Theory of Market Equilibrium under Conditions of Risk",
                &[("Sharpe", "William F.")],
                1964,
                "The Journal of Finance",
                "10.1111/j.1540-6261.1964.tb02865.x",
                0,
            ),
            Some(finance),
            &[p2],
        ),
        (
            (
                "Diffusion maps",
                &[("Coifman", "Ronald R."), ("Lafon", "Stéphane")],
                2006,
                "Applied and Computational Harmonic Analysis",
                "10.1016/j.acha.2006.04.006",
                0,
            ),
            Some(math),
            &[],
        ),
        (
            (
                "Efficient Capital Markets: A Review of Theory and Empirical Work",
                &[("Fama", "Eugene F.")],
                1970,
                "The Journal of Finance",
                "10.2307/2325486",
                5,
            ),
            Some(finance),
            &[p2],
        ),
        (
            (
                "Modular Elliptic Curves and Fermat's Last Theorem",
                &[("Wiles", "Andrew")],
                1995,
                "The Annals of Mathematics",
                "10.2307/2118559",
                0,
            ),
            Some(math),
            &[],
        ),
        (
            (
                "Non-Cooperative Games",
                &[("Nash", "John")],
                1951,
                "The Annals of Mathematics",
                "10.2307/1969529",
                0,
            ),
            Some(math),
            &[p3],
        ),
        (
            (
                "On Computable Numbers, with an Application to the Entscheidungsproblem",
                &[("Turing", "A. M.")],
                1937,
                "Proceedings of the London Mathematical Society",
                "10.1112/plms/s2-42.1.230",
                0,
            ),
            Some(cs),
            &[],
        ),
        (
            (
                "Portfolio Selection",
                &[("Markowitz", "Harry")],
                1952,
                "The Journal of Finance",
                "10.2307/2975974",
                0,
            ),
            Some(finance),
            &[],
        ),
        (
            (
                "Prospect Theory: An Analysis of Decision under Risk",
                &[("Kahneman", "Daniel"), ("Tversky", "Amos")],
                1979,
                "Econometrica",
                "10.2307/1914185",
                0,
            ),
            Some(finance),
            &[],
        ),
        (
            (
                "The anatomy of a large-scale hypertextual Web search engine",
                &[("Brin", "Sergey"), ("Page", "Lawrence")],
                1998,
                "Computer Networks and ISDN Systems",
                "10.1016/S0169-7552(98)00110-X",
                0,
            ),
            Some(cs),
            &[],
        ),
        (
            (
                "The Pricing of Options and Corporate Liabilities",
                &[("Black", "Fischer"), ("Scholes", "Myron")],
                1973,
                "Journal of Political Economy",
                "10.1086/260062",
                0,
            ),
            Some(finance),
            &[],
        ),
        (
            (
                "The quantum theory of the electron",
                &[("Dirac", "Paul Adrien Maurice")],
                1928,
                "Proceedings of the Royal Society of London A",
                "10.1098/rspa.1928.0023",
                0,
            ),
            Some(physics),
            &[],
        ),
        (
            (
                "Theory of Superconductivity",
                &[
                    ("Bardeen", "J."),
                    ("Cooper", "L. N."),
                    ("Schrieffer", "J. R."),
                ],
                1957,
                "Physical Review",
                "10.1103/PhysRev.108.1175",
                0,
            ),
            Some(physics),
            &[],
        ),
        (
            (
                "Über formal unentscheidbare Sätze der Principia Mathematica und verwandter Systeme I",
                &[("Gödel", "Kurt")],
                1931,
                "Monatshefte für Mathematik und Physik",
                "10.1007/BF01700692",
                0,
            ),
            Some(math),
            &[],
        ),
        (
            (
                "Non-Euclidean notes on everything",
                &[("Example", "Ada")],
                2024,
                "",
                "",
                0,
            ),
            None,
            &[],
        ),
    ];
    let pdf_dir = files::pdf_dir(dir).join("1978");
    std::fs::create_dir_all(&pdf_dir).map_err(|e| e.to_string())?;
    let demo_pdf = pdf_dir.join("rivest-1978.pdf");
    trellis_pdf::write_test_pdf(&demo_pdf)?;
    let mut abstract_for = std::collections::HashMap::new();
    abstract_for.insert("Attention Is All You Need", "The dominant sequence transduction models are based on complex recurrent or convolutional neural networks in an encoder-decoder configuration. The best performing models also connect the encoder and decoder through an attention mechanism. We propose a new simple network architecture, the Transformer, based solely on attention mechanisms, dispensing with recurrence and convolutions entirely.");
    for ((title, authors, year, journal, doi, rating), coll, tags) in rows {
        let mut p = Paper::new(*title);
        p.authors = authors.iter().map(|(f, g)| Author::new(*f, *g)).collect();
        p.year = Some(*year);
        p.journal = journal.to_string();
        p.doi = doi.to_string();
        p.rating = *rating;
        if journal.is_empty() {
            p.paper_type = PaperType::Manuscript;
        }
        if *journal == "arXiv" {
            p.arxiv_id = "1706.03762".into();
            p.paper_type = PaperType::Preprint;
        }
        if let Some(a) = abstract_for.get(title) {
            p.abstract_text = a.to_string();
        }
        if title.starts_with("A method for obtaining") {
            p.pdf_path = Some(demo_pdf.clone());
        }
        let colls: Vec<_> = coll.iter().copied().collect();
        let out = store
            .add(
                Incoming {
                    paper: p,
                    tags: Vec::new(),
                },
                &colls,
                tags,
                Duplicate::Skip,
            )
            .map_err(|e| e.to_string())?;
        if title.starts_with("A method for obtaining") {
            let anns = trellis_pdf::annotations(&demo_pdf)?;
            store
                .set_annotations(out.id(), &anns, trellis_pdf::mtime(&demo_pdf))
                .map_err(|e| e.to_string())?;
        }
    }
    let _ = others;
    println!(
        "Seeded {} papers into {}",
        store.lib.papers.len(),
        dir.display()
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("trellis: {e}");
            ExitCode::FAILURE
        }
    }
}
