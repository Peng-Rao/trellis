//! The PDFs Trellis keeps: a copy of each paper's PDF in the library's own
//! `PDFs` folder, sorted into subfolders and named as the settings say.
//!
//! However a PDF comes in, its paper first refers to the file where it lies;
//! [`store_outside`] then copies it in and points the paper at the copy. That
//! is slow work for a background thread, and it can stop anywhere: a paper's
//! path changes only once its copy is complete, and a paper whose path is
//! still outside is simply copied next time. Files outside the folder are
//! only ever read.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::db::Database;
use crate::library::Library;
use crate::model::{Paper, PaperId};
use crate::settings::{OrganizeScheme, Settings};
use crate::store::Store;
use crate::text_clean::sanitize_filename;

/// The folder inside the library's that holds the PDFs.
const FOLDER: &str = "PDFs";
/// How the files still being copied are called; the time follows.
const PARTIAL: &str = ".copying-";

/// Where the library in `dir` keeps its PDFs.
pub fn pdf_dir(dir: &Path) -> PathBuf {
    std::path::absolute(dir)
        .unwrap_or_else(|_| dir.to_path_buf())
        .join(FOLDER)
}

/// Whether `path` is one of the library's own PDFs, which Trellis may rename
/// and delete. Any other file is the user's.
pub fn is_stored(dir: &Path, path: &Path) -> bool {
    path.starts_with(pdf_dir(dir))
}

/// The papers whose PDF is not in the library's folder. Looks at no file, so
/// the UI thread can ask.
pub fn outside<'a>(lib: &'a Library, dir: &Path) -> impl Iterator<Item = &'a Paper> {
    let root = pdf_dir(dir);
    lib.papers
        .iter()
        .filter(move |p| p.pdf_path.as_ref().is_some_and(|f| !f.starts_with(&root)))
}

/// The file name a rename template gives a paper, with `.pdf`.
pub fn rename_filename(template: &str, p: &Paper) -> String {
    let auth = p
        .authors
        .first()
        .map(|a| a.family.clone())
        .unwrap_or_else(|| "Unknown".into());
    let year = p.year.map(|y| y.to_string()).unwrap_or_default();
    let short_title: String = p
        .title
        .split_whitespace()
        .take(6)
        .collect::<Vec<_>>()
        .join(" ");
    let name = template
        .replace("{auth}", &auth)
        .replace("{Auth}", &auth)
        .replace("{year}", &year)
        .replace("{title}", &short_title)
        .replace("{fulltitle}", &p.title)
        .replace("{citekey}", &p.citekey)
        .replace("{journal}", &p.journal);
    let name = name.trim_matches(['_', '-', ' ']).replace("__", "_");
    format!("{}.pdf", sanitize_filename(&name, 150))
}

/// The subfolder a paper belongs in under the organize scheme.
pub fn subfolder(scheme: OrganizeScheme, p: &Paper, lib: &Library) -> PathBuf {
    match scheme {
        OrganizeScheme::Flat => PathBuf::new(),
        OrganizeScheme::Year => PathBuf::from(
            p.year
                .map(|y| y.to_string())
                .unwrap_or_else(|| "Unknown Year".into()),
        ),
        OrganizeScheme::Collection => match lib.collections_of(p.id).first() {
            Some(c) => lib
                .collection_path(c.id)
                .split('/')
                .map(|part| sanitize_filename(part, 80))
                .collect(),
            None => PathBuf::from("Unfiled"),
        },
        OrganizeScheme::AuthorInitial => {
            let initial = p
                .authors
                .first()
                .and_then(|a| {
                    deunicode::deunicode(&a.family)
                        .chars()
                        .find(|c| c.is_ascii_alphabetic())
                })
                .map(|c| c.to_ascii_uppercase().to_string())
                .unwrap_or_else(|| "#".into());
            PathBuf::from(initial)
        }
    }
}

/// Why a PDF was not copied into the library's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// There is no file where the paper says.
    Missing,
    DiskFull,
    Other(String),
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Why::Missing => f.write_str("the file is missing"),
            Why::DiskFull => f.write_str("the disk is full"),
            Why::Other(e) => f.write_str(e),
        }
    }
}

impl From<io::Error> for Why {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound => Why::Missing,
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Why::DiskFull,
            _ => Why::Other(e.to_string()),
        }
    }
}

impl From<crate::db::Error> for Why {
    fn from(e: crate::db::Error) -> Self {
        match &e {
            crate::db::Error::Sqlite(s)
                if s.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull) =>
            {
                Why::DiskFull
            }
            _ => Why::Other(e.to_string()),
        }
    }
}

/// A paper whose PDF stays where it was, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotStored {
    pub id: PaperId,
    pub title: String,
    pub path: PathBuf,
    pub why: Why,
}

/// A PDF that is now in the library's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub id: PaperId,
    pub from: PathBuf,
    pub to: PathBuf,
}

/// Copies the PDFs of `ids` that lie outside the library's folder into it and
/// points their papers at the copies. Returns those it could not copy, whose
/// papers are as they were. `progress` hears of each paper once it is done,
/// with its PDF's new place if it has one.
///
/// The app and the `trellis` tool may both be at it: each writes only files
/// of its own, and a paper takes the first copy made.
pub fn store_outside(
    db: &Database,
    lib: &Library,
    dir: &Path,
    settings: &Settings,
    ids: &[PaperId],
    mut progress: impl FnMut(Option<&Stored>),
) -> Vec<NotStored> {
    let root = pdf_dir(dir);
    remove_abandoned(&root);
    let mut failed = Vec::new();
    let mut full = false;
    for id in ids {
        // As the paper is now: this may run for a while.
        let paper = db.paper(*id).ok().flatten();
        let outside = paper.and_then(|p| Some((p.pdf_path.clone()?, p)));
        let mut stored = None;
        if let Some((path, p)) = outside.filter(|(path, _)| !path.starts_with(&root)) {
            let result = if full {
                // The rest would only fill what little is left.
                Err(Why::DiskFull)
            } else {
                store_one(db, lib, &root, settings, &p, &path)
            };
            match result {
                Ok(to) => {
                    stored = to.map(|to| Stored {
                        id: *id,
                        from: path,
                        to,
                    })
                }
                Err(why) => {
                    full |= why == Why::DiskFull;
                    failed.push(NotStored {
                        id: *id,
                        title: p.title,
                        path,
                        why,
                    });
                }
            }
        }
        progress(stored.as_ref());
    }
    failed
}

/// `None` when there is nothing to do yet, or any more.
fn store_one(
    db: &Database,
    lib: &Library,
    root: &Path,
    settings: &Settings,
    p: &Paper,
    src: &Path,
) -> Result<Option<PathBuf>, Why> {
    if let Some(here) = relocated(root, src)
        && claim(db, p.id, src, &here, false, false)? == Claim::Done
    {
        return Ok(Some(here));
    }
    // The copy sync keeps for the other computers, named after the paper.
    let synced = src.file_name() == Some(crate::sync::pdf_name(&p.id.to_string()).as_ref());
    match std::fs::metadata(src) {
        Ok(m) if m.is_file() => {}
        Ok(_) => return Err(Why::Other("it is not a file".into())),
        // iCloud Drive has yet to download it.
        Err(e) if e.kind() == io::ErrorKind::NotFound && synced && settings.sync.enabled => {
            return Ok(None);
        }
        Err(e) => return Err(e.into()),
    }
    let g = &settings.general;
    let name = match src.file_name() {
        Some(name) if !synced && !g.rename_on_import => name.to_string_lossy().into_owned(),
        _ => rename_filename(&g.rename_template, p),
    };
    let dest = root.join(subfolder(g.organize_scheme, p, lib)).join(name);
    for _ in 0..10 {
        let (path, made) = copy_in(src, root, &dest, |there| {
            db.pdf_in_use(there).is_ok_and(|used| !used)
        })?;
        match claim(db, p.id, src, &path, made, synced)? {
            Claim::Done => return Ok(Some(path)),
            Claim::Moot => return Ok(None),
            Claim::Taken => {}
        }
    }
    Err(Why::Other("its copies were taken by other papers".into()))
}

#[derive(Debug, PartialEq, Eq)]
enum Claim {
    /// The paper has the copy.
    Done,
    /// The paper is gone, or has another PDF by now.
    Moot,
    /// Another paper has the copy by now, or it is gone.
    Taken,
}

/// Points a paper at the copy `path` of its PDF `src`. A copy that was just
/// `made` and is of no use to anyone goes again. All at once: the `trellis`
/// tool may be copying too, and take a copy this one made for its own.
fn claim(
    db: &Database,
    id: PaperId,
    src: &Path,
    path: &Path,
    made: bool,
    synced: bool,
) -> crate::db::Result<Claim> {
    db.exclusively(|| {
        let free = !db.pdf_in_use(path)?;
        if free && path.is_file() && db.repoint_pdf(id, src, path)? {
            if synced {
                crate::sync::follow(db.connection(), &id.to_string(), path)?;
            }
            return Ok(Claim::Done);
        }
        if free && made {
            let _ = std::fs::remove_file(path);
        }
        let waiting = db
            .paper(id)?
            .is_some_and(|p| p.pdf_path.as_deref() == Some(src));
        Ok(if waiting { Claim::Taken } else { Claim::Moot })
    })
}

/// Where in `root` the file `path` names is, when the path only spells it
/// differently: through a link, or as it was on another computer, before the
/// library's folder was copied here.
fn relocated(root: &Path, path: &Path) -> Option<PathBuf> {
    if let (Ok(root_now), Ok(now)) = (root.canonicalize(), path.canonicalize()) {
        return Some(root.join(now.strip_prefix(root_now).ok()?));
    }
    let library = Path::new(root.parent()?.file_name()?).join(FOLDER);
    let old = path.ancestors().skip(1).find(|a| a.ends_with(&library))?;
    let here = root.join(path.strip_prefix(old).ok()?);
    here.is_file().then_some(here)
}

/// Copies `src` to `dest`, or to `name 2.pdf`… beside it: never over another
/// file. The copy is checked against `src` before it gets its name. A file
/// already there with the same content is taken instead when it is `free`,
/// as one left by a run that was cut short is. True when the file is new.
fn copy_in(
    src: &Path,
    root: &Path,
    dest: &Path,
    free: impl Fn(&Path) -> bool,
) -> io::Result<(PathBuf, bool)> {
    for n in 1.. {
        let there = numbered(dest, n);
        if !there.exists() {
            break;
        }
        // An empty one is a name just taken (see `settle`).
        let empty = std::fs::metadata(&there).is_ok_and(|m| m.len() == 0);
        if !empty && free(&there) && same_content(src, &there).unwrap_or(false) {
            return Ok((there, false));
        }
    }
    std::fs::create_dir_all(dest.parent().unwrap_or(root))?;
    let partial = Partial::new(root);
    complete_copy(src, &partial.0)?;
    Ok((settle(&partial.0, dest)?, true))
}

/// A file being written, removed unless it was given its name.
struct Partial(PathBuf);

impl Partial {
    fn new(root: &Path) -> Self {
        let now = chrono::Utc::now().timestamp();
        Self(root.join(format!("{PARTIAL}{now}-{}", uuid::Uuid::new_v4())))
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Removes what copies cut short left behind. Anything from the last day may
/// still be being written, by the `trellis` tool if not by the app.
fn remove_abandoned(root: &Path) {
    let day_ago = chrono::Utc::now().timestamp() - 24 * 60 * 60;
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let started = name
            .to_str()
            .and_then(|n| n.strip_prefix(PARTIAL))
            .and_then(|n| n.split('-').next()?.parse::<i64>().ok());
        if started.is_some_and(|t| t < day_ago) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Copies `src` to the new file `dest` with its modification time, checks
/// that the two are the same, and waits until the copy is on the disk.
pub(crate) fn complete_copy(src: &Path, dest: &Path) -> io::Result<()> {
    let meta = std::fs::metadata(src)?;
    if locked(&meta) {
        // Only the content: a copy with the lock could not be given its name.
        io::copy(&mut File::open(src)?, &mut File::create_new(dest)?)?;
    } else {
        // Takes no room on disks that can share it, such as APFS.
        std::fs::copy(src, dest)?;
        make_writable(dest, &meta)?;
    }
    let file = File::options().write(true).open(dest)?;
    // Annotations are read again when this changes, and sync compares it.
    // `fs::copy` keeps it on macOS and Windows, but not on Linux.
    file.set_modified(meta.modified()?)?;
    file.sync_all()?;
    if !same_content(src, dest)? {
        return Err(io::Error::other("the copy does not match the file"));
    }
    Ok(())
}

/// Whether the file was locked in Finder, which `fs::copy` copies along.
#[cfg(target_os = "macos")]
fn locked(meta: &std::fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    // UF_IMMUTABLE, UF_APPEND, SF_IMMUTABLE and SF_APPEND in <sys/stat.h>.
    meta.st_flags() & 0x0006_0006 != 0
}

#[cfg(not(target_os = "macos"))]
fn locked(_: &std::fs::Metadata) -> bool {
    false
}

/// Trellis's copy of a read-only file is its own to rename and replace.
fn make_writable(path: &Path, meta: &std::fs::Metadata) -> io::Result<()> {
    let mut permissions = meta.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(permissions.mode() | 0o600);
    }
    // The lint is about Unix, where this would let everyone write to it.
    #[cfg(not(unix))]
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(path, permissions)
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    const CHUNK: u64 = 1 << 20;
    let (a, b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (Vec::new(), Vec::new());
    loop {
        x.clear();
        y.clear();
        (&a).take(CHUNK).read_to_end(&mut x)?;
        (&b).take(CHUNK).read_to_end(&mut y)?;
        if x != y {
            return Ok(false);
        }
        if x.is_empty() {
            return Ok(true);
        }
    }
}

/// Gives the finished file `from` the name `dest`, or the first `name 2.pdf`…
/// that is free. Creating the name first makes sure it is, even with another
/// Trellis at work; the rename then replaces only that empty file.
fn settle(from: &Path, dest: &Path) -> io::Result<PathBuf> {
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    for n in 1.. {
        let to = numbered(dest, n);
        match File::create_new(&to).map(drop) {
            Ok(()) => {
                return match std::fs::rename(from, &to) {
                    Ok(()) => Ok(to),
                    Err(e) => {
                        let _ = std::fs::remove_file(&to);
                        Err(e)
                    }
                };
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    unreachable!("some number is free")
}

/// `name.pdf`, then `name 2.pdf`, `name 3.pdf`…, short enough for any disk.
fn numbered(path: &Path, n: usize) -> PathBuf {
    let part = |s: Option<&std::ffi::OsStr>| s.unwrap_or_default().to_string_lossy().into_owned();
    let (mut stem, ext) = (part(path.file_stem()), part(path.extension()));
    let mut end = stem.len().min(220);
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    stem.truncate(end);
    if n > 1 {
        stem += &format!(" {n}");
    }
    if !ext.is_empty() {
        stem += &format!(".{ext}");
    }
    path.with_file_name(stem)
}

/// The one of `stored` with the same content as `path`. An import asks, so
/// that a PDF already in the library is known by its content: where it was
/// copied from may hold another paper by now.
pub fn same_pdf<'a>(stored: &'a [PathBuf], path: &Path) -> Option<&'a PathBuf> {
    let len = std::fs::metadata(path).ok()?.len();
    stored.iter().find(|s| {
        std::fs::metadata(s).is_ok_and(|m| m.len() == len) && same_content(s, path).unwrap_or(false)
    })
}

/// Puts a newer version of a PDF in place of the library's copy `dest`, all
/// at once.
pub(crate) fn refresh_copy(src: &Path, dest: &Path) -> io::Result<()> {
    let root = dest.ancestors().find(|a| a.ends_with(FOLDER));
    let partial = Partial::new(root.or(dest.parent()).unwrap_or(Path::new(".")));
    complete_copy(src, &partial.0)?;
    std::fs::rename(&partial.0, dest)
}

impl Store {
    /// Names a paper's stored PDF from the template. Returns its new path.
    pub fn rename_pdf(&mut self, id: PaperId) -> Result<PathBuf, String> {
        let template = self.settings.general.rename_template.clone();
        self.move_pdf(id, |_, _, p, now| {
            now.with_file_name(rename_filename(&template, p))
        })
    }

    /// Moves a paper's stored PDF to the subfolder it belongs in, renamed if
    /// PDFs are on import. Returns its new path.
    pub fn organize_pdf(&mut self, id: PaperId) -> Result<PathBuf, String> {
        let g = self.settings.general.clone();
        self.move_pdf(id, |root, lib, p, now| {
            let dir = root.join(subfolder(g.organize_scheme, p, lib));
            if g.rename_on_import {
                dir.join(rename_filename(&g.rename_template, p))
            } else {
                dir.join(now.file_name().unwrap_or_default())
            }
        })
    }

    fn move_pdf(
        &mut self,
        id: PaperId,
        to: impl Fn(&Path, &Library, &Paper, &Path) -> PathBuf,
    ) -> Result<PathBuf, String> {
        let p = self.lib.paper(id).ok_or("the paper is gone")?;
        let now = p
            .pdf_path
            .clone()
            .filter(|path| path.is_file())
            .ok_or("its PDF is missing")?;
        if !is_stored(&self.dir, &now) {
            return Err("its PDF has not been copied into Trellis's folder".into());
        }
        let root = pdf_dir(&self.dir);
        let dest = to(&root, &self.lib, p, &now);
        // It may have that name already, with a number or in other letter case.
        let named = (1..)
            .map(|n| numbered(&dest, n))
            .find(|there| !there.exists() || same_file(there, &now))
            .unwrap_or_default();
        if named == now {
            return Ok(now);
        }
        let db = self.db();
        let mut moved = None;
        let recorded = db.exclusively(|| {
            let to = if named.exists() {
                std::fs::rename(&now, &named).map(|_| named)
            } else {
                settle(&now, &dest)
            }
            .map_err(|e| crate::db::Error::Invalid(e.to_string()))?;
            db.move_pdf(&now, moved.insert(to))
        });
        let moved = match (recorded, moved) {
            (Ok(()), Some(moved)) => moved,
            (result, moved) => {
                if let Some(moved) = moved {
                    let _ = std::fs::rename(moved, &now);
                }
                return Err(result.err().map(|e| e.to_string()).unwrap_or_default());
            }
        };
        if let Some(dir) = now.parent().filter(|d| *d != root) {
            // Goes only when this was the last file in it.
            let _ = std::fs::remove_dir(dir);
        }
        self.pdf_moved(id, &moved);
        Ok(moved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Author, Highlight, OutlineEntry, ReadingPosition};

    /// A library in `lib` and a folder `mine` with the user's own PDFs.
    struct Setup {
        dir: tempfile::TempDir,
        store: Store,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("lib")).unwrap();
        Setup { dir, store }
    }

    impl Setup {
        /// One of the user's files.
        fn file(&self, name: &str, content: &str) -> PathBuf {
            let path = self.dir.path().join("mine").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, content).unwrap();
            path
        }

        fn paper(&mut self, title: &str, year: i32, pdf: &Path) -> PaperId {
            let mut p = Paper::new(title);
            p.authors = vec![Author::new("Vaswani", "Ashish")];
            p.year = Some(year);
            p.pdf_path = Some(pdf.to_path_buf());
            self.store.db().insert_paper(&p).unwrap();
            self.store.reload().unwrap();
            p.id
        }

        fn run(&mut self, ids: &[PaperId]) -> Vec<NotStored> {
            let s = &mut self.store;
            let failed = store_outside(s.db(), &s.lib, &s.dir, &s.settings, ids, |_| {});
            s.reload().unwrap();
            failed
        }

        fn all(&self) -> Vec<PaperId> {
            outside(&self.store.lib, &self.store.dir)
                .map(|p| p.id)
                .collect()
        }

        fn pdf(&self, id: PaperId) -> PathBuf {
            self.store.lib.paper(id).unwrap().pdf_path.clone().unwrap()
        }

        fn stored(&self, name: &str) -> PathBuf {
            pdf_dir(&self.store.dir).join(name)
        }

        /// Every file in the library's `PDFs` folder.
        fn files(&self) -> Vec<String> {
            let root = pdf_dir(&self.store.dir);
            let mut out: Vec<String> = walkdir::WalkDir::new(&root)
                .into_iter()
                .flatten()
                .filter(|e| e.file_type().is_file())
                .map(|e| e.path().strip_prefix(&root).unwrap().display().to_string())
                .map(|name| name.replace('\\', "/"))
                .collect();
            out.sort();
            out
        }
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn copies_pdfs_in_and_leaves_the_originals() {
        let mut t = setup();
        let original = t.file("download.pdf", "attention");
        let id = t.paper("Attention", 2017, &original);
        // All a paper has stays with it, and nothing needs reading again.
        let s = &mut t.store;
        s.add_highlight(Highlight {
            id: 0,
            paper_id: id,
            page_index: 0,
            quote: "a line".into(),
            occurrence: 0,
            color: "#ffd400".into(),
            note: "why".into(),
            created: 1,
        })
        .unwrap();
        let outline = vec![OutlineEntry {
            title: "1 Introduction".into(),
            level: 0,
            page: 0,
        }];
        s.set_outline(id, &outline).unwrap();
        s.save_reading_position(id, ReadingPosition { page: 3, total: 9 })
            .unwrap();
        s.set_annotations(id, &[], Some(12)).unwrap();
        let before = s.lib.paper(id).unwrap().clone();

        let mut heard = Vec::new();
        let failed = store_outside(s.db(), &s.lib, &s.dir, &s.settings, &[id], |at| {
            heard.push(at.cloned())
        });
        s.reload().unwrap();
        assert_eq!(failed, []);
        let copy = t.stored("2017/download.pdf");
        let (from, to) = (original.clone(), copy.clone());
        assert_eq!(heard, [Some(Stored { id, from, to })]);
        let mut after = t.store.lib.paper(id).unwrap().clone();
        assert_eq!(after.pdf_path.replace(original.clone()), Some(copy.clone()));
        assert_eq!(after, before);
        assert_eq!(t.store.highlights(id).len(), 1);
        assert_eq!(t.store.outline(id), outline);
        assert_eq!(t.store.lib.reading_positions[&id].page, 3);
        assert_eq!(
            (read(&original), read(&copy)),
            ("attention".into(), "attention".into())
        );
        let mtime = |p: &Path| std::fs::metadata(p).unwrap().modified().unwrap();
        assert_eq!(mtime(&original), mtime(&copy));

        // Nothing is left to do, and doing it anyway changes nothing.
        assert!(t.all().is_empty());
        assert_eq!(t.run(&[id]), []);
        assert_eq!(t.files(), ["2017/download.pdf"]);
    }

    #[test]
    fn files_with_the_same_name_stay_apart() {
        let mut t = setup();
        // Not a paper's: left there by someone, and not to be touched.
        std::fs::create_dir_all(t.stored("2017")).unwrap();
        std::fs::write(t.stored("2017/main.pdf"), "somebody's").unwrap();
        let ids = ["a", "b", "c", "b"].map(|name| {
            // Two papers have the very same file, and each gets its own.
            let pdf = t.file(&format!("{name}/main.pdf"), name);
            t.paper(name, 2017, &pdf)
        });
        assert_eq!(t.run(&ids), []);
        assert_eq!(read(&t.stored("2017/main.pdf")), "somebody's");
        let mut names = ids.map(|id| t.pdf(id)).to_vec();
        assert_eq!(
            names.iter().map(|p| read(p)).collect::<Vec<_>>(),
            ["a", "b", "c", "b"]
        );
        names.sort();
        names.dedup();
        assert_eq!((names.len(), t.files().len()), (4, 5));
        assert!(names.contains(&t.stored("2017/main 5.pdf")));
    }

    #[test]
    fn what_cannot_be_copied_is_told_and_left() {
        let mut t = setup();
        let good = t.file("good.pdf", "good");
        let folder = t.dir.path().join("mine/folder.pdf");
        std::fs::create_dir_all(&folder).unwrap();
        let gone = t.dir.path().join("mine/gone.pdf");
        let secret = t.file("secret.pdf", "secret");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o0)).unwrap();
        }
        let readable = File::open(&secret).is_ok(); // Windows, or as root
        let ids = [&gone, &folder, &secret, &good].map(|pdf| t.paper("Paper", 2020, pdf));
        let failed = t.run(&ids);
        assert_eq!((failed[0].id, &failed[0].why), (ids[0], &Why::Missing));
        assert_eq!(
            (failed[0].title.as_str(), &failed[0].path),
            ("Paper", &gone)
        );
        assert_eq!(failed[1].id, ids[1]);
        assert_eq!(failed.len(), if readable { 2 } else { 3 });
        for f in &failed {
            assert_eq!(t.pdf(f.id), f.path, "as it was");
        }
        assert_eq!(read(&t.pdf(ids[3])), "good", "the others go on");
        assert_eq!(t.files().len(), 4 - failed.len(), "and leave no scraps");

        // Once the file is back, so is its turn.
        t.file("gone.pdf", "found");
        assert!(t.run(&t.all()).iter().all(|f| f.id != ids[0]));
        assert_eq!(read(&t.pdf(ids[0])), "found");
    }

    #[test]
    fn a_full_disk_is_known_as_one() {
        assert_eq!(
            Why::from(io::Error::from(io::ErrorKind::StorageFull)),
            Why::DiskFull
        );
        assert_eq!(
            Why::from(io::Error::from(io::ErrorKind::NotFound)),
            Why::Missing
        );
    }

    #[test]
    fn a_run_cut_short_is_taken_up_again() {
        let mut t = setup();
        let ids = ["one", "two", "three"].map(|name| {
            let pdf = t.file(&format!("{name}.pdf"), name);
            t.paper(name, 2020, &pdf)
        });
        // The first was done; the second was copied but not recorded; the
        // third was being copied, a while ago, and another is being now.
        assert_eq!(t.run(&ids[..1]), []);
        std::fs::write(t.stored("2020/two.pdf"), "two").unwrap();
        std::fs::write(t.stored(".copying-1000000000-x"), "thr").unwrap();
        let now = format!(".copying-{}-y", chrono::Utc::now().timestamp());
        std::fs::write(t.stored(&now), "th").unwrap();

        assert_eq!(t.all().len(), 2);
        assert_eq!(t.run(&t.all()), []);
        assert_eq!(
            t.files(),
            [
                now.as_str(),
                "2020/one.pdf",
                "2020/three.pdf",
                "2020/two.pdf"
            ]
        );
        for (id, name) in ids.iter().zip(["one", "two", "three"]) {
            assert_eq!(read(&t.pdf(*id)), name);
        }
    }

    #[test]
    fn a_half_written_copy_is_not_taken_for_the_pdf() {
        let mut t = setup();
        let pdf = t.file("one.pdf", "the whole");
        let id = t.paper("One", 2020, &pdf);
        std::fs::create_dir_all(t.stored("2020")).unwrap();
        std::fs::write(t.stored("2020/one.pdf"), "the w").unwrap();
        assert_eq!(t.run(&[id]), []);
        assert_eq!(t.pdf(id), t.stored("2020/one 2.pdf"));
        assert_eq!(read(&t.pdf(id)), "the whole");
    }

    #[test]
    fn the_app_and_the_tool_can_copy_at_once() {
        let mut t = setup();
        let ids: Vec<PaperId> = (0..20)
            .map(|n| {
                let pdf = t.file(&format!("{n}/main.pdf"), &format!("paper {n}"));
                t.paper("Paper", 2020, &pdf)
            })
            .collect();
        let dir = t.store.dir.clone();
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    let s = Store::open(&dir).unwrap();
                    let failed = store_outside(s.db(), &s.lib, &dir, &s.settings, &ids, |_| {});
                    assert_eq!(failed, []);
                });
            }
        });
        t.store.reload().unwrap();
        for (n, id) in ids.iter().enumerate() {
            assert_eq!(read(&t.pdf(*id)), format!("paper {n}"));
        }
        assert_eq!(t.files().len(), 20, "{:?}", t.files());
    }

    #[test]
    fn a_pdf_replaced_meanwhile_stays() {
        let mut t = setup();
        let (old, new) = (t.file("old.pdf", "old"), t.file("new.pdf", "new"));
        let id = t.paper("Paper", 2020, &new);
        let s = &t.store;
        let p = s.lib.paper(id).unwrap();
        let root = pdf_dir(&s.dir);
        let done = store_one(s.db(), &s.lib, &root, &s.settings, p, &old);
        assert_eq!(done, Ok(None));
        t.store.reload().unwrap();
        assert_eq!(t.pdf(id), new);
        assert!(t.files().is_empty(), "the copy went again");
    }

    #[test]
    fn finds_the_pdfs_of_a_library_from_another_computer() {
        let mut t = setup();
        let there = Path::new("/Users/old/lib/PDFs/2017/a.pdf");
        let (a, b) = (t.paper("A", 2017, there), t.paper("B", 2017, there));
        // Only another folder of the same name.
        let c = t.paper("C", 2017, Path::new("/Users/old/Documents/PDFs/2017/a.pdf"));
        std::fs::create_dir_all(t.stored("2017")).unwrap();
        std::fs::write(t.stored("2017/a.pdf"), "a").unwrap();
        let failed = t.run(&[c, a, b]);
        assert_eq!(failed.iter().map(|f| f.id).collect::<Vec<_>>(), [c, b]);
        assert_eq!(t.pdf(a), t.stored("2017/a.pdf"));
        assert_eq!(t.files(), ["2017/a.pdf"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_locked_in_finder_is_copied_without_its_lock() {
        let mut t = setup();
        let pdf = t.file("locked.pdf", "locked");
        let chflags = |flag: &str| {
            let mut cmd = std::process::Command::new("chflags");
            assert!(cmd.arg(flag).arg(&pdf).status().unwrap().success());
        };
        let id = t.paper("Locked", 2020, &pdf);
        chflags("uchg");
        let failed = t.run(&[id]);
        chflags("nouchg");
        assert_eq!(failed, []);
        std::fs::write(t.pdf(id), "Trellis can change it").unwrap();
        assert_eq!(t.files(), ["2020/locked.pdf"]);
    }

    #[test]
    fn renames_and_organizes_only_its_own() {
        let mut t = setup();
        let pdf = t.file("download.pdf", "attention");
        let id = t.paper("Attention Is All You Need: A Long Title", 2017, &pdf);
        assert!(t.store.rename_pdf(id).is_err(), "the user's file");
        assert!(t.store.organize_pdf(id).is_err());
        assert!(pdf.exists());
        assert_eq!(t.run(&[id]), []);

        let named = t.stored("2017/Vaswani_2017_Attention Is All You Need- A.pdf");
        assert_eq!(t.store.rename_pdf(id).as_deref(), Ok(named.as_path()));
        assert_eq!(
            t.store.rename_pdf(id).as_deref(),
            Ok(named.as_path()),
            "again"
        );
        assert_eq!(t.pdf(id), named);
        t.store.settings.general.organize_scheme = OrganizeScheme::AuthorInitial;
        std::fs::create_dir_all(t.stored("V")).unwrap();
        let taken = t.stored("V").join(named.file_name().unwrap());
        std::fs::write(&taken, "another").unwrap();
        let moved = t.store.organize_pdf(id).unwrap();
        assert_ne!(moved, taken);
        assert_eq!(
            (read(&taken), read(&moved)),
            ("another".into(), "attention".into())
        );
        assert_eq!(t.store.organize_pdf(id), Ok(moved.clone()), "again");
        t.store.reload().unwrap();
        assert_eq!(t.pdf(id), moved);
        assert!(!t.stored("2017").exists(), "the empty folder went");
    }

    #[test]
    fn named_on_the_way_in_when_the_settings_say_so() {
        let mut t = setup();
        t.store.settings.general.rename_on_import = true;
        t.store.settings.general.organize_scheme = OrganizeScheme::Flat;
        let pdf = t.file("download.pdf", "attention");
        let id = t.paper("Attention", 2017, &pdf);
        assert_eq!(t.run(&[id]), []);
        assert_eq!(t.pdf(id), t.stored("Vaswani_2017_Attention.pdf"));
        assert!(pdf.exists());
    }

    #[test]
    fn knows_a_pdf_by_its_content() {
        let t = setup();
        let stored = [t.file("a.pdf", "one"), t.file("b.pdf", "two")];
        assert_eq!(same_pdf(&stored, &t.file("c.pdf", "two")), Some(&stored[1]));
        assert_eq!(same_pdf(&stored, &t.file("d.pdf", "six")), None);
    }

    #[test]
    fn long_names_leave_room_for_a_number() {
        let long = format!("{}.pdf", "文".repeat(200));
        let name = numbered(&Path::new("dir").join(long), 12);
        let name = name.file_name().unwrap().to_str().unwrap();
        assert!(name.len() < 255 && name.ends_with("文 12.pdf"), "{name}");
    }
}
