//! Work that leaves the UI thread: reading PDFs, asking metadata services,
//! and the import pipeline that puts the results into the library.
//!
//! Blocking calls run on Rune's task pool (`Trellis::spawn`); each hands its
//! result back to the UI thread, where it changes the state.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rune::{AppHandle, Tx};
use trellis_core::import::{self, Incoming, Source};
use trellis_core::metadata;
use trellis_core::model::{Annotation, CollectionId, PaperId, TagId};
use trellis_core::store::{AddOutcome, Duplicate};

use crate::state::{Modal, Progress, Trellis};

/// PDFs read and looked up at once. Each lookup already queries several
/// services in parallel, so a few at a time keeps within their rate limits.
const PDF_CONCURRENCY: usize = 4;

/// What a PDF being read is doing, for its row over the table.
#[derive(Clone, Copy, PartialEq)]
pub enum PdfStage {
    Opening,
    Metadata,
    Pages { done: usize, total: usize },
}

pub struct PdfRead {
    pub id: u64,
    pub filename: String,
    pub stage: PdfStage,
}

/// Reports a worker's progress on one PDF back to its row.
#[derive(Clone)]
pub struct PdfReporter {
    handle: Option<AppHandle<Trellis>>,
    id: u64,
}

impl PdfReporter {
    fn send(&self, stage: PdfStage) {
        let Some(handle) = &self.handle else { return };
        let id = self.id;
        handle.update(move |s: &mut Trellis, _: &mut Tx| {
            if let Some(r) = s.pdf_reads.iter_mut().find(|r| r.id == id) {
                r.stage = stage;
            }
        });
    }
}

/// A paper waiting to be added, where it goes, and the annotations read from
/// its PDF.
struct Pending {
    incoming: Incoming,
    annotations: Option<(Vec<Annotation>, Option<i64>)>,
    colls: Vec<CollectionId>,
    tags: Vec<TagId>,
}

/// An import in progress. More files dropped while it runs join it.
#[derive(Default)]
pub struct ImportJob {
    queue: VecDeque<Pending>,
    pdfs: VecDeque<(PathBuf, Vec<CollectionId>, Vec<TagId>)>,
    reading: usize,
    /// Reference files still being parsed.
    parsing: usize,
    /// The paper whose duplicate question is open.
    asking: Option<Pending>,
    /// The answer that applies to the rest of the import.
    remembered: Option<Duplicate>,
    added: usize,
    skipped: usize,
    replaced: usize,
    last_added: Option<PaperId>,
    done: usize,
    total: usize,
}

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
        progress.send(PdfStage::Metadata);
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
    progress.send(PdfStage::Opening);
    let mut last_update = Instant::now();
    trellis_pdf::annotations_with_progress(path, |done, total| {
        if done == 0 || done == total || last_update.elapsed() >= Duration::from_millis(60) {
            progress.send(PdfStage::Pages { done, total });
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

impl Trellis {
    /// A row over the table while `path` is read; [`Trellis::end_pdf_read`]
    /// takes it away.
    fn begin_pdf_read(&mut self, path: &Path, stage: PdfStage) -> PdfReporter {
        self.next_pdf_read += 1;
        let id = self.next_pdf_read;
        let filename = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        self.pdf_reads.push(PdfRead {
            id,
            filename,
            stage,
        });
        PdfReporter {
            handle: self.handle.clone(),
            id,
        }
    }

    fn end_pdf_read(&mut self, id: u64) {
        self.pdf_reads.retain(|r| r.id != id);
    }

    fn set_progress(&mut self, label: &str, done: usize, total: usize) {
        self.progress = (done < total).then(|| Progress {
            label: label.to_string(),
            done,
            total,
        });
    }

    pub fn import_files_prompt(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: t!("Import").into(),
            ..Default::default()
        }
        .allow_directories(true);
        tx.open_files(options, |s: &mut Trellis, result, _: &mut Tx| {
            if let Ok(Some(paths)) = result {
                s.import_paths(paths);
            }
        });
    }

    pub fn import_paths(&mut self, paths: Vec<PathBuf>) {
        let (colls, tags) = self.inherited();
        self.import_paths_into(paths, colls, tags);
    }

    pub fn import_paths_into(
        &mut self,
        paths: Vec<PathBuf>,
        colls: Vec<CollectionId>,
        tags: Vec<TagId>,
    ) {
        let sources = import::expand(&paths);
        if sources.is_empty() {
            self.error(t!(
                "Nothing to import: choose PDFs, folders of PDFs, .bib or .ris files."
            ));
            return;
        }
        let job = self.import.get_or_insert_with(ImportJob::default);
        let mut refs = Vec::new();
        for source in sources {
            match source {
                Source::Pdf(path) => {
                    job.total += 1;
                    job.pdfs.push_back((path, colls.clone(), tags.clone()));
                }
                other => {
                    job.parsing += 1;
                    refs.push(other);
                }
            }
        }
        // Reference files parse quickly, and may hold many papers.
        for other in refs {
            let (colls, tags) = (colls.clone(), tags.clone());
            self.spawn(
                "read reference file",
                move || import::read_reference_file(&other),
                move |s, parsed, tx| {
                    let Some(job) = s.import.as_mut() else { return };
                    job.parsing -= 1;
                    match parsed {
                        Ok(items) => {
                            job.total += items.len();
                            job.queue.extend(items.into_iter().map(|incoming| Pending {
                                incoming,
                                annotations: None,
                                colls: colls.clone(),
                                tags: tags.clone(),
                            }));
                        }
                        Err(e) => s.error(tf!("Could not read file: {e}", e = e)),
                    }
                    s.pump_import(tx);
                },
            );
        }
        self.pump_import_now();
    }

    /// Starts PDF reads without a `Tx` (the queue of parsed papers waits for
    /// the next answer to come back).
    fn pump_import_now(&mut self) {
        let Some(job) = self.import.as_mut() else {
            return;
        };
        let mut start = Vec::new();
        while job.reading < PDF_CONCURRENCY
            && let Some(next) = job.pdfs.pop_front()
        {
            job.reading += 1;
            start.push(next);
        }
        let (done, total) = (job.done, job.total);
        self.set_progress(t!("Importing"), done, total.max(done + 1));
        for (path, colls, tags) in start {
            let progress = self.begin_pdf_read(&path, PdfStage::Opening);
            let read_id = progress.id;
            self.spawn(
                "import pdf",
                move || process_pdf(path, progress),
                move |s, p, tx| {
                    s.end_pdf_read(read_id);
                    let Some(job) = s.import.as_mut() else { return };
                    job.reading -= 1;
                    job.queue.push_back(Pending {
                        incoming: p.incoming,
                        annotations: Some((p.annotations, p.mtime)),
                        colls,
                        tags,
                    });
                    s.pump_import(tx);
                },
            );
        }
    }

    /// Adds what is ready, asks about the first duplicate that needs an
    /// answer, starts more PDF reads, and finishes when nothing is left.
    pub fn pump_import(&mut self, tx: &mut Tx) {
        loop {
            let Some(job) = self.import.as_mut() else {
                return;
            };
            if job.asking.is_some() {
                return;
            }
            let Some(pending) = job.queue.pop_front() else {
                break;
            };
            let remembered = job.remembered;
            let duplicate = import::find_duplicate(&self.store.lib, &pending.incoming.paper)
                .map(|d| d.title.clone());
            let policy = match (duplicate, remembered) {
                (None, _) => Duplicate::Skip,
                (Some(_), Some(choice)) => choice,
                (Some(title), None) => {
                    if let Some(job) = self.import.as_mut() {
                        job.asking = Some(pending);
                    }
                    self.modal = Some(Modal::Duplicate { title, all: false });
                    return;
                }
            };
            self.add_pending(pending, policy);
        }
        self.pump_import_now();
        let Some(job) = self.import.as_ref() else {
            return;
        };
        if job.reading > 0 || job.parsing > 0 || !job.pdfs.is_empty() {
            return;
        }
        let job = self.import.take().unwrap_or_default();
        self.progress = None;
        if let (Some(id), 1) = (job.last_added, job.added + job.replaced) {
            self.select_paper(id, tx);
        }
        let mut parts = vec![if job.added == 1 {
            t!("Imported 1 paper").to_string()
        } else {
            tf!("Imported {n} papers", n = job.added)
        }];
        if job.replaced > 0 {
            parts.push(tf!("replaced {n}", n = job.replaced));
        }
        if job.skipped > 0 {
            parts.push(if job.skipped == 1 {
                t!("skipped 1 duplicate").to_string()
            } else {
                tf!("skipped {n} duplicates", n = job.skipped)
            });
        }
        self.notify(parts.join(t!(", ")));
    }

    /// The user's answer to the duplicate question.
    pub fn answer_duplicate(&mut self, choice: Duplicate, all: bool, tx: &mut Tx) {
        self.modal = None;
        let Some(job) = self.import.as_mut() else {
            return;
        };
        if all {
            job.remembered = Some(choice);
        }
        if let Some(pending) = job.asking.take() {
            self.add_pending(pending, choice);
        }
        self.pump_import(tx);
    }

    fn add_pending(&mut self, pending: Pending, policy: Duplicate) {
        let Pending {
            incoming,
            annotations,
            colls,
            tags,
        } = pending;
        let outcome = self.add_incoming(incoming, &colls, &tags, policy);
        if let Some(outcome) = &outcome {
            let id = outcome.id();
            if let Some((anns, mtime)) = &annotations
                && !matches!(outcome, AddOutcome::Skipped(_))
            {
                self.mutate(|s| s.set_annotations(id, anns, *mtime));
                if matches!(outcome, AddOutcome::Added(_)) {
                    self.place_pdf(id);
                }
            }
        }
        let Some(job) = self.import.as_mut() else {
            return;
        };
        job.done += 1;
        match outcome {
            Some(AddOutcome::Added(id)) => {
                job.added += 1;
                job.last_added = Some(id);
            }
            Some(AddOutcome::Replaced(id)) => {
                job.replaced += 1;
                job.last_added = Some(id);
            }
            Some(AddOutcome::Skipped(_)) => job.skipped += 1,
            None => {}
        }
        let (done, total) = (job.done, job.total);
        self.set_progress(t!("Importing"), done, total);
    }

    /// Re-reads metadata for papers, keeping their curated fields.
    pub fn refresh_metadata(&mut self, ids: Vec<PaperId>) {
        let papers = self.papers(&ids);
        if papers.is_empty() {
            return;
        }
        let total = papers.len();
        self.refresh = Some(RefreshJob {
            queue: papers.into(),
            running: 0,
            done: 0,
            failed: 0,
            total,
        });
        self.set_progress(t!("Fetching metadata"), 0, total);
        self.pump_refresh();
    }

    fn pump_refresh(&mut self) {
        let Some(job) = self.refresh.as_mut() else {
            return;
        };
        let mut start = Vec::new();
        while job.running < PDF_CONCURRENCY
            && let Some(p) = job.queue.pop_front()
        {
            job.running += 1;
            start.push(p);
        }
        if start.is_empty() && job.running == 0 {
            let job = self.refresh.take().unwrap_or_else(|| unreachable!());
            self.progress = None;
            if job.failed == 0 {
                self.notify(if job.total == 1 {
                    t!("Refreshed 1 paper").to_string()
                } else {
                    tf!("Refreshed {n} papers", n = job.total)
                });
            } else {
                self.error(tf!(
                    "No metadata found for {failed} of {total} papers.",
                    failed = job.failed,
                    total = job.total
                ));
            }
            return;
        }
        for p in start {
            let pdf = p
                .pdf_path
                .clone()
                .filter(|path| path.is_file())
                .map(|path| {
                    let progress = self.begin_pdf_read(&path, PdfStage::Metadata);
                    (path, progress)
                });
            let read_id = pdf.as_ref().map(|(_, r)| r.id);
            self.spawn(
                "refresh metadata",
                move || {
                    let record = metadata::resolve(&metadata::lookup_for(&p));
                    let anns = pdf.and_then(|(path, progress)| extract(path, &progress).ok());
                    (p, record, anns)
                },
                move |s, (mut p, record, anns), _| {
                    if let Some(id) = read_id {
                        s.end_pdf_read(id);
                    }
                    let found = record.is_some();
                    if let Some(r) = record {
                        let citekey = p.citekey.clone();
                        r.apply(&mut p, true);
                        p.citekey = citekey;
                        s.mutate(|st| st.update(&p));
                    }
                    if let Some((anns, mtime)) = anns {
                        s.mutate(|st| st.set_annotations(p.id, &anns, mtime));
                    }
                    let Some(job) = s.refresh.as_mut() else {
                        return;
                    };
                    job.running -= 1;
                    job.done += 1;
                    if !found {
                        job.failed += 1;
                    }
                    let (done, total) = (job.done, job.total);
                    s.set_progress(t!("Fetching metadata"), done, total);
                    s.pump_refresh();
                },
            );
        }
    }

    /// Re-reads a paper's annotations from its PDF.
    pub fn refresh_annotations(&mut self, id: PaperId) {
        let Some(path) = self
            .store
            .lib
            .paper(id)
            .and_then(|p| p.pdf_path.clone())
            .filter(|p| p.is_file())
        else {
            return;
        };
        if !self.annotations_reading.insert(id) {
            return;
        }
        // Selecting or opening a paper re-reads it in the background; it is
        // quick, so it shows no progress row.
        let quiet = PdfReporter {
            handle: None,
            id: 0,
        };
        self.spawn(
            "read annotations",
            move || extract(path, &quiet),
            move |s, result, _| {
                s.annotations_reading.remove(&id);
                match result {
                    Ok((anns, mtime)) => {
                        s.mutate(|st| st.set_annotations(id, &anns, mtime));
                    }
                    Err(e) => tracing::warn!("annotation extraction failed: {e}"),
                }
            },
        );
    }

    /// Reads annotations again only when the PDF changed since the last read.
    pub fn refresh_annotations_if_stale(&mut self, id: PaperId) {
        let stale = self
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
            self.refresh_annotations(id);
        }
    }

    /// Adds one incoming paper with `policy` for a duplicate.
    pub(crate) fn add_incoming(
        &mut self,
        incoming: Incoming,
        colls: &[CollectionId],
        tags: &[TagId],
        policy: Duplicate,
    ) -> Option<AddOutcome> {
        self.mutate(|s| s.add(incoming, colls, tags, policy))
    }

    /// After a PDF paper is added: organize or rename its file as configured.
    fn place_pdf(&mut self, id: PaperId) {
        let general = self.store.settings.general.clone();
        let Some(mut p) = self.store.lib.paper(id).cloned() else {
            return;
        };
        let moved = if general.organize_on_import && general.organize_dir.is_some() {
            trellis_core::files::organize(&p, &self.store.lib, &general)
        } else if general.rename_on_import {
            trellis_core::files::rename(&p, &general.rename_template)
        } else {
            return;
        };
        match moved {
            Ok(path) => {
                p.pdf_path = Some(path);
                self.mutate(|s| s.update(&p));
            }
            Err(e) => tracing::warn!("could not place the imported PDF: {e}"),
        }
    }

    /// Looks an identifier up and adds the paper it names.
    pub fn add_identifier(&mut self, text: String) {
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
            self.error(t!("Enter a DOI (10.xxxx/…), an arXiv id or an ISBN."));
            return;
        }
        let (colls, tags) = self.inherited();
        self.set_progress(t!("Fetching metadata"), 0, 1);
        self.spawn(
            "add identifier",
            move || metadata::resolve(&lookup),
            move |s, record, tx| {
                s.progress = None;
                let Some(record) = record else {
                    s.error(t!("No metadata found for that identifier."));
                    return;
                };
                let mut paper = trellis_core::model::Paper::new(record.title.clone());
                record.apply(&mut paper, true);
                let pending = Pending {
                    incoming: Incoming {
                        paper,
                        tags: Vec::new(),
                    },
                    annotations: None,
                    colls,
                    tags,
                };
                // Through the import queue, so a duplicate is asked about.
                let job = s.import.get_or_insert_with(ImportJob::default);
                job.total += 1;
                job.queue.push_back(pending);
                s.pump_import(tx);
            },
        );
    }
}

/// A metadata refresh in progress.
pub struct RefreshJob {
    queue: VecDeque<trellis_core::model::Paper>,
    running: usize,
    done: usize,
    failed: usize,
    total: usize,
}

/// The PDFs being read, floating over the foot of the table.
pub fn pdf_reads_view(s: &Trellis, look: &crate::theme::Look) -> rune::El {
    use rune::{col, row, text};
    let p = look.p;
    let mut list = col()
        .key("pdf-reads")
        .w_full()
        .max_h(144.0)
        .py(4.0)
        .scroll(rune::ScrollSpec::default());
    for r in &s.pdf_reads {
        let (status, fraction) = match r.stage {
            PdfStage::Opening => (t!("Reading PDF").to_string(), None),
            PdfStage::Metadata => (t!("Fetching metadata").to_string(), None),
            PdfStage::Pages { done, total } => (
                tf!("{done}/{total} pages", done = done, total = total),
                Some(if total == 0 {
                    1.0
                } else {
                    done as f32 / total as f32
                }),
            ),
        };
        list = list.child(
            col()
                .key(format!("pdf-read-{}", r.id))
                .w_full()
                .px(16.0)
                .py(4.0)
                .gap(4.0)
                .label(tf!("Processing {file}", file = r.filename))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            text(r.filename.clone())
                                .font(look.ty(11.0, 400.0))
                                .color(p.text)
                                .truncate()
                                .shrink()
                                .grow(1.0),
                        )
                        .child(
                            text(status)
                                .font(look.ty(11.0, 400.0))
                                .color(p.text_secondary),
                        ),
                )
                .child(crate::util::progress_bar(
                    fraction.unwrap_or(0.0),
                    p.separator,
                    p.accent,
                    3.0,
                )),
        );
    }
    rune::el().w_full().px(12.0).pb(12.0).child(
        list.radius(10.0)
            .fill(p.capsule)
            .border(1.0, p.separator)
            .shadow(4.0, 16.0, rune::Color::BLACK.alpha(0.15)),
    )
}
