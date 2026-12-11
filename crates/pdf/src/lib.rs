//! PDF reading: document info and first-page text for metadata detection,
//! annotation extraction, and rendering of annotated regions. macOS reads PDFs
//! through Apple's PDFKit and previews them with Quick Look; Linux and Windows
//! read them through PDFium, which Trellis ships beside the app.

#[cfg(target_os = "macos")]
mod macos;
// Built everywhere so its tests also run on macOS.
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod pdfium;
#[cfg(target_os = "macos")]
pub mod quicklook;

use std::path::Path;

use trellis_core::import::PdfProbe;
use trellis_core::model::Annotation;

#[cfg(target_os = "macos")]
use macos as backend;
#[cfg(not(target_os = "macos"))]
use pdfium as backend;

/// Runs `read` and turns a panic inside it into an error. PDFKit, PDFium and
/// their Rust bindings meet every kind of PDF; one that trips them must fail
/// that file, not take the app down.
fn guarded<T>(path: &Path, read: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).unwrap_or_else(|panic| {
        let why = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown error".into());
        Err(format!("couldn’t read {}: {why}", path.display()))
    })
}

/// Reads the document's title and author and the text of its first `pages`.
pub fn probe(path: &Path, pages: usize) -> Result<PdfProbe, String> {
    guarded(path, || backend::probe(path, pages))
}

/// The text of some of a document's pages.
#[derive(Debug, Clone, Default)]
pub struct PdfText {
    /// Pages in the whole document.
    pub page_count: usize,
    pub pages: Vec<PageText>,
}

#[derive(Debug, Clone, Default)]
pub struct PageText {
    /// 0-based.
    pub index: usize,
    /// The page's printed label ("iv", "235"), when it differs from index + 1.
    pub label: String,
    pub text: String,
}

/// The text of pages `first..first + count` (0-based; clamped to the document).
pub fn text(path: &Path, first: usize, count: usize) -> Result<PdfText, String> {
    guarded(path, || backend::text(path, first, count))
}

/// Every supported annotation in the document, in reading order. Square and
/// circle annotations carry a PNG of the region they mark.
pub fn annotations(path: &Path) -> Result<Vec<Annotation>, String> {
    annotations_with_progress(path, |_, _| {})
}

/// Reports pages scanned and total pages while extracting annotations.
pub fn annotations_with_progress(
    path: &Path,
    progress: impl FnMut(usize, usize),
) -> Result<Vec<Annotation>, String> {
    guarded(path, || backend::annotations(path, progress))
}

/// The file's modification time, which decides whether annotations are stale.
pub fn mtime(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let secs = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(secs as i64)
}

/// Writes a one-page PDF with a title line, a DOI, a blue box, and three
/// annotations: a highlight with a note, a square, and a sticky note. Used by
/// the tests here and by `trellis seed-demo`.
#[doc(hidden)]
pub fn write_test_pdf(path: &Path) -> Result<(), String> {
    let content = "BT /F1 12 Tf 72 700 Td (A method for obtaining digital signatures and public-key cryptosystems) Tj ET\n\
                   BT /F1 10 Tf 72 680 Td (doi:10.1145/359340.359342) Tj ET\n\
                   0.2 0.4 0.8 rg 72 400 200 150 re f\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R /Annots [7 0 R 8 0 R 9 0 R] >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
        "<< /Title (A method for obtaining digital signatures) /Author (R. L. Rivest) >>".to_string(),
        "<< /Type /Annot /Subtype /Highlight /Rect [70 696 540 712] /QuadPoints [70 712 540 712 70 696 540 696] /C [1 1 0] /Contents (Key idea) /P 3 0 R >>".to_string(),
        "<< /Type /Annot /Subtype /Square /Rect [62 390 282 560] /C [0 1 0] /P 3 0 R >>".to_string(),
        "<< /Type /Annot /Subtype /Text /Rect [300 300 320 320] /C [1 0 0] /Contents (Remember this) /P 3 0 R >>".to_string(),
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
    std::fs::write(path, pdf).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use trellis_core::import::PdfProbe;
    use trellis_core::model::{Annotation, AnnotationKind};

    type Probe = fn(&Path, usize) -> Result<PdfProbe, String>;
    type Read = fn(&Path, &mut dyn FnMut(usize, usize)) -> Result<Vec<Annotation>, String>;
    type Text = fn(&Path, usize, usize) -> Result<super::PdfText, String>;

    fn check(probe: Probe, read: Read, text: Text) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.pdf");
        super::write_test_pdf(&path).unwrap();
        let info = probe(&path, 2).unwrap();
        assert!(
            info.text.contains("doi:10.1145/359340.359342"),
            "{}",
            info.text
        );
        assert_eq!(info.title, "A method for obtaining digital signatures");
        assert_eq!(info.author, "R. L. Rivest");

        let mut pages = Vec::new();
        let anns = read(&path, &mut |done, total| pages.push((done, total))).unwrap();
        assert_eq!(pages, [(0, 1), (1, 1)]);
        let kinds: Vec<_> = anns.iter().map(|a| a.kind).collect();
        assert_eq!(
            kinds,
            vec![
                AnnotationKind::Highlight,
                AnnotationKind::Square,
                AnnotationKind::Text
            ]
        );
        assert!(
            anns[0].text.contains("public-key"),
            "highlight text: {:?}",
            anns[0].text
        );
        assert_eq!(anns[0].comment, "Key idea");
        assert_eq!(anns[0].color, "#FFFF00");
        let png = anns[1].image_png.as_ref().expect("square renders an image");
        assert_eq!(&png[1..4], b"PNG");
        assert_eq!(anns[2].text, "Remember this");

        let all = text(&path, 0, 10).unwrap();
        assert_eq!(all.page_count, 1);
        assert_eq!(all.pages.len(), 1);
        assert_eq!(all.pages[0].index, 0);
        assert!(all.pages[0].text.contains("doi:10.1145/359340.359342"));
        assert!(text(&path, 5, 1).unwrap().pages.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn pdfkit_reads_info_annotations_and_region_images() {
        check(
            super::macos::probe,
            |p, f| super::macos::annotations(p, f),
            super::macos::text,
        );
    }

    #[test]
    fn a_panic_while_reading_becomes_an_error() {
        let path = Path::new("broken.pdf");
        let err = super::guarded::<()>(path, || panic!("unexpected NULL")).unwrap_err();
        assert!(
            err.contains("broken.pdf") && err.contains("unexpected NULL"),
            "{err}"
        );
    }

    /// Needs PDFium: run `script/fetch-pdfium.sh` first.
    #[test]
    fn pdfium_reads_info_annotations_and_region_images() {
        check(
            super::pdfium::probe,
            |p, f| super::pdfium::annotations(p, f),
            super::pdfium::text,
        );
    }
}
