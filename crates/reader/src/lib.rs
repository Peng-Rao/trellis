//! The PDF reader in Trellis's tabs, on Rune.
//!
//! Pages are drawn by Rune's [`rune::PdfPreview`] on macOS (CoreGraphics) and
//! by hayro elsewhere (see `engine`); each page carries a selectable text
//! layer ([`rune::positioned_text`]) built from hayro's glyph positions, so
//! text selects and copies as the system's own does. Trellis's highlights are
//! drawn over the pages and found again by their quote.
//!
//! [`PdfReader`] is plain state. Its slow work (opening the file, drawing a
//! page, reading a page's text) comes out as [`Job`]s from
//! [`PdfReader::take_jobs`] for the app to run on a worker thread and hand
//! back with [`PdfReader::finish`]. What the user does that the app must act
//! on (a highlight made or clicked, a link out) comes out of
//! [`PdfReader::take_events`].

#![forbid(unsafe_code)]

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use rune::{
    Color, El, Pixels, PositionedText, ScrollSpec, SelectionChange, TextEdit, TextStyle, Tx, col,
    el, positioned_text, row, spacer, text, text_input,
};

mod engine;
mod outline;
mod page_text;

pub use engine::{Bitmap, Document};
pub use outline::{LinkTarget, OutlineItem, PdfLink};
pub use page_text::{NormRect, PageText, Selection};

/// The reader's interface text, in English, for the host to translate (see
/// [`set_translator`]).
pub const UI_STRINGS: &[&str] = &[
    "Add Note",
    "Copy",
    "{n} pages",
    "Table of contents",
    "Remove this table of contents",
    "Previous page",
    "Next page",
    "Zoom out",
    "Zoom in",
    "Fit width",
    "Fit page",
    "Find",
    "Find…",
    "Previous match",
    "Next match",
    "Close",
    "No matches",
    "{current} of {total}",
    "Loading PDF…",
    "This PDF couldn’t be opened",
    "This PDF is locked",
    "Password",
    "Unlock",
    "Wrong password",
    "Highlight",
    "Notes",
    "Edit",
    "Page {n}",
    "No highlights yet",
    "Select text to highlight it or add a note.",
];

static TRANSLATOR: std::sync::OnceLock<fn(&str) -> Option<&'static str>> =
    std::sync::OnceLock::new();

/// Gives the reader the host's translation of each of [`UI_STRINGS`]; `None`
/// keeps the English.
pub fn set_translator(translate: fn(&str) -> Option<&'static str>) {
    let _ = TRANSLATOR.set(translate);
}

/// The host's translation of `text`, which is one of [`UI_STRINGS`].
fn tr(text: &'static str) -> &'static str {
    TRANSLATOR.get().and_then(|f| f(text)).unwrap_or(text)
}

/// Why loading a PDF failed.
#[derive(Debug, Clone)]
pub enum LoadError {
    /// Encrypted, and the password was missing or wrong.
    Locked,
    Other(String),
}

/// Space around and between pages, in points.
const GAP: f32 = 12.0;
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 5.0;
/// Pages kept drawn either side of the visible ones.
const KEEP: usize = 1;
/// A page is drawn again when it would be this much sharper.
const SHARPER: f32 = 1.25;

/// How the pages are sized.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    Width,
    Page,
}

/// A Trellis highlight, as the reader draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub id: i64,
    /// 0-based.
    pub page: usize,
    pub quote: String,
    pub occurrence: usize,
    pub color: Color,
    /// The note written on it; empty if none.
    pub note: String,
}

/// Something the app has to act on.
#[derive(Clone, Debug)]
pub enum ReaderEvent {
    /// Highlight the selection in `color` (`None`: the default); `note`: and
    /// open it to write a note.
    Highlight {
        page: usize,
        quote: String,
        occurrence: usize,
        color: Option<String>,
        note: bool,
    },
    /// A Trellis highlight was clicked.
    HighlightClicked(i64),
    Copy(String),
    OpenUrl(String),
    /// The user took away the outline given with [`PdfReader::set_outline`].
    RemoveOutline,
    /// The user opened or closed the outline, or the notes.
    OutlineShown(bool),
    NotesShown(bool),
}

/// Colours and type the reader draws with.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub background: Color,
    pub bar: Color,
    pub text: Color,
    pub secondary: Color,
    pub accent: Color,
    pub hover: Color,
    pub chip: Color,
    pub separator: Color,
    pub danger: Color,
    /// Selected text's highlight.
    pub selection: Color,
    pub body: TextStyle,
    pub small: TextStyle,
}

/// What a worker thread does for the reader.
pub enum Job {
    Load {
        path: PathBuf,
        password: String,
    },
    Render {
        doc: Arc<Document>,
        page: usize,
        edge: u32,
    },
    Text {
        doc: Arc<Document>,
        page: usize,
    },
}

/// What a [`Job`] came back with.
pub enum Done {
    Loaded(Result<Loaded, LoadError>),
    Rendered {
        page: usize,
        edge: u32,
        bitmap: Result<Bitmap, String>,
    },
    Text {
        page: usize,
        text: Option<PageText>,
    },
}

/// A document, opened and measured.
pub struct Loaded {
    doc: Arc<Document>,
    dims: Vec<(f32, f32)>,
    outline: Vec<OutlineItem>,
    links: Vec<Vec<PdfLink>>,
}

impl Job {
    /// Does the work. Blocking: run it off the UI thread.
    pub fn run(self) -> Done {
        match self {
            Job::Load { path, password } => Done::Loaded(load(&path, &password)),
            Job::Render { doc, page, edge } => Done::Rendered {
                page,
                edge,
                bitmap: engine::render_page(&doc, page, edge),
            },
            Job::Text { doc, page } => Done::Text {
                page,
                text: page_text::extract_page_text(&doc, page),
            },
        }
    }
}

/// The PDF's first page, its longer edge `max_edge` pixels: a preview for a
/// paper that is not open. Slow (it reads the file): call it off the UI
/// thread. Locked PDFs have none.
pub fn first_page(path: &std::path::Path, max_edge: u32) -> Result<Bitmap, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let doc = engine::parse(bytes, "").map_err(|e| match e {
        LoadError::Locked => "the PDF is locked".to_string(),
        LoadError::Other(why) => why,
    })?;
    engine::render_page(&doc, 0, max_edge)
}

fn load(path: &std::path::Path, password: &str) -> Result<Loaded, LoadError> {
    let bytes = std::fs::read(path).map_err(|e| LoadError::Other(e.to_string()))?;
    let doc = engine::parse(bytes, password)?;
    Ok(Loaded {
        dims: engine::page_dims(&doc),
        outline: outline::outline(&doc),
        links: outline::page_links(&doc),
        doc,
    })
}

enum State {
    Loading,
    Locked { wrong: bool },
    Failed(String),
    Ready,
}

/// A page's text: the index highlights and search use, and the layer that
/// selects.
struct Layer {
    text: PageText,
    positioned: PositionedText,
}

struct Drawn {
    pixels: Pixels,
    edge: u32,
}

/// The selection, made into a quote.
#[derive(Clone)]
struct Picked {
    page: usize,
    quote: String,
    occurrence: usize,
    text: String,
    /// Where the selection is on its page, for the bar that floats over it.
    rects: Vec<NormRect>,
}

struct Find {
    query: TextEdit,
    /// `(page, rects)` per match, in reading order.
    matches: Vec<(usize, Vec<NormRect>)>,
    current: usize,
}

/// A piece of text to go to.
struct Spot {
    page: usize,
    quote: String,
    occurrence: usize,
    /// How far down the view it goes, as a share of the view's height.
    lead: f32,
    /// Found on its page, once that has its text.
    rects: Vec<NormRect>,
    /// Still to be scrolled to.
    pending: bool,
}

pub struct PdfReader {
    pub path: PathBuf,
    key: String,
    state: State,
    doc: Option<Arc<Document>>,
    dims: Vec<(f32, f32)>,
    /// The PDF's own outline, and the one shown in its place when not empty.
    outline: Vec<OutlineItem>,
    given_outline: Vec<OutlineItem>,
    links: Vec<Vec<PdfLink>>,
    layers: HashMap<usize, Rc<Layer>>,
    text_asked: HashSet<usize>,
    drawn: HashMap<usize, Drawn>,
    rendering: HashSet<usize>,
    visible: BTreeSet<usize>,
    zoom: f32,
    fit: Option<Fit>,
    /// The scroll viewport's size, in points.
    viewport: (f32, f32),
    /// Pixels per point on the window's display.
    px_scale: f32,
    show_outline: bool,
    /// Whether the outline shows once the PDF is read, if it has one.
    pub want_outline: bool,
    /// The list of highlights and notes beside the pages.
    pub show_notes: bool,
    find: Option<Find>,
    marks: Vec<Mark>,
    /// Each page's highlights, found: `(id, colour, rects)`.
    mark_rects: HashMap<usize, Vec<(i64, Color, Vec<NormRect>)>>,
    picked: Option<Picked>,
    /// The highlight under the pointer.
    hovered: Option<i64>,
    /// The highlight last picked in the notes list, drawn outlined.
    focused: Option<i64>,
    /// Scroll to this highlight once its page has its text.
    reveal: Option<i64>,
    /// The text last gone to, drawn outlined.
    spot: Option<Spot>,
    events: Vec<ReaderEvent>,
    jobs: Vec<Job>,
    /// Scroll to this page on the next frame.
    go_to: Option<usize>,
    /// The page the view is on its way to: it counts as the current page
    /// until the view shows it, so nothing records the page it passes.
    anchor: Option<usize>,
    /// Each page's height as last laid out, to scroll only once a page has
    /// its size at this zoom.
    laid: HashMap<usize, f32>,
    /// Out of sight (another tab is shown); its place is kept in `anchor`.
    released: bool,
    /// The page to open at, once the pages exist.
    resume: Option<usize>,
    password: TextEdit,
    page_field: TextEdit,
    palette: Vec<(String, Color, &'static str)>,
}

impl PdfReader {
    /// A reader for `path`, `key` unique among the app's readers. It opens
    /// at 0-based `page`, at `zoom` or else fitted.
    pub fn new(
        key: impl Into<String>,
        path: PathBuf,
        page: usize,
        zoom: Option<f32>,
        fit: Option<Fit>,
    ) -> Self {
        Self {
            key: key.into(),
            state: State::Loading,
            doc: None,
            dims: Vec::new(),
            outline: Vec::new(),
            given_outline: Vec::new(),
            links: Vec::new(),
            layers: HashMap::new(),
            text_asked: HashSet::new(),
            drawn: HashMap::new(),
            rendering: HashSet::new(),
            visible: BTreeSet::new(),
            zoom: zoom.unwrap_or(1.0).clamp(MIN_ZOOM, MAX_ZOOM),
            fit: fit.or(if zoom.is_none() {
                Some(Fit::Width)
            } else {
                None
            }),
            viewport: (0.0, 0.0),
            px_scale: 2.0,
            show_outline: false,
            want_outline: true,
            show_notes: false,
            find: None,
            marks: Vec::new(),
            mark_rects: HashMap::new(),
            picked: None,
            hovered: None,
            focused: None,
            reveal: None,
            spot: None,
            events: Vec::new(),
            jobs: vec![Job::Load {
                path: path.clone(),
                password: String::new(),
            }],
            go_to: None,
            anchor: None,
            laid: HashMap::new(),
            released: false,
            resume: (page > 0).then_some(page),
            password: TextEdit::new(""),
            page_field: TextEdit::new(""),
            palette: Vec::new(),
            path,
        }
    }

    /// The highlight colours the selection bar offers: `(#RRGGBB, colour, name)`.
    pub fn set_palette(&mut self, palette: Vec<(String, Color, &'static str)>) {
        self.palette = palette;
    }

    pub fn set_highlights(&mut self, marks: Vec<Mark>) {
        if marks != self.marks {
            self.marks = marks;
            self.locate_marks(None);
        }
    }

    /// Finds the highlights on `page` (on every page with text when `None`).
    fn locate_marks(&mut self, page: Option<usize>) {
        let pages: Vec<usize> = match page {
            Some(p) => vec![p],
            None => {
                self.mark_rects.clear();
                self.layers.keys().copied().collect()
            }
        };
        for p in pages {
            let Some(layer) = self.layers.get(&p) else {
                continue;
            };
            let found: Vec<_> = self
                .marks
                .iter()
                .filter(|m| m.page == p)
                .map(|m| (m.id, m.color, layer.text.locate(&m.quote, m.occurrence)))
                .filter(|(_, _, rects)| !rects.is_empty())
                .collect();
            self.mark_rects.insert(p, found);
        }
    }

    /// Lets go of the drawn pages, for a tab that isn't shown; they are drawn
    /// again when it is.
    pub fn release(&mut self) {
        if !self.released {
            // The view is built again when the tab is shown: back to this page.
            self.released = true;
            let page = self.current_page();
            self.go_to = page;
            self.anchor = page;
            self.laid.clear();
        }
        self.drawn.clear();
    }

    /// The tab is shown again.
    pub fn show(&mut self) {
        self.released = false;
    }

    pub fn page_count(&self) -> usize {
        self.dims.len()
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.state, State::Ready)
    }

    /// The 0-based page at the top of the view.
    pub fn current_page(&self) -> Option<usize> {
        if !self.is_ready() || self.dims.is_empty() {
            return None;
        }
        self.anchor.or_else(|| self.visible.first().copied())
    }

    pub fn has_outline(&self) -> bool {
        !self.contents().is_empty()
    }

    /// The outline shown: the one given, or else the PDF's own.
    fn contents(&self) -> &[OutlineItem] {
        if self.given_outline.is_empty() {
            &self.outline
        } else {
            &self.given_outline
        }
    }

    /// Shows `items` in place of the PDF's own outline; none brings that back.
    pub fn set_outline(&mut self, items: Vec<OutlineItem>) {
        self.given_outline = items;
    }

    /// Opens the outline beside the pages.
    pub fn open_outline(&mut self) {
        self.want_outline = true;
        self.show_outline = true;
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn fit(&self) -> Option<Fit> {
        self.fit
    }

    pub fn take_events(&mut self) -> Vec<ReaderEvent> {
        std::mem::take(&mut self.events)
    }

    /// The work the reader wants done: run each [`Job`] off the UI thread
    /// and give its result back through [`Self::finish`].
    pub fn take_jobs(&mut self) -> Vec<Job> {
        self.want_pages();
        std::mem::take(&mut self.jobs)
    }

    /// Applies a finished [`Job`].
    pub fn finish(&mut self, done: Done) {
        match done {
            Done::Loaded(Ok(l)) => {
                self.dims = l.dims;
                self.outline = l.outline;
                self.links = l.links;
                self.doc = Some(l.doc);
                self.state = State::Ready;
                self.show_outline = self.want_outline && self.has_outline();
                let n = self.dims.len();
                let start = self.resume.take().unwrap_or(0).min(n.saturating_sub(1));
                // Something shows at once, before the pages report in.
                self.visible = (start..(start + 2).min(n)).collect();
                if start > 0 {
                    self.go_to = Some(start);
                    self.anchor = Some(start);
                }
                self.apply_fit();
            }
            Done::Loaded(Err(LoadError::Locked)) => {
                let wrong = matches!(self.state, State::Locked { .. });
                self.state = State::Locked { wrong };
            }
            Done::Loaded(Err(LoadError::Other(e))) => {
                tracing::warn!("reader: {e}");
                self.state = State::Failed(e);
            }
            Done::Rendered { page, edge, bitmap } => {
                self.rendering.remove(&page);
                match bitmap {
                    Ok(b) => {
                        self.drawn.insert(
                            page,
                            Drawn {
                                // Only the GPU keeps the pixels; a page is drawn
                                // again if Rune asks for them back.
                                pixels: Pixels::from_rgba_gpu_only(b.width, b.height, b.rgba),
                                edge,
                            },
                        );
                    }
                    Err(e) => tracing::warn!("reader: {e}"),
                }
            }
            Done::Text { page, text } => {
                let Some(text) = text else { return };
                let (w, h) = self.dims.get(page).copied().unwrap_or((1.0, 1.0));
                let positioned = text.positioned(w, h);
                self.layers
                    .insert(page, Rc::new(Layer { text, positioned }));
                self.locate_marks(Some(page));
                self.locate_spot();
                self.refind();
            }
        }
    }

    /// Asks for the visible pages (and a couple around them) to be drawn
    /// sharp and their text read, and lets go of pages far away.
    fn want_pages(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let n = self.dims.len();
        let (Some(&first), Some(&last)) = (self.visible.first(), self.visible.last()) else {
            return;
        };
        if n == 0 {
            return;
        }
        let lo = first.saturating_sub(KEEP);
        let hi = (last + KEEP).min(n - 1);
        self.drawn.retain(|p, _| (lo..=hi).contains(p));
        for page in lo..=hi {
            let edge = self.edge_for(page);
            let sharp = self.drawn.get(&page).is_some_and(|d| {
                (d.edge as f32) * SHARPER >= edge as f32 && !d.pixels.take_reload_requested()
            });
            if !sharp && !self.rendering.contains(&page) {
                self.rendering.insert(page);
                self.jobs.push(Job::Render {
                    doc: doc.clone(),
                    page,
                    edge,
                });
            }
            if self.text_asked.insert(page) {
                self.jobs.push(Job::Text {
                    doc: doc.clone(),
                    page,
                });
            }
        }
    }

    /// The pixels the longer edge of `page` needs at this zoom.
    fn edge_for(&self, page: usize) -> u32 {
        let (w, h) = self.dims.get(page).copied().unwrap_or((612.0, 792.0));
        let px = w.max(h) * self.zoom * self.px_scale.max(1.0);
        // Rounded up to a step, so small zoom changes reuse the drawing.
        ((px / 256.0).ceil() * 256.0).clamp(256.0, rune::PdfPreview::MAX_EDGE_PX as f32) as u32
    }

    fn widest(&self) -> (f32, f32) {
        self.dims
            .iter()
            .fold((1.0f32, 1.0f32), |(w, h), d| (w.max(d.0), h.max(d.1)))
    }

    fn apply_fit(&mut self) {
        let (vw, vh) = self.viewport;
        if vw <= 0.0 || self.dims.is_empty() {
            return;
        }
        let (pw, ph) = self.widest();
        match self.fit {
            Some(Fit::Width) => self.zoom = ((vw - 2.0 * GAP) / pw).clamp(MIN_ZOOM, MAX_ZOOM),
            Some(Fit::Page) => {
                self.zoom = ((vw - 2.0 * GAP) / pw)
                    .min((vh - 2.0 * GAP) / ph)
                    .clamp(MIN_ZOOM, MAX_ZOOM)
            }
            None => {}
        }
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.fit = None;
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.keep_page();
    }

    pub fn zoom_in(&mut self) {
        self.set_zoom(self.zoom * 1.2);
    }

    pub fn zoom_out(&mut self) {
        self.set_zoom(self.zoom / 1.2);
    }

    pub fn set_fit(&mut self, fit: Fit) {
        self.fit = Some(fit);
        self.apply_fit();
        self.keep_page();
    }

    /// Keeps the page at the top in view across a zoom.
    fn keep_page(&mut self) {
        if let Some(p) = self.current_page() {
            self.go_to = Some(p);
            self.anchor = Some(p);
        }
    }

    /// Scrolls to highlight `id` and outlines it.
    pub fn go_to_mark(&mut self, id: i64) {
        let Some(page) = self.marks.iter().find(|m| m.id == id).map(|m| m.page) else {
            return;
        };
        self.focused = Some(id);
        self.go_to_page(page);
        self.reveal = Some(id);
    }

    fn mark_key(&self, id: i64) -> String {
        format!("{}/mark-{id}-0", self.key)
    }

    /// Whether highlight `id` was found on its page, so it is drawn.
    fn located(&self, id: i64) -> bool {
        self.mark_rects
            .values()
            .any(|m| m.iter().any(|(mid, _, _)| *mid == id))
    }

    pub fn go_to_page(&mut self, page: usize) {
        self.reveal = None;
        self.spot = None;
        if self.dims.is_empty() {
            self.resume = Some(page);
            return;
        }
        let page = page.min(self.dims.len() - 1);
        self.go_to = Some(page);
        self.anchor = Some(page);
        self.visible = std::iter::once(page).collect();
    }

    /// Scrolls to the `occurrence`-th match of `quote` on a page and outlines
    /// it; to the page, if it isn't there. `lead` is how far down the view it
    /// goes, as a share of the view's height.
    pub fn go_to_text(&mut self, page: usize, quote: &str, occurrence: usize, lead: f32) {
        self.go_to_page(page);
        self.focused = None;
        self.spot = Some(Spot {
            page,
            quote: quote.to_string(),
            occurrence,
            lead,
            rects: Vec::new(),
            pending: true,
        });
        self.locate_spot();
    }

    fn locate_spot(&mut self) {
        if let Some(spot) = &mut self.spot
            && let Some(layer) = self.layers.get(&spot.page)
        {
            spot.rects = layer.text.locate(&spot.quote, spot.occurrence);
            if spot.rects.is_empty() {
                spot.rects = layer.text.locate(&spot.quote, 0);
            }
        }
    }

    fn spot_key(&self) -> String {
        format!("{}/spot-0", self.key)
    }

    pub fn next_page(&mut self) {
        if let Some(p) = self.current_page() {
            self.go_to_page(p + 1);
        }
    }

    pub fn prev_page(&mut self) {
        if let Some(p) = self.current_page() {
            self.go_to_page(p.saturating_sub(1));
        }
    }

    fn page_key(&self, page: usize) -> String {
        format!("{}/page-{page}", self.key)
    }

    /// Whether page `p` is laid out at its size for this zoom, so a scroll to
    /// it lands where it will stay.
    fn laid_out(&self, p: usize) -> bool {
        let h = self.dims.get(p).map_or(0.0, |d| d.1 * self.zoom);
        self.laid.get(&p).is_some_and(|laid| (laid - h).abs() < 0.5)
    }

    /// Scrolls to a page asked for, once that page is laid out at this zoom;
    /// until then the page's own layout does it. Call from a handler or the
    /// app's poll.
    pub fn apply_scroll(&mut self, tx: &mut Tx) {
        if let Some(p) = self.go_to
            && self.laid_out(p)
        {
            self.go_to = None;
            tx.scroll_key_to(self.page_key(p), 0.0);
        }
        // A highlight asked for: its page first, then the highlight itself,
        // a little below the top, once the page's text has found it.
        if let Some(id) = self.reveal
            && self.go_to.is_none()
            && self.located(id)
        {
            self.reveal = None;
            tx.scroll_key_to(self.mark_key(id), 96.0);
        }
        let key = self.spot_key();
        if let Some(spot) = &mut self.spot
            && spot.pending
            && self.go_to.is_none()
            && !spot.rects.is_empty()
        {
            spot.pending = false;
            tx.scroll_key_to(key, self.viewport.1 * spot.lead);
        }
    }

    // Find

    pub fn toggle_find(&mut self, tx: &mut Tx) {
        if self.find.is_some() {
            self.close_find();
            return;
        }
        let mut query = TextEdit::new("");
        query.focused = true;
        self.find = Some(Find {
            query,
            matches: Vec::new(),
            current: 0,
        });
        tx.focus(format!("{}/find", self.key), true);
    }

    pub fn close_find(&mut self) {
        self.find = None;
    }

    /// Searches again; the search reads every page's text.
    fn refind(&mut self) {
        let Some(find) = &mut self.find else { return };
        let query = find.query.text.trim().to_string();
        find.matches.clear();
        if query.is_empty() {
            return;
        }
        let mut pages: Vec<usize> = self.layers.keys().copied().collect();
        pages.sort_unstable();
        for p in pages {
            for m in self.layers[&p].text.find_matches(&query) {
                find.matches.push((p, m));
            }
        }
        find.current = find.current.min(find.matches.len().saturating_sub(1));
        if let Some(doc) = self.doc.clone() {
            for page in 0..self.dims.len() {
                if self.text_asked.insert(page) {
                    self.jobs.push(Job::Text {
                        doc: doc.clone(),
                        page,
                    });
                }
            }
        }
    }

    fn step_match(&mut self, forward: bool) {
        let Some(find) = &mut self.find else { return };
        let n = find.matches.len();
        if n == 0 {
            return;
        }
        find.current = if forward {
            (find.current + 1) % n
        } else {
            (find.current + n - 1) % n
        };
        let page = find.matches[find.current].0;
        self.go_to_page(page);
    }

    // What the view reports

    fn on_selection(&mut self, change: &SelectionChange) {
        if change.dragging() {
            return;
        }
        // Pressing the selection bar clears the selection before its buttons
        // hear the press, so what was picked stays until it is used, a click
        // on a page, or a new selection.
        let Some(sel) = change.selection() else {
            return;
        };
        let prefix = format!("{}/text-", self.key);
        self.picked = sel.texts().iter().find_map(|t| {
            let page: usize = t.key()?.strip_prefix(prefix.as_str())?.parse().ok()?;
            let text = &self.layers.get(&page)?.text;
            let s = text.select_bytes(t.range())?;
            let rects = text.locate(&s.quote, s.occurrence);
            Some(Picked {
                rects,
                page,
                quote: s.quote,
                occurrence: s.occurrence,
                text: sel.text().to_string(),
            })
        });
    }

    fn highlight_selection(&mut self, color: Option<String>, note: bool, tx: &mut Tx) {
        if let Some(p) = self.picked.take() {
            self.events.push(ReaderEvent::Highlight {
                page: p.page,
                quote: p.quote,
                occurrence: p.occurrence,
                color,
                note,
            });
        }
        tx.clear_text_selection();
    }

    fn unlock(&mut self) {
        self.state = State::Locked { wrong: false };
        self.jobs.push(Job::Load {
            path: self.path.clone(),
            password: self.password.text.clone(),
        });
    }
}

/// Finds this reader in the app's state.
pub type Access<S> = Rc<dyn Fn(&mut S) -> Option<&mut PdfReader>>;

/// A handler that runs `f` on the reader.
fn with<S: 'static>(
    access: &Access<S>,
    f: impl Fn(&mut PdfReader, &mut Tx) + 'static,
) -> impl Fn(&mut S, &mut Tx) + 'static {
    let access = access.clone();
    move |s: &mut S, tx: &mut Tx| {
        if let Some(r) = access(s) {
            f(r, tx);
            r.apply_scroll(tx);
        }
    }
}

fn tool<S: 'static>(
    st: &Style,
    key: String,
    label: &'static str,
    glyph: &'static rune::Icon,
    on: bool,
    run: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(tr(label))
        .help(tr(label))
        .focusable(true)
        .size(26.0, 26.0)
        .center()
        .radius(6.0)
        .fill(if on { st.chip } else { Color::TRANSPARENT })
        .hover(st.hover)
        .on_press(run)
        .child(rune::icon(glyph, 15.0).color(st.secondary))
}

fn word_button<S: 'static>(
    st: &Style,
    key: String,
    label: &str,
    run: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .h(24.0)
        .px(8.0)
        .center()
        .radius(6.0)
        .hover(st.hover)
        .on_press(run)
        .child(
            text(label.to_string())
                .font(st.small)
                .color(st.text)
                .a11y_hidden(),
        )
}

fn edit<S: 'static>(
    access: &Access<S>,
    field: fn(&mut PdfReader) -> &mut TextEdit,
) -> impl for<'a> Fn(&'a mut S) -> &'a mut TextEdit + 'static {
    let access = access.clone();
    move |s: &mut S| field(access(s).expect("the reader is open"))
}

/// The reader for `r`, which `access` finds again in the state.
pub fn view<S: 'static>(r: &PdfReader, st: &Style, access: Access<S>) -> El {
    let k = &r.key;
    let root = col()
        .key(format!("{k}/reader"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(st.background);
    let center = |msg: String| {
        col()
            .w_full()
            .grow(1.0)
            .center()
            .child(text(msg).font(st.body).color(st.secondary).wrap())
    };
    match &r.state {
        State::Loading => return root.child(center(tr("Loading PDF…").into())),
        State::Failed(e) => {
            return root.child(center(format!(
                "{}\n{e}",
                tr("This PDF couldn’t be opened")
            )));
        }
        State::Locked { wrong } => {
            let field = text_input(&r.password, st.body)
                .key(format!("{k}/password"))
                .label(tr("Password"))
                .placeholder(tr("Password"), st.secondary)
                .secure()
                .single_line()
                .align_y(rune::Align::Center)
                .color(st.text)
                .w(240.0)
                .h(30.0)
                .px(8.0)
                .radius(6.0)
                .fill(st.bar)
                .border(1.0, st.separator)
                .on_edit(edit(&access, |r| &mut r.password))
                .on_submit(with(&access, |r, _| r.unlock()));
            let mut c = col()
                .w_full()
                .grow(1.0)
                .center()
                .gap(12.0)
                .child(text(tr("This PDF is locked")).font(st.body).color(st.text))
                .child(field)
                .child(word_button(
                    st,
                    format!("{k}/unlock"),
                    tr("Unlock"),
                    with(&access, |r, _| r.unlock()),
                ));
            if *wrong {
                c = c.child(text(tr("Wrong password")).font(st.small).color(st.danger));
            }
            return root.child(c);
        }
        State::Ready => {}
    }
    root.child(toolbar(r, st, &access))
        .child(el().w_full().h(1.0).fill(st.separator))
        .children(find_bar(r, st, &access))
        .child(body(r, st, &access))
}

fn toolbar<S: 'static>(r: &PdfReader, st: &Style, access: &Access<S>) -> El {
    let k = &r.key;
    let n = r.dims.len();
    let current = r.current_page().map_or(0, |p| p + 1);
    let mut bar = row()
        .key(format!("{k}/bar"))
        .w_full()
        .h(38.0)
        .px(8.0)
        .gap(2.0)
        .items_center()
        .fill(st.bar);
    if r.has_outline() {
        bar = bar.child(tool(
            st,
            format!("{k}/toc"),
            "Table of contents",
            &icons::LIST_TREE,
            r.show_outline,
            with(access, |r, _| {
                r.show_outline = !r.show_outline;
                r.events.push(ReaderEvent::OutlineShown(r.show_outline));
            }),
        ));
    }
    bar = bar
        .child(tool(
            st,
            format!("{k}/prev"),
            "Previous page",
            &icons::CHEVRON_UP,
            false,
            with(access, |r, _| r.prev_page()),
        ))
        .child(tool(
            st,
            format!("{k}/next"),
            "Next page",
            &icons::CHEVRON_DOWN,
            false,
            with(access, |r, _| r.next_page()),
        ))
        .child(
            text_input(&r.page_field, st.small)
                .key(format!("{k}/page-field"))
                .label(tr("{n} pages").replace("{n}", &n.to_string()))
                .placeholder(current.to_string(), st.text)
                .single_line()
                .align_y(rune::Align::Center)
                .color(st.text)
                .w(44.0)
                .h(22.0)
                .px(6.0)
                .radius(5.0)
                .fill(st.chip)
                .on_edit(edit(access, |r| &mut r.page_field))
                .on_submit(with(access, |r, tx| {
                    if let Ok(p) = r.page_field.text.trim().parse::<usize>() {
                        r.go_to_page(p.saturating_sub(1));
                    }
                    r.page_field = TextEdit::new("");
                    tx.blur();
                })),
        )
        .child(
            text(format!("/ {n}"))
                .font(st.small)
                .color(st.secondary)
                .ml(6.0),
        )
        .child(spacer());
    bar.child(tool(
        st,
        format!("{k}/zoom-out"),
        "Zoom out",
        &icons::ZOOM_OUT,
        false,
        with(access, |r, _| r.zoom_out()),
    ))
    .child(
        text(format!("{:.0}%", r.zoom * 100.0))
            .font(st.small)
            .color(st.secondary)
            .w(40.0)
            .align(rune::Align::Center),
    )
    .child(tool(
        st,
        format!("{k}/zoom-in"),
        "Zoom in",
        &icons::ZOOM_IN,
        false,
        with(access, |r, _| r.zoom_in()),
    ))
    .child(tool(
        st,
        format!("{k}/fit-width"),
        "Fit width",
        &icons::FIT_WIDTH,
        r.fit == Some(Fit::Width),
        with(access, |r, _| r.set_fit(Fit::Width)),
    ))
    .child(tool(
        st,
        format!("{k}/fit-page"),
        "Fit page",
        &icons::FIT_PAGE,
        r.fit == Some(Fit::Page),
        with(access, |r, _| r.set_fit(Fit::Page)),
    ))
    .child(tool(
        st,
        format!("{k}/find-toggle"),
        "Find",
        &icons::SEARCH,
        r.find.is_some(),
        with(access, |r, tx| r.toggle_find(tx)),
    ))
    .child(tool(
        st,
        format!("{k}/notes-toggle"),
        "Notes",
        &icons::NOTES,
        r.show_notes,
        with(access, |r, _| {
            r.show_notes = !r.show_notes;
            r.events.push(ReaderEvent::NotesShown(r.show_notes));
        }),
    ))
}

fn find_bar<S: 'static>(r: &PdfReader, st: &Style, access: &Access<S>) -> Option<El> {
    let k = &r.key;
    let f = r.find.as_ref()?;
    let count = if f.query.text.trim().is_empty() {
        String::new()
    } else if f.matches.is_empty() {
        tr("No matches").to_string()
    } else {
        tr("{current} of {total}")
            .replace("{current}", &(f.current + 1).to_string())
            .replace("{total}", &f.matches.len().to_string())
    };
    Some(
        col()
            .w_full()
            .child(
                row()
                    .key(format!("{k}/findbar"))
                    .w_full()
                    .h(36.0)
                    .px(8.0)
                    .gap(4.0)
                    .items_center()
                    .fill(st.bar)
                    .on_escape(with(access, |r, _| r.close_find()))
                    .child(
                        text_input(&f.query, st.body)
                            .key(format!("{k}/find"))
                            .label(tr("Find"))
                            .placeholder(tr("Find…"), st.secondary)
                            .single_line()
                            .align_y(rune::Align::Center)
                            .color(st.text)
                            .w(240.0)
                            .h(26.0)
                            .px(8.0)
                            .radius(6.0)
                            .fill(st.chip)
                            .on_edit(edit(access, |r| {
                                &mut r.find.as_mut().expect("find is open").query
                            }))
                            .on_input_change(with(access, |r, _| {
                                if let Some(f) = &mut r.find {
                                    f.current = 0;
                                }
                                r.refind();
                                let first =
                                    r.find.as_ref().and_then(|f| f.matches.first()).map(|m| m.0);
                                if let Some(page) = first {
                                    r.go_to_page(page);
                                }
                            }))
                            .on_submit(with(access, |r, _| r.step_match(true))),
                    )
                    .child(text(count).font(st.small).color(st.secondary).ml(6.0))
                    .child(spacer())
                    .child(tool(
                        st,
                        format!("{k}/find-prev"),
                        "Previous match",
                        &icons::CHEVRON_UP,
                        false,
                        with(access, |r, _| r.step_match(false)),
                    ))
                    .child(tool(
                        st,
                        format!("{k}/find-next"),
                        "Next match",
                        &icons::CHEVRON_DOWN,
                        false,
                        with(access, |r, _| r.step_match(true)),
                    ))
                    .child(tool(
                        st,
                        format!("{k}/find-close"),
                        "Close",
                        &icons::X,
                        false,
                        with(access, |r, _| r.close_find()),
                    )),
            )
            .child(el().w_full().h(1.0).fill(st.separator)),
    )
}

fn body<S: 'static>(r: &PdfReader, st: &Style, access: &Access<S>) -> El {
    let k = &r.key;
    let mut pages = col()
        .key(format!("{k}/pages"))
        .w_full()
        .py(GAP)
        .gap(GAP)
        .items_center()
        .selection_group(true)
        .on_selection_change({
            let access = access.clone();
            move |s: &mut S, change: &SelectionChange, _: &mut Tx| {
                if let Some(r) = access(s) {
                    r.on_selection(change);
                }
            }
        });
    let current_match = r.find.as_ref().and_then(|f| f.matches.get(f.current));
    for i in 0..r.dims.len() {
        pages = pages.child(page_view(r, st, access, i, current_match));
    }
    let scroll = col()
        .key(format!("{k}/scroll"))
        .grow(1.0)
        .h_full()
        .min_w(0.0)
        .scroll(ScrollSpec::default())
        .on_layout_tx({
            let access = access.clone();
            move |s: &mut S, rect: [f32; 4], tx: &mut Tx| {
                if let Some(r) = access(s) {
                    let size = (rect[2], rect[3]);
                    let scale = tx.scale();
                    if size != r.viewport || scale != r.px_scale {
                        r.viewport = size;
                        r.px_scale = scale;
                        r.apply_fit();
                    }
                }
            }
        })
        .child(pages);
    let mut body = row().key(format!("{k}/body")).w_full().grow(1.0).min_h(0.0);
    if r.show_outline && r.has_outline() {
        body = body
            .child(outline_view(r, st, access))
            .child(el().w(1.0).h_full().fill(st.separator));
    }
    body = body.child(scroll);
    if r.show_notes {
        body = body
            .child(el().w(1.0).h_full().fill(st.separator))
            .child(notes_view(r, st, access));
    }
    body
}

/// The highlights and notes made in this PDF, in reading order: a click goes
/// to one, its pencil opens it.
fn notes_view<S: 'static>(r: &PdfReader, st: &Style, access: &Access<S>) -> El {
    let k = &r.key;
    // Reading order: by page, then by where the highlight starts on it when
    // the page's text has found it.
    let top = |id: i64, page: usize| {
        r.mark_rects
            .get(&page)
            .and_then(|m| m.iter().find(|(mid, _, _)| *mid == id))
            .and_then(|(_, _, rects)| rects.first())
            .map_or(f32::MAX, |n| n.y)
    };
    let mut marks: Vec<&Mark> = r.marks.iter().collect();
    marks.sort_by(|a, b| {
        (a.page, top(a.id, a.page), a.occurrence, a.id)
            .partial_cmp(&(b.page, top(b.id, b.page), b.occurrence, b.id))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let header = row()
        .w_full()
        .px(14.0)
        .pt(12.0)
        .pb(4.0)
        .items_center()
        .child(text(tr("Notes")).font(st.body).color(st.text))
        .child(spacer())
        .child(
            text(marks.len().to_string())
                .font(st.small)
                .color(st.secondary),
        );
    let mut list = col()
        .key(format!("{k}/notes-list"))
        .w_full()
        .px(8.0)
        .pt(4.0)
        .pb(12.0)
        .gap(8.0);
    if marks.is_empty() {
        list = list.child(
            col()
                .w_full()
                .px(6.0)
                .pt(8.0)
                .gap(4.0)
                .child(text(tr("No highlights yet")).font(st.small).color(st.text))
                .child(
                    text(tr("Select text to highlight it or add a note."))
                        .font(st.small)
                        .color(st.secondary)
                        .wrap(),
                ),
        );
    }
    for m in marks {
        let id = m.id;
        let lit = r.hovered == Some(id) || r.focused == Some(id);
        let mut body = col().grow(1.0).min_w(0.0).gap(6.0).child(
            text(m.quote.clone())
                .font(st.small)
                .color(st.secondary)
                .wrap()
                .max_lines(if m.note.is_empty() { 6 } else { 3 }),
        );
        if !m.note.is_empty() {
            body = body.child(text(m.note.clone()).font(st.body).color(st.text).wrap());
        }
        body = body.child(
            row()
                .w_full()
                .items_center()
                .child(
                    text(tr("Page {n}").replace("{n}", &(m.page + 1).to_string()))
                        .font(st.small)
                        .color(st.secondary),
                )
                .child(spacer())
                .child(tool(
                    st,
                    format!("{k}/note-edit-{id}"),
                    "Edit",
                    &icons::PENCIL,
                    false,
                    with(access, move |r, _| {
                        r.events.push(ReaderEvent::HighlightClicked(id));
                    }),
                )),
        );
        let hover_access = access.clone();
        list = list.child(
            row()
                .key(format!("{k}/note-{id}"))
                .role("button")
                .label(m.quote.clone())
                .w_full()
                .gap(10.0)
                .padding(10.0)
                .radius(8.0)
                .fill(if lit { st.hover } else { st.chip })
                .hover(st.hover)
                .cursor(rune::Cursor::Pointer)
                .on_press(with(access, move |r, _| r.go_to_mark(id)))
                .on_hover_change(move |s: &mut S, inside: bool, _: &mut Tx| {
                    if let Some(r) = hover_access(s) {
                        if inside {
                            r.hovered = Some(id);
                        } else if r.hovered == Some(id) {
                            r.hovered = None;
                        }
                    }
                })
                .child(el().w(3.0).h_full().radius(1.5).fill(m.color))
                .child(body),
        );
    }
    col()
        .key(format!("{k}/notes"))
        .w(280.0)
        .h_full()
        .min_h(0.0)
        .fill(st.bar)
        .scroll(ScrollSpec::default())
        .child(header)
        .child(list)
}

fn outline_view<S: 'static>(r: &PdfReader, st: &Style, access: &Access<S>) -> El {
    let k = &r.key;
    // The section in view: the first that starts on the page at the top, or
    // else the last one that started before it.
    let here_at = r.current_page().and_then(|page| {
        r.contents()
            .iter()
            .position(|item| item.page == Some(page))
            .or_else(|| {
                r.contents()
                    .iter()
                    .rposition(|item| item.page.is_some_and(|p| p < page))
            })
    });
    let mut list = col()
        .key(format!("{k}/outline-list"))
        .w_full()
        .py(8.0)
        .px(6.0);
    if !r.given_outline.is_empty() {
        list = list.child(
            row()
                .w_full()
                .pl(8.0)
                .pb(4.0)
                .items_center()
                .child(text(tr("Table of contents")).font(st.body).color(st.text))
                .child(spacer())
                .child(tool(
                    st,
                    format!("{k}/outline-remove"),
                    "Remove this table of contents",
                    &icons::X,
                    false,
                    with(access, |r, _| r.events.push(ReaderEvent::RemoveOutline)),
                )),
        );
    }
    for (i, item) in r.contents().iter().enumerate() {
        let target = item.page;
        let here = here_at == Some(i);
        list = list.child(
            row()
                .key(format!("{k}/outline-{i}"))
                .role("treeitem")
                .label(item.title.clone())
                .w_full()
                .pl(8.0 + 14.0 * item.level as f32)
                .pr(8.0)
                .py(4.0)
                .radius(5.0)
                .fill(if here { st.chip } else { Color::TRANSPARENT })
                .hover(st.hover)
                .on_press(with(access, move |r, _| {
                    if let Some(p) = target {
                        r.go_to_page(p);
                    }
                }))
                .child(
                    text(item.title.clone())
                        .font(st.small)
                        .color(if target.is_some() {
                            st.text
                        } else {
                            st.secondary
                        })
                        .wrap()
                        .shrink(),
                ),
        );
    }
    col()
        .key(format!("{k}/outline"))
        .w(240.0)
        .h_full()
        .min_h(0.0)
        .fill(st.bar)
        .scroll(ScrollSpec::default())
        .child(list)
}

/// What the selection can become, floating over it on its page: above its
/// first line, or below its last when the page's top is too near.
fn selection_bar<S: 'static>(
    r: &PdfReader,
    st: &Style,
    access: &Access<S>,
    p: &Picked,
    (w, h): (f32, f32),
) -> Option<El> {
    const BAR_H: f32 = 34.0;
    const BAR_W: f32 = 380.0;
    const GAP: f32 = 8.0;
    let first = p.rects.first()?;
    let last = p.rects.last()?;
    let top = first.y * h;
    let y = if top - BAR_H - GAP >= 0.0 {
        top - BAR_H - GAP
    } else {
        ((last.y + last.h) * h + GAP).min(h - BAR_H)
    };
    let mid = (first.x + first.w / 2.0) * w;
    let x = (mid - BAR_W / 2.0).clamp(0.0, (w - BAR_W).max(0.0));
    let k = &r.key;
    let mut picks = row()
        .key(format!("{k}/selection"))
        .pin(Some(x), Some(y), None, None)
        .gap(4.0)
        .items_center()
        .px(8.0)
        .h(BAR_H)
        .radius(9.0)
        .fill(st.bar)
        .border(1.0, st.separator)
        .shadow(4.0, 14.0, Color::BLACK.alpha(0.22))
        .child(
            text(tr("Highlight"))
                .font(st.small)
                .color(st.secondary)
                .mr(2.0),
        );
    for (hex, color, name) in &r.palette {
        let hex = hex.clone();
        picks = picks.child(
            el().key(format!("{k}/swatch-{hex}"))
                .role("button")
                .label(name.to_string())
                .help(name.to_string())
                .size(16.0, 16.0)
                .radius(8.0)
                .fill(*color)
                .border(1.0, st.separator)
                .on_press(with(access, move |r, tx| {
                    r.highlight_selection(Some(hex.clone()), false, tx)
                })),
        );
    }
    let copied = p.text.clone();
    Some(
        picks
            .child(el().w(1.0).h(16.0).mx(2.0).fill(st.separator))
            .child(word_button(
                st,
                format!("{k}/add-note"),
                tr("Add Note"),
                with(access, |r, tx| r.highlight_selection(None, true, tx)),
            ))
            .child(word_button(
                st,
                format!("{k}/copy"),
                tr("Copy"),
                with(access, move |r, tx| {
                    r.events.push(ReaderEvent::Copy(copied.clone()));
                    r.picked = None;
                    tx.clear_text_selection();
                }),
            )),
    )
}

fn page_view<S: 'static>(
    r: &PdfReader,
    st: &Style,
    access: &Access<S>,
    i: usize,
    current_match: Option<&(usize, Vec<NormRect>)>,
) -> El {
    let (pw, ph) = r.dims[i];
    let (w, h) = (pw * r.zoom, ph * r.zoom);
    let mut page = el()
        .key(r.page_key(i))
        .size(w, h)
        .fill(Color::WHITE)
        .shadow(1.0, 4.0, Color::BLACK.alpha(0.25))
        .on_visible({
            let access = access.clone();
            move |s: &mut S, visible: bool, _: &mut Tx| {
                if let Some(r) = access(s) {
                    if visible {
                        r.visible.insert(i);
                    } else {
                        r.visible.remove(&i);
                    }
                    // Arrived: the page in view is the current one again.
                    if r.go_to.is_none() && r.anchor.is_some_and(|a| r.visible.contains(&a)) {
                        r.anchor = None;
                    }
                }
            }
        })
        .on_layout_tx({
            let access = access.clone();
            move |s: &mut S, rect: [f32; 4], tx: &mut Tx| {
                if let Some(r) = access(s) {
                    r.laid.insert(i, rect[3]);
                    if r.go_to == Some(i) {
                        r.apply_scroll(tx);
                    }
                }
            }
        });
    if let Some(d) = r.drawn.get(&i) {
        page = page.child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels(&d.pixels),
        );
    }
    let boxes = |rects: &[NormRect], fill: Color| -> Vec<El> {
        rects
            .iter()
            .map(|n| {
                el().pin(Some(n.x * w), Some(n.y * h), None, None)
                    .size(n.w * w, n.h * h)
                    .radius(2.0)
                    .fill(fill)
            })
            .collect()
    };
    // Search matches, the current one stronger.
    if let Some(f) = &r.find {
        for (p, rects) in &f.matches {
            if *p != i {
                continue;
            }
            let is_current = current_match.is_some_and(|(cp, cr)| cp == p && cr == rects);
            let fill = if is_current {
                Color::srgba(0xFF9500AA)
            } else {
                Color::srgba(0xFFD40066)
            };
            page = page.children(boxes(rects, fill));
        }
    }
    // Highlights under the text, so a drag over them still selects; the one
    // under the pointer stronger and outlined, as it opens on a click.
    for (id, color, rects) in r.mark_rects.get(&i).map(Vec::as_slice).unwrap_or(&[]) {
        let hovered = r.hovered == Some(*id) || r.focused == Some(*id);
        page = page.children(
            boxes(rects, color.alpha(if hovered { 0.5 } else { 0.35 }))
                .into_iter()
                .enumerate()
                .map(|(j, b)| {
                    let b = b.key(format!("{}/mark-{id}-{j}", r.key));
                    if hovered { b.border(1.0, *color) } else { b }
                }),
        );
    }
    if let Some(spot) = r.spot.as_ref().filter(|s| s.page == i) {
        let accent = Color::srgb(0x2F7CF6);
        // Around the words, clear of their letters.
        let pad = 3.0;
        page = page.children(spot.rects.iter().enumerate().map(|(j, n)| {
            el().key(format!("{}/spot-{j}", r.key))
                .pin(Some(n.x * w - pad), Some(n.y * h - pad), None, None)
                .size(n.w * w + 2.0 * pad, n.h * h + 2.0 * pad)
                .radius(3.0)
                .fill(accent.alpha(0.18))
                .border(1.0, accent)
        }));
    }
    if let Some(layer) = r.layers.get(&i) {
        let marks: Vec<(i64, Vec<NormRect>)> = r
            .mark_rects
            .get(&i)
            .map(|m| {
                m.iter()
                    .map(|(id, _, rects)| (*id, rects.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let marks = Rc::new(marks);
        let hit = |marks: &[(i64, Vec<NormRect>)], x: f32, y: f32| {
            marks
                .iter()
                .find(|(_, rects)| {
                    rects
                        .iter()
                        .any(|n| x >= n.x && x <= n.x + n.w && y >= n.y && y <= n.y + n.h)
                })
                .map(|(id, _)| *id)
        };
        let (press_marks, move_marks) = (marks.clone(), marks);
        let (press_access, move_access, leave_access) =
            (access.clone(), access.clone(), access.clone());
        let mut layer_el = positioned_text(&layer.positioned)
            .key(format!("{}/text-{i}", r.key))
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .selectable(true)
            .selection_color(st.selection)
            // A click (not a drag) on a highlight opens it.
            .on_press(move |s: &mut S, tx: &mut Tx| {
                let at = tx.press_point();
                let Some(r) = press_access(s) else { return };
                r.picked = None;
                r.focused = None;
                r.spot = None;
                let Some(at) = at else { return };
                let (x, y) = (at.x / at.w.max(1.0), at.y / at.h.max(1.0));
                if let Some(id) = hit(&press_marks, x, y) {
                    r.events.push(ReaderEvent::HighlightClicked(id));
                }
            })
            .on_pointer_move_local(move |s: &mut S, at: rune::PointerEvent, _: &mut Tx| {
                let (x, y) = (at.x / at.w.max(1.0), at.y / at.h.max(1.0));
                let id = hit(&move_marks, x, y);
                if let Some(r) = move_access(s)
                    && r.hovered != id
                {
                    r.hovered = id;
                }
            })
            .on_hover_change(move |s: &mut S, inside: bool, _: &mut Tx| {
                if !inside && let Some(r) = leave_access(s) {
                    r.hovered = None;
                }
            });
        if r.mark_rects
            .get(&i)
            .is_some_and(|m| m.iter().any(|(id, _, _)| r.hovered == Some(*id)))
        {
            layer_el = layer_el.cursor(rune::Cursor::Pointer);
        }
        page = page.child(layer_el);
    }
    // Links, over the text.
    for (j, link) in r
        .links
        .get(i)
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let target = match &link.target {
            LinkTarget::Page(p) => Ok(*p),
            LinkTarget::Uri(u) => Err(u.clone()),
        };
        page = page.child(
            el().key(format!("{}/link-{i}-{j}", r.key))
                .role("link")
                .pin(Some(link.x * w), Some(link.y * h), None, None)
                .size(link.w * w, link.h * h)
                .cursor(rune::Cursor::Pointer)
                .on_press(with(access, move |r, _| match &target {
                    Ok(p) => r.go_to_page(*p),
                    Err(url) => r.events.push(ReaderEvent::OpenUrl(url.clone())),
                })),
        );
    }
    // The selection's bar, over everything on its page.
    if let Some(p) = r.picked.as_ref().filter(|p| p.page == i)
        && let Some(bar) = selection_bar(r, st, access, p, (w, h))
    {
        page = page.child(bar);
    }
    page
}

/// The few icons the reader draws (Lucide, ISC).
mod icons {
    use rune::Icon;

    macro_rules! lucide {
        ($name:ident, $id:literal, $body:literal) => {
            pub static $name: Icon = Icon::svg(
                $id,
                concat!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
                    $body,
                    "</svg>"
                ),
            );
        };
    }

    lucide!(
        LIST_TREE,
        "reader-list-tree",
        r#"<path d="M21 12h-8"/><path d="M21 6H8"/><path d="M21 18h-8"/><path d="M3 6v4c0 1.1.9 2 2 2h3"/><path d="M3 10v6c0 1.1.9 2 2 2h3"/>"#
    );
    lucide!(
        CHEVRON_UP,
        "reader-chevron-up",
        r#"<path d="m18 15-6-6-6 6"/>"#
    );
    lucide!(
        CHEVRON_DOWN,
        "reader-chevron-down",
        r#"<path d="m6 9 6 6 6-6"/>"#
    );
    lucide!(
        ZOOM_IN,
        "reader-zoom-in",
        r#"<circle cx="11" cy="11" r="8"/><line x1="21" x2="16.65" y1="21" y2="16.65"/><line x1="11" x2="11" y1="8" y2="14"/><line x1="8" x2="14" y1="11" y2="11"/>"#
    );
    lucide!(
        ZOOM_OUT,
        "reader-zoom-out",
        r#"<circle cx="11" cy="11" r="8"/><line x1="21" x2="16.65" y1="21" y2="16.65"/><line x1="8" x2="14" y1="11" y2="11"/>"#
    );
    lucide!(
        FIT_WIDTH,
        "reader-fit-width",
        r#"<path d="M21 12H3"/><path d="m6 9-3 3 3 3"/><path d="m18 9 3 3-3 3"/>"#
    );
    lucide!(
        FIT_PAGE,
        "reader-fit-page",
        r#"<rect width="14" height="18" x="5" y="3" rx="2"/>"#
    );
    lucide!(
        SEARCH,
        "reader-search",
        r#"<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>"#
    );
    lucide!(
        NOTES,
        "reader-notes",
        r#"<path d="M13.4 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-7.4"/><path d="M2 6h4"/><path d="M2 10h4"/><path d="M2 14h4"/><path d="M2 18h4"/><path d="M21.378 5.626a1 1 0 1 0-3.004-3.004l-5.01 5.012a2 2 0 0 0-.506.854l-.837 2.87a.5.5 0 0 0 .62.62l2.87-.837a2 2 0 0 0 .854-.506z"/>"#
    );
    lucide!(
        PENCIL,
        "reader-pencil",
        r#"<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/>"#
    );
    lucide!(
        X,
        "reader-x",
        r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#
    );
}
