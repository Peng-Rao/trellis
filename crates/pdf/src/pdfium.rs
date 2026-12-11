//! PDF reading through Google's PDFium, for Linux and Windows. It mirrors the
//! PDFKit reader in `macos.rs`: document info and first-page text, annotations
//! in reading order, and a PNG of the region a square or circle marks. It is
//! built on every platform so its tests also run on macOS.

use std::path::Path;

use image::{ImageFormat, RgbaImage};
use trellis_core::import::PdfProbe;
use trellis_core::model::{Annotation, AnnotationKind};
use trellis_core::text_clean::clean_annotation_text;
use trellis_pdfium::pdfium_render::prelude::*;
use trellis_pdfium::{lock, pdfium};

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

fn hex(r: u32, g: u32, b: u32) -> String {
    format!("#{:02X}{:02X}{:02X}", r.min(255), g.min(255), b.min(255))
}

/// An annotation's colours as PDFium reports them: its own `/C` entry, and
/// the fill and stroke of the first drawing object of its appearance.
#[derive(Default)]
struct Colors {
    own: Option<String>,
    fill: Option<String>,
    stroke: Option<String>,
}

impl Colors {
    /// A highlight or note is coloured by its fill; a box, circle or line by
    /// its stroke.
    fn for_kind(self, kind: AnnotationKind) -> String {
        let fill_first = matches!(kind, AnnotationKind::Highlight | AnnotationKind::Text);
        let (first, second) = if fill_first {
            (self.fill, self.stroke)
        } else {
            (self.stroke, self.fill)
        };
        self.own.or(first).or(second).unwrap_or_default()
    }
}

/// A second, raw handle on the document for reading annotation colours
/// through PDFium's C API. pdfium-render 0.9.7's `stroke_color()` and
/// `fill_color()` treat the annotation handle as a page object when the
/// annotation has an appearance stream, which crashes PDFium.
struct RawColors {
    bindings: &'static dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
    /// PDFium reads from this buffer for as long as the document is open.
    _bytes: Vec<u8>,
}

impl RawColors {
    fn open(bindings: &'static dyn PdfiumLibraryBindings, bytes: Vec<u8>) -> Option<Self> {
        // SAFETY: `bytes` is kept alive in `self` until the document closes.
        let doc = unsafe { bindings.FPDF_LoadMemDocument64(&bytes, None) };
        (!doc.is_null()).then_some(Self {
            bindings,
            doc,
            _bytes: bytes,
        })
    }

    /// The colours of every annotation on page `index`, in PDFium's order,
    /// which is also the order `PdfPage::annotations()` iterates in.
    fn page(&self, index: usize) -> Vec<Colors> {
        let b = self.bindings;
        let Ok(index) = i32::try_from(index) else {
            return Vec::new();
        };
        // SAFETY: handles come from PDFium and are closed once, below.
        unsafe {
            let page = b.FPDF_LoadPage(self.doc, index);
            if page.is_null() {
                return Vec::new();
            }
            let colors = (0..b.FPDFPage_GetAnnotCount(page))
                .map(|i| {
                    let annot = b.FPDFPage_GetAnnot(page, i);
                    if annot.is_null() {
                        return Colors::default();
                    }
                    let colors = self.annot(annot);
                    b.FPDFPage_CloseAnnot(annot);
                    colors
                })
                .collect();
            b.FPDF_ClosePage(page);
            colors
        }
    }

    unsafe fn annot(&self, annot: FPDF_ANNOTATION) -> Colors {
        let b = self.bindings;
        let (mut r, mut g, mut bl, mut a) = (0, 0, 0, 0);
        let mut out = Colors::default();
        // 0 is FPDFANNOT_COLORTYPE_Color, the `/C` entry.
        if b.is_true(unsafe { b.FPDFAnnot_GetColor(annot, 0, &mut r, &mut g, &mut bl, &mut a) }) {
            out.own = Some(hex(r, g, bl));
        }
        for i in 0..unsafe { b.FPDFAnnot_GetObjectCount(annot) } {
            let obj = unsafe { b.FPDFAnnot_GetObject(annot, i) };
            if obj.is_null() {
                continue;
            }
            if out.fill.is_none()
                && b.is_true(unsafe {
                    b.FPDFPageObj_GetFillColor(obj, &mut r, &mut g, &mut bl, &mut a)
                })
            {
                out.fill = Some(hex(r, g, bl));
            }
            if out.stroke.is_none()
                && b.is_true(unsafe {
                    b.FPDFPageObj_GetStrokeColor(obj, &mut r, &mut g, &mut bl, &mut a)
                })
            {
                out.stroke = Some(hex(r, g, bl));
            }
        }
        out
    }
}

impl Drop for RawColors {
    fn drop(&mut self) {
        // SAFETY: opened in `open`, closed once here.
        unsafe { self.bindings.FPDF_CloseDocument(self.doc) };
    }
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
