//! PDF reading through hayro (see `trellis-pdfdoc`): document info and
//! first-page text, annotations in reading order, and a PNG of the region a
//! square or circle marks.

use std::path::Path;

use image::{ImageFormat, RgbaImage};
use trellis_core::import::PdfProbe;
use trellis_core::model::{Annotation, AnnotationKind, OutlineEntry};
use trellis_core::text_clean::clean_annotation_text;
use trellis_pdfdoc::{Document, OpenError, RawAnnotation, Rect};

/// The longest side of a region image, in pixels.
const MAX_SIDE: f64 = 2400.0;

fn open(path: &Path) -> Result<Document, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    trellis_pdfdoc::open(bytes, "").map_err(|e| match e {
        OpenError::Locked => format!("{} is password-protected", path.display()),
        OpenError::Invalid(why) => format!("{} is not a readable PDF: {why}", path.display()),
    })
}

pub fn probe(path: &Path, pages: usize) -> Result<PdfProbe, String> {
    let doc = open(path)?;
    let info = doc.info();
    let mut text = String::new();
    for index in 0..pages.min(doc.page_count()) {
        text.push_str(&doc.page_text(index));
        text.push('\n');
    }
    Ok(PdfProbe {
        title: info.title,
        author: info.author,
        text,
    })
}

pub fn text(path: &Path, first: usize, count: usize) -> Result<crate::PdfText, String> {
    let doc = open(path)?;
    let page_count = doc.page_count();
    let pages = (first..first.saturating_add(count).min(page_count))
        .map(|index| crate::PageText {
            index,
            label: doc.page_label(index),
            text: doc.page_text(index),
        })
        .collect();
    Ok(crate::PdfText { page_count, pages })
}

pub fn outline(path: &Path) -> Result<Vec<OutlineEntry>, String> {
    let items = open(path)?.outline(10_000, 32).into_iter();
    Ok(items
        .filter_map(|i| {
            Some(OutlineEntry {
                title: i.title,
                level: i.level as u32,
                page: i.page? as u32,
            })
        })
        .collect())
}

fn kind_of(subtype: &str) -> Option<AnnotationKind> {
    Some(match subtype {
        "Highlight" => AnnotationKind::Highlight,
        "Underline" => AnnotationKind::Underline,
        "StrikeOut" => AnnotationKind::StrikeOut,
        "Text" => AnnotationKind::Text,
        "FreeText" => AnnotationKind::FreeText,
        "Square" => AnnotationKind::Square,
        "Circle" => AnnotationKind::Circle,
        _ => return None,
    })
}

/// The text under a markup annotation: one box per quadrilateral, so a
/// highlight spanning lines reads in order and skips the gaps between them.
fn markup_text(doc: &Document, index: usize, raw: &RawAnnotation) -> String {
    let boxes = if raw.quads.is_empty() {
        std::slice::from_ref(&raw.display)
    } else {
        raw.quads.as_slice()
    };
    // A quadrilateral usually overlaps the lines above and below a little;
    // trimming its height keeps their glyphs out.
    let trimmed: Vec<Rect> = boxes
        .iter()
        .map(|r| {
            let inset = r.height() * 0.25;
            Rect::new(r.x0, r.y0 + inset, r.x1, r.y1 - inset)
        })
        .collect();
    let parts: Vec<String> = doc
        .text_in(index, &trimmed)
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect();
    clean_annotation_text(&parts.join("\n"))
}

pub fn annotations(
    path: &Path,
    mut progress: impl FnMut(usize, usize),
) -> Result<Vec<Annotation>, String> {
    let doc = open(path)?;
    let total = doc.page_count();
    let mut out = Vec::new();
    for index in 0..total {
        progress(index, total);
        let label = doc.page_label(index);
        let mut on_page = Vec::new();
        for raw in doc.annotations(index) {
            let Some(kind) = kind_of(&raw.subtype) else {
                continue;
            };
            let (text, comment) = match kind {
                AnnotationKind::Text | AnnotationKind::FreeText => {
                    (raw.contents.clone(), String::new())
                }
                AnnotationKind::Square | AnnotationKind::Circle => {
                    (String::new(), raw.contents.clone())
                }
                _ => {
                    let quoted = markup_text(&doc, index, &raw);
                    // Some apps copy the highlighted text into the note.
                    let comment = if raw.contents == quoted {
                        String::new()
                    } else {
                        raw.contents.clone()
                    };
                    (quoted, comment)
                }
            };
            let image_png = if kind.is_region() {
                render_region(&doc, index, raw.display)
            } else {
                None
            };
            on_page.push(Annotation {
                kind,
                page_index: index as u32,
                page_label: label.clone(),
                rect: raw.rect,
                text,
                comment,
                // A markup's own colour; a box or circle without a border
                // colour is known by its fill.
                color: raw.color.or(raw.interior).unwrap_or_default(),
                image_png,
            });
        }
        // Top of the page first (PDF space grows upwards), then left to right.
        on_page.sort_by(|a, b| {
            let top_a = a.rect[1] + a.rect[3];
            let top_b = b.rect[1] + b.rect[3];
            top_b
                .total_cmp(&top_a)
                .then(a.rect[0].total_cmp(&b.rect[0]))
        });
        out.extend(on_page);
    }
    progress(total, total);
    Ok(out)
}

/// Renders `rect` (display points) of the page at up to 2x, annotations
/// included, as a PNG.
fn render_region(doc: &Document, index: usize, rect: Rect) -> Option<Vec<u8>> {
    let longest = rect.width().max(rect.height());
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return None;
    }
    let scale = 2f64.min(MAX_SIDE / longest) as f32;
    let region = doc.render_region(index, rect, scale)?;
    let image = RgbaImage::from_raw(region.width, region.height, region.rgba)?;
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner())
}
