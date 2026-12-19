//! A page's text and per-character rectangles, read by running hayro's
//! interpreter over the page (see `engine`), without rasterizing it. It gives
//! the reader its selectable text layer ([`PageText::positioned`]), finds
//! highlights' quotes and search matches on the page, and turns a selection
//! into a quote.
//!
//! This is the substrate for text-anchored markup. A host can take a quote stored in
//! a note, [`PageText::locate`] it on the page, and draw a highlight over the
//! returned rectangles — all in **normalized** (0..1) page coordinates, so it's
//! independent of zoom and display DPI. Matching ignores whitespace, so a quote
//! survives the small spacing quirks of PDF text extraction.

use std::ops::Range;

use rune::PositionedText;

use crate::Document;

/// A rectangle in normalized page coordinates: each component is a fraction (0..1) of
/// the page's width/height, origin at the top-left. Resolution- and zoom-independent,
/// so a host maps it to the on-screen page rect at paint time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl NormRect {
    fn right(&self) -> f32 {
        self.x + self.w
    }
    fn bottom(&self) -> f32 {
        self.y + self.h
    }
    fn center_y(&self) -> f32 {
        self.y + self.h / 2.0
    }
}

/// The result of a drag selection: the selected text (as a single-line quote), which
/// occurrence of that quote on the page it is (so it re-locates unambiguously), and
/// the rects to draw while selecting.
#[derive(Clone, Debug)]
pub struct Selection {
    pub quote: String,
    pub occurrence: usize,
    pub rects: Vec<NormRect>,
}

/// One extracted glyph cluster: its text (usually one char; a ligature may be
/// several) and its bounding rect on the page.
struct Run {
    text: String,
    rect: NormRect,
    /// The break between two lines (its text is a space).
    line_break: bool,
}

/// Extract the text layer of page `index` (0-based). Interprets the page without drawing —
/// cheaper than rendering, but a host should still cache the result. Returns
/// `None` if the page doesn't exist.
pub fn extract_page_text(doc: &Document, index: usize) -> Option<PageText> {
    let runs = crate::engine::page_chars(doc, index)?
        .into_iter()
        .map(|c| {
            let (x, y, w, h) = c.rect;
            Run {
                text: c.text,
                rect: NormRect { x, y, w, h },
                line_break: c.line_break,
            }
        })
        .collect();
    Some(PageText::new(runs))
}

/// A page's extracted text: the runs in draw order, plus a whitespace-stripped,
/// lowercased index for robust quote matching.
pub struct PageText {
    runs: Vec<Run>,
    /// Lowercased, whitespace-removed concatenation of every run's text — what
    /// [`locate`](PageText::locate) searches.
    letters: String,
    /// `owner[b]` is the run index that produced byte `b` of `letters` (byte-aligned,
    /// so byte offsets from `find` / slicing map straight to runs, even across
    /// multi-byte chars).
    owner: Vec<usize>,
    /// The page's text as the selectable layer shows it: runs in order, line
    /// breaks as newlines.
    shown: String,
    /// One normalized `[x, y, w, h]` per char of `shown` (zero for breaks).
    shown_rects: Vec<[f32; 4]>,
    /// The run each byte of `shown` belongs to.
    shown_run: Vec<usize>,
}

impl PageText {
    fn new(runs: Vec<Run>) -> Self {
        let mut letters = String::new();
        let mut owner = Vec::new();
        for (ri, run) in runs.iter().enumerate() {
            for ch in run.text.chars() {
                if ch.is_whitespace() {
                    continue;
                }
                for lc in ch.to_lowercase() {
                    let before = letters.len();
                    letters.push(lc);
                    // One owner entry per *byte*, so byte indices from `find` /
                    // slicing line up with `owner` even for multi-byte (non-ASCII)
                    // chars — otherwise a byte index can land mid-char and panic.
                    for _ in before..letters.len() {
                        owner.push(ri);
                    }
                }
            }
        }
        let mut shown = String::new();
        let mut shown_rects = Vec::new();
        let mut shown_run = Vec::new();
        for (ri, run) in runs.iter().enumerate() {
            if run.line_break {
                if !shown.is_empty() && !shown.ends_with('\n') {
                    if shown.ends_with(' ') {
                        shown.pop();
                        shown_rects.pop();
                        shown_run.pop();
                    }
                    shown.push('\n');
                    shown_rects.push([0.0; 4]);
                    shown_run.push(ri);
                }
                continue;
            }
            // Each char of a ligature takes an equal share of its box.
            let n = run.text.chars().count().max(1) as f32;
            let r = run.rect;
            for (i, ch) in run.text.chars().enumerate() {
                shown.push(ch);
                shown_rects.push(if ch.is_whitespace() {
                    [0.0; 4]
                } else {
                    [r.x + r.w * i as f32 / n, r.y, r.w / n, r.h]
                });
                shown_run.extend(std::iter::repeat_n(ri, ch.len_utf8()));
            }
        }
        Self {
            runs,
            letters,
            owner,
            shown,
            shown_rects,
            shown_run,
        }
    }

    /// The selectable text layer for a page `width` by `height` points.
    pub fn positioned(&self, width: f32, height: f32) -> PositionedText {
        let rects: Vec<[f32; 4]> = self
            .shown_rects
            .iter()
            .map(|r| [r[0] * width, r[1] * height, r[2] * width, r[3] * height])
            .collect();
        PositionedText::new(self.shown.clone(), rects).view_box(width, height)
    }

    /// The selection of `bytes` of [`positioned`](Self::positioned)'s text, as
    /// a one-line quote, which occurrence of it on the page it is, and the
    /// rects to draw. `None` if it selects no text.
    pub fn select_bytes(&self, bytes: Range<usize>) -> Option<Selection> {
        let end = bytes.end.min(self.shown_run.len());
        if bytes.start >= end {
            return None;
        }
        let lo = self.shown_run[bytes.start];
        let hi = self.shown_run[end - 1];
        let quote = self.runs_text(lo, hi);
        if quote.trim().is_empty() {
            return None;
        }
        let occurrence = self.occurrence_at(lo, &quote);
        let ids: Vec<usize> = (lo..=hi).collect();
        Some(Selection {
            quote,
            occurrence,
            rects: self.group_lines(&ids),
        })
    }

    /// Whether the page has any extractable text (false for pure scans with no OCR
    /// layer — the host should then fall back to area markup).
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// The whitespace-stripped, lowercased search key for `s` — the same normalization
    /// `letters` is built with, so a key produced here matches against it.
    fn search_key(s: &str) -> String {
        s.chars()
            .filter(|c| !c.is_whitespace())
            .flat_map(|c| c.to_lowercase())
            .collect()
    }

    /// A readable reconstruction of the page text (spaces inserted on horizontal
    /// gaps, newlines on baseline changes). For search / display — `locate` uses the
    /// whitespace-insensitive index instead.
    pub fn text(&self) -> String {
        Self::join_runs(&self.runs, true)
    }

    /// Walk `runs`, appending each run's text with a break inserted between two *real*
    /// glyphs (the PDF's own space glyphs carry word breaks, so spaces are excluded from
    /// the compare — an unreliable space rect mustn't force a break). With `newlines`, a
    /// baseline change becomes a newline and a horizontal gap a space (the readable
    /// reconstruction); without it, either one becomes a single space (the one-line join).
    fn join_runs(runs: &[Run], newlines: bool) -> String {
        let mut out = String::new();
        let mut prev: Option<&Run> = None;
        for run in runs {
            if let Some(p) = prev
                && run.text != " "
                && p.text != " "
            {
                let line_h = run.rect.h.max(p.rect.h).max(0.001);
                let new_line = (run.rect.center_y() - p.rect.center_y()).abs() > line_h * 0.6;
                let gap = run.rect.x - p.rect.right() > line_h * 0.6;
                if newlines {
                    if new_line {
                        out.push('\n');
                    } else if gap && !out.ends_with(|c: char| c.is_whitespace()) {
                        out.push(' ');
                    }
                } else if new_line || gap {
                    out.push(' ');
                }
            }
            out.push_str(&run.text);
            prev = Some(run);
        }
        out
    }

    /// Locate the `occurrence`-th (0-based) case- and whitespace-insensitive match of
    /// `needle` on the page and return one normalized rect per line it spans (so a
    /// wrapped quote highlights as multiple line boxes). Empty if not found.
    pub fn locate(&self, needle: &str, occurrence: usize) -> Vec<NormRect> {
        let key = Self::search_key(needle);
        if key.is_empty() {
            return Vec::new();
        }
        // Find the nth occurrence's byte range in `letters`.
        let mut from = 0;
        let mut hit = None;
        for _ in 0..=occurrence {
            match self.letters[from..].find(&key) {
                Some(rel) => {
                    let start = from + rel;
                    hit = Some(start);
                    from = start + 1;
                    // Trellis patch: stay on a char boundary (non-ASCII text).
                    while !self.letters.is_char_boundary(from) {
                        from += 1;
                    }
                }
                None => {
                    hit = None;
                    break;
                }
            }
        }
        let Some(start) = hit else {
            return Vec::new();
        };
        let end = start + key.len();
        // Map the matched byte range to the set of runs it covers (in order).
        let mut run_ids: Vec<usize> = self.owner[start..end].to_vec();
        run_ids.dedup();
        self.group_lines(&run_ids)
    }

    /// Every (non-overlapping) case- and whitespace-insensitive match of `needle` on
    /// the page, each as one normalized rect per line it spans (for find-in-PDF).
    /// Matches are returned in reading order. (`search` feature.)
    pub fn find_matches(&self, needle: &str) -> Vec<Vec<NormRect>> {
        let key = Self::search_key(needle);
        if key.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(rel) = self.letters[from..].find(&key) {
            let start = from + rel;
            let end = start + key.len();
            let mut run_ids: Vec<usize> = self.owner[start..end].to_vec();
            run_ids.dedup();
            out.push(self.group_lines(&run_ids));
            from = end; // non-overlapping
        }
        out
    }

    /// Merge a set of run indices into one rect per text line (runs sharing a
    /// baseline), so a multi-line match yields one box per line.
    fn group_lines(&self, run_ids: &[usize]) -> Vec<NormRect> {
        let mut rects: Vec<NormRect> = run_ids
            .iter()
            .filter(|&&i| !self.runs[i].line_break)
            .map(|&i| self.runs[i].rect)
            .collect();
        // Reading order: top-to-bottom, then left-to-right.
        rects.sort_by(|a, b| {
            a.y.partial_cmp(&b.y)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
        });
        let mut lines: Vec<NormRect> = Vec::new();
        for r in rects {
            if let Some(last) = lines.last_mut() {
                let line_h = last.h.max(r.h).max(0.001);
                if (r.center_y() - last.center_y()).abs() <= line_h * 0.6 {
                    // Same line — extend the union.
                    let x = last.x.min(r.x);
                    let y = last.y.min(r.y);
                    let right = last.right().max(r.right());
                    let bottom = last.bottom().max(r.bottom());
                    *last = NormRect {
                        x,
                        y,
                        w: right - x,
                        h: bottom - y,
                    };
                    continue;
                }
            }
            lines.push(r);
        }
        lines
    }

    /// The text of runs `lo..=hi` joined into one line (gaps and line breaks become
    /// spaces), suitable for storing as a one-line quote.
    fn runs_text(&self, lo: usize, hi: usize) -> String {
        let out = Self::join_runs(&self.runs[lo..=hi], false);
        // Collapse recorded + inserted spaces to single spaces, trim.
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Which occurrence (0-based) of `quote` on the page the run at `lo` begins — so
    /// the stored highlight re-locates to the right match.
    fn occurrence_at(&self, lo: usize, quote: &str) -> usize {
        let key = Self::search_key(quote);
        if key.is_empty() {
            return 0;
        }
        // The first letter at or after run `lo` (a selection may begin on a space).
        let start = self
            .owner
            .iter()
            .position(|&r| r >= lo)
            .unwrap_or(self.letters.len());
        // Trellis patch: count overlapping matches, as `locate` finds them —
        // `str::matches` skips overlaps, so in repetitive text a highlight was
        // drawn over a different occurrence than the one selected.
        let mut count = 0;
        let mut from = 0;
        while let Some(rel) = self.letters.get(from..).and_then(|s| s.find(&key)) {
            if from + rel >= start {
                break;
            }
            count += 1;
            from += rel + 1;
            while !self.letters.is_char_boundary(from) {
                from += 1;
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, x: f32, y: f32, w: f32, h: f32) -> Run {
        Run {
            text: text.to_string(),
            rect: NormRect { x, y, w, h },
            line_break: false,
        }
    }

    fn line_break() -> Run {
        Run {
            text: " ".into(),
            rect: NormRect {
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            },
            line_break: true,
        }
    }

    // "Hello World" on one line, then "second" on the next.
    fn sample() -> PageText {
        PageText::new(vec![
            run("Hello", 0.10, 0.10, 0.10, 0.02),
            run(" ", 0.20, 0.10, 0.02, 0.02),
            run("World", 0.22, 0.10, 0.10, 0.02),
            line_break(),
            run("second", 0.10, 0.14, 0.12, 0.02),
        ])
    }

    #[test]
    fn locate_ignores_case_and_whitespace() {
        let pt = sample();
        let rects = pt.locate("hello world", 0);
        assert_eq!(rects.len(), 1); // one line
        let r = rects[0];
        assert!((r.x - 0.10).abs() < 1e-4);
        assert!((r.right() - 0.32).abs() < 1e-4);
    }

    #[test]
    fn the_text_layer_breaks_lines_and_boxes_every_char() {
        let pt = sample();
        let layer = pt.positioned(600.0, 800.0);
        assert_eq!(layer.text(), "Hello World\nsecond");
        assert_eq!(layer.char_count(), "Hello World\nsecond".chars().count());
    }

    #[test]
    fn locate_missing_is_empty() {
        assert!(sample().locate("absent", 0).is_empty());
    }

    #[test]
    fn locate_occurrence_index() {
        let pt = PageText::new(vec![
            run("cat", 0.1, 0.1, 0.06, 0.02),
            run("cat", 0.1, 0.2, 0.06, 0.02),
        ]);
        assert_eq!(pt.locate("cat", 0)[0].y, 0.1);
        assert_eq!(pt.locate("cat", 1)[0].y, 0.2);
        assert!(pt.locate("cat", 2).is_empty());
    }

    #[test]
    fn multi_line_match_yields_a_rect_per_line() {
        let rects = sample().locate("HelloWorldsecond", 0);
        assert_eq!(rects.len(), 2);
        assert!(rects[0].y < rects[1].y);
    }

    #[test]
    fn a_selection_becomes_a_one_line_quote() {
        let pt = sample();
        // "llo World\nsec"
        let sel = pt.select_bytes(2..15).unwrap();
        assert_eq!(sel.quote, "Hello World second");
        assert_eq!(sel.occurrence, 0);
        assert_eq!(sel.rects.len(), 2);
        assert!(
            pt.select_bytes(5..6).is_none(),
            "a space alone selects nothing"
        );
    }

    #[test]
    fn a_selection_counts_earlier_matches() {
        let pt = PageText::new(vec![
            run("cat", 0.1, 0.1, 0.06, 0.02),
            line_break(),
            run("cat", 0.1, 0.2, 0.06, 0.02),
        ]);
        // The second "cat", after "cat\n".
        let sel = pt.select_bytes(4..7).unwrap();
        assert_eq!(sel.quote, "cat");
        assert_eq!(sel.occurrence, 1);
    }

    #[test]
    fn find_matches_returns_all_occurrences_in_reading_order() {
        let pt = PageText::new(vec![
            run("cat", 0.1, 0.1, 0.06, 0.02),
            run("dog", 0.1, 0.2, 0.06, 0.02),
            run("cat", 0.1, 0.3, 0.06, 0.02),
        ]);
        let ms = pt.find_matches("CAT");
        assert_eq!(ms.len(), 2);
        assert_eq!(ms[0][0].y, 0.1);
        assert_eq!(ms[1][0].y, 0.3);
        assert!(pt.find_matches("zebra").is_empty());
    }
}
