//! What the assistant changes in a paper's PDF as the user sees it: the
//! highlights and the outline it makes. The model has no tool for this. It
//! ends its answer with a block of changes, which Trellis takes out of the
//! answer, checks against the PDF's text and carries out itself, so nothing
//! else can change and the user can undo it.
//!
//! Like the user's own highlights these are kept in the library, never
//! written into the PDF.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use crate::db::Result;
use crate::model::{HIGHLIGHT_COLORS, Highlight, OutlineEntry, PaperId, highlight_color};
use crate::places::{self, Place};
use crate::store::Store;

/// How the model is told to make changes.
pub(crate) const INSTRUCTIONS: &str = r#"
- When the user asks you to highlight or annotate a paper, or to make its outline (table of contents), do it: end your answer with one code block of the language `trellis`, holding a JSON object for each change, like
```trellis
{"paper":"ref:…","highlight":"the exact words","page":"4","color":"yellow","note":"Why it matters"}
{"paper":"ref:…","outline":[{"title":"1 Introduction","page":"1","level":1},{"title":"1.1 Scope","page":"2","level":2}]}
```
  Trellis makes the changes and hides the block, so say what you marked, but not how. `paper` is the paper's Link. `page` is the page's name, as in [Page 4]. `highlight` is copied letter by letter from one page of the text attached, a sentence or two at most. `color` is yellow, red, green, blue, purple, magenta, orange or gray. `note` is what you have to say about the passage; leave it out when there is nothing to say. An outline takes the place of the PDF's own in Trellis: list the headings that are in the text, in order, with the page each is on. Change nothing the user did not ask for. You cannot delete or change what is there; the user can."#;

/// The most entries an outline holds.
const MAX_ENTRIES: usize = 2000;

/// A change as the model writes it.
#[derive(Debug, Deserialize)]
struct Edit {
    #[serde(default)]
    paper: String,
    #[serde(default)]
    highlight: Option<String>,
    #[serde(default)]
    page: Value,
    #[serde(default)]
    color: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    outline: Option<Vec<Heading>>,
}

/// An outline's entry as agents write it: pages by name, levels from 1.
#[derive(Debug, Clone, Deserialize)]
pub struct Heading {
    pub title: String,
    #[serde(default)]
    pub page: Value,
    #[serde(default)]
    pub level: u32,
}

/// An answer as the user sees it, without its block of changes, and whether
/// it has one. Also for one that is still arriving.
pub fn shown(answer: &str) -> (String, bool) {
    let (text, block) = split(answer);
    (text, block.is_some())
}

/// An answer's text, and what is in its blocks of changes.
fn split(answer: &str) -> (String, Option<String>) {
    let mut text = String::with_capacity(answer.len());
    let mut block: Option<String> = None;
    // Inside a block of changes, and inside some other code.
    let (mut inside, mut code) = (false, false);
    for line in answer.split_inclusive('\n') {
        let fence = line.trim().strip_prefix("```");
        if inside {
            match fence {
                Some(_) => inside = false,
                None => block.get_or_insert_default().push_str(line),
            }
        } else if code {
            code = fence.is_none();
            text.push_str(line);
        } else if fence.is_some_and(|l| l.trim() == "trellis") {
            inside = true;
            block.get_or_insert_default();
        } else if !line.ends_with('\n') && line.len() >= 3 && "```trellis".starts_with(line) {
            // The start of a block, still arriving.
        } else {
            code = fence.is_some();
            text.push_str(line);
        }
    }
    (text.trim_end().to_string(), block)
}

/// Every change in a block, and whether some of it could not be read.
fn read(block: &str) -> (Vec<Edit>, bool) {
    let (mut edits, mut broken) = (Vec::new(), false);
    let mut rest = block;
    loop {
        let mut values = serde_json::Deserializer::from_str(rest).into_iter::<Edit>();
        let failed = loop {
            match values.next() {
                Some(Ok(e)) => edits.push(e),
                Some(Err(_)) => break true,
                None => break false,
            }
        };
        if !failed {
            return (edits, broken);
        }
        // On from the line after the one that makes no sense.
        broken = true;
        let at = values.byte_offset();
        let Some(next) = rest[at..].trim_start().find('\n') else {
            return (edits, broken);
        };
        let skipped = rest[at..].len() - rest[at..].trim_start().len();
        rest = &rest[at + skipped + next + 1..];
    }
}

/// A paper in the chat and its PDF's pages, each a label and its text.
pub type Source = (PaperId, Arc<Vec<(String, String)>>);

/// A passage to highlight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    pub paper: PaperId,
    pub place: Place,
    /// `#RRGGBB`.
    pub color: &'static str,
    pub note: String,
}

/// The changes an answer asks for, checked against the PDFs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// The answer without them.
    pub text: String,
    pub highlights: Vec<Passage>,
    pub outlines: Vec<(PaperId, Vec<OutlineEntry>)>,
    /// Quotes that are in none of the paper's pages.
    pub missing: Vec<String>,
    /// Some of the changes made no sense.
    pub broken: bool,
}

/// Reads an answer. Slow with long PDFs.
pub fn plan(answer: &str, sources: &[Source]) -> Plan {
    let (text, block) = split(answer);
    let mut plan = Plan {
        text,
        ..Plan::default()
    };
    let Some(block) = block else { return plan };
    let (edits, broken) = read(&block);
    plan.broken = broken;
    for e in edits {
        let Some((paper, pages)) = named(&e.paper, sources) else {
            plan.broken = true;
            continue;
        };
        if let Some(quote) = &e.highlight {
            let page = places::find_page(pages, &page_name(&e.page));
            match places::find_quote(pages, page, quote) {
                Some(place) => plan.highlights.push(Passage {
                    paper: *paper,
                    place,
                    color: highlight_color(&e.color).unwrap_or(HIGHLIGHT_COLORS[0].0),
                    note: e.note.trim().to_string(),
                }),
                None => plan.missing.push(quote.trim().to_string()),
            }
        }
        if let Some(headings) = &e.outline {
            let (items, unplaced) = outline(headings, |name| {
                places::find_page(pages, name).map(|p| p as u32)
            });
            plan.broken |= unplaced > 0 || items.is_empty();
            if !items.is_empty() {
                plan.outlines.retain(|(p, _)| p != paper);
                plan.outlines.push((*paper, items));
            }
        }
        plan.broken |= e.highlight.is_none() && e.outline.is_none();
    }
    plan
}

/// The paper an edit names by its link; there may be no need to.
fn named<'a>(link: &str, sources: &'a [Source]) -> Option<&'a Source> {
    let id = link.trim().strip_prefix("ref:").unwrap_or(link.trim());
    let found = sources
        .iter()
        .find(|(p, _)| id.len() >= 6 && p.simple().to_string().starts_with(id));
    match sources {
        [only] => found.or(Some(only)),
        _ => found,
    }
}

/// A page's name, which models also write as a number.
fn page_name(page: &Value) -> String {
    match page {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// An outline from what an agent wrote, and how many of its entries were left
/// out for want of a title or a page. `find` tells the 0-based page a name is.
pub fn outline(
    headings: &[Heading],
    find: impl Fn(&str) -> Option<u32>,
) -> (Vec<OutlineEntry>, usize) {
    let mut items: Vec<OutlineEntry> = Vec::new();
    for h in headings.iter().take(MAX_ENTRIES) {
        let title = h.title.split_whitespace().collect::<Vec<_>>().join(" ");
        let (false, Some(page)) = (title.is_empty(), find(&page_name(&h.page))) else {
            continue;
        };
        // No deeper than one under the entry before it.
        let deepest = items.last().map_or(0, |i| i.level + 1);
        items.push(OutlineEntry {
            title,
            level: h.level.saturating_sub(1).min(deepest),
            page,
        });
    }
    let left = headings.len() - items.len();
    (items, left)
}

/// What came of a [`Plan`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Done {
    /// How many highlights each paper got.
    pub highlights: Vec<(PaperId, usize)>,
    pub outlines: Vec<PaperId>,
    /// Passages that were highlighted before.
    pub already: usize,
}

impl Store {
    /// Highlights a passage, unless it is already: then `false`.
    pub fn highlight(&mut self, p: &Passage) -> Result<bool> {
        let new = Highlight {
            id: 0,
            paper_id: p.paper,
            page_index: p.place.page as u32,
            quote: p.place.quote.clone(),
            occurrence: p.place.occurrence as u32,
            color: p.color.to_string(),
            note: p.note.clone(),
            created: chrono::Utc::now().timestamp(),
        };
        let there = self.db().highlights(p.paper)?.iter().any(|h| {
            (h.page_index, h.occurrence) == (new.page_index, new.occurrence)
                && places::same_text(&h.quote, &new.quote)
        });
        if !there {
            self.add_highlight(new)?;
        }
        Ok(!there)
    }

    /// Makes all of a plan's changes, or none if one fails. Papers that are
    /// gone are passed over.
    pub fn carry_out(&mut self, plan: &Plan) -> Result<Done> {
        self.batch(|s| {
            let mut done = Done::default();
            for p in &plan.highlights {
                if s.lib.paper(p.paper).is_none() {
                    continue;
                }
                if !s.highlight(p)? {
                    done.already += 1;
                    continue;
                }
                match done.highlights.iter_mut().find(|(id, _)| *id == p.paper) {
                    Some((_, n)) => *n += 1,
                    None => done.highlights.push((p.paper, 1)),
                }
            }
            for (paper, items) in &plan.outlines {
                if s.lib.paper(*paper).is_some() {
                    s.set_outline(*paper, items)?;
                    done.outlines.push(*paper);
                }
            }
            Ok(done)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Paper;

    fn source(id: PaperId, pages: &[(&str, &str)]) -> Source {
        let pages = pages.iter().map(|(l, t)| (l.to_string(), t.to_string()));
        (id, Arc::new(pages.collect()))
    }

    #[test]
    fn a_block_of_changes_is_taken_out_of_the_answer() {
        let answer = "I marked it.\n\n```trellis\n{\"highlight\":\"a\"}\n```\n";
        assert_eq!(shown(answer), ("I marked it.".into(), true));
        // While it arrives, from its first backticks on.
        for end in ["```", "```tre", "```trellis", "```trellis\n{\"high"] {
            let (text, _) = shown(&format!("I marked it.\n\n{end}"));
            assert_eq!(text, "I marked it.", "{end}");
        }
        let code = "Like this:\n```python\nx = 1\n```";
        assert_eq!(shown(code), (code.into(), false));
    }

    #[test]
    fn plans_highlights_and_outlines() {
        let id = PaperId::new_v4();
        let pages = source(
            id,
            &[
                ("iv", "Preface"),
                ("1", "1 Introduction\nWe pro-\npose the ﬁrst\nmodel."),
                ("2", "2 Method\nIt works."),
            ],
        );
        let link = places::reference(id);
        let answer = format!(
            "Done.\n```trellis\n\
             {{\"paper\":\"{link}\",\"highlight\":\"We propose the first model.\",\"page\":1,\"color\":\"green\",\"note\":\" New \"}}\n\
             not json\n\
             {{\"highlight\":\"It fails.\",\"page\":\"2\"}}\n\
             {{\"outline\":[{{\"title\":\"1  Introduction\",\"page\":\"1\",\"level\":1}},\n\
             {{\"title\":\"2 Method\",\"page\":2,\"level\":3}},{{\"title\":\"3 Gone\",\"page\":\"99\"}}]}}\n```"
        );
        let plan = plan(&answer, &[pages]);
        assert_eq!(plan.text, "Done.");
        assert!(plan.broken);
        assert_eq!(plan.missing, ["It fails."]);
        assert_eq!(
            plan.highlights,
            [Passage {
                paper: id,
                place: Place {
                    page: 1,
                    quote: "We pro- pose the ﬁrst model.".into(),
                    occurrence: 0,
                },
                color: "#5fb236",
                note: "New".into(),
            }]
        );
        let entry = |title: &str, level, page| OutlineEntry {
            title: title.into(),
            level,
            page,
        };
        let items = vec![entry("1 Introduction", 0, 1), entry("2 Method", 1, 2)];
        assert_eq!(plan.outlines, [(id, items)]);
    }

    #[test]
    fn with_several_papers_an_edit_has_to_say_which() {
        let (a, b) = (PaperId::new_v4(), PaperId::new_v4());
        let sources = [source(a, &[("1", "Same")]), source(b, &[("1", "Same")])];
        let edit = |paper: &str| {
            let block = format!("{{\"paper\":\"{paper}\",\"highlight\":\"Same\"}}");
            plan(&format!("```trellis\n{block}\n```"), &sources)
        };
        assert_eq!(edit(&places::reference(b)).highlights[0].paper, b);
        let unnamed = edit("");
        assert!(unnamed.highlights.is_empty() && unnamed.broken);
    }

    #[test]
    fn carries_a_plan_out_once() {
        let mut store = Store::in_memory().unwrap();
        let paper = Paper::new("Here");
        let id = paper.id;
        store.db().insert_paper(&paper).unwrap();
        store.reload().unwrap();
        let passage = |paper| Passage {
            paper,
            place: Place {
                page: 1,
                quote: "A line".into(),
                occurrence: 0,
            },
            color: "#ffd400",
            note: String::new(),
        };
        let entry = OutlineEntry {
            title: "1 Introduction".into(),
            level: 0,
            page: 0,
        };
        let gone = PaperId::new_v4();
        let plan = Plan {
            highlights: vec![passage(id), passage(gone)],
            outlines: vec![(id, vec![entry.clone()]), (gone, vec![entry.clone()])],
            ..Plan::default()
        };
        let first = store.carry_out(&plan).unwrap();
        assert_eq!(
            (first.highlights, first.outlines, first.already),
            (vec![(id, 1)], vec![id], 0)
        );
        let again = store.carry_out(&plan).unwrap();
        assert_eq!((again.highlights, again.already), (vec![], 1));
        assert_eq!(store.highlights(id).len(), 1);
        assert_eq!(store.outline(id), [entry]);
    }
}
