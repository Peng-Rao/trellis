//! Keeps a copy of every PDF in Trellis's own folder. Whatever gives a paper
//! a PDF that lies elsewhere (an import, Zotero, another computer through
//! sync, a library from before Trellis kept copies), the file is copied in the
//! background, and the paper then has the copy. See `trellis_core::files`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rune::{El, Tx, col, text};
use trellis_core::db::Database;
use trellis_core::files::{self, NotStored, Why};
use trellis_core::model::PaperId;
use trellis_core::settings::database_path;

use crate::state::{Modal, Progress, Trellis};
use crate::theme::Look;

/// How long a run goes on before it shows, in seconds: most take an instant.
const SHOW_AFTER: f64 = 0.5;

#[derive(Default)]
pub struct PdfCopies {
    running: Option<Run>,
    /// The PDFs a run has been at, where they were then. What is still there
    /// is left alone: what failed until the next launch or until the user
    /// asks, what iCloud Drive has yet to download until the next sync.
    tried: HashSet<(PaperId, PathBuf)>,
    /// The PDFs that could not be copied.
    pub failed: Vec<NotStored>,
    /// The run goes through the whole library, and says how it went.
    whole: bool,
}

struct Run {
    done: usize,
    total: usize,
    copied: usize,
    since: f64,
}

/// Why a PDF could not be copied, for the user.
fn why(w: &Why) -> String {
    match w {
        Why::Missing => t!("the file is missing").into(),
        Why::DiskFull => t!("the disk is full").into(),
        Why::Other(e) => e.clone(),
    }
}

impl Trellis {
    /// Copies every PDF that is still elsewhere, at launch and when another
    /// library took this one's place.
    pub fn copy_all_pdfs(&mut self) {
        self.copies.failed.clear();
        self.copies.tried.clear();
        self.copies.whole = true;
        self.copy_pdfs();
        if self.copies.running.is_none() {
            self.copies.whole = false;
        }
    }

    /// Tries those again that could not be copied.
    pub fn retry_pdfs(&mut self) {
        self.copies.failed.clear();
        self.copies.tried.clear();
        self.store.settings.interface.told_not_stored.clear();
        self.copy_pdfs();
    }

    /// After a sync: a PDF iCloud Drive had yet to download may be there now.
    pub fn copy_synced_pdfs(&mut self) {
        let PdfCopies { tried, failed, .. } = &mut self.copies;
        tried.retain(|(id, _)| failed.iter().any(|f| f.id == *id));
        self.copy_pdfs();
    }

    /// Whether PDFs are being copied now.
    pub fn copying_pdfs(&self) -> bool {
        self.copies.running.is_some()
    }

    /// Copies the PDFs that are elsewhere, if there are any it has not tried.
    /// Called after every change to the library.
    pub fn copy_pdfs(&mut self) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        if self.copies.running.is_some() {
            return; // and again after this run
        }
        let tried = &mut self.copies.tried;
        let ids: Vec<PaperId> = files::outside(&self.store.lib, &self.store.dir)
            .filter_map(|p| Some((p.id, p.pdf_path.clone()?)))
            .filter(|pdf| tried.insert(pdf.clone()))
            .map(|(id, _)| id)
            .collect();
        if ids.is_empty() {
            return;
        }
        self.copies.running = Some(Run {
            done: 0,
            total: ids.len(),
            copied: 0,
            since: self.now,
        });
        let (dir, settings) = (self.store.dir.clone(), self.store.settings.clone());
        self.spawn(
            "copy PDFs",
            move || {
                // Its own connection, as for sync: the app's keeps working.
                let open = Database::open(&database_path(&dir))
                    .and_then(|db| Ok((trellis_core::library::Library::load(&db)?, db)));
                let (lib, db) = open.map_err(|e| (e.to_string(), ids.clone()))?;
                Ok(files::store_outside(
                    &db,
                    &lib,
                    &dir,
                    &settings,
                    &ids,
                    |copied| {
                        let copied = copied.cloned();
                        handle.update(move |s: &mut Trellis, _: &mut Tx| {
                            if let Some(run) = &mut s.copies.running {
                                run.done += 1;
                                run.copied += usize::from(copied.is_some());
                            }
                            if let Some(c) = copied {
                                s.pdf_moved(c.id, &c.from, &c.to);
                            }
                        });
                    },
                ))
            },
            |s, result, _| s.pdfs_copied(result),
        );
    }

    fn pdfs_copied(&mut self, result: Result<Vec<NotStored>, (String, Vec<PaperId>)>) {
        let run = self.copies.running.take();
        let whole = std::mem::take(&mut self.copies.whole);
        let failed = result.unwrap_or_else(|(e, ids)| {
            self.papers(&ids)
                .into_iter()
                .filter_map(|p| {
                    Some(NotStored {
                        id: p.id,
                        path: p.pdf_path?,
                        title: p.title,
                        why: Why::Other(e.clone()),
                    })
                })
                .collect()
        });
        let copied = run.map_or(0, |r| r.copied);
        if whole && copied > 0 {
            self.notify(if copied == 1 {
                t!("Copied 1 PDF into Trellis’s folder. The original is where it was.").to_string()
            } else {
                tf!(
                    "Copied {n} PDFs into Trellis’s folder. The originals are where they were.",
                    n = copied
                )
            });
        }
        self.tell_not_copied(&failed, whole);
        self.copies.failed.extend(failed);
        if copied > 0 {
            self.mutate(|s| s.reload());
        }
        // What came in meanwhile.
        self.copy_pdfs();
    }

    /// Says which PDFs could not be copied, once for each.
    fn tell_not_copied(&mut self, failed: &[NotStored], whole: bool) {
        let told = &mut self.store.settings.interface.told_not_stored;
        let new: Vec<NotStored> = failed
            .iter()
            .filter(|f| !told.contains(&f.id))
            .cloned()
            .collect();
        let before = told.clone();
        if whole {
            // Those copied since are forgotten.
            told.clear();
        }
        told.extend(failed.iter().map(|f| f.id));
        told.sort_unstable();
        told.dedup();
        if *told != before {
            self.save_settings();
        }
        match new.as_slice() {
            [] => {}
            // Something the user did not just do: it stays until they saw it.
            _ if whole && self.modal.is_none() => self.modal = Some(Modal::NotCopied(new)),
            [one] => self.error(tf!(
                "The PDF of “{title}” could not be copied into Trellis’s folder: {why}",
                title = one.title,
                why = why(&one.why)
            )),
            many => self.error(tf!(
                "{n} PDFs could not be copied into Trellis’s folder. Settings → General lists them.",
                n = many.len()
            )),
        }
    }

    /// A paper's PDF is the same file in another place: what shows it stays
    /// as it is.
    pub fn pdf_moved(&mut self, id: PaperId, from: &Path, to: &Path) {
        self.store.pdf_moved(id, to);
        for tab in &mut self.tabs {
            if tab.id == id && tab.path == from {
                tab.path = to.to_path_buf();
            }
        }
        self.inspector.pdf_moved(from, to);
        self.assistant.pdf_moved(from, to);
    }

    /// How far the copying is, once it takes long enough to show.
    pub fn copy_progress(&self) -> Option<Progress> {
        let run = self.copies.running.as_ref()?;
        (self.now - run.since >= SHOW_AFTER).then(|| Progress {
            label: t!("Copying PDFs").to_string(),
            done: run.done,
            total: run.total,
        })
    }
}

/// `of` names a file and its modification time; the file moved.
pub fn follow(of: &mut (PathBuf, Option<i64>), from: &Path, to: &Path) {
    if of.0 == from {
        of.0 = to.to_path_buf();
    }
}

/// The papers whose PDF could not be copied, each with the reason.
pub fn not_copied_list(look: &Look, failed: &[NotStored], height: f32) -> El {
    let p = look.p;
    let mut list = col()
        .key("not-copied")
        .w_full()
        .max_h(height)
        .gap(8.0)
        .scroll(rune::ScrollSpec::default());
    for f in failed {
        list = list.child(
            col()
                .key(format!("not-copied-{}", f.id))
                .w_full()
                .gap(2.0)
                .child(
                    text(format!("{} — {}", f.title, why(&f.why)))
                        .font(look.ty(12.0, 400.0))
                        .color(p.text)
                        .wrap()
                        .w_full(),
                )
                .child(
                    text(f.path.display().to_string())
                        .font(look.ty(11.0, 400.0))
                        .color(p.text_tertiary)
                        .truncate_middle()
                        .w_full(),
                ),
        );
    }
    list
}
