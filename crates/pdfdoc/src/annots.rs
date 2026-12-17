//! A page's annotations as the PDF states them: type, box, the
//! quadrilaterals a markup annotation covers, its note and its colours.

use hayro::hayro_syntax::object::{Array, Dict, Name, Rect as PdfRect, String as PdfString};
use hayro::kurbo::{Point, Rect};

use crate::{Document, strings};

/// One annotation, before Trellis decides what it means.
#[derive(Debug, Clone, PartialEq)]
pub struct RawAnnotation {
    /// `/Subtype`: "Highlight", "Square", "Text", …
    pub subtype: String,
    /// `/Rect` in PDF user space: x, y (bottom-left), width, height.
    pub rect: [f64; 4],
    /// `/Rect` in display points.
    pub display: Rect,
    /// `/QuadPoints`, one display-point box per quadrilateral; empty when the
    /// annotation has none.
    pub quads: Vec<Rect>,
    /// `/Contents`: the note, or a text annotation's text.
    pub contents: String,
    /// `/C` as `#RRGGBB`: a markup's colour, a box's border.
    pub color: Option<String>,
    /// `/IC` as `#RRGGBB`: a box's or circle's fill.
    pub interior: Option<String>,
}

/// `#RRGGBB` from a colour array: grey, RGB or CMYK, each 0–1. An empty
/// array means transparent, which is no colour.
fn hex(array: Option<Array<'_>>) -> Option<String> {
    let c: Vec<f32> = array?.iter::<f32>().collect();
    let (r, g, b) = match c.as_slice() {
        [k] => (*k, *k, *k),
        [r, g, b] => (*r, *g, *b),
        [c, m, y, k] => (
            (1. - c) * (1. - k),
            (1. - m) * (1. - k),
            (1. - y) * (1. - k),
        ),
        _ => return None,
    };
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(format!("#{:02X}{:02X}{:02X}", byte(r), byte(g), byte(b)))
}

impl Document {
    /// Page `index`'s annotations in the order the PDF lists them, links and
    /// form widgets left out.
    pub fn annotations(&self, index: usize) -> Vec<RawAnnotation> {
        let Some(page) = self.page(index) else {
            return Vec::new();
        };
        let Some(annots) = page.raw().get::<Array<'_>>("Annots") else {
            return Vec::new();
        };
        let to_display = Self::to_display(page);
        annots
            .iter::<Dict<'_>>()
            .filter_map(|a| {
                let subtype = a.get::<Name<'_>>("Subtype")?.as_str().to_string();
                if matches!(subtype.as_str(), "Link" | "Widget" | "Popup") {
                    return None;
                }
                let r = a.get::<PdfRect>("Rect")?;
                let r = Rect::new(r.x0, r.y0, r.x1, r.y1).abs();
                let quads = a
                    .get::<Array<'_>>("QuadPoints")
                    .map(|q| {
                        let v: Vec<f64> = q.iter::<f64>().collect();
                        v.as_chunks::<8>()
                            .0
                            .iter()
                            .map(|c| {
                                let pts: Vec<Point> = c
                                    .as_chunks::<2>()
                                    .0
                                    .iter()
                                    .map(|[x, y]| to_display * Point::new(*x, *y))
                                    .collect();
                                crate::bounds(&pts)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Some(RawAnnotation {
                    subtype,
                    rect: [r.x0, r.y0, r.width(), r.height()],
                    display: Self::display_rect(page, r),
                    quads,
                    contents: a
                        .get::<PdfString<'_>>("Contents")
                        .map(|s| strings::decode(s.as_bytes()).trim().to_string())
                        .unwrap_or_default(),
                    color: hex(a.get::<Array<'_>>("C")),
                    interior: hex(a.get::<Array<'_>>("IC")),
                })
            })
            .collect()
    }
}
