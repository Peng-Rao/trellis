//! **Text layer** (`markup` feature): a page's text and per-character rectangles,
//! read by running hayro's interpreter over the page (Trellis patch; see
//! `engine`) — no rasterization.
//!
//! This is the substrate for text-anchored markup. A host can take a quote stored in
//! a note, [`PageText::locate`] it on the page, and draw a highlight over the
//! returned rectangles — all in **normalized** (0..1) page coordinates, so it's
//! independent of zoom and display DPI. Matching ignores whitespace, so a quote
//! survives the small spacing quirks of PDF text extraction.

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

/// A point in normalized page coordinates (0..1 of width/height, top-left origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormPoint {
    pub x: f32,
    pub y: f32,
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

/// Squared distance from a normalized point to a rect (0 if inside).
fn dist2(p: NormPoint, r: NormRect) -> f32 {
    let dx = (r.x - p.x).max(p.x - r.right()).max(0.0);
    let dy = (r.y - p.y).max(p.y - r.bottom()).max(0.0);
    dx * dx + dy * dy
}

/// One extracted glyph cluster: its text (usually one char; a ligature may be
/// several) and its bounding rect on the page.
struct Run {
    text: String,
    rect: NormRect,
}

/// Extract the text layer of page `index` (0-based). Interprets the page without drawing —
/// cheaper than rendering, but a host should still cache the result. Returns
/// `None` if the page doesn't exist.
pub fn extract_page_text(doc: &Document, index: usize) -> Option<PageText> {
    let runs = crate::engine::page_chars(doc, index)?
        .into_iter()
        .map(|(text, (x, y, w, h))| Run {
            text,
            rect: NormRect { x, y, w, h },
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
        Self {
            runs,
            letters,
            owner,
        }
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
    #[cfg(feature = "search")]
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
        let mut rects: Vec<NormRect> = run_ids.iter().map(|&i| self.runs[i].rect).collect();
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

    /// The index of the run nearest a normalized point (0 distance if inside it).
    fn nearest_run(&self, p: NormPoint) -> Option<usize> {
        self.runs
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                dist2(p, a.rect)
                    .partial_cmp(&dist2(p, b.rect))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
    }

    /// Trellis patch: the glyph under `p`, allowing a hair of slack around it.
    fn run_at(&self, p: NormPoint) -> Option<usize> {
        let i = self.nearest_run(p)?;
        let r = self.runs[i].rect;
        let slack = (r.h * 0.25).max(0.002);
        (self.runs[i].text != " " && dist2(p, r) <= slack * slack).then_some(i)
    }

    /// Trellis patch: whether `p` is over text, for the I-beam cursor.
    pub fn is_over_text(&self, p: NormPoint) -> bool {
        self.run_at(p).is_some()
    }

    /// Trellis patch: the word under `p`, as the two points to pass to
    /// [`select`](Self::select) (the centres of its first and last glyphs).
    /// Letters, digits and apostrophes make a word, on one line and without a
    /// gap; a punctuation mark on its own is selected alone. `None` off text.
    pub fn word_at(&self, p: NormPoint) -> Option<(NormPoint, NormPoint)> {
        let i = self.run_at(p)?;
        let wordy = |run: &Run| {
            run.text
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '\'' | '’' | '_'))
        };
        let joined = |a: &Run, b: &Run| {
            let h = a.rect.h.max(b.rect.h).max(0.001);
            (a.rect.center_y() - b.rect.center_y()).abs() <= h * 0.6
                && b.rect.x - a.rect.right() <= h * 0.3
        };
        let (mut lo, mut hi) = (i, i);
        if wordy(&self.runs[i]) {
            while lo > 0 && wordy(&self.runs[lo - 1]) && joined(&self.runs[lo - 1], &self.runs[lo])
            {
                lo -= 1;
            }
            while hi + 1 < self.runs.len()
                && wordy(&self.runs[hi + 1])
                && joined(&self.runs[hi], &self.runs[hi + 1])
            {
                hi += 1;
            }
        }
        let centre = |r: NormRect| NormPoint {
            x: r.x + r.w / 2.0,
            y: r.center_y(),
        };
        Some((centre(self.runs[lo].rect), centre(self.runs[hi].rect)))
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
        let start = self.owner.iter().position(|&r| r == lo).unwrap_or(0);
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

    /// The text a drag from `from` to `to` covers, for copying: line breaks kept,
    /// each line's spaces collapsed. `None` if there's no text there.
    pub fn selected_text(&self, from: NormPoint, to: NormPoint) -> Option<String> {
        let i0 = self.nearest_run(from)?;
        let i1 = self.nearest_run(to)?;
        let raw = Self::join_runs(&self.runs[i0.min(i1)..=i0.max(i1)], true);
        let text = raw
            .lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
            .join("\n");
        (!text.trim().is_empty()).then_some(text)
    }

    /// Resolve a drag from `from` to `to` into a [`Selection`]: the run range between
    /// the nearest glyphs (draw order ≈ reading order), its one-line quote, the
    /// occurrence index, and the rects to draw. `None` if there's no text or the
    /// selection is empty.
    pub fn select(&self, from: NormPoint, to: NormPoint) -> Option<Selection> {
        let i0 = self.nearest_run(from)?;
        let i1 = self.nearest_run(to)?;
        let (lo, hi) = (i0.min(i1), i0.max(i1));
        let quote = self.runs_text(lo, hi);
        if quote.trim().is_empty() {
            return None;
        }
        let occurrence = self.occurrence_at(lo, &quote);
        let ids: Vec<usize> = (lo..=hi).collect();
        let rects = self.group_lines(&ids);
        Some(Selection {
            quote,
            occurrence,
            rects,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, x: f32, y: f32, w: f32, h: f32) -> Run {
        Run {
            text: text.to_string(),
            rect: NormRect { x, y, w, h },
        }
    }

    // "Hello World" on one line, then "second" on the next.
    fn sample() -> PageText {
        PageText::new(vec![
            run("Hello", 0.10, 0.10, 0.10, 0.02),
            run("World", 0.22, 0.10, 0.10, 0.02),
            run("second", 0.10, 0.14, 0.12, 0.02),
        ])
    }

    #[test]
    fn locate_ignores_case_and_whitespace() {
        let pt = sample();
        // "hello world" with a space matches "Hello"+"World" (no space stored).
        let rects = pt.locate("hello world", 0);
        assert_eq!(rects.len(), 1); // one line
        let r = rects[0];
        // Spans from Hello's x to World's right edge.
        assert!((r.x - 0.10).abs() < 1e-4);
        assert!((r.right() - 0.32).abs() < 1e-4);
    }

    #[test]
    fn selected_text_keeps_line_breaks() {
        let pt = sample();
        let from = NormPoint { x: 0.11, y: 0.11 };
        let to = NormPoint { x: 0.2, y: 0.15 };
        assert_eq!(
            pt.selected_text(from, to).as_deref(),
            Some("Hello World\nsecond")
        );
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
        // "Helloworldsecond" spans two lines (Hello+World on line 1, second on line 2).
        let rects = sample().locate("HelloWorldsecond", 0);
        assert_eq!(rects.len(), 2);
        assert!(rects[0].y < rects[1].y);
    }

    #[test]
    fn text_reconstruction_inserts_space_and_newline() {
        let t = sample().text();
        assert_eq!(t, "Hello World\nsecond");
    }

    #[test]
    fn letter_spacing_keeps_words_whole_and_recorded_space_breaks_them() {
        // Tracked "Counters for": the letters have small intra-word gaps that must NOT
        // split (the old 0.25*line_h gap heuristic mis-read them as spaces — "Co u nte
        // rs"), and the PDF's own space glyph (text " ", sitting low at the baseline so
        // its center_y differs from the letters') provides the single word break —
        // without forcing a line break (it must be excluded from the baseline compare).
        let mut runs = Vec::new();
        for (i, c) in "Counters".chars().enumerate() {
            runs.push(run(
                &c.to_string(),
                0.10 + i as f32 * 0.025,
                0.10,
                0.02,
                0.02,
            ));
        }
        runs.push(run(" ", 0.30, 0.125, 0.002, 0.002));
        for (i, c) in "for".chars().enumerate() {
            runs.push(run(
                &c.to_string(),
                0.31 + i as f32 * 0.025,
                0.10,
                0.02,
                0.02,
            ));
        }
        let pt = PageText::new(runs);
        assert_eq!(pt.text(), "Counters for");
        // And a drag across both words yields the same clean, single-spaced quote.
        let sel = pt
            .select(
                NormPoint { x: 0.105, y: 0.11 },
                NormPoint { x: 0.370, y: 0.11 },
            )
            .unwrap();
        assert_eq!(sel.quote, "Counters for");
    }

    #[test]
    fn select_spans_runs_into_a_quote() {
        let pt = sample();
        // Drag from inside "Hello" to inside "World".
        let sel = pt
            .select(
                NormPoint { x: 0.12, y: 0.11 },
                NormPoint { x: 0.27, y: 0.11 },
            )
            .unwrap();
        assert_eq!(sel.quote, "Hello World");
        assert_eq!(sel.occurrence, 0);
        assert_eq!(sel.rects.len(), 1);
    }

    #[test]
    fn select_occurrence_counts_earlier_matches() {
        let pt = PageText::new(vec![
            run("cat", 0.1, 0.1, 0.06, 0.02),
            run("cat", 0.1, 0.2, 0.06, 0.02),
        ]);
        // Selecting the second "cat" reports occurrence 1.
        let sel = pt
            .select(NormPoint { x: 0.12, y: 0.2 }, NormPoint { x: 0.14, y: 0.2 })
            .unwrap();
        assert_eq!(sel.quote, "cat");
        assert_eq!(sel.occurrence, 1);
    }

    #[cfg(feature = "search")]
    #[test]
    fn find_matches_returns_all_occurrences_in_reading_order() {
        let pt = PageText::new(vec![
            run("cat", 0.1, 0.1, 0.06, 0.02),
            run("dog", 0.1, 0.2, 0.06, 0.02),
            run("cat", 0.1, 0.3, 0.06, 0.02),
        ]);
        let ms = pt.find_matches("CAT"); // case-insensitive
        assert_eq!(ms.len(), 2);
        assert_eq!(ms[0][0].y, 0.1); // first occurrence, top
        assert_eq!(ms[1][0].y, 0.3); // second, lower
        assert!(pt.find_matches("zebra").is_empty());
    }
}
