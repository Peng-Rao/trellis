//! PDF reading through Apple's PDFKit: document info and first-page text for
//! metadata detection, annotation extraction, and rendering of annotated
//! regions. Also Quick Look previews.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub mod quicklook;
#[cfg(target_os = "macos")]
pub mod reader;

use std::path::Path;

use trellis_core::import::PdfProbe;
use trellis_core::model::Annotation;

/// Reads the document's title and author and the text of its first `pages`.
pub fn probe(path: &Path, pages: usize) -> Result<PdfProbe, String> {
    #[cfg(target_os = "macos")]
    {
        macos::probe(path, pages)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, pages);
        Err("PDF reading needs macOS".into())
    }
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
    #[cfg(target_os = "macos")]
    {
        macos::annotations(path, progress)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, progress);
        Err("PDF reading needs macOS".into())
    }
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

/// Writes a small annotated PDF, for tests here and in the app.
#[doc(hidden)]
pub fn write_test_pdf(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::write_test_pdf(path)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        Err("needs macOS".into())
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use trellis_core::model::AnnotationKind;

    #[test]
    fn extracts_annotations_and_region_images() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.pdf");
        super::write_test_pdf(&path).unwrap();
        let probe = super::probe(&path, 2).unwrap();
        assert!(
            probe.text.contains("doi:10.1145/359340.359342"),
            "{}",
            probe.text
        );
        assert_eq!(probe.title, "A method for obtaining digital signatures");

        let mut pages = Vec::new();
        let anns = super::annotations_with_progress(&path, |done, total| pages.push((done, total)))
            .unwrap();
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
    }
}
