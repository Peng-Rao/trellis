//! PDF reading through Google's PDFium: document info and first-page text,
//! annotations in reading order, and a PNG of the region a square or circle
//! marks.

use std::path::Path;

use image::{ImageFormat, RgbaImage};
use trellis_core::import::PdfProbe;
use trellis_core::model::{Annotation, AnnotationKind};
use trellis_core::text_clean::clean_annotation_text;
use trellis_pdfium::pdfium_render::prelude::*;
use trellis_pdfium::{lock, pdfium};

use crate::annot_colors::RawColors;

const MAX_SIDE: f32 = 2400.0;

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Opens the PDF from its bytes, as the viewer does, rather than through
/// pdfium-render's streaming file loader.
fn load(path: &Path, bytes: Vec<u8>) -> Result<PdfDocument<'static>, String> {
    pdfium()?
        .load_pdf_from_byte_vec(bytes, None)
        .map_err(|e| format!("{} is not a readable PDF: {e:?}", path.display()))
}

fn open(path: &Path) -> Result<PdfDocument<'static>, String> {
    load(path, read(path)?)
}

pub fn probe(path: &Path, pages: usize) -> Result<PdfProbe, String> {
    let _guard = lock();
    let doc = open(path)?;
    let tag = |t| {
        doc.metadata()
            .get(t)
            .map(|tag| tag.value().trim().to_string())
            .unwrap_or_default()
    };
    let (title, author) = (
        tag(PdfDocumentMetadataTagType::Title),
        tag(PdfDocumentMetadataTagType::Author),
    );
    let mut text = String::new();
    for page in doc.pages().iter().take(pages) {
        if let Ok(t) = page.text() {
            text.push_str(&t.all());
            text.push('\n');
        }
    }
    Ok(PdfProbe {
        title,
        author,
        text,
    })
}

pub fn text(path: &Path, first: usize, count: usize) -> Result<crate::PdfText, String> {
    let _guard = lock();
    let doc = open(path)?;
    let page_count = doc.pages().len() as usize;
    let pages = doc
        .pages()
        .iter()
        .enumerate()
        .skip(first)
        .take(count)
        .map(|(index, page)| crate::PageText {
            index,
            label: page
                .label()
                .map(str::to_string)
                .filter(|l| *l != (index + 1).to_string())
                .unwrap_or_default(),
            text: page.text().map(|t| t.all()).unwrap_or_default(),
        })
        .collect();
    Ok(crate::PdfText { page_count, pages })
}

fn kind_of(t: PdfPageAnnotationType) -> Option<AnnotationKind> {
    Some(match t {
        PdfPageAnnotationType::Highlight => AnnotationKind::Highlight,
        PdfPageAnnotationType::Underline => AnnotationKind::Underline,
        PdfPageAnnotationType::Strikeout => AnnotationKind::StrikeOut,
        PdfPageAnnotationType::Text => AnnotationKind::Text,
        PdfPageAnnotationType::FreeText => AnnotationKind::FreeText,
        PdfPageAnnotationType::Square => AnnotationKind::Square,
        PdfPageAnnotationType::Circle => AnnotationKind::Circle,
        _ => return None,
    })
}

/// The text under a markup annotation: one rectangle per quadrilateral, so a
/// highlight spanning lines reads in order and skips the gaps between them.
fn markup_text(text: &PdfPageText, ann: &PdfPageAnnotation, bounds: PdfRect) -> String {
    let mut rects: Vec<PdfRect> = ann
        .attachment_points()
        .iter()
        .map(|q| q.to_rect())
        .collect();
    if rects.is_empty() {
        rects.push(bounds);
    }
    let parts: Vec<String> = rects
        .into_iter()
        .map(|r| {
            // A quadrilateral usually overlaps the lines above and below a little;
            // trimming its height keeps their glyphs out.
            let inset = r.height().value * 0.25;
            text.inside_rect(PdfRect::new_from_values(
                r.bottom().value + inset,
                r.left().value,
                (r.top().value - inset).max(r.bottom().value + inset + 1.0),
                r.right().value,
            ))
        })
        .filter(|s| !s.trim().is_empty())
        .collect();
    clean_annotation_text(&parts.join("\n"))
}

pub fn annotations(
    path: &Path,
    mut progress: impl FnMut(usize, usize),
) -> Result<Vec<Annotation>, String> {
    let _guard = lock();
    let bytes = read(path)?;
    let doc = load(path, bytes.clone())?;
    let raw = RawColors::open(doc.bindings(), bytes);
    let total = doc.pages().len().max(0) as usize;
    let mut out = Vec::new();
    for (index, page) in doc.pages().iter().enumerate() {
        progress(index, total);
        // Physical page numbers that merely restate the index add nothing.
        let label = page
            .label()
            .filter(|l| *l != (index + 1).to_string())
            .unwrap_or_default()
            .to_string();
        let text = page.text().ok();
        let mut colors = raw.as_ref().map(|r| r.page(index)).unwrap_or_default();
        let mut on_page = Vec::new();
        for (ai, ann) in page.annotations().iter().enumerate() {
            let Some(kind) = kind_of(ann.annotation_type()) else {
                continue;
            };
            let Ok(bounds) = ann.bounds() else {
                continue;
            };
            let contents = ann.contents().unwrap_or_default().trim().to_string();
            let (text_, comment) = match kind {
                AnnotationKind::Text | AnnotationKind::FreeText => (contents, String::new()),
                AnnotationKind::Square | AnnotationKind::Circle => (String::new(), contents),
                _ => {
                    let quoted = text
                        .as_ref()
                        .map(|t| markup_text(t, &ann, bounds))
                        .unwrap_or_default();
                    // Some apps copy the highlighted text into the note.
                    let comment = if contents == quoted {
                        String::new()
                    } else {
                        contents
                    };
                    (quoted, comment)
                }
            };
            let image_png = if kind.is_region() {
                render_region(&page, bounds)
            } else {
                None
            };
            on_page.push(Annotation {
                kind,
                page_index: index as u32,
                page_label: label.clone(),
                rect: [
                    bounds.left().value as f64,
                    bounds.bottom().value as f64,
                    bounds.width().value as f64,
                    bounds.height().value as f64,
                ],
                text: text_,
                comment,
                color: colors
                    .get_mut(ai)
                    .map(|c| std::mem::take(c).for_kind(kind))
                    .unwrap_or_default(),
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

/// Renders `rect` (page space) of the page at up to 2x, annotations included,
/// as a PNG.
fn render_region(page: &PdfPage, rect: PdfRect) -> Option<Vec<u8>> {
    let (rw, rh) = (rect.width().value, rect.height().value);
    if rw < 2.0 || rh < 2.0 {
        return None;
    }
    let scale = 2f32.min(MAX_SIDE / rw.max(rh));
    let w = (page.width().value * scale).round() as Pixels;
    let h = (page.height().value * scale).round() as Pixels;
    let config = PdfRenderConfig::new()
        .set_target_size(w, h)
        .set_format(PdfBitmapFormat::BGRA)
        .set_reverse_byte_order(false)
        .set_clear_color(PdfColor::WHITE)
        .render_annotations(true);
    // The region's corners in the rendered bitmap; PDFium handles the page box
    // offset and rotation.
    let corner = |x: f32, y: f32| {
        page.points_to_pixels(PdfPoints::new(x), PdfPoints::new(y), &config)
            .ok()
    };
    let (ax, ay) = corner(rect.left().value, rect.bottom().value)?;
    let (bx, by) = corner(rect.right().value, rect.top().value)?;
    let bitmap = page.render_with_config(&config).ok()?;
    let (bw, bh) = (bitmap.width(), bitmap.height());
    let (x0, x1) = (ax.min(bx).clamp(0, bw), ax.max(bx).clamp(0, bw));
    let (y0, y1) = (ay.min(by).clamp(0, bh), ay.max(by).clamp(0, bh));
    if x1 - x0 < 2 || y1 - y0 < 2 {
        return None;
    }
    let raw = bitmap.as_raw_bytes();
    let stride = raw.len() / bh as usize;
    let mut rgba = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
    for y in y0..y1 {
        let row = &raw[y as usize * stride..];
        for x in x0..x1 {
            let p = &row[x as usize * 4..x as usize * 4 + 4];
            rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
    }
    let image = RgbaImage::from_raw((x1 - x0) as u32, (y1 - y0) as u32, rgba)?;
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner())
}
