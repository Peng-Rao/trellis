use std::ffi::c_void;
use std::path::Path;
use std::ptr::NonNull;

use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSColorSpace};
use objc2_core_foundation::{CFRetained, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGBitmapContextCreateImage, CGColorSpace, CGContext};
use objc2_foundation::{NSDictionary, NSString, NSURL};
use objc2_pdf_kit::{PDFAnnotation, PDFDisplayBox, PDFDocument, PDFPage};
use trellis_core::import::PdfProbe;
use trellis_core::model::{Annotation, AnnotationKind};
use trellis_core::text_clean::clean_annotation_text;

fn open(path: &Path) -> Result<Retained<PDFDocument>, String> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    unsafe { PDFDocument::initWithURL(PDFDocument::alloc(), &url) }
        .ok_or_else(|| format!("{} is not a readable PDF", path.display()))
}

fn attribute(attrs: &NSDictionary, key: &str) -> String {
    let key = NSString::from_str(key);
    let key: &AnyObject = key.as_ref();
    attrs
        .objectForKey(key)
        .and_then(|v| v.downcast::<NSString>().ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

pub fn probe(path: &Path, pages: usize) -> Result<PdfProbe, String> {
    autoreleasepool(|_| {
        let doc = open(path)?;
        let (title, author) = match unsafe { doc.documentAttributes() } {
            Some(attrs) => (attribute(&attrs, "Title"), attribute(&attrs, "Author")),
            None => (String::new(), String::new()),
        };
        let count = unsafe { doc.pageCount() };
        let mut text = String::new();
        for i in 0..count.min(pages) {
            if let Some(page) = unsafe { doc.pageAtIndex(i) }
                && let Some(s) = unsafe { page.string() }
            {
                text.push_str(&s.to_string());
                text.push('\n');
            }
        }
        Ok(PdfProbe {
            title,
            author,
            text,
        })
    })
}

pub fn text(path: &Path, first: usize, count: usize) -> Result<crate::PdfText, String> {
    autoreleasepool(|_| {
        let doc = open(path)?;
        let page_count = unsafe { doc.pageCount() };
        let mut pages = Vec::new();
        for index in first..page_count.min(first.saturating_add(count)) {
            let Some(page) = (unsafe { doc.pageAtIndex(index) }) else {
                continue;
            };
            let label = unsafe { page.label() }
                .map(|s| s.to_string())
                .filter(|l| *l != (index + 1).to_string())
                .unwrap_or_default();
            let text = unsafe { page.string() }
                .map(|s| s.to_string())
                .unwrap_or_default();
            pages.push(crate::PageText { index, label, text });
        }
        Ok(crate::PdfText { page_count, pages })
    })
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

/// The annotation's colour, or `None` when it has none. objc2-pdf-kit declares
/// `-[PDFAnnotation color]` as never nil, but PDFKit returns nil for an
/// annotation without a `/C` entry, and the binding then panics.
fn annotation_color(ann: &PDFAnnotation) -> Option<Retained<NSColor>> {
    // SAFETY: `color` takes no arguments and returns an NSColor or nil.
    unsafe { objc2::msg_send![ann, color] }
}

fn hex_color(color: &NSColor) -> String {
    // PDF colors are DeviceRGB; reading them in that space keeps the values
    // the authoring app wrote.
    let rgb = color.colorUsingColorSpace(&NSColorSpace::deviceRGBColorSpace());
    let Some(rgb) = rgb else {
        return String::new();
    };
    let c = |v: CGFloat| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02X}{:02X}{:02X}",
        c(rgb.redComponent()),
        c(rgb.greenComponent()),
        c(rgb.blueComponent())
    )
}

/// The text under a markup annotation: one selection per quadrilateral, so
/// a highlight spanning lines reads in order and skips the gaps between them.
fn markup_text(page: &PDFPage, ann: &PDFAnnotation) -> String {
    let bounds = unsafe { ann.bounds() };
    let quads = unsafe { ann.quadrilateralPoints() };
    let mut rects = Vec::new();
    if let Some(quads) = quads {
        let points: Vec<CGPoint> = quads.iter().map(|v| unsafe { v.pointValue() }).collect();
        for q in points.chunks(4) {
            if q.len() < 4 {
                continue;
            }
            let xs = q.iter().map(|p| p.x);
            let ys = q.iter().map(|p| p.y);
            let (minx, maxx) = xs.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
            let (miny, maxy) = ys.fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(y), b.max(y)));
            rects.push(CGRect::new(
                CGPoint::new(bounds.origin.x + minx, bounds.origin.y + miny),
                CGSize::new(maxx - minx, maxy - miny),
            ));
        }
    }
    if rects.is_empty() {
        rects.push(bounds);
    }
    let mut parts = Vec::new();
    for r in rects {
        // A quadrilateral usually overlaps the lines above and below a little;
        // trimming its height keeps their glyphs out of the selection.
        let inset = r.size.height * 0.25;
        let r = CGRect::new(
            CGPoint::new(r.origin.x, r.origin.y + inset),
            CGSize::new(r.size.width, (r.size.height - 2.0 * inset).max(1.0)),
        );
        if let Some(sel) = unsafe { page.selectionForRect(r) }
            && let Some(s) = unsafe { sel.string() }
        {
            parts.push(s.to_string());
        }
    }
    clean_annotation_text(&parts.join("\n"))
}

pub fn annotations(
    path: &Path,
    mut progress: impl FnMut(usize, usize),
) -> Result<Vec<Annotation>, String> {
    autoreleasepool(|_| {
        let doc = open(path)?;
        let mut out = Vec::new();
        let total = unsafe { doc.pageCount() };
        for index in 0..total {
            progress(index, total);
            let Some(page) = (unsafe { doc.pageAtIndex(index) }) else {
                continue;
            };
            let label = unsafe { page.label() }
                .map(|s| s.to_string())
                .unwrap_or_default();
            // Physical page numbers that merely restate the index add nothing.
            let label = if label == (index + 1).to_string() {
                String::new()
            } else {
                label
            };
            let mut on_page = Vec::new();
            for ann in unsafe { page.annotations() }.iter() {
                let Some(subtype) = (unsafe { ann.r#type() }) else {
                    continue;
                };
                let Some(kind) = kind_of(&subtype.to_string()) else {
                    continue;
                };
                let bounds = unsafe { ann.bounds() };
                let contents = unsafe { ann.contents() }
                    .map(|s| s.to_string().trim().to_string())
                    .unwrap_or_default();
                let color = annotation_color(&ann)
                    .map(|c| hex_color(&c))
                    .unwrap_or_default();
                let (text, comment) = match kind {
                    AnnotationKind::Text | AnnotationKind::FreeText => (contents, String::new()),
                    AnnotationKind::Square | AnnotationKind::Circle => (String::new(), contents),
                    _ => {
                        let text = markup_text(&page, &ann);
                        // Some apps copy the highlighted text into the note.
                        let comment = if contents == text {
                            String::new()
                        } else {
                            contents
                        };
                        (text, comment)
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
                        bounds.origin.x,
                        bounds.origin.y,
                        bounds.size.width,
                        bounds.size.height,
                    ],
                    text,
                    comment,
                    color,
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
    })
}

unsafe extern "C" {
    // objc2-core-graphics 0.3 does not bind the classic constructor.
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: Option<&CGColorSpace>,
        bitmap_info: u32,
    ) -> Option<NonNull<CGContext>>;
}

const PREMULTIPLIED_LAST: u32 = 1;
const MAX_SIDE: f64 = 2400.0;

/// Renders `rect` (page space) of the page at 2x, annotations included.
fn render_region(page: &PDFPage, rect: CGRect) -> Option<Vec<u8>> {
    if rect.size.width < 2.0 || rect.size.height < 2.0 {
        return None;
    }
    let scale = (2.0f64).min(MAX_SIDE / rect.size.width.max(rect.size.height));
    let width = (rect.size.width * scale).ceil() as usize;
    let height = (rect.size.height * scale).ceil() as usize;
    let space = CGColorSpace::new_device_rgb()?;
    let ctx = unsafe {
        CGBitmapContextCreate(
            std::ptr::null_mut(),
            width,
            height,
            8,
            0,
            Some(&space),
            PREMULTIPLIED_LAST,
        )
    }?;
    let ctx: CFRetained<CGContext> = unsafe { CFRetained::from_raw(ctx) };
    let media = unsafe { page.boundsForBox(PDFDisplayBox::MediaBox) };
    CGContext::set_rgb_fill_color(Some(&ctx), 1.0, 1.0, 1.0, 1.0);
    CGContext::fill_rect(
        Some(&ctx),
        CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(width as f64, height as f64),
        ),
    );
    CGContext::scale_ctm(Some(&ctx), scale, scale);
    CGContext::translate_ctm(
        Some(&ctx),
        -(rect.origin.x - media.origin.x),
        -(rect.origin.y - media.origin.y),
    );
    unsafe { page.drawWithBox_toContext(PDFDisplayBox::MediaBox, &ctx) };
    let image = CGBitmapContextCreateImage(Some(&ctx))?;
    let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
    let data = unsafe {
        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(data.to_vec())
}
