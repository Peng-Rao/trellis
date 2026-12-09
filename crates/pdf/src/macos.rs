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

pub(super) fn open(path: &Path) -> Result<Retained<PDFDocument>, String> {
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
                let color = hex_color(&*unsafe { ann.color() });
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

/// A one-page PDF with a title line, a DOI, a blue box, and three
/// annotations: a highlight with a note, a square, and a sticky note.
pub fn write_test_pdf(path: &Path) -> Result<(), String> {
    let content = "BT /F1 12 Tf 72 700 Td (A method for obtaining digital signatures and public-key cryptosystems) Tj ET\n\
                   BT /F1 10 Tf 72 680 Td (doi:10.1145/359340.359342) Tj ET\n\
                   0.2 0.4 0.8 rg 72 400 200 150 re f\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
        "<< /Title (A method for obtaining digital signatures) /Author (R. L. Rivest) >>".to_string(),
    ];
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
    }
    let xref = pdf.len();
    pdf.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for off in offsets {
        pdf.push_str(&format!("{off:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    ));
    std::fs::write(path, pdf).map_err(|e| e.to_string())?;

    autoreleasepool(|_| {
        let doc = open(path)?;
        let page = unsafe { doc.pageAtIndex(0) }.ok_or("no page")?;
        let make = |kind: &str, rect: CGRect, color: Retained<NSColor>, contents: &str| unsafe {
            let ann = PDFAnnotation::initWithBounds_forType_withProperties(
                PDFAnnotation::alloc(),
                rect,
                &NSString::from_str(kind),
                None,
            );
            ann.setColor(&color);
            ann.setContents(Some(&NSString::from_str(contents)));
            ann
        };
        let yellow = NSColor::colorWithDeviceRed_green_blue_alpha(1.0, 1.0, 0.0, 1.0);
        let green = NSColor::colorWithDeviceRed_green_blue_alpha(0.0, 1.0, 0.0, 1.0);
        let red = NSColor::colorWithDeviceRed_green_blue_alpha(1.0, 0.0, 0.0, 1.0);
        let highlight = make(
            "Highlight",
            CGRect::new(CGPoint::new(70.0, 696.0), CGSize::new(470.0, 16.0)),
            yellow,
            "Key idea",
        );
        let square = make(
            "Square",
            CGRect::new(CGPoint::new(62.0, 390.0), CGSize::new(220.0, 170.0)),
            green,
            "",
        );
        let note = make(
            "Text",
            CGRect::new(CGPoint::new(300.0, 300.0), CGSize::new(20.0, 20.0)),
            red,
            "Remember this",
        );
        unsafe {
            page.addAnnotation(&highlight);
            page.addAnnotation(&square);
            page.addAnnotation(&note);
        }
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        if unsafe { doc.writeToURL(&url) } {
            Ok(())
        } else {
            Err("PDFKit could not write the test PDF".to_string())
        }
    })
}
