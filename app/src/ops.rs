//! Everything that acts on papers, collections and tags. Each paper operation
//! takes explicit ids, so menus can act on a row that is not selected.

use std::path::{Path, PathBuf};

use rune::{FileDialogOptions, Tx};
use trellis_core::export;
use trellis_core::library::Filter;
use trellis_core::model::{CollectionId, PaperId, TagId};

use crate::state::Trellis;

impl Trellis {
    pub fn open_pdfs(&mut self, ids: &[PaperId], _: &mut Tx) {
        let reader = self.store.settings.general.pdf_reader.clone();
        let mut missing = 0;
        for p in self.papers(ids) {
            match p.pdf_path.as_ref().filter(|path| path.is_file()) {
                Some(path) => {
                    if let Some(app) = &reader {
                        if let Err(e) = open_with(app, path) {
                            self.error(tf!("Could not open the PDF: {e}", e = e));
                        }
                    } else {
                        self.open_reader(p.id);
                    }
                    self.refresh_annotations(p.id);
                }
                None => missing += 1,
            }
        }
        if missing > 0 {
            self.error(if missing == 1 && ids.len() == 1 {
                t!("This paper has no PDF, or its PDF has moved.").to_string()
            } else {
                tf!(
                    "{n} papers have no PDF, or their PDF has moved.",
                    n = missing
                )
            });
        }
    }

    pub fn reveal_pdfs(&mut self, ids: &[PaperId], tx: &mut Tx) {
        let paths: Vec<PathBuf> = self
            .papers(ids)
            .into_iter()
            .filter_map(|p| p.pdf_path.filter(|path| path.exists()))
            .collect();
        if paths.is_empty() {
            self.error(t!("No PDF to reveal."));
        }
        for path in paths {
            if let Err(e) = tx.reveal_path(&path) {
                self.error(e.to_string());
            }
        }
    }

    pub fn replace_pdf(&mut self, id: PaperId, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: t!("Choose PDF").into(),
            ..Default::default()
        }
        .filter("PDF", &["pdf"]);
        tx.open_files(options, move |s: &mut Trellis, result, _: &mut Tx| {
            let Ok(Some(paths)) = result else { return };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            s.mutate(|st| st.set_pdf(id, Some(path.clone())));
            s.refresh_annotations(id);
        });
    }

    pub fn set_rating(&mut self, ids: &[PaperId], rating: u8) {
        self.change(|s| s.set_rating(ids, rating));
    }

    pub fn set_collection(&mut self, ids: &[PaperId], c: CollectionId, on: bool) {
        self.change(|s| {
            if on {
                s.add_to_collection(ids, c)
            } else {
                s.remove_from_collection(ids, c)
            }
        });
    }

    /// Moves papers from collection `from` into `to`.
    pub fn move_papers(&mut self, ids: &[PaperId], from: CollectionId, to: CollectionId) {
        self.change(|s| {
            s.add_to_collection(ids, to)?;
            s.remove_from_collection(ids, from)
        });
    }

    pub fn set_tag(&mut self, ids: &[PaperId], t: TagId, on: bool) {
        self.change(|s| {
            if on {
                s.add_tag(ids, t)
            } else {
                s.remove_tag(ids, t)
            }
        });
    }

    pub fn confirm_delete(&mut self, ids: Vec<PaperId>) {
        if ids.is_empty() {
            return;
        }
        let papers = self.papers(&ids);
        let default_delete_pdf = self.store.settings.general.delete_pdf_with_paper;
        let any_pdf = papers.iter().any(|p| p.pdf_exists());
        let title = if ids.len() == 1 {
            let t = papers.first().map(|p| p.title.clone()).unwrap_or_default();
            tf!("Delete “{title}”?", title = t)
        } else {
            tf!("Delete {n} papers?", n = ids.len())
        };
        self.confirm(
            title,
            t!(
                "The papers are removed from your library. Linked PDFs stay on disk unless you choose otherwise."
            ),
            t!("Delete"),
            any_pdf.then(|| {
                (
                    t!("Also move the PDF files to the Trash").to_string(),
                    default_delete_pdf,
                )
            }),
            move |s, delete_pdfs, tx| s.delete_papers(ids.clone(), delete_pdfs, tx),
        );
    }

    fn delete_papers(&mut self, ids: Vec<PaperId>, delete_pdfs: bool, _: &mut Tx) {
        if delete_pdfs {
            // Trash rather than unlink, so a mistaken delete can be recovered.
            for p in self.papers(&ids) {
                if let Some(path) = p.pdf_path.filter(|p| p.exists())
                    && let Err(e) = trash(&path)
                {
                    self.error(tf!(
                        "Could not trash {file}: {e}",
                        file = path.display(),
                        e = e
                    ));
                }
            }
        }
        self.change(|s| s.delete(&ids, false));
        self.close_stale_readers();
    }

    pub fn copy_markdown(&mut self, ids: &[PaperId], tx: &mut Tx) {
        let store = &self.store;
        let mut parts = Vec::new();
        for p in self.papers(ids) {
            let anns = store.annotations(p.id);
            match export::render(
                &p,
                &store.lib,
                &anns,
                &store.settings,
                store.settings.citation.include_annotations,
                export::Images::Omit,
            ) {
                Ok(r) => parts.push(r.markdown),
                Err(e) => {
                    self.error(tf!("Template error: {e}", e = e));
                    return;
                }
            }
        }
        if parts.is_empty() {
            return;
        }
        tx.copy(parts.join("\n\n---\n\n"));
        self.notify(t!("Copied as Markdown"));
    }

    pub fn copy_bibtex(&mut self, ids: &[PaperId], tx: &mut Tx) {
        let papers = self.papers(ids);
        let refs: Vec<&_> = papers.iter().collect();
        tx.copy(export::bibtex(&refs, &self.store.lib, &self.store.settings));
        self.notify(t!("Copied BibTeX"));
    }

    pub fn copy_ris(&mut self, ids: &[PaperId], tx: &mut Tx) {
        let papers = self.papers(ids);
        let refs: Vec<&_> = papers.iter().collect();
        tx.copy(export::ris(&refs, &self.store.lib));
        self.notify(t!("Copied RIS"));
    }

    pub fn copy_citekeys(&mut self, ids: &[PaperId], tx: &mut Tx) {
        let keys: Vec<String> = self
            .papers(ids)
            .into_iter()
            .map(|p| p.citekey)
            .filter(|k| !k.is_empty())
            .collect();
        if keys.is_empty() {
            self.error(t!("No citekey to copy."));
            return;
        }
        tx.copy(keys.join(", "));
        self.notify(t!("Copied citekey"));
    }

    pub fn export_notes(&mut self, ids: Vec<PaperId>, tx: &mut Tx) {
        if ids.is_empty() {
            return;
        }
        let options = FileDialogOptions {
            title: t!("Export Here").into(),
            ..Default::default()
        }
        .allow_directories(true);
        tx.open_files(options, move |s: &mut Trellis, result, _: &mut Tx| {
            let Ok(Some(dirs)) = result else { return };
            let Some(dir) = dirs.into_iter().next() else {
                return;
            };
            let store = &s.store;
            let mut written = 0;
            let mut errors = Vec::new();
            for p in s.papers(&ids) {
                let anns = store.annotations(p.id);
                match export::export_note(&dir, &p, &store.lib, &anns, &store.settings) {
                    Ok(_) => written += 1,
                    Err(e) => errors.push(format!("{}: {e}", p.title)),
                }
            }
            s.report(if errors.is_empty() {
                Ok(if written == 1 {
                    t!("Exported 1 note").to_string()
                } else {
                    tf!("Exported {n} notes", n = written)
                })
            } else {
                Err(tf!(
                    "Exported {written}; {failed} failed: {errors}",
                    written = written,
                    failed = errors.len(),
                    errors = errors.join("; ")
                ))
            });
        });
    }

    fn export_text(
        &mut self,
        ids: Vec<PaperId>,
        default_name: &str,
        render: fn(&Trellis, &[PaperId]) -> String,
        tx: &mut Tx,
    ) {
        if ids.is_empty() {
            return;
        }
        let options = FileDialogOptions {
            file_name: Some(default_name.to_string()),
            directory: Some(dirs_home()),
            ..Default::default()
        };
        tx.save_file(options, move |s: &mut Trellis, result, _: &mut Tx| {
            let Ok(Some(path)) = result else { return };
            let text = render(s, &ids);
            let result = std::fs::write(&path, text)
                .map(|_| {
                    if ids.len() == 1 {
                        t!("Exported 1 paper").to_string()
                    } else {
                        tf!("Exported {n} papers", n = ids.len())
                    }
                })
                .map_err(|e| tf!("Export failed: {e}", e = e));
            s.report(result);
        });
    }

    pub fn export_bibtex(&mut self, ids: Vec<PaperId>, tx: &mut Tx) {
        self.export_text(
            ids,
            "library.bib",
            |s, ids| {
                let papers = s.papers(ids);
                let refs: Vec<&_> = papers.iter().collect();
                export::bibtex(&refs, &s.store.lib, &s.store.settings)
            },
            tx,
        );
    }

    pub fn export_ris(&mut self, ids: Vec<PaperId>, tx: &mut Tx) {
        self.export_text(
            ids,
            "library.ris",
            |s, ids| {
                let papers = s.papers(ids);
                let refs: Vec<&_> = papers.iter().collect();
                export::ris(&refs, &s.store.lib)
            },
            tx,
        );
    }

    pub fn rename_pdfs(&mut self, ids: &[PaperId]) {
        let template = self.store.settings.general.rename_template.clone();
        let mut updated = Vec::new();
        let mut errors = Vec::new();
        for mut p in self.papers(ids) {
            match trellis_core::files::rename(&p, &template) {
                Ok(path) => {
                    p.pdf_path = Some(path);
                    updated.push(p);
                }
                Err(e) => errors.push(format!("{}: {e}", p.title)),
            }
        }
        self.mutate(|s| s.update_many(&updated));
        if errors.is_empty() {
            self.notify(if updated.len() == 1 {
                t!("Renamed 1 PDF").to_string()
            } else {
                tf!("Renamed {n} PDFs", n = updated.len())
            });
        } else {
            self.error(errors.join("\n"));
        }
    }

    pub fn organize_pdfs(&mut self, ids: &[PaperId]) {
        let general = self.store.settings.general.clone();
        if general.organize_dir.is_none() {
            self.error(t!("Choose an organize folder in Settings → General first."));
            return;
        }
        let mut updated = Vec::new();
        let mut errors = Vec::new();
        for mut p in self.papers(ids) {
            match trellis_core::files::organize(&p, &self.store.lib, &general) {
                Ok(path) => {
                    p.pdf_path = Some(path);
                    updated.push(p);
                }
                Err(e) => errors.push(format!("{}: {e}", p.title)),
            }
        }
        self.mutate(|s| s.update_many(&updated));
        if errors.is_empty() {
            self.notify(if updated.len() == 1 {
                t!("Organized 1 PDF").to_string()
            } else {
                tf!("Organized {n} PDFs", n = updated.len())
            });
        } else {
            self.error(errors.join("\n"));
        }
    }

    // Collections and tags

    pub fn new_collection_for(&mut self, parent: Option<CollectionId>, papers: Vec<PaperId>) {
        self.prompt(
            t!("New Collection"),
            t!("Collection name"),
            "",
            t!("Create"),
            move |s, name, _| {
                let papers = papers.clone();
                s.change(|st| {
                    let id = st.create_collection(&name, parent)?;
                    if !papers.is_empty() {
                        st.add_to_collection(&papers, id)?;
                    }
                    Ok(id)
                });
                if let Some(parent) = parent {
                    s.collapsed.remove(&parent);
                }
            },
        );
    }

    pub fn rename_collection(&mut self, id: CollectionId) {
        let name = self
            .store
            .lib
            .collection(id)
            .map(|c| c.name.clone())
            .unwrap_or_default();
        self.prompt(
            t!("Rename Collection"),
            t!("Collection name"),
            &name,
            t!("Rename"),
            move |s, name, _| {
                s.change(|st| st.rename_collection(id, &name));
            },
        );
    }

    pub fn set_include_children(&mut self, id: CollectionId, include: bool) {
        self.change(|s| s.set_include_children(id, include));
    }

    pub fn move_collection(
        &mut self,
        id: CollectionId,
        parent: Option<CollectionId>,
        index: usize,
    ) {
        self.change(|s| s.move_collection(id, parent, index));
    }

    pub fn confirm_delete_collection(&mut self, id: CollectionId) {
        let name = self
            .store
            .lib
            .collection(id)
            .map(|c| c.name.clone())
            .unwrap_or_default();
        self.confirm(
            tf!("Delete the collection “{name}”?", name = name),
            t!("Its subcollections are deleted too. The papers stay in your library."),
            t!("Delete"),
            None,
            move |s, _, _| {
                if matches!(s.filter, Filter::Collection(c) if c == id) {
                    s.set_filter(Filter::All);
                }
                s.change(|st| st.delete_collection(id));
            },
        );
    }

    pub fn new_tag_for(&mut self, papers: Vec<PaperId>) {
        self.prompt(
            t!("New Tag"),
            t!("Tag name"),
            "",
            t!("Create"),
            move |s, name, _| {
                let papers = papers.clone();
                s.change(|st| {
                    let id = st.ensure_tag(&name)?;
                    if !papers.is_empty() {
                        st.add_tag(&papers, id)?;
                    }
                    Ok(id)
                });
            },
        );
    }

    pub fn rename_tag(&mut self, id: TagId) {
        let name = self
            .store
            .lib
            .tag(id)
            .map(|t| t.name.clone())
            .unwrap_or_default();
        self.prompt(
            t!("Rename Tag"),
            t!("Tag name"),
            &name,
            t!("Rename"),
            move |s, name, _| {
                s.change(|st| st.rename_tag(id, &name));
            },
        );
    }

    pub fn set_tag_color(&mut self, id: TagId, color: Option<String>) {
        self.change(|s| s.set_tag_color(id, color));
    }

    pub fn confirm_delete_tag(&mut self, id: TagId) {
        let name = self
            .store
            .lib
            .tag(id)
            .map(|t| t.name.clone())
            .unwrap_or_default();
        self.confirm(
            tf!("Delete the tag “{name}”?", name = name),
            t!("It is removed from every paper. The papers stay in your library."),
            t!("Delete"),
            None,
            move |s, _, _| {
                if matches!(s.filter, Filter::Tag(t) if t == id) {
                    s.set_filter(Filter::All);
                }
                s.change(|st| st.delete_tag(id));
            },
        );
    }
}

fn dirs_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Opens `path` with the reader the user chose: an app bundle on macOS, a
/// program elsewhere.
fn open_with(app: &Path, path: &Path) -> std::io::Result<()> {
    let mut cmd = if cfg!(target_os = "macos") {
        let mut cmd = std::process::Command::new("open");
        cmd.arg("-a").arg(app);
        cmd
    } else {
        std::process::Command::new(app)
    };
    cmd.arg(path).spawn().map(|_| ())
}

/// Moves a file to the Recycle Bin or the desktop's trash.
#[cfg(not(target_os = "macos"))]
fn trash(path: &Path) -> std::io::Result<()> {
    trash::delete(path).map_err(std::io::Error::other)
}

/// Moves a file to the Trash through Finder, so it can be put back.
#[cfg(target_os = "macos")]
fn trash(path: &Path) -> std::io::Result<()> {
    let script = format!(
        "tell application \"Finder\" to delete POSIX file \"{}\"",
        path.display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    );
    let status = std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .stdout(std::process::Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(t!(
            "Finder refused to move it to the Trash"
        )))
    }
}
