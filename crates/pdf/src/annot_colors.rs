//! Annotation colours, read through PDFium's C API: one of the three places
//! in Trellis that use `unsafe`, because pdfium-render's safe API cannot do it.
//!
//! pdfium-render 0.9.7's `stroke_color()` and `fill_color()` treat the
//! annotation handle as a page object when the annotation has an appearance
//! stream, which crashes PDFium. And PDFium itself refuses an annotation's own
//! colour (`/C`) while it has one, which is nearly always: a highlight from
//! Preview or Acrobat has an appearance stream whose first object is often
//! filled black. So the colours are read from a second copy of the document
//! that nothing else sees, with each annotation's appearance stream cleared
//! once its drawing objects have been read.
#![allow(unsafe_code)]

use trellis_core::model::AnnotationKind;
use trellis_pdfium::pdfium_render::prelude::*;

/// `FPDFANNOT_COLORTYPE_Color`: the `/C` entry.
const OWN_COLOR: u32 = 0;
/// `FPDF_ANNOT_APPEARANCEMODE_NORMAL`; clearing it clears every mode.
const NORMAL_APPEARANCE: i32 = 0;

fn hex(r: u32, g: u32, b: u32) -> String {
    format!("#{:02X}{:02X}{:02X}", r.min(255), g.min(255), b.min(255))
}

/// An annotation's colours: its own `/C` entry, and the fill and stroke of
/// the first drawing object of its appearance.
#[derive(Default)]
pub struct Colors {
    own: Option<String>,
    fill: Option<String>,
    stroke: Option<String>,
}

impl Colors {
    /// Its own colour; failing that, a highlight or note is coloured by its
    /// fill and a box, circle or line by its stroke.
    pub fn for_kind(self, kind: AnnotationKind) -> String {
        let fill_first = matches!(kind, AnnotationKind::Highlight | AnnotationKind::Text);
        let (first, second) = if fill_first {
            (self.fill, self.stroke)
        } else {
            (self.stroke, self.fill)
        };
        self.own.or(first).or(second).unwrap_or_default()
    }
}

/// A private copy of the document for reading colours, which it changes.
pub struct RawColors {
    bindings: &'static dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
    /// PDFium reads from this buffer for as long as the document is open.
    _bytes: Vec<u8>,
}

impl RawColors {
    /// Call with PDFium's lock held, as for every PDFium call.
    pub fn open(bindings: &'static dyn PdfiumLibraryBindings, bytes: Vec<u8>) -> Option<Self> {
        // SAFETY: PDFium reads `bytes` until the document closes; `bytes`
        // lives in `self`, and the document closes in `drop`, before it.
        let doc = unsafe { bindings.FPDF_LoadMemDocument64(&bytes, None) };
        (!doc.is_null()).then_some(Self {
            bindings,
            doc,
            _bytes: bytes,
        })
    }

    /// The colours of every annotation on page `index`, in PDFium's order,
    /// which is also the order `PdfPage::annotations()` iterates in.
    pub fn page(&self, index: usize) -> Vec<Colors> {
        let b = self.bindings;
        let Ok(index) = i32::try_from(index) else {
            return Vec::new();
        };
        // SAFETY: `self.doc` is open. The page handle is checked for null,
        // used only below, and closed once at the end.
        let page = unsafe { b.FPDF_LoadPage(self.doc, index) };
        if page.is_null() {
            return Vec::new();
        }
        // SAFETY: `page` is a valid page handle.
        let count = unsafe { b.FPDFPage_GetAnnotCount(page) };
        let colors = (0..count)
            .map(|i| {
                // SAFETY: `i` is below the page's annotation count.
                let annot = unsafe { b.FPDFPage_GetAnnot(page, i) };
                if annot.is_null() {
                    return Colors::default();
                }
                let colors = self.annot(annot);
                // SAFETY: `annot` came from this page and is closed once.
                unsafe { b.FPDFPage_CloseAnnot(annot) };
                colors
            })
            .collect();
        // SAFETY: `page` came from `self.doc` and is closed once, after its
        // annotations.
        unsafe { b.FPDF_ClosePage(page) };
        colors
    }

    /// `annot` must be a valid annotation handle on an open page.
    fn annot(&self, annot: FPDF_ANNOTATION) -> Colors {
        let b = self.bindings;
        let mut out = Colors::default();
        // SAFETY: `annot` is valid for the length of this call.
        let objects = unsafe { b.FPDFAnnot_GetObjectCount(annot) };
        for i in 0..objects {
            // SAFETY: `i` is below the annotation's object count.
            let obj = unsafe { b.FPDFAnnot_GetObject(annot, i) };
            if obj.is_null() {
                continue;
            }
            let (mut r, mut g, mut bl, mut a) = (0, 0, 0, 0);
            if out.fill.is_none()
                // SAFETY: `obj` is a non-null object of `annot`; the
                // out-pointers are locals.
                && b.is_true(unsafe {
                    b.FPDFPageObj_GetFillColor(obj, &mut r, &mut g, &mut bl, &mut a)
                })
            {
                out.fill = Some(hex(r, g, bl));
            }
            if out.stroke.is_none()
                // SAFETY: as above.
                && b.is_true(unsafe {
                    b.FPDFPageObj_GetStrokeColor(obj, &mut r, &mut g, &mut bl, &mut a)
                })
            {
                out.stroke = Some(hex(r, g, bl));
            }
        }
        let own = || {
            let (mut r, mut g, mut bl, mut a) = (0, 0, 0, 0);
            // SAFETY: `annot` is valid; the out-pointers are locals.
            let found = b.is_true(unsafe {
                b.FPDFAnnot_GetColor(annot, OWN_COLOR, &mut r, &mut g, &mut bl, &mut a)
            });
            found.then(|| hex(r, g, bl))
        };
        // PDFium answers only once the appearance stream is gone; this copy
        // of the document is never drawn or saved.
        out.own = own().or_else(|| {
            // SAFETY: `annot` is valid; "AP" is a valid key.
            let has_appearance = b.is_true(unsafe { b.FPDFAnnot_HasKey(annot, "AP") });
            // SAFETY: `annot` is valid; a null value clears its appearance.
            let cleared = has_appearance
                && b.is_true(unsafe {
                    b.FPDFAnnot_SetAP(annot, NORMAL_APPEARANCE, std::ptr::null())
                });
            cleared.then(own).flatten()
        });
        out
    }
}

impl Drop for RawColors {
    fn drop(&mut self) {
        // SAFETY: opened in `open` and closed only here, while `_bytes`,
        // dropped after this, still holds its data.
        unsafe { self.bindings.FPDF_CloseDocument(self.doc) };
    }
}
