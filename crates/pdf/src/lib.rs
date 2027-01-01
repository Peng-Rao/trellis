//! PDF reading: document info and first-page text for metadata detection,
//! annotation extraction, and rendering of annotated regions, all through
//! hayro in pure Rust (`trellis-pdfdoc`), which the viewer also uses.
#![forbid(unsafe_code)]

mod read;

use std::path::Path;

use trellis_core::import::{self, PdfProbe};
use trellis_core::metadata;
use trellis_core::model::{Annotation, OutlineEntry, Paper};

use read as backend;

/// Runs `read` and turns a panic inside it into an error. The parser meets
/// every kind of PDF; one that trips it must fail that file, not take the app
/// down.
fn guarded<T>(path: &Path, read: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    trellis_pdfdoc::guard(read).map_err(|why| {
        if why.contains(&path.display().to_string()) {
            why
        } else {
            format!("couldn’t read {}: {why}", path.display())
        }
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

impl PageText {
    /// What the page is called: its label, or else its number.
    pub fn name(&self) -> String {
        if self.label.trim().is_empty() {
            (self.index + 1).to_string()
        } else {
            self.label.clone()
        }
    }
}

/// The text of pages `first..first + count` (0-based; clamped to the document).
pub fn text(path: &Path, first: usize, count: usize) -> Result<PdfText, String> {
    guarded(path, || backend::text(path, first, count))
}

/// The PDF's own outline (bookmarks), without the entries that open no page.
pub fn outline(path: &Path) -> Result<Vec<OutlineEntry>, String> {
    guarded(path, || backend::outline(path))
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

/// The paper an imported PDF becomes: what the file says about itself, then,
/// when `online` and it names a DOI, arXiv id, ISBN or a plausible title,
/// the record the metadata services return (`looking_up` runs just before).
/// Annotations are read separately, with [`annotations`].
pub fn paper_for_import(path: &Path, online: bool, looking_up: impl FnOnce()) -> Paper {
    let probe = probe(path, 2).unwrap_or_default();
    let mut paper = import::baseline_paper(path, &probe);
    let mut lookup = import::lookup_from_probe(&probe);
    if lookup.isbn.is_none()
        && let Some((isbn, front)) = book_isbn(path)
    {
        paper.isbn = isbn.clone();
        lookup.isbn = Some(isbn);
        append_text(&mut lookup, &front);
    }
    if online && !lookup.is_empty() {
        looking_up();
        if let Some(record) = metadata::resolve(&lookup) {
            record.apply(&mut paper, true);
        }
    }
    paper.pdf_path = Some(path.to_path_buf());
    paper
}

/// What a metadata refresh asks about `p`: the identifiers it carries, and,
/// when its PDF can be read, what the PDF says: identifiers it lacks, a
/// book's ISBN, and the first pages' text, where the right record's authors
/// are named.
pub fn refresh_lookup(p: &Paper) -> metadata::Lookup {
    let mut lookup = metadata::lookup_for(p);
    let Some(path) = p.pdf_path.as_deref().filter(|path| path.is_file()) else {
        return lookup;
    };
    let probe = probe(path, 2).unwrap_or_default();
    let found = import::lookup_from_probe(&probe);
    lookup.doi = lookup.doi.or(found.doi);
    lookup.arxiv = lookup.arxiv.or(found.arxiv);
    lookup.isbn = lookup.isbn.or(found.isbn);
    lookup.text = found.text;
    if let Some((isbn, front)) = book_isbn(path) {
        lookup.isbn.get_or_insert(isbn);
        append_text(&mut lookup, &front);
    }
    lookup
}

fn append_text(lookup: &mut metadata::Lookup, more: &str) {
    let text = lookup.text.get_or_insert_with(String::new);
    text.push('\n');
    text.push_str(more);
}

/// Below this many pages a PDF is taken for an article, not a book.
const BOOK_PAGES: usize = 40;
/// A book's ISBN is on its copyright page, a few pages after the cover.
const ISBN_PAGES: usize = 12;

/// The ISBN on a book's front pages, past the two the probe read, with those
/// pages' text: the title page names the authors.
fn book_isbn(path: &Path) -> Option<(String, String)> {
    let pages = text(path, 0, 0).ok()?.page_count;
    if pages < BOOK_PAGES {
        return None;
    }
    let front = text(path, 2, ISBN_PAGES - 2).ok()?;
    let isbn = front
        .pages
        .iter()
        .find_map(|p| trellis_core::identifiers::find_isbn(&p.text))?;
    let text = front
        .pages
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Some((isbn, text))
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

    #[test]
    fn pages_without_a_label_go_by_number() {
        let page = |label: &str| super::PageText {
            index: 3,
            label: label.into(),
            ..Default::default()
        };
        assert_eq!(page("").name(), "4");
        assert_eq!(page("iv").name(), "iv");
    }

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

    #[test]
    fn a_panic_while_reading_becomes_an_error() {
        let path = Path::new("broken.pdf");
        let err = super::guarded::<()>(path, || panic!("unexpected NULL")).unwrap_err();
        assert!(
            err.contains("broken.pdf") && err.contains("unexpected NULL"),
            "{err}"
        );
    }

    #[test]
    fn reads_info_annotations_and_region_images() {
        check(
            super::read::probe,
            |p, f| super::read::annotations(p, f),
            super::read::text,
        );
    }
}
