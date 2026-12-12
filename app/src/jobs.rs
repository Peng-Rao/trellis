//! Work that leaves the main thread: reading PDFs, asking metadata services,
//! and the import pipeline that puts the results into the library.
//!
//! Blocking calls run on the `blocking` crate's pool and are awaited from GPUI
//! tasks; nothing here puts a tokio future on GPUI's executor.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures::future::join_all;
use gpui::{AsyncWindowContext, Context, WeakEntity, Window};
use trellis_core::import::{self, Incoming, Source};
use trellis_core::metadata;
use trellis_core::model::{Annotation, CollectionId, PaperId, TagId};
use trellis_core::store::{AddOutcome, Duplicate};

use crate::pdf_progress::{PdfReporter, PdfStage};
use crate::util::{notify, notify_error};
use crate::workspace::{Progress, Workspace};

/// PDFs read and looked up at once. Each lookup already queries several
/// services in parallel, so a few at a time keeps within their rate limits.
const PDF_CONCURRENCY: usize = 4;

/// A paper waiting to be added, with the annotations read from its PDF.
type Pending = (Incoming, Option<(Vec<Annotation>, Option<i64>)>);

struct Processed {
    incoming: Incoming,
    annotations: Vec<Annotation>,
    mtime: Option<i64>,
}

fn process_pdf(path: PathBuf, progress: PdfReporter) -> Processed {
    let probe = trellis_pdf::probe(&path, 2).unwrap_or_default();
    let mut paper = import::baseline_paper(&path, &probe);
    let mut lookup = import::lookup_from_probe(&probe);
    if lookup.isbn.is_none()
        && let Some(isbn) = book_isbn(&path)
    {
        paper.isbn = isbn.clone();
        lookup.isbn = Some(isbn);
    }
    if !lookup.is_empty() {
        let _ = progress.unbounded_send(PdfStage::Metadata);
        if let Some(record) = metadata::resolve(&lookup) {
            record.apply(&mut paper, true);
        }
    }
    paper.pdf_path = Some(path.clone());
    let annotations = read_annotations(&path, &progress).unwrap_or_default();
    Processed {
        incoming: Incoming {
            paper,
            tags: Vec::new(),
        },
        annotations,
        mtime: trellis_pdf::mtime(&path),
    }
}

/// Below this many pages a PDF is taken for an article, not a book.
const BOOK_PAGES: usize = 40;
/// A book's ISBN is on its copyright page, a few pages after the cover.
const ISBN_PAGES: usize = 12;

/// The ISBN on a book's front pages, past the two the probe read.
fn book_isbn(path: &Path) -> Option<String> {
    let pages = trellis_pdf::text(path, 0, 0).ok()?.page_count;
    if pages < BOOK_PAGES {
        return None;
    }
    let front = trellis_pdf::text(path, 2, ISBN_PAGES - 2).ok()?;
    front
        .pages
        .iter()
        .find_map(|p| trellis_core::identifiers::find_isbn(&p.text))
}

fn read_annotations(path: &Path, progress: &PdfReporter) -> Result<Vec<Annotation>, String> {
    let _ = progress.unbounded_send(PdfStage::Opening);
    let mut last_update = Instant::now();
    trellis_pdf::annotations_with_progress(path, |done, total| {
        if done == 0 || done == total || last_update.elapsed() >= Duration::from_millis(60) {
            let _ = progress.unbounded_send(PdfStage::Pages { done, total });
            last_update = Instant::now();
        }
    })
}

fn extract(
    path: PathBuf,
    progress: &PdfReporter,
) -> Result<(Vec<Annotation>, Option<i64>), String> {
    let anns = read_annotations(&path, progress)?;
    Ok((anns, trellis_pdf::mtime(&path)))
}

impl Workspace {
    pub fn import_files_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some(t!("Import").into()),
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            this.update_in(cx, |ws, window, cx| ws.import_paths(paths, window, cx))
                .ok();
        });
        self.tasks.push(task);
    }

    pub fn import_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (colls, tags) = self.inherited();
        self.import_paths_into(paths, colls, tags, window, cx);
    }

    pub fn import_paths_into(
        &mut self,
        paths: Vec<PathBuf>,
        colls: Vec<CollectionId>,
        tags: Vec<TagId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sources = import::expand(&paths);
        if sources.is_empty() {
            notify_error(
                window,
                cx,
                t!("Nothing to import: choose PDFs, folders of PDFs, .bib or .ris files."),
            );
            return;
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            run_import(this, sources, colls, tags, cx).await;
        });
        self.tasks.push(task);
    }

    fn set_progress(&mut self, label: &str, done: usize, total: usize, cx: &mut Context<Self>) {
        self.progress = (done < total).then(|| Progress {
            label: label.to_string(),
            done,
            total,
        });
        cx.notify();
    }

    /// Re-reads metadata for papers, keeping their curated fields.
    pub fn refresh_metadata(
        &mut self,
        ids: Vec<PaperId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let papers: Vec<_> = {
            let lib = &self.library.read(cx).store.lib;
            ids.iter()
                .filter_map(|id| lib.paper(*id).cloned())
                .collect()
        };
        if papers.is_empty() {
            return;
        }
        let total = papers.len();
        self.set_progress(t!("Fetching metadata"), 0, total, cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            let mut done = 0;
            let mut failed = 0;
            for chunk in papers.chunks(PDF_CONCURRENCY) {
                let Ok(jobs) = this.update(cx, |ws, cx| {
                    chunk
                        .iter()
                        .cloned()
                        .map(|p| {
                            let pdf =
                                p.pdf_path
                                    .clone()
                                    .filter(|path| path.is_file())
                                    .map(|path| {
                                        let progress =
                                            ws.begin_pdf_read(&path, PdfStage::Metadata, cx);
                                        (path, progress)
                                    });
                            blocking::unblock(move || {
                                let record = metadata::resolve(&metadata::lookup_for(&p));
                                let anns =
                                    pdf.and_then(|(path, progress)| extract(path, &progress).ok());
                                (p, record, anns)
                            })
                        })
                        .collect::<Vec<_>>()
                }) else {
                    return;
                };
                let results = join_all(jobs).await;
                let ok = this.update(cx, |ws, cx| {
                    for (mut p, record, anns) in results {
                        done += 1;
                        match record {
                            Some(r) => {
                                let citekey = p.citekey.clone();
                                r.apply(&mut p, true);
                                p.citekey = citekey;
                                ws.library.update(cx, |l, cx| {
                                    l.mutate(cx, |s| s.update(&p));
                                });
                            }
                            None => failed += 1,
                        }
                        if let Some((anns, mtime)) = anns {
                            ws.library.update(cx, |l, cx| {
                                l.mutate(cx, |s| s.set_annotations(p.id, &anns, mtime));
                            });
                        }
                    }
                    ws.set_progress(t!("Fetching metadata"), done, total, cx);
                });
                if ok.is_err() {
                    return;
                }
            }
            this.update_in(cx, |ws, window, cx| {
                ws.progress = None;
                if failed == 0 {
                    notify(
                        window,
                        cx,
                        if total == 1 {
                            t!("Refreshed 1 paper").to_string()
                        } else {
                            tf!("Refreshed {n} papers", n = total)
                        },
                    );
                } else {
                    notify_error(
                        window,
                        cx,
                        tf!(
                            "No metadata found for {failed} of {total} papers.",
                            failed = failed,
                            total = total
                        ),
                    );
                }
                cx.notify();
            })
            .ok();
        });
        self.tasks.push(task);
    }

    /// Re-reads a paper's annotations from its PDF.
    pub fn refresh_annotations(&mut self, id: PaperId, cx: &mut Context<Self>) {
        let Some(path) = self
            .library
            .read(cx)
            .store
            .lib
            .paper(id)
            .and_then(|p| p.pdf_path.clone())
            .filter(|p| p.is_file())
        else {
            return;
        };
        // Selecting or opening a paper re-reads it in the background; it is quick,
        // so it shows no progress row.
        let (progress, _) = futures::channel::mpsc::unbounded();
        let task = cx.spawn(async move |this, cx| {
            let result = blocking::unblock(move || extract(path, &progress)).await;
            this.update(cx, |ws, cx| match result {
                Ok((anns, mtime)) => {
                    ws.library.update(cx, |l, cx| {
                        l.mutate(cx, |s| s.set_annotations(id, &anns, mtime));
                    });
                }
                Err(e) => tracing::warn!("annotation extraction failed: {e}"),
            })
            .ok();
        });
        self.tasks.retain(|t| !t.is_ready());
        self.tasks.push(task);
    }

    /// Reads annotations again only when the PDF changed since the last read.
    pub fn refresh_annotations_if_stale(&mut self, id: PaperId, cx: &mut Context<Self>) {
        let stale = self
            .library
            .read(cx)
            .store
            .lib
            .paper(id)
            .and_then(|p| {
                p.pdf_path
                    .as_deref()
                    .map(|path| (trellis_pdf::mtime(path), p.pdf_mtime))
            })
            .is_some_and(|(disk, seen)| disk.is_some() && disk != seen);
        if stale {
            self.refresh_annotations(id, cx);
        }
    }

    /// Adds one incoming paper, asking about duplicates unless a choice was
    /// already made for the whole batch.
    pub(crate) fn add_incoming(
        &mut self,
        incoming: Incoming,
        colls: &[CollectionId],
        tags: &[TagId],
        policy: Duplicate,
        cx: &mut Context<Self>,
    ) -> Option<AddOutcome> {
        let colls = colls.to_vec();
        let tags = tags.to_vec();
        self.library.update(cx, |l, cx| {
            l.mutate(cx, |s| s.add(incoming, &colls, &tags, policy))
        })
    }

    /// After a PDF paper is added: organize or rename its file as configured.
    fn place_pdf(&mut self, id: PaperId, cx: &mut Context<Self>) {
        let (general, paper) = {
            let store = &self.library.read(cx).store;
            (store.settings.general.clone(), store.lib.paper(id).cloned())
        };
        let Some(mut p) = paper else { return };
        let moved = if general.organize_on_import && general.organize_dir.is_some() {
            let lib = &self.library.read(cx).store.lib;
            trellis_core::files::organize(&p, lib, &general)
        } else if general.rename_on_import {
            trellis_core::files::rename(&p, &general.rename_template)
        } else {
            return;
        };
        match moved {
            Ok(path) => {
                p.pdf_path = Some(path);
                self.library.update(cx, |l, cx| {
                    l.mutate(cx, |s| s.update(&p));
                });
            }
            Err(e) => tracing::warn!("could not place the imported PDF: {e}"),
        }
    }
}

/// Asks whether to skip or replace a duplicate. Returns the choice and
/// whether it applies to the rest of the batch.
async fn ask_duplicate(
    this: &WeakEntity<Workspace>,
    title: String,
    cx: &mut AsyncWindowContext,
) -> (Duplicate, bool) {
    let (tx, rx) = futures::channel::oneshot::channel();
    let shown = this.update_in(cx, move |_, window, cx| {
        crate::dialogs::duplicate_dialog(window, cx, title, tx);
    });
    if shown.is_err() {
        return (Duplicate::Skip, true);
    }
    rx.await.unwrap_or((Duplicate::Skip, false))
}

async fn run_import(
    this: WeakEntity<Workspace>,
    sources: Vec<Source>,
    colls: Vec<CollectionId>,
    tags: Vec<TagId>,
    cx: &mut AsyncWindowContext,
) {
    let mut remembered: Option<Duplicate> = None;
    let mut added = 0usize;
    let mut skipped = 0usize;
    let mut replaced = 0usize;
    let mut last_added: Option<PaperId> = None;

    // Reference files first: they parse quickly and may be large.
    let refs: Vec<Source> = sources
        .iter()
        .filter(|s| !matches!(s, Source::Pdf(_)))
        .cloned()
        .collect();
    let pdfs: Vec<PathBuf> = sources
        .iter()
        .filter_map(|s| match s {
            Source::Pdf(p) => Some(p.clone()),
            _ => None,
        })
        .collect();

    let mut incoming: Vec<Pending> = Vec::new();
    for source in refs {
        let parsed = blocking::unblock(move || import::read_reference_file(&source)).await;
        match parsed {
            Ok(items) => incoming.extend(items.into_iter().map(|i| (i, None))),
            Err(e) => {
                this.update_in(cx, |_, window, cx| {
                    notify_error(window, cx, tf!("Could not read file: {e}", e = e))
                })
                .ok();
            }
        }
    }

    let total = incoming.len() + pdfs.len();
    let mut done = 0usize;
    if this
        .update(cx, |ws, cx| ws.set_progress(t!("Importing"), 0, total, cx))
        .is_err()
    {
        return;
    }

    let mut pending_pdfs = pdfs.into_iter().peekable();
    let mut queue = incoming.into_iter();
    loop {
        // Drain parsed references, then read the next batch of PDFs.
        let batch: Vec<Pending> = {
            let refs: Vec<_> = queue.by_ref().collect();
            if !refs.is_empty() {
                refs
            } else if pending_pdfs.peek().is_some() {
                let Ok(jobs) = this.update(cx, |ws, cx| {
                    pending_pdfs
                        .by_ref()
                        .take(PDF_CONCURRENCY)
                        .map(|path| {
                            let progress = ws.begin_pdf_read(&path, PdfStage::Opening, cx);
                            blocking::unblock(move || process_pdf(path, progress))
                        })
                        .collect::<Vec<_>>()
                }) else {
                    return;
                };
                join_all(jobs)
                    .await
                    .into_iter()
                    .map(|p| (p.incoming, Some((p.annotations, p.mtime))))
                    .collect()
            } else {
                break;
            }
        };

        for (inc, anns) in batch {
            done += 1;
            let duplicate_title = this
                .update(cx, |ws, cx| {
                    let lib = &ws.library.read(cx).store.lib;
                    import::find_duplicate(lib, &inc.paper).map(|d| d.title.clone())
                })
                .ok()
                .flatten();
            let policy = match (duplicate_title, remembered) {
                (None, _) => Duplicate::Skip,
                (Some(_), Some(choice)) => choice,
                (Some(title), None) => {
                    let (choice, all) = ask_duplicate(&this, title, cx).await;
                    if all {
                        remembered = Some(choice);
                    }
                    choice
                }
            };
            let result = this.update(cx, |ws, cx| {
                let outcome = ws.add_incoming(inc, &colls, &tags, policy, cx);
                if let Some(outcome) = &outcome {
                    let id = outcome.id();
                    if let Some((anns, mtime)) = &anns
                        && !matches!(outcome, AddOutcome::Skipped(_))
                    {
                        ws.library.update(cx, |l, cx| {
                            l.mutate(cx, |s| s.set_annotations(id, anns, *mtime));
                        });
                        if matches!(outcome, AddOutcome::Added(_)) {
                            ws.place_pdf(id, cx);
                        }
                    }
                }
                ws.set_progress(t!("Importing"), done, total, cx);
                outcome
            });
            match result {
                Ok(Some(AddOutcome::Added(id))) => {
                    added += 1;
                    last_added = Some(id);
                }
                Ok(Some(AddOutcome::Replaced(id))) => {
                    replaced += 1;
                    last_added = Some(id);
                }
                Ok(Some(AddOutcome::Skipped(_))) => skipped += 1,
                Ok(None) => {}
                Err(_) => return,
            }
        }
    }

    this.update_in(cx, |ws, window, cx| {
        ws.progress = None;
        if let (Some(id), 1) = (last_added, added + replaced) {
            ws.select_paper(id, cx);
        }
        let mut parts = vec![if added == 1 {
            t!("Imported 1 paper").to_string()
        } else {
            tf!("Imported {n} papers", n = added)
        }];
        if replaced > 0 {
            parts.push(tf!("replaced {n}", n = replaced));
        }
        if skipped > 0 {
            parts.push(if skipped == 1 {
                t!("skipped 1 duplicate").to_string()
            } else {
                tf!("skipped {n} duplicates", n = skipped)
            });
        }
        notify(window, cx, parts.join(t!(", ")));
        cx.notify();
    })
    .ok();
}

/// Looks an identifier up and adds the paper it names.
pub fn add_identifier(
    text: String,
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let text = text.trim().to_string();
    let lookup = metadata::Lookup {
        doi: trellis_core::identifiers::find_doi(&text)
            .or_else(|| text.starts_with("10.").then(|| text.clone())),
        arxiv: trellis_core::identifiers::find_arxiv(&format!("arXiv:{text}"))
            .filter(|_| !text.starts_with("10.")),
        isbn: trellis_core::identifiers::valid_isbn(&text)
            .then(|| text.chars().filter(|c| c.is_ascii_alphanumeric()).collect()),
        title: None,
        author: None,
        text: None,
    };
    if lookup.is_empty() {
        notify_error(
            window,
            cx,
            t!("Enter a DOI (10.xxxx/…), an arXiv id or an ISBN."),
        );
        return;
    }
    let (colls, tags) = ws.inherited();
    ws.set_progress(t!("Fetching metadata"), 0, 1, cx);
    let task = cx.spawn_in(window, async move |this, cx| {
        let record = blocking::unblock(move || metadata::resolve(&lookup)).await;
        let Some(record) = record else {
            this.update_in(cx, |ws, window, cx| {
                ws.progress = None;
                notify_error(window, cx, t!("No metadata found for that identifier."));
                cx.notify();
            })
            .ok();
            return;
        };
        let mut paper = trellis_core::model::Paper::new(record.title.clone());
        record.apply(&mut paper, true);
        let inc = Incoming {
            paper,
            tags: Vec::new(),
        };
        let duplicate = this
            .update(cx, |ws, cx| {
                import::find_duplicate(&ws.library.read(cx).store.lib, &inc.paper)
                    .map(|d| d.title.clone())
            })
            .ok()
            .flatten();
        let policy = match duplicate {
            Some(title) => ask_duplicate(&this, title, cx).await.0,
            None => Duplicate::Skip,
        };
        this.update_in(cx, |ws, window, cx| {
            ws.progress = None;
            if let Some(outcome) = ws.add_incoming(inc, &colls, &tags, policy, cx) {
                ws.select_paper(outcome.id(), cx);
                let msg = match outcome {
                    AddOutcome::Added(_) => t!("Added"),
                    AddOutcome::Replaced(_) => t!("Replaced the existing paper"),
                    AddOutcome::Skipped(_) => t!("Already in your library"),
                };
                notify(window, cx, msg);
            }
            cx.notify();
        })
        .ok();
    });
    ws.tasks.push(task);
}
