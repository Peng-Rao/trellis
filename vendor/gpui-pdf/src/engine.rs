//! Trellis patch: the PDF engine is Google's PDFium (through `pdfium-render`)
//! instead of `hayro`. Everything that reads a document lives here: parsing,
//! page sizes, rasterizing, and the raw material for the outline, links and
//! text layer. The viewer above it is unchanged.
//!
//! PDFium is a dynamic library loaded at runtime. It is looked for in the
//! directories given to [`set_pdfium_search_paths`], then next to the
//! executable and in `../Frameworks` (a macOS app bundle), then wherever the
//! system's loader finds it.
//!
//! PDFium is not thread-safe, so every call into it holds one process-wide
//! lock. The viewer renders on background threads; they simply take turns.

use std::mem::ManuallyDrop;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use pdfium_render::prelude::*;

use crate::LoadError;

static SEARCH_PATHS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static PDFIUM: OnceLock<Result<Pdfium, String>> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());

/// Directories to look for `libpdfium.dylib` (or the platform's equivalent)
/// in, before the default locations. Call before the first document opens.
pub fn set_pdfium_search_paths(dirs: Vec<PathBuf>) {
    *SEARCH_PATHS.lock().unwrap_or_else(|e| e.into_inner()) = dirs;
}

fn lock() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn pdfium() -> Result<&'static Pdfium, String> {
    PDFIUM
        .get_or_init(|| {
            let mut dirs = SEARCH_PATHS.lock().map(|d| d.clone()).unwrap_or_default();
            if let Some(dir) = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(PathBuf::from))
            {
                dirs.push(dir.clone());
                dirs.push(dir.join("../Frameworks"));
            }
            for dir in dirs {
                let path = Pdfium::pdfium_platform_library_name_at_path(&dir);
                if path.is_file() {
                    return Pdfium::bind_to_library(&path)
                        .map(Pdfium::new)
                        .map_err(|e| format!("couldn’t load {}: {e:?}", path.display()));
                }
            }
            Pdfium::bind_to_system_library()
                .map(Pdfium::new)
                .map_err(|_| "the PDFium library (libpdfium) was not found".to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// A parsed PDF, shared via `Arc` with the background render tasks.
pub struct Document {
    doc: ManuallyDrop<PdfDocument<'static>>,
}

impl Drop for Document {
    fn drop(&mut self) {
        // Closing the document is a PDFium call too.
        let _guard = lock();
        // SAFETY: dropped exactly once, here.
        unsafe { ManuallyDrop::drop(&mut self.doc) };
    }
}

impl Document {
    /// The number of pages.
    pub fn page_count(&self) -> usize {
        let _guard = lock();
        self.doc.pages().len().max(0) as usize
    }
}

pub(crate) fn parse(bytes: Arc<Vec<u8>>, password: &str) -> Result<Arc<Document>, LoadError> {
    let pdfium = pdfium().map_err(LoadError::Other)?;
    let bytes = Arc::try_unwrap(bytes).unwrap_or_else(|shared| (*shared).clone());
    let password = (!password.is_empty()).then_some(password);
    let _guard = lock();
    match pdfium.load_pdf_from_byte_vec(bytes, password) {
        Ok(doc) => Ok(Arc::new(Document {
            doc: ManuallyDrop::new(doc),
        })),
        Err(PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError)) => {
            Err(LoadError::Locked)
        }
        Err(e) => Err(LoadError::Other(format!("parse PDF: {e:?}"))),
    }
}

/// Each page's displayed `(width, height)` in points, after its `/Rotate`.
pub(crate) fn page_dims(doc: &Document) -> Vec<(f32, f32)> {
    let _guard = lock();
    doc.doc
        .pages()
        .page_sizes()
        .map(|sizes| {
            sizes
                .iter()
                .map(|r| (r.width().value, r.height().value))
                .collect()
        })
        .unwrap_or_default()
}

/// Rasterize page `idx` (0-based) at `scale` pixels per point, onto white, as
/// the BGRA image GPUI paints.
pub(crate) fn render_page(
    doc: &Document,
    idx: usize,
    scale: f32,
) -> Result<Arc<RenderImage>, String> {
    let index = PdfPageIndex::try_from(idx).map_err(|_| format!("no page {idx}"))?;
    let (w, h, raw) = {
        let _guard = lock();
        let page = doc
            .doc
            .pages()
            .get(index)
            .map_err(|e| format!("page {idx}: {e:?}"))?;
        let w = (page.width().value * scale).round().max(1.0) as Pixels;
        let h = (page.height().value * scale).round().max(1.0) as Pixels;
        let config = PdfRenderConfig::new()
            .set_target_size(w, h)
            .set_format(PdfBitmapFormat::BGRA)
            .set_reverse_byte_order(false)
            .set_clear_color(PdfColor::WHITE)
            .render_annotations(true)
            .render_form_data(true);
        let bitmap = page
            .render_with_config(&config)
            .map_err(|e| format!("render page {idx}: {e:?}"))?;
        (bitmap.width(), bitmap.height(), bitmap.as_raw_bytes())
    };
    let (w, h) = (w.max(1) as usize, h.max(1) as usize);
    let stride = raw.len() / h;
    if stride < w * 4 {
        return Err(format!("render page {idx}: short bitmap"));
    }
    let mut bgra = Vec::with_capacity(w * h * 4);
    for row in raw.chunks_exact(stride).take(h) {
        for px in row[..w * 4].chunks_exact(4) {
            bgra.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
    }
    let buf = RgbaImage::from_raw(w as u32, h as u32, bgra)
        .ok_or_else(|| "bad pixel buffer".to_string())?;
    Ok(Arc::new(RenderImage::new(vec![Frame::new(buf)])))
}

/// Maps PDF user space (points, bottom-left origin, before `/Rotate`) to the
/// displayed page in normalized (0..1, top-left origin) coordinates. PDFium
/// does the mapping; it is affine, so three probes per page are enough.
struct PageMap {
    origin: (f32, f32),
    per_x: (f32, f32),
    per_y: (f32, f32),
    size: (f32, f32),
}

impl PageMap {
    fn new(page: &PdfPage) -> Option<Self> {
        // Probe at 8 px per point so integer device coordinates lose little.
        const SCALE: f32 = 8.0;
        const PROBE: f32 = 1000.0;
        let w = (page.width().value * SCALE).round() as Pixels;
        let h = (page.height().value * SCALE).round() as Pixels;
        if w <= 0 || h <= 0 {
            return None;
        }
        let config = PdfRenderConfig::new().set_target_size(w, h);
        let at = |x: f32, y: f32| {
            page.points_to_pixels(PdfPoints::new(x), PdfPoints::new(y), &config)
                .ok()
                .map(|(dx, dy)| (dx as f32, dy as f32))
        };
        let origin = at(0.0, 0.0)?;
        let x = at(PROBE, 0.0)?;
        let y = at(0.0, PROBE)?;
        Some(Self {
            origin,
            per_x: ((x.0 - origin.0) / PROBE, (x.1 - origin.1) / PROBE),
            per_y: ((y.0 - origin.0) / PROBE, (y.1 - origin.1) / PROBE),
            size: (w as f32, h as f32),
        })
    }

    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (self.origin.0 + x * self.per_x.0 + y * self.per_y.0) / self.size.0,
            (self.origin.1 + x * self.per_x.1 + y * self.per_y.1) / self.size.1,
        )
    }

    /// `(x, y, w, h)` of a user-space rect on the displayed page, clamped to it.
    fn rect(&self, r: &PdfRect) -> (f32, f32, f32, f32) {
        let corners = [
            self.point(r.left().value, r.bottom().value),
            self.point(r.right().value, r.bottom().value),
            self.point(r.right().value, r.top().value),
            self.point(r.left().value, r.top().value),
        ];
        let (mut x0, mut y0, mut x1, mut y1) = (1f32, 1f32, 0f32, 0f32);
        for (x, y) in corners {
            x0 = x0.min(x.clamp(0.0, 1.0));
            y0 = y0.min(y.clamp(0.0, 1.0));
            x1 = x1.max(x.clamp(0.0, 1.0));
            y1 = y1.max(y.clamp(0.0, 1.0));
        }
        (x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }
}

/// A bookmark, flattened depth-first: `(title, depth, 0-based page)`.
pub(crate) fn bookmarks(
    doc: &Document,
    max_items: usize,
    max_depth: usize,
) -> Vec<(String, usize, Option<usize>)> {
    fn walk(
        first: Option<PdfBookmark<'_>>,
        level: usize,
        max_items: usize,
        max_depth: usize,
        out: &mut Vec<(String, usize, Option<usize>)>,
    ) {
        let mut next = first;
        while let Some(bookmark) = next {
            if out.len() >= max_items {
                return;
            }
            let page = bookmark
                .destination()
                .and_then(|d| d.page_index().ok())
                .or_else(|| {
                    bookmark.action().and_then(|a| {
                        a.as_local_destination_action()
                            .and_then(|l| l.destination().ok())
                            .and_then(|d| d.page_index().ok())
                    })
                })
                .and_then(|i| usize::try_from(i).ok());
            let title = bookmark.title().unwrap_or_default().trim().to_string();
            out.push((title, level, page));
            if level + 1 < max_depth {
                walk(bookmark.first_child(), level + 1, max_items, max_depth, out);
            }
            next = bookmark.next_sibling();
        }
    }
    let _guard = lock();
    let mut out = Vec::new();
    walk(
        doc.doc.bookmarks().root(),
        0,
        max_items,
        max_depth,
        &mut out,
    );
    out
}

/// Where a link annotation leads.
pub(crate) enum RawLinkTarget {
    Page(usize),
    Uri(String),
}

/// Every page's link annotations: normalized `(x, y, w, h)` and target.
pub(crate) fn links(doc: &Document) -> Vec<Vec<((f32, f32, f32, f32), RawLinkTarget)>> {
    let _guard = lock();
    let pages = doc.doc.pages();
    (0..pages.len())
        .map(|index| {
            let Ok(page) = pages.get(index) else {
                return Vec::new();
            };
            let Some(map) = PageMap::new(&page) else {
                return Vec::new();
            };
            page.links()
                .iter()
                .filter_map(|link| {
                    let rect = map.rect(&link.rect().ok()?);
                    let page_of = |d: PdfDestination<'_>| {
                        d.page_index().ok().and_then(|i| usize::try_from(i).ok())
                    };
                    let target = if let Some(page) = link.destination().and_then(page_of) {
                        RawLinkTarget::Page(page)
                    } else {
                        let action = link.action()?;
                        if let Some(uri) = action.as_uri_action() {
                            RawLinkTarget::Uri(uri.uri().ok()?)
                        } else {
                            RawLinkTarget::Page(
                                action
                                    .as_local_destination_action()?
                                    .destination()
                                    .ok()
                                    .and_then(page_of)?,
                            )
                        }
                    };
                    Some((rect, target))
                })
                .collect()
        })
        .collect()
}

/// Page `index`'s characters in reading order with their normalized boxes;
/// whitespace (including PDFium's generated word and line breaks) comes back
/// as a single space. `None` if the page doesn't exist.
#[cfg(feature = "markup")]
pub(crate) fn page_chars(
    doc: &Document,
    index: usize,
) -> Option<Vec<(String, (f32, f32, f32, f32))>> {
    let _guard = lock();
    let page = doc
        .doc
        .pages()
        .get(PdfPageIndex::try_from(index).ok()?)
        .ok()?;
    let map = PageMap::new(&page)?;
    let text = page.text().ok()?;
    let mut out: Vec<(String, (f32, f32, f32, f32))> = Vec::new();
    for ch in text.chars().iter() {
        let Some(s) = ch.unicode_string().filter(|s| !s.is_empty()) else {
            continue;
        };
        if s.chars().all(char::is_whitespace) {
            // No reliable box: a hairline after the previous glyph.
            let (x, y, w, h) = out.last().map(|(_, r)| *r).unwrap_or_default();
            out.push((" ".to_string(), (x + w, y, 0.001, h)));
            continue;
        }
        let Ok(bounds) = ch.tight_bounds().or_else(|_| ch.loose_bounds()) else {
            continue;
        };
        out.push((s, map.rect(&bounds)));
    }
    Some(out)
}
