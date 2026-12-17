//! Trellis patch: documents are read and rendered through Trellis's
//! `trellis-pdfdoc` crate, which wraps the pure-Rust `hayro` and is shared
//! with the rest of Trellis. Everything that reads a document lives here:
//! parsing, page sizes, rasterizing, and the raw material for the outline,
//! links and text layer. The viewer above it is unchanged.
//!
//! A document is `Send + Sync` and needs no lock, so the background render
//! tasks run side by side.

use std::sync::Arc;

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use trellis_pdfdoc::{LinkTarget, OpenError, Rect};

use crate::LoadError;

/// `(x, y, w, h)` on a page, each a fraction (0..1) of its width or height,
/// origin at the top left.
pub(crate) type NormBox = (f32, f32, f32, f32);

/// A parsed PDF, shared via `Arc` with the background render tasks.
pub struct Document {
    doc: trellis_pdfdoc::Document,
    /// Each page's displayed size, for normalizing positions.
    sizes: Vec<(f32, f32)>,
}

impl Document {
    /// The number of pages.
    pub fn page_count(&self) -> usize {
        self.doc.page_count()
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

pub(crate) fn parse(bytes: Arc<Vec<u8>>, password: &str) -> Result<Arc<Document>, LoadError> {
    let bytes = Arc::try_unwrap(bytes).unwrap_or_else(|shared| (*shared).clone());
    let opened = trellis_pdfdoc::guard(|| match trellis_pdfdoc::open(bytes, password) {
        Ok(doc) => Ok(Ok(doc)),
        Err(e) => Ok(Err(e)),
    })
    .map_err(|why| LoadError::Other(format!("parse PDF: {why}")))?;
    match opened {
        Ok(doc) => Ok(Arc::new(Document {
            sizes: doc.page_sizes(),
            doc,
        })),
        Err(OpenError::Locked) => Err(LoadError::Locked),
        Err(OpenError::Invalid(why)) => Err(LoadError::Other(format!("parse PDF: {why}"))),
    }
}

/// Each page's displayed `(width, height)` in points, after its `/Rotate`.
pub(crate) fn page_dims(doc: &Document) -> Vec<(f32, f32)> {
    doc.sizes.clone()
}

/// Rasterize page `idx` (0-based) at `scale` pixels per point, onto white,
/// as the BGRA image GPUI paints.
pub(crate) fn render_page(
    doc: &Document,
    idx: usize,
    scale: f32,
) -> Result<Arc<RenderImage>, String> {
    let bitmap = trellis_pdfdoc::guard(|| {
        doc.doc
            .render(idx, scale, true)
            .ok_or_else(|| format!("no page {idx}"))
    })
    .map_err(|why| format!("render page {idx}: {why}"))?;
    let mut bgra = bitmap.rgba;
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let buf = RgbaImage::from_raw(bitmap.width.max(1), bitmap.height.max(1), bgra)
        .ok_or_else(|| "bad pixel buffer".to_string())?;
    Ok(Arc::new(RenderImage::new(vec![Frame::new(buf)])))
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

/// Page `index`'s characters in reading order with their normalized boxes;
/// word and line breaks come back as a single space. `None` if the page
/// doesn't exist.
#[cfg(feature = "markup")]
pub(crate) fn page_chars(doc: &Document, index: usize) -> Option<Vec<(String, NormBox)>> {
    let glyphs = trellis_pdfdoc::guard(|| Ok(doc.doc.glyphs(index)))
        .ok()
        .flatten()?;
    Some(
        glyphs
            .into_iter()
            .map(|g| {
                let rect = doc.normalize(index, g.rect);
                (g.text, rect)
            })
            .collect(),
    )
}
