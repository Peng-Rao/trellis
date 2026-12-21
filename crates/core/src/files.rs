//! Organizing and renaming linked PDFs on disk.

use std::io;
use std::path::{Path, PathBuf};

use crate::library::Library;
use crate::model::Paper;
use crate::settings::{General, OrganizeMode, OrganizeScheme};
use crate::text_clean::sanitize_filename;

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

/// `path`, or `name 2.pdf`… beside it when something else is already there.
pub fn unique_file(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    crate::export::unique_path(dir, stem, ext)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn place(src: &Path, dest: &Path, mode: OrganizeMode) -> io::Result<PathBuf> {
    if same_file(src, dest) {
        return Ok(dest.to_path_buf());
    }
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let dest = unique_file(dest);
    match mode {
        OrganizeMode::Copy => {
            std::fs::copy(src, &dest)?;
        }
        OrganizeMode::Move => {
            if std::fs::rename(src, &dest).is_err() {
                // Across volumes rename fails; copy then remove instead.
                std::fs::copy(src, &dest)?;
                std::fs::remove_file(src)?;
            }
        }
    }
    Ok(dest)
}

/// Copies or moves a paper's PDF into the organize folder. Returns the new
/// path, which the caller stores as the paper's link.
pub fn organize(p: &Paper, lib: &Library, g: &General) -> io::Result<PathBuf> {
    let src = p
        .pdf_path
        .as_deref()
        .filter(|s| s.is_file())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the linked PDF is missing"))?;
    let root = g
        .organize_dir
        .as_deref()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no organize folder is set"))?;
    let name = if g.rename_on_import {
        rename_filename(&g.rename_template, p)
    } else {
        src.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("paper.pdf")
            .to_string()
    };
    let dest = root.join(subfolder(g.organize_scheme, p, lib)).join(name);
    place(src, &dest, g.organize_mode)
}

/// Where a newly imported paper's PDF goes, as the settings say: into the
/// organize folder, renamed in place, or (`None`) left alone.
pub fn place_imported(p: &Paper, lib: &Library, g: &General) -> Option<io::Result<PathBuf>> {
    if g.organize_on_import && g.organize_dir.is_some() {
        Some(organize(p, lib, g))
    } else if g.rename_on_import {
        Some(rename(p, &g.rename_template))
    } else {
        None
    }
}

/// Renames a paper's PDF in place from the template.
pub fn rename(p: &Paper, template: &str) -> io::Result<PathBuf> {
    let src = p
        .pdf_path
        .as_deref()
        .filter(|s| s.is_file())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the linked PDF is missing"))?;
    let dest = src
        .parent()
        .unwrap_or(Path::new("."))
        .join(rename_filename(template, p));
    place(src, &dest, OrganizeMode::Move)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::model::Author;

    #[test]
    fn rename_and_organize_by_year() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("download.pdf");
        std::fs::write(&src, b"%PDF-1.4").unwrap();
        let mut p = Paper::new("Attention Is All You Need: A Long Title Here");
        p.authors = vec![Author::new("Vaswani", "Ashish")];
        p.year = Some(2017);
        p.pdf_path = Some(src.clone());
        assert_eq!(
            rename_filename("{auth}_{year}_{title}", &p),
            "Vaswani_2017_Attention Is All You Need- A.pdf"
        );

        let lib = Library::load(&Database::open_in_memory().unwrap()).unwrap();
        let g = General {
            organize_dir: Some(dir.path().join("papers")),
            organize_mode: OrganizeMode::Copy,
            organize_scheme: OrganizeScheme::Year,
            ..General::default()
        };
        let out = organize(&p, &lib, &g).unwrap();
        assert_eq!(out, dir.path().join("papers/2017/download.pdf"));
        assert!(src.exists());
        let again = organize(&p, &lib, &g).unwrap();
        assert_eq!(again, dir.path().join("papers/2017/download 2.pdf"));
        assert_eq!(
            subfolder(OrganizeScheme::AuthorInitial, &p, &lib),
            PathBuf::from("V")
        );
    }
}
