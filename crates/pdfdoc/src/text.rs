//! A page's text with each glyph's box, read by running a hayro [`Device`]
//! that records glyphs and ignores everything else; nothing is rasterized.
//!
//! PDFs rarely draw spaces: words are set apart by moving the pen. Spaces and
//! line breaks are therefore inferred from the glyphs' positions along their
//! own baseline, so rotated and vertical-ish text is read in its direction.

use hayro::hayro_interpret::font::{Glyph as HayroGlyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use hayro::kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};

use crate::Document;

/// hayro scales glyph outlines to 1000 units per em before placing them
/// (`hayro_font::UNITS_PER_EM`), so a glyph's transform maps 1000 units to one
/// em on the page.
const UNITS_PER_EM: f64 = 1000.0;
/// Where the previous glyph's advance left the pen and where the next glyph
/// starts differ by kerning (under 0.1 em) or by a word space (0.2–0.33 em,
/// a little less on a tightly justified line). More than this is a word break.
const WORD_GAP_EM: f64 = 0.15;
/// Without an advance width (Type 3 glyphs) the gap is measured between glyph
/// boxes, which also holds the side bearings: about 0.05–0.2 em between
/// letters, so the threshold is higher.
const BOX_GAP_EM: f64 = 0.3;
/// Origins further apart than this many ems across the baseline are on
/// different lines.
const LINE_SHIFT_EM: f64 = 0.5;

/// One glyph as the viewer's text layer sees it: its text (usually one
/// character, several for a ligature) and its box in display points. Word and
/// line breaks come back as `" "` with a hairline box.
#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    pub text: String,
    pub rect: Rect,
    /// A break between lines, where `text` is a space.
    pub line_break: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Space,
    LineBreak,
}

/// A glyph with the geometry needed to tell word and line breaks apart.
#[derive(Debug, Clone)]
struct Placed {
    kind: Kind,
    text: String,
    rect: Rect,
    origin: Point,
    /// Unit vector along the baseline, in display space.
    dir: Vec2,
    /// One em, in display points.
    em: f64,
    /// How far the glyph moves the pen along `dir`, in display points, when
    /// the font says.
    advance: Option<f64>,
}

impl Placed {
    /// The extent of the box along `dir`.
    fn span(&self, dir: Vec2) -> (f64, f64) {
        let r = self.rect;
        let proj = [
            Point::new(r.x0, r.y0),
            Point::new(r.x1, r.y0),
            Point::new(r.x1, r.y1),
            Point::new(r.x0, r.y1),
        ]
        .map(|p| p.to_vec2().dot(dir));
        (
            proj.iter().copied().fold(f64::INFINITY, f64::min),
            proj.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        )
    }
}

/// Records every glyph drawn, including invisible ones: that is the text
/// layer of a scanned page with OCR.
struct Collector {
    glyphs: Vec<Placed>,
}

impl<'a> Device<'a> for Collector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            self.record(glyph, props.transform * glyph.transform());
        }
    }
}

impl Collector {
    fn record(&mut self, glyph: &HayroGlyph<'_>, m: Affine) {
        let text = match glyph.as_unicode() {
            Some(BfString::Char(c)) => c.to_string(),
            Some(BfString::String(s)) => s,
            // Without Unicode the glyph cannot be searched or quoted.
            None => return,
        };
        let origin = m * Point::ORIGIN;
        let along = (m * Point::new(UNITS_PER_EM, 0.0)) - origin;
        let up = (m * Point::new(0.0, UNITS_PER_EM)) - origin;
        let em = up.hypot().max(along.hypot());
        if !em.is_finite() || em <= 0.0 {
            return;
        }
        let dir = along.normalize();
        let dir = if dir.is_finite() {
            dir
        } else {
            Vec2::new(1.0, 0.0)
        };
        // The pen's move across this glyph, in display space.
        let advance_vec = match glyph {
            HayroGlyph::Outline(o) => o.advance_width(),
            HayroGlyph::Type3(_) => None,
        }
        .map(|w| (m * Point::new(f64::from(w), 0.0)) - origin)
        .filter(|v| v.is_finite() && v.hypot() > 0.0);
        let advance = advance_vec.map(Vec2::hypot);
        if text.chars().all(char::is_whitespace) {
            // The PDF's own space: a real word boundary, with no outline. Its
            // box spans the text's height, as a letter's would, so a
            // selection or highlight across the line takes it in.
            let width = advance_vec.unwrap_or(along * 0.25);
            self.glyphs.push(Placed {
                kind: Kind::Space,
                text: " ".into(),
                rect: crate::bounds(&[
                    origin,
                    origin + width,
                    origin + up * 0.7,
                    origin + width + up * 0.7,
                ]),
                origin,
                dir,
                em,
                advance,
            });
            return;
        }
        let rect = match glyph {
            HayroGlyph::Outline(o) => {
                let b = o.outline().bounding_box();
                if b.is_zero_area() {
                    Rect::from_points(origin, origin + up * 0.7)
                } else {
                    crate::bounds(&[
                        m * Point::new(b.x0, b.y0),
                        m * Point::new(b.x1, b.y0),
                        m * Point::new(b.x1, b.y1),
                        m * Point::new(b.x0, b.y1),
                    ])
                }
            }
            // Type 3 glyphs are drawn by procedures and have no outline to
            // measure: a box one em tall and half an em wide at the pen.
            HayroGlyph::Type3(_) => {
                crate::bounds(&[origin, origin + along * 0.5, origin + up * 0.7])
            }
        };
        self.glyphs.push(Placed {
            kind: Kind::Text,
            text,
            rect,
            origin,
            dir,
            em,
            advance,
        });
    }
}

/// Inserts word and line breaks between glyphs and drops the PDF's own
/// repeated spaces.
fn layout(raw: Vec<Placed>) -> Vec<Placed> {
    let mut out: Vec<Placed> = Vec::with_capacity(raw.len() + raw.len() / 5);
    let mut last_text: Option<usize> = None;
    for g in raw {
        if g.kind != Kind::Text {
            if out.last().is_some_and(|l| l.kind == Kind::Text) {
                out.push(g);
            }
            continue;
        }
        if let Some(p) = last_text.map(|i| &out[i]) {
            let em = p.em.max(g.em);
            let d = g.origin - p.origin;
            let across = d.cross(p.dir).abs();
            let along = d.dot(p.dir);
            let new_line = across > em * LINE_SHIFT_EM || along < -em;
            let separated = out.last().is_some_and(|l| l.kind != Kind::Text);
            if new_line {
                let brk = Placed {
                    kind: Kind::LineBreak,
                    text: " ".into(),
                    rect: Rect::from_origin_size(p.rect.origin(), (0.5, p.rect.height())),
                    ..p.clone()
                };
                match out.last_mut() {
                    Some(l) if l.kind == Kind::Space => *l = brk,
                    _ => out.push(brk),
                }
            } else if !separated {
                let gap = match p.advance {
                    Some(advance) => along - advance > em * WORD_GAP_EM,
                    None => {
                        let (_, p_end) = p.span(p.dir);
                        let (g_start, _) = g.span(p.dir);
                        g_start - p_end > em * BOX_GAP_EM
                    }
                };
                if gap {
                    let at = p.rect.center().lerp(g.rect.center(), 0.5);
                    out.push(Placed {
                        kind: Kind::Space,
                        text: " ".into(),
                        rect: Rect::from_center_size(at, (0.5, p.rect.height())),
                        ..p.clone()
                    });
                }
            }
        }
        out.push(g);
        last_text = Some(out.len() - 1);
    }
    while out.last().is_some_and(|l| l.kind != Kind::Text) {
        out.pop();
    }
    out
}

/// Joins laid-out glyphs into text: line breaks as `\n`, spaces as one space.
fn join<'a>(glyphs: impl IntoIterator<Item = &'a Placed>) -> String {
    let mut out = String::new();
    for g in glyphs {
        match g.kind {
            Kind::Text => out.push_str(&g.text),
            Kind::Space if !out.ends_with([' ', '\n']) && !out.is_empty() => out.push(' '),
            Kind::LineBreak if !out.is_empty() => {
                if out.ends_with(' ') {
                    out.pop();
                }
                out.push('\n');
            }
            _ => {}
        }
    }
    out
}

impl Document {
    fn placed(&self, index: usize) -> Option<Vec<Placed>> {
        let page = self.page(index)?;
        let (w, h) = page.render_dimensions();
        let cache = InterpreterCache::new();
        let mut ctx = Context::new(
            Self::to_display(page),
            Rect::new(0.0, 0.0, f64::from(w), f64::from(h)),
            &cache,
            page.xref(),
            InterpreterSettings::default(),
        );
        let mut collector = Collector { glyphs: Vec::new() };
        interpret_page(page, &mut ctx, &mut collector);
        Some(layout(collector.glyphs))
    }

    /// Page `index`'s glyphs in drawing order, word and line breaks included,
    /// for the viewer's text layer. `None` if there is no such page.
    pub fn glyphs(&self, index: usize) -> Option<Vec<Glyph>> {
        Some(
            self.placed(index)?
                .into_iter()
                .map(|p| Glyph {
                    line_break: p.kind == Kind::LineBreak,
                    text: p.text,
                    rect: p.rect,
                })
                .collect(),
        )
    }

    /// Page `index`'s text, one line per line of the page.
    pub fn page_text(&self, index: usize) -> String {
        self.placed(index).map(|p| join(&p)).unwrap_or_default()
    }

    /// The text inside each of `rects` (display points), in order: a glyph
    /// counts when its centre lies inside.
    pub fn text_in(&self, index: usize, rects: &[Rect]) -> Vec<String> {
        let Some(placed) = self.placed(index) else {
            return vec![String::new(); rects.len()];
        };
        rects
            .iter()
            .map(|r| {
                let inside = placed.iter().filter(|g| r.contains(g.rect.center()));
                join(inside).trim().to_string()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(text: &str, x: f64, y: f64) -> Placed {
        Placed {
            kind: Kind::Text,
            text: text.into(),
            rect: Rect::new(x, y - 7.0, x + 5.0, y),
            origin: Point::new(x, y),
            dir: Vec2::new(1.0, 0.0),
            em: 10.0,
            advance: Some(5.5),
        }
    }

    #[test]
    fn infers_word_and_line_breaks() {
        // "ab" tight, a word gap, "c"; then "d" on the next line.
        let raw = vec![
            glyph("a", 0.0, 10.0),
            glyph("b", 5.5, 10.0),
            glyph("c", 14.0, 10.0),
            glyph("d", 0.0, 24.0),
        ];
        assert_eq!(join(&layout(raw)), "ab c\nd");
    }

    #[test]
    fn a_narrow_glyph_in_a_wide_slot_is_no_word_break() {
        // "1" is drawn thin in the middle of its advance: the boxes are far
        // apart, but the pen moved by exactly the advance.
        let mut one = glyph("1", 5.5, 10.0);
        one.rect = Rect::new(7.5, 3.0, 8.5, 10.0);
        let raw = vec![glyph("0", 0.0, 10.0), one, glyph("2", 11.0, 10.0)];
        assert_eq!(join(&layout(raw)), "012");
    }

    #[test]
    fn a_quote_cut_from_the_middle_of_the_line_keeps_its_spaces() {
        // Highlights trim their boxes to the middle of the line; spaces must
        // reach into it like letters do.
        let raw = vec![glyph("a", 0.0, 10.0), glyph("b", 14.0, 10.0)];
        let laid = layout(raw);
        let middle = Rect::new(-1.0, 5.0, 30.0, 8.0);
        assert_eq!(
            join(laid.iter().filter(|g| middle.contains(g.rect.center()))),
            "a b"
        );
    }

    #[test]
    fn keeps_one_space_for_runs_of_pdf_spaces() {
        let mut space = glyph(" ", 5.0, 10.0);
        space.kind = Kind::Space;
        let raw = vec![
            glyph("a", 0.0, 10.0),
            space.clone(),
            space,
            glyph("b", 12.0, 10.0),
        ];
        assert_eq!(join(&layout(raw)), "a b");
    }
}
