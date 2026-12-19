//! Everything that reads a document: parsing, page sizes, rasterizing, and the
//! raw material for the outline, links and text layer.
//!
//! Pages are drawn by Rune's `PdfPreview` on macOS (CoreGraphics), and by
//! hayro through `trellis-pdfdoc` elsewhere, or when CoreGraphics refuses a
//! file (password-protected, or over its 64 MiB limit). Text, outline and
//! links always come from `trellis-pdfdoc`.
//!
//! A document is `Send + Sync` and needs no lock, so page renders run side by
//! side on worker threads.

use std::sync::Arc;

use rune::PdfPreview;
use trellis_pdfdoc::{LinkTarget, OpenError, Rect};

use crate::LoadError;

/// `(x, y, w, h)` on a page, each a fraction (0..1) of its width or height,
/// origin at the top left.
pub(crate) type NormBox = (f32, f32, f32, f32);

/// A parsed PDF, shared via `Arc` with the render workers.
pub struct Document {
    doc: trellis_pdfdoc::Document,
    /// CoreGraphics' handle on the same bytes, where it took them.
    preview: Option<PdfPreview>,
    /// Each page's displayed size, for normalizing positions.
    sizes: Vec<(f32, f32)>,
}

impl Document {
    /// The number of pages.
    pub fn page_count(&self) -> usize {
        self.doc.page_count()
    }

    /// Whether pages are drawn by the system (CoreGraphics) rather than hayro.
    pub fn system_rendered(&self) -> bool {
        self.preview.is_some()
    }

    /// `(x, y, w, h)` of a display-point rect on page `index`, as fractions
    /// of the page, clamped to it.
    fn normalize(&self, index: usize, r: Rect) -> NormBox {
        let (w, h) = self.sizes.get(index).copied().unwrap_or((1.0, 1.0));
        let (w, h) = (f64::from(w.max(1.0)), f64::from(h.max(1.0)));
        let x0 = (r.x0.min(r.x1) / w).clamp(0.0, 1.0);
        let x1 = (r.x0.max(r.x1) / w).clamp(0.0, 1.0);
        let y0 = (r.y0.min(r.y1) / h).clamp(0.0, 1.0);
        let y1 = (r.y0.max(r.y1) / h).clamp(0.0, 1.0);
        (x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32)
    }
}

pub(crate) fn parse(bytes: Vec<u8>, password: &str) -> Result<Arc<Document>, LoadError> {
    // One copy of the file, read by both CoreGraphics and hayro. CoreGraphics
    // opens only unlocked files; hayro still reads their text.
    let bytes: Arc<[u8]> = Arc::from(bytes);
    let preview = if PdfPreview::is_supported() && password.is_empty() {
        PdfPreview::open(bytes.clone()).ok()
    } else {
        None
    };
    let opened =
        trellis_pdfdoc::guard(
            || match trellis_pdfdoc::open_shared(bytes.clone(), password) {
                Ok(doc) => Ok(Ok(doc)),
                Err(e) => Ok(Err(e)),
            },
        )
        .map_err(|why| LoadError::Other(format!("parse PDF: {why}")))?;
    match opened {
        Ok(doc) => {
            // The two readers must agree on the pages, or positions would drift.
            let preview = preview.filter(|p| p.page_count() == doc.page_count());
            Ok(Arc::new(Document {
                sizes: doc.page_sizes(),
                preview,
                doc,
            }))
        }
        Err(OpenError::Locked) => Err(LoadError::Locked),
        Err(OpenError::Invalid(why)) => Err(LoadError::Other(format!("parse PDF: {why}"))),
    }
}

/// Each page's displayed `(width, height)` in points, after its `/Rotate`.
pub(crate) fn page_dims(doc: &Document) -> Vec<(f32, f32)> {
    doc.sizes.clone()
}

/// A rasterized page: straight-alpha RGBA, composited onto white.
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Rasterize page `idx` (0-based) so its longer edge is `max_edge` pixels.
pub(crate) fn render_page(doc: &Document, idx: usize, max_edge: u32) -> Result<Bitmap, String> {
    let max_edge = max_edge.clamp(16, PdfPreview::MAX_EDGE_PX);
    if let Some(preview) = &doc.preview {
        match preview.rasterize(idx, max_edge) {
            Ok(page) => {
                return Ok(Bitmap {
                    width: page.width,
                    height: page.height,
                    rgba: page.rgba,
                });
            }
            Err(e) => tracing::debug!("CoreGraphics could not draw page {idx}: {e}"),
        }
    }
    let (w, h) = doc
        .sizes
        .get(idx)
        .copied()
        .ok_or_else(|| format!("no page {idx}"))?;
    let scale = max_edge as f32 / w.max(h).max(1.0);
    let bitmap = trellis_pdfdoc::guard(|| {
        doc.doc
            .render(idx, scale, true)
            .ok_or_else(|| format!("no page {idx}"))
    })
    .map_err(|why| format!("render page {idx}: {why}"))?;
    Ok(Bitmap {
        width: bitmap.width.max(1),
        height: bitmap.height.max(1),
        rgba: bitmap.rgba,
    })
}

/// A bookmark, flattened depth-first: `(title, depth, 0-based page)`.
pub(crate) fn bookmarks(
    doc: &Document,
    max_items: usize,
    max_depth: usize,
) -> Vec<(String, usize, Option<usize>)> {
    trellis_pdfdoc::guard(|| Ok(doc.doc.outline(max_items, max_depth)))
        .unwrap_or_default()
        .into_iter()
        .map(|item| (item.title, item.level, item.page))
        .collect()
}

/// Where a link annotation leads.
pub(crate) enum RawLinkTarget {
    Page(usize),
    Uri(String),
}

/// Every page's link annotations: normalized `(x, y, w, h)` and target.
pub(crate) fn links(doc: &Document) -> Vec<Vec<(NormBox, RawLinkTarget)>> {
    (0..doc.page_count())
        .map(|index| {
            trellis_pdfdoc::guard(|| Ok(doc.doc.links(index)))
                .unwrap_or_default()
                .into_iter()
                .map(|link| {
                    let target = match link.target {
                        LinkTarget::Page(p) => RawLinkTarget::Page(p),
                        LinkTarget::Uri(u) => RawLinkTarget::Uri(u),
                    };
                    (doc.normalize(index, link.rect), target)
                })
                .collect()
        })
        .collect()
}

/// A glyph cluster in reading order: its text, normalized box, and whether
/// it is the break between two lines.
pub(crate) struct Char {
    pub text: String,
    pub rect: NormBox,
    pub line_break: bool,
}

/// Page `index`'s characters in reading order with their normalized boxes;
/// word breaks come back as a space. `None` if the page doesn't exist.
pub(crate) fn page_chars(doc: &Document, index: usize) -> Option<Vec<Char>> {
    let glyphs = trellis_pdfdoc::guard(|| Ok(doc.doc.glyphs(index)))
        .ok()
        .flatten()?;
    Some(
        glyphs
            .into_iter()
            .map(|g| Char {
                rect: doc.normalize(index, g.rect),
                text: g.text,
                line_break: g.line_break,
            })
            .collect(),
    )
}
