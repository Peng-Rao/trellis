//! PDFs read and rendered with [hayro], in pure Rust. The PDF viewer and
//! Trellis's own PDF reading (metadata, annotations, region images) both go
//! through here, so they agree on page geometry and text.
//!
//! Every position this crate hands out is in *display points*: the page as it
//! is shown, after its crop box and `/Rotate`, with the origin at the top left
//! and one unit per PDF point. [`Document::page_sizes`] gives each page's size
//! in that space, so a caller normalizes by dividing.
//!
//! A [`Document`] is `Send + Sync` and needs no lock: the viewer renders pages
//! on several threads at once.
#![forbid(unsafe_code)]

mod annots;
mod nav;
mod strings;
mod text;

use std::collections::HashMap;
use std::sync::OnceLock;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::object::ObjRef;
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::kurbo::{Affine, Point};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

pub use annots::RawAnnotation;
pub use hayro::kurbo::Rect;
pub use nav::{Link, LinkTarget, OutlineItem};
pub use text::Glyph;

/// Why a PDF could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// The file is encrypted and the password is missing or wrong.
    Locked,
    /// Not a PDF hayro can read, or encrypted in a way it does not support.
    Invalid(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Locked => f.write_str("the PDF is password-protected"),
            OpenError::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for OpenError {}

/// The document's own title and author, from its info dictionary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    pub title: String,
    pub author: String,
}

/// A rendered page: `width × height` pixels of RGBA, opaque, row by row.
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// An open PDF.
pub struct Document {
    pdf: Pdf,
    /// Each page object's 0-based index, for destinations that name a page by
    /// reference.
    page_index: HashMap<ObjRef, usize>,
    labels: OnceLock<Vec<String>>,
}

/// Opens a PDF from its bytes. An empty `password` opens an unencrypted file,
/// or one encrypted with an empty user password.
pub fn open(bytes: Vec<u8>, password: &str) -> Result<Document, OpenError> {
    open_data(bytes.into(), password)
}

/// The bytes of a PDF shared with someone else (the reader's system renderer),
/// so the file is held in memory once.
struct Shared(std::sync::Arc<[u8]>);

impl AsRef<[u8]> for Shared {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// [`open`] on bytes shared with other readers of the same file.
pub fn open_shared(bytes: std::sync::Arc<[u8]>, password: &str) -> Result<Document, OpenError> {
    open_data(std::sync::Arc::new(Shared(bytes)).into(), password)
}

fn open_data(bytes: hayro::hayro_syntax::PdfData, password: &str) -> Result<Document, OpenError> {
    let pdf = match Pdf::new_with_password(bytes, password) {
        Ok(pdf) => pdf,
        Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected)) => {
            return Err(OpenError::Locked);
        }
        Err(e) => return Err(OpenError::Invalid(e.to_string())),
    };
    let page_index = pdf
        .pages()
        .iter()
        .enumerate()
        .filter_map(|(i, page)| Some((ObjRef::from(page.raw().obj_id()?), i)))
        .collect();
    Ok(Document {
        pdf,
        page_index,
        labels: OnceLock::new(),
    })
}

/// Runs `f`, turning a panic inside hayro into an error: a PDF that trips the
/// parser must fail that file, not take the app down.
pub fn guard<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|panic| {
        let why = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown error".into());
        Err(why)
    })
}

impl Document {
    pub fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    fn page(&self, index: usize) -> Option<&Page<'_>> {
        self.pdf.pages().get(index)
    }

    /// Every page's displayed size, in order.
    pub fn page_sizes(&self) -> Vec<(f32, f32)> {
        self.pdf
            .pages()
            .iter()
            .map(Page::render_dimensions)
            .collect()
    }

    /// Maps PDF user space (bottom-left origin, before `/Rotate`) to display
    /// points.
    pub(crate) fn to_display(page: &Page<'_>) -> Affine {
        page.initial_transform(true).to_kurbo()
    }

    /// Display-point bounds of a user-space rectangle.
    pub(crate) fn display_rect(page: &Page<'_>, r: Rect) -> Rect {
        let m = Self::to_display(page);
        let corners = [
            m * Point::new(r.x0, r.y0),
            m * Point::new(r.x1, r.y0),
            m * Point::new(r.x1, r.y1),
            m * Point::new(r.x0, r.y1),
        ];
        bounds(&corners)
    }

    pub fn info(&self) -> Info {
        let meta = self.pdf.metadata();
        let text = |b: &Option<Box<[u8]>>| {
            b.as_deref()
                .map(strings::decode)
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        Info {
            title: text(&meta.title),
            author: text(&meta.author),
        }
    }

    /// Page `index`'s printed label ("iv", "235"); empty when the document
    /// defines none or the label just restates `index + 1`.
    pub fn page_label(&self, index: usize) -> String {
        let labels = self.labels.get_or_init(|| nav::page_labels(self));
        labels
            .get(index)
            .filter(|l| **l != (index + 1).to_string())
            .cloned()
            .unwrap_or_default()
    }

    /// Rasterizes page `index` at `scale` pixels per point onto white, with
    /// the PDF's own annotations drawn when `annotations` is set.
    pub fn render(&self, index: usize, scale: f32, annotations: bool) -> Option<Bitmap> {
        use hayro::hayro_interpret::RenderContent;
        let page = self.page(index)?;
        let settings = InterpreterSettings {
            render_content: if annotations {
                RenderContent::all()
            } else {
                RenderContent::PAGE
            },
            ..InterpreterSettings::default()
        };
        let cache = RenderCache::new();
        let pixmap = hayro::render(
            page,
            &cache,
            &settings,
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        // On an opaque white background, premultiplied RGBA is plain RGBA.
        Some(Bitmap {
            width: u32::from(pixmap.width()),
            height: u32::from(pixmap.height()),
            rgba: pixmap.data_as_u8_slice().to_vec(),
        })
    }

    /// Renders page `index` at `scale` and cuts out `rect` (display points).
    /// `None` if the region is degenerate or off the page.
    pub fn render_region(&self, index: usize, rect: Rect, scale: f32) -> Option<Bitmap> {
        let page = self.render(index, scale, true)?;
        let s = f64::from(scale);
        let clamp_x = |v: f64| (v * s).round().clamp(0.0, f64::from(page.width)) as u32;
        let clamp_y = |v: f64| (v * s).round().clamp(0.0, f64::from(page.height)) as u32;
        let (x0, x1) = (clamp_x(rect.x0.min(rect.x1)), clamp_x(rect.x0.max(rect.x1)));
        let (y0, y1) = (clamp_y(rect.y0.min(rect.y1)), clamp_y(rect.y0.max(rect.y1)));
        if x1 - x0 < 2 || y1 - y0 < 2 {
            return None;
        }
        let stride = page.width as usize * 4;
        let mut rgba = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
        for y in y0..y1 {
            let row = &page.rgba[y as usize * stride..];
            rgba.extend_from_slice(&row[x0 as usize * 4..x1 as usize * 4]);
        }
        Some(Bitmap {
            width: x1 - x0,
            height: y1 - y0,
            rgba,
        })
    }
}

/// The axis-aligned bounds of some points.
pub(crate) fn bounds(points: &[Point]) -> Rect {
    let mut r = Rect::new(points[0].x, points[0].y, points[0].x, points[0].y);
    for p in &points[1..] {
        r = r.union_pt(*p);
    }
    r
}
