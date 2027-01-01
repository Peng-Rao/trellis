//! Places in papers that the assistant's answers name, "Table 1" or "p. 4",
//! made into links: where each is in a PDF's text, and which words of an
//! answer name one. Only what is found in a paper becomes a link.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use uuid::Uuid;

use crate::model::PaperId;

/// How a link to a place starts, in an answer as it is shown.
const PLACE: &str = "place:";
/// How the model links to a paper: this and the start of its id.
const REF: &str = "ref:";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Page,
    Table,
    Figure,
    Algorithm,
    Section,
    Equation,
}

impl Kind {
    const ALL: [Kind; 6] = [
        Kind::Page,
        Kind::Table,
        Kind::Figure,
        Kind::Algorithm,
        Kind::Section,
        Kind::Equation,
    ];

    fn name(self) -> &'static str {
        match self {
            Kind::Page => "page",
            Kind::Table => "table",
            Kind::Figure => "figure",
            Kind::Algorithm => "algorithm",
            Kind::Section => "section",
            Kind::Equation => "equation",
        }
    }

    /// What a word of an answer or a caption names, in any of the languages
    /// Trellis speaks.
    fn of(word: &str) -> Option<Kind> {
        let w = word.to_lowercase();
        let any = |starts: &[&str]| starts.iter().any(|s| w.starts_with(s));
        Some(if any(&["tab", "表", "附表"]) {
            Kind::Table
        } else if any(&["fig", "abb", "图", "圖", "図", "插图"]) {
            Kind::Figure
        } else if any(&["alg", "算法", "演算法", "アルゴ"]) {
            Kind::Algorithm
        } else if any(&["sec", "§", "abs", "节", "節", "章"]) {
            Kind::Section
        } else if any(&["eq", "éq", "ec", "gl", "式", "公式", "方程"]) {
            Kind::Equation
        } else if any(&["p", "s", "页", "頁", "ペ"]) {
            Kind::Page
        } else {
            return None;
        })
    }

    /// How far down the view the place goes, as a share of its height: a
    /// figure is above its caption, everything else below its first line.
    pub fn lead(self) -> f32 {
        match self {
            Kind::Figure => 0.7,
            _ => 0.2,
        }
    }
}

/// A place in a PDF: a line of a page's text, or the page itself when
/// `quote` is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    /// 0-based.
    pub page: usize,
    pub quote: String,
    /// Which match of `quote` on the page it is, spaces and case aside.
    pub occurrence: usize,
}

/// Where a paper's tables, figures and the like are.
#[derive(Debug, Clone, Default)]
pub struct Places(HashMap<(Kind, String), Place>);

/// "3", "3.2", "A.1", "S2" or "IV".
const NUMBER: &str = r"(?:[A-Z]\.?)?\d+(?:\.\d+)*|[IVX]+";

static CAPTION: LazyLock<Regex> = LazyLock::new(|| {
    let words = r"table|tab\.|figure|fig\.?|algorithm|tabelle|abbildung|abb\.|algorithmus|tableau|algorithme|tabla|figura|algoritmo|附表|表|图|圖|図|算法|演算法|アルゴリズム";
    regex(&format!(r"^\s*(?i:({words}))\s*({NUMBER})(.*)$"))
});
static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    regex(&format!(
        r"^\s*({NUMBER})\.?\s+(\p{{Lu}}|\p{{Lo}})([^.,;=]{{2,90}})$"
    ))
});
static APPENDIX: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"^\s*(?:Appendix\s+)?([A-Z](?:\.\d+)+|[A-Z])\.?\s+\p{Lu}[^.,;=]{2,90}$")
});
static NUMBERED: LazyLock<Regex> =
    LazyLock::new(|| regex(&format!(r"^(.*?)[(（]({NUMBER})[)）]\s*$")));
/// The dots, or the page number, that end a line of a table of contents.
static CONTENTS: LazyLock<Regex> = LazyLock::new(|| regex(r"(?:[.·…]\s?){4,}|\s\d+\s*$"));
/// "1 University of Somewhere" is an author's address.
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)universit|department|institut|laborator|school of|college|academy|hospital")
});

/// The patterns are this file's own, and a test uses them all.
#[allow(clippy::expect_used)]
fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

impl Places {
    /// Reads a PDF's pages, each a label and its text.
    pub fn new(pages: &[(String, String)]) -> Self {
        let mut found: HashMap<(Kind, String), Place> = HashMap::new();
        // Captions followed by no punctuation, which may be sentences.
        let mut likely: HashMap<(Kind, String), Place> = HashMap::new();
        for (page, (label, text)) in pages.iter().enumerate() {
            let top = Place {
                page,
                ..Place::default()
            };
            found.entry((Kind::Page, label.clone())).or_insert(top);
            let mut start = 0;
            for line in text.split_inclusive('\n') {
                let at = start;
                start += line.len();
                let line = line.trim();
                if line.is_empty() || line.len() > 600 {
                    continue;
                }
                let Some((kind, number, sure)) = names(line) else {
                    continue;
                };
                let key = (kind, number.to_uppercase());
                let into = if sure { &mut found } else { &mut likely };
                into.entry(key)
                    .or_insert_with(|| place(page, text, at, line));
            }
        }
        for (key, place) in likely {
            found.entry(key).or_insert(place);
        }
        Self(found)
    }

    pub fn find(&self, kind: Kind, number: &str) -> Option<&Place> {
        let key = match kind {
            Kind::Page => number.to_string(),
            _ => number.to_uppercase(),
        };
        self.0.get(&(kind, key))
    }
}

/// What a line is the caption, heading or number of, and whether surely.
fn names(line: &str) -> Option<(Kind, &str, bool)> {
    if let Some(c) = CAPTION.captures(line) {
        let kind = Kind::of(c.get(1)?.as_str())?;
        let after = c.get(3)?.as_str();
        // "Table 1 shows …" is a sentence, and "Table 1 … 12" the contents.
        let next = after.trim_start().chars().next();
        let sure = next.is_none_or(|c| ".:|：。．".contains(c));
        let title = after.starts_with(char::is_whitespace)
            && next.is_some_and(|c| c.is_alphabetic() && !c.is_lowercase());
        let listed = CONTENTS.is_match(after) && !sure;
        return ((sure || title) && !listed).then_some((kind, c.get(2)?.as_str(), sure));
    }
    let heading = HEADING.captures(line).or_else(|| APPENDIX.captures(line));
    if let Some(c) = heading
        && !CONTENTS.is_match(line)
        && !ADDRESS.is_match(line)
    {
        return Some((Kind::Section, c.get(1)?.as_str(), true));
    }
    let c = NUMBERED.captures(line)?;
    let body = c.get(1)?.as_str().trim();
    let formula = body.is_empty() || body.contains(['=', '≤', '≥', '<', '>', '≈', '∼', '∝', '→']);
    formula.then_some((Kind::Equation, c.get(2)?.as_str(), !body.is_empty()))
}

/// Where `quote` is in a PDF's pages, each a label and its text: on `page`
/// (0-based), or else on the page nearest to it that has it. Spaces, case and
/// hyphens don't count, nor whether ligatures and quotation marks are typed
/// plainly, as models do. The place's quote is the page's own text, which the
/// reader finds again.
pub fn find_quote(pages: &[(String, String)], page: Option<usize>, quote: &str) -> Option<Place> {
    let quote = quote
        .trim()
        .trim_matches(|c| matches!(c, '"' | '“' | '”' | '…'));
    let (wanted, _) = loose(quote);
    if wanted.is_empty() {
        return None;
    }
    let mut order: Vec<usize> = (0..pages.len()).collect();
    if let Some(page) = page {
        order.sort_by_key(|p| p.abs_diff(page));
    }
    order.into_iter().find_map(|page| {
        let text = &pages[page].1;
        let (all, from) = loose(text);
        let at = all.find(&wanted)?;
        let range = from[at].start..from[at + wanted.len() - 1].end;
        let words: Vec<&str> = text[range.clone()].split_whitespace().collect();
        let quote = words.join(" ");
        Some(Place {
            page,
            occurrence: occurrence(text, range.start, &key(&quote)),
            quote,
        })
    })
}

/// The 0-based page that `name` is: its label, or else its number.
pub fn find_page(pages: &[(String, String)], name: &str) -> Option<usize> {
    let name = name.trim();
    pages
        .iter()
        .position(|(label, _)| label.trim() == name)
        .or_else(|| name.parse::<usize>().ok()?.checked_sub(1))
        .filter(|p| *p < pages.len())
}

/// `s` as [`find_quote`] compares it, and for each byte of that, the
/// character of `s` it came from.
fn loose(s: &str) -> (String, Vec<std::ops::Range<usize>>) {
    let mut out = String::with_capacity(s.len());
    let mut from = Vec::with_capacity(s.len());
    for (i, c) in s.char_indices() {
        match c {
            c if c.is_whitespace() => {}
            '-' | '\u{ad}' | '\u{2010}'..='\u{2015}' | '\u{2212}' => {}
            '‘' | '’' | '‚' | '′' => out.push('\''),
            '“' | '”' | '„' | '″' => out.push('"'),
            '…' => out.push_str("..."),
            'ﬀ' => out.push_str("ff"),
            'ﬁ' => out.push_str("fi"),
            'ﬂ' => out.push_str("fl"),
            'ﬃ' => out.push_str("ffi"),
            'ﬄ' => out.push_str("ffl"),
            'ﬅ' | 'ﬆ' => out.push_str("st"),
            c => out.extend(c.to_lowercase()),
        }
        from.resize(out.len(), i..i + c.len_utf8());
    }
    (out, from)
}

/// As the reader matches text: without spaces and case.
fn key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether the reader takes two quotes for the same.
pub(crate) fn same_text(a: &str, b: &str) -> bool {
    key(a) == key(b)
}

fn place(page: usize, text: &str, at: usize, line: &str) -> Place {
    let quote: String = line.chars().take(120).collect();
    Place {
        page,
        quote: quote.trim_end().to_string(),
        occurrence: occurrence(text, at, &key(&quote)),
    }
}

/// How many times `needle`, a [`key`], is in `text` before byte `at`.
fn occurrence(text: &str, at: usize, needle: &str) -> usize {
    let before = key(&text[..at]).len();
    let all = key(text);
    let mut occurrence = 0;
    let mut from = 0;
    while let Some(rel) = all[from..].find(needle) {
        if from + rel >= before {
            break;
        }
        occurrence += 1;
        from += rel + needle.chars().next().map_or(1, char::len_utf8);
    }
    occurrence
}

/// A paper in a chat, and where things are in it.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub paper: PaperId,
    pub places: &'a Places,
}

/// How the model is told to link to a paper.
pub fn reference(paper: PaperId) -> String {
    format!("{REF}{}", &paper.simple().to_string()[..8])
}

/// The paper and the place in it that a link in an answer leads to.
pub fn read_link(url: &str) -> Option<(PaperId, Option<(Kind, &str)>)> {
    let mut parts = url.strip_prefix(PLACE)?.splitn(3, '/');
    let paper = Uuid::parse_str(parts.next()?).ok()?;
    let place = parts.next().and_then(|name| {
        let kind = Kind::ALL.into_iter().find(|k| k.name() == name)?;
        Some((kind, parts.next()?))
    });
    Some((paper, place))
}

/// An answer's Markdown with the places it names as links. With several
/// papers, one is linked if the model said whose it is, or only one has it.
pub fn link(answer: &str, sources: &[Source]) -> String {
    let mut out = String::with_capacity(answer.len() * 2);
    for part in parts(answer) {
        match part {
            Part::Text(t) => link_text(t, sources, &mut out),
            Part::Verbatim(t) => out.push_str(t),
            Part::Ref { text, id } => {
                let source = sources
                    .iter()
                    .find(|s| id.len() >= 6 && s.paper.simple().to_string().starts_with(id));
                match source {
                    Some(s) => {
                        // "Table 2, p. 4" is about the table.
                        let named = mentions(text, std::slice::from_ref(s));
                        let best = named
                            .iter()
                            .find(|m| m.kind != Kind::Page)
                            .or(named.first());
                        let url = match best {
                            Some(m) => m.url(),
                            None => format!("{PLACE}{}", s.paper),
                        };
                        out.push_str(&format!("[{text}]({url})"));
                    }
                    None => out.push_str(text),
                }
            }
        }
    }
    out
}

/// An answer without the links that only Trellis understands.
pub fn unlinked(answer: &str) -> String {
    parts(answer)
        .into_iter()
        .map(|p| match p {
            Part::Text(t) | Part::Verbatim(t) | Part::Ref { text: t, .. } => t,
        })
        .collect()
}

enum Part<'a> {
    Text(&'a str),
    /// Code, formulas, links and addresses, which stay as they are.
    Verbatim(&'a str),
    /// The model's link to a paper.
    Ref {
        text: &'a str,
        id: &'a str,
    },
}

fn parts(s: &str) -> Vec<Part<'_>> {
    let mut out = Vec::new();
    // `text` is where the text not handed over yet starts.
    let (mut text, mut i) = (0, 0);
    while i < s.len() {
        let rest = &s[i..];
        let line_start = || {
            let before = s[..i].rsplit('\n').next();
            before.is_some_and(|l| l.trim().is_empty())
        };
        let part = if rest.starts_with('`') || (rest.starts_with("~~~") && line_start()) {
            code(rest, line_start()).map(|n| (n, Part::Verbatim(&rest[..n])))
        } else if let Some(n) = formula(rest) {
            Some((n, Part::Verbatim(&rest[..n])))
        } else if rest.starts_with('[') {
            markdown_link(rest)
        } else if rest.starts_with("http://") || rest.starts_with("https://") {
            let n = rest.find(char::is_whitespace).unwrap_or(rest.len());
            Some((n, Part::Verbatim(&rest[..n])))
        } else {
            None
        };
        match part {
            Some((n, part)) => {
                if text < i {
                    out.push(Part::Text(&s[text..i]));
                }
                out.push(part);
                i += n;
                text = i;
            }
            None => {
                // Past the whole of a run of backticks that opens nothing.
                let mut run = rest.len() - rest.trim_start_matches('`').len();
                // A dollar sign written as such opens no formula.
                if rest.starts_with("\\$") {
                    run = 2;
                }
                i += run.max(rest.chars().next().map_or(1, char::len_utf8));
            }
        }
    }
    if text < s.len() {
        out.push(Part::Text(&s[text..]));
    }
    out
}

/// The length of the code that `s` starts with.
fn code(s: &str, line_start: bool) -> Option<usize> {
    let mark = &s[..1];
    let run = s.len() - s.trim_start_matches(mark).len();
    let fence = &s[..run];
    if line_start && run >= 3 {
        // To the line that closes it, or to the end.
        let mut at = s.find('\n').map_or(s.len(), |n| n + 1);
        for line in s[at..].split_inclusive('\n') {
            at += line.len();
            if line.trim().starts_with(fence) {
                break;
            }
        }
        return Some(at);
    }
    let mut at = run;
    while let Some(rel) = s[at..].find(fence) {
        let start = at + rel;
        let len = s[start..].len() - s[start..].trim_start_matches(mark).len();
        if len == run {
            return Some(start + run);
        }
        at = start + len;
    }
    None
}

/// The length of the LaTeX formula that `s` starts with: `$x$`, `$$x$$`,
/// `\(x\)` or `\[x\]`.
fn formula(s: &str) -> Option<usize> {
    let marks = [("$$", "$$"), ("\\[", "\\]"), ("\\(", "\\)"), ("$", "$")];
    let (open, close) = marks.into_iter().find(|(open, _)| s.starts_with(open))?;
    let inner = &s[open.len()..];
    let end = if open == "$" {
        let end = inner
            .match_indices('$')
            .map(|(i, _)| i)
            .find(|i| !inner[..*i].ends_with('\\'))?;
        let (x, after) = (&inner[..end], &inner[end + 1..]);
        // `$5 to $6` are prices.
        let price = x.is_empty()
            || x.starts_with(char::is_whitespace)
            || x.ends_with(char::is_whitespace)
            || x.contains("\n\n")
            || after.starts_with(|c: char| c.is_ascii_digit());
        (!price).then_some(end)?
    } else {
        inner.find(close)?
    };
    Some(open.len() + end + close.len())
}

fn markdown_link(s: &str) -> Option<(usize, Part<'_>)> {
    let mut depth = 0;
    let close = s.char_indices().take(400).find_map(|(i, c)| {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(i)
    })?;
    let target = s[close + 1..].strip_prefix('(')?;
    let (end, n) = match target.find(')') {
        Some(end) => (end, close + 2 + end + 1),
        // Still arriving.
        None if target.starts_with(REF) && !target.contains(char::is_whitespace) => {
            (target.len(), s.len())
        }
        None => return None,
    };
    let part = match target[..end].trim().strip_prefix(REF) {
        Some(id) => Part::Ref {
            text: &s[1..close],
            id,
        },
        None => Part::Verbatim(&s[..n]),
    };
    Some((n, part))
}

/// A place named in a text.
struct Mention<'a> {
    range: std::ops::Range<usize>,
    kind: Kind,
    number: &'a str,
    paper: PaperId,
}

impl Mention<'_> {
    fn url(&self) -> String {
        format!("{PLACE}{}/{}/{}", self.paper, self.kind.name(), self.number)
    }
}

fn link_text(text: &str, sources: &[Source], out: &mut String) {
    let mut at = 0;
    for m in mentions(text, sources) {
        out.push_str(&text[at..m.range.start]);
        out.push_str(&format!("[{}]({})", &text[m.range.clone()], m.url()));
        at = m.range.end;
    }
    out.push_str(&text[at..]);
}

static MENTION: LazyLock<Regex> = LazyLock::new(|| {
    let words = r"tables?|tab\.|figures?|figs?\.?|algorithms?|alg\.|sections?|secs?\.|equations?|eqs?\.?|pages?|pp?\.|tabellen?|abbildung(?:en)?|abb\.|algorithmus|abschnitte?|gleichung(?:en)?|seiten?|tableaux?|algorithmes?|équations?|tablas?|figuras?|algoritmos?|secci(?:ón|ones)|ecuaci(?:ón|ones)|páginas?|págs?\.";
    let number = format!(r"{NUMBER}|[ivxlc]+");
    regex(&format!(
        r"(?:(?P<word>(?i:{words})|S\.|§|附表|表格?|插图|图|圖|図|算法|演算法|アルゴリズム|公式|方程式?|式)\s*(?P<open>[(（])?\s*(?P<number>{number})|第\s*(?P<nth>{number})\s*(?P<unit>页|頁|ページ|节|節|章))"
    ))
});
/// The end of a range, or a figure's part: "–5", "a", "(b)".
static TAIL: LazyLock<Regex> = LazyLock::new(|| {
    regex(&format!(
        r"^(?:\s?[–—-]\s?(?:{NUMBER}|[ivxlc]+)|[a-z]|\s?\([a-z]\))"
    ))
});
/// Another of the same after "Tables 1": ", 2 and 3".
static MORE: LazyLock<Regex> = LazyLock::new(|| {
    regex(&format!(
        r"^\s*(?:[,，、&]\s*)?(?:(?:and|und|et|y|和|及|与|與|と)\s*)?({NUMBER})"
    ))
});

fn mentions<'a>(text: &'a str, sources: &[Source]) -> Vec<Mention<'a>> {
    // Whose it is, when that is clear.
    let owner = |kind, number| {
        let mut have = sources
            .iter()
            .filter(|s| s.places.find(kind, number).is_some());
        let first = have.next()?;
        have.next().is_none().then_some(first.paper)
    };
    // "Table 1" is not in "Table 10", nor "p. 4" in "Hyp. 4".
    let ends = |at: usize| !text[at..].starts_with(|c: char| c.is_ascii_alphanumeric());
    let starts = |at: usize| {
        !text[..at].ends_with(|c: char| c.is_alphanumeric() && (c.is_ascii() || !is_cjk(c)))
    };
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(c) = MENTION.captures_at(text, from) {
        let (Some(all), Some(word), Some(number)) = (
            c.get(0),
            c.name("word").or(c.name("unit")),
            c.name("number").or(c.name("nth")),
        ) else {
            break;
        };
        // On, unless this turns out to name something.
        from = all.start() + text[all.start()..].chars().next().map_or(1, char::len_utf8);
        let mut end = all.end();
        if let Some(t) = TAIL.find(&text[end..])
            && c.name("number").is_some()
            && ends(end + t.end())
        {
            end += t.end();
        }
        if c.name("open").is_some() {
            match text[end..].chars().next() {
                Some(c @ (')' | '）')) => end += c.len_utf8(),
                _ => continue,
            }
        } else if word.as_str() == "式" {
            continue;
        }
        let Some(kind) = Kind::of(word.as_str()) else {
            continue;
        };
        let latin = word
            .as_str()
            .starts_with(|c: char| c.is_alphabetic() && !is_cjk(c));
        if !ends(end) || (latin && !starts(all.start())) {
            continue;
        }
        let Some(paper) = owner(kind, number.as_str()) else {
            continue;
        };
        out.push(Mention {
            range: all.start()..end,
            kind,
            number: number.as_str(),
            paper,
        });
        let w = word.as_str().to_lowercase();
        let several = !latin
            || w == "pp."
            || w.trim_end_matches('.').ends_with(['s', 'x'])
            || w.ends_with("en");
        while several && let Some(m) = MORE.captures(&text[end..]).and_then(|m| m.get(1)) {
            let range = end + m.start()..end + m.end();
            // "Table 1 2" is no list.
            let joined = text[end..range.start].trim().is_empty();
            let Some(paper) = owner(kind, m.as_str()).filter(|_| ends(range.end) && !joined) else {
                break;
            };
            end = range.end;
            let number = &text[range.clone()];
            out.push(Mention {
                range,
                kind,
                number,
                paper,
            });
        }
        from = end;
    }
    out
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(texts: &[&str]) -> Places {
        let pages: Vec<_> = texts
            .iter()
            .enumerate()
            .map(|(i, t)| ((i + 1).to_string(), t.to_string()))
            .collect();
        Places::new(&pages)
    }

    fn sample() -> Places {
        pages(&[
            "1 University of Somewhere\nContents\n2 Method . . . . . . 2\nTable 1 Results 3\n1 Introduction\n\
             Table 1 shows that it works, as in\nFigure 2 of the last study.",
            "2 Method\n2.1 The setting\nL = a + b (4)\nFigure 1: The model.\nTable 2 Sizes of things",
            "Table 1: Results\nTable 1: Results of the second run\n12.5 43.1\nTABLE IV\nFig. 3. More\n(5)\nA.1 Proofs",
        ])
    }

    /// The links in an answer about one paper, as `text>kind/number`.
    fn links(answer: &str) -> Vec<String> {
        let places = sample();
        let paper = Uuid::from_u128(1);
        let out = link(
            answer,
            &[Source {
                paper,
                places: &places,
            }],
        );
        let mut found = Vec::new();
        let mut rest = out.as_str();
        let mark = format!("]({PLACE}{paper}/");
        while let Some(i) = rest.find(&mark) {
            let text = &rest[rest[..i].rfind('[').unwrap() + 1..i];
            let after = &rest[i + mark.len()..];
            let end = after.find(')').unwrap();
            found.push(format!("{text}>{}", &after[..end]));
            rest = &after[end..];
        }
        found
    }

    #[test]
    fn finds_a_quote_as_a_model_copies_it() {
        let page = |label: &str, text: &str| (label.to_string(), text.to_string());
        let pages = [
            page("1", "The model wins."),
            page(
                "2",
                "A the model wins.\nWe call it “self-at-\ntention”, the ﬁrst.",
            ),
            page("3", "Nothing\nhere. The model wins."),
        ];
        let found = find_quote(&pages, Some(1), "\"Self-attention\", the first").unwrap();
        assert_eq!(found.page, 1);
        assert_eq!(found.quote, "self-at- tention”, the ﬁrst");
        // The page named first, then the nearest.
        let on = |page| find_quote(&pages, page, "the model wins").unwrap().page;
        assert_eq!((on(Some(2)), on(Some(1)), on(None)), (2, 1, 0));
        assert_eq!(find_quote(&pages, Some(1), "the model loses"), None);
        assert_eq!(find_quote(&pages, None, " - "), None);

        assert_eq!(find_page(&pages, " 3 "), Some(2));
        let front = [page("i", ""), page("1", "")];
        assert_eq!(find_page(&front, "1"), Some(1));
        assert_eq!(find_page(&front, "2"), Some(1));
        assert_eq!(
            (find_page(&front, "0"), find_page(&front, "9")),
            (None, None)
        );
    }

    #[test]
    fn formulas_stay_as_they_are() {
        let formulas = [
            "$x_{Table 1}$",
            "$$\nL = a + b \\tag{Table 1}\n$$",
            r"\(a \text{ in Table 1}\)",
            r"\[[Table 1](b)\]",
            r"$5\$ + \text{Table 1}$",
        ];
        for f in formulas {
            assert!(links(f).is_empty(), "{f}");
            assert_eq!(links(&format!("{f} and Table 1")), ["Table 1>table/1"]);
            assert_eq!(unlinked(f), f);
        }
        // Prices and lone signs are no formulas.
        for text in [
            "$5 in Table 1, $6 later",
            "US$ in Table 1 or C$",
            r"\$a in Table 1\$",
            "$ Table 1 $",
        ] {
            assert_eq!(links(text), ["Table 1>table/1"], "{text}");
        }
    }

    #[test]
    fn finds_captions_headings_and_equations() {
        let p = sample();
        let page = |kind, n: &str| p.find(kind, n).map(|p| (p.page, p.quote.as_str()));
        assert_eq!(page(Kind::Table, "1"), Some((2, "Table 1: Results")));
        assert_eq!(page(Kind::Table, "2"), Some((1, "Table 2 Sizes of things")));
        assert_eq!(page(Kind::Table, "iv"), Some((2, "TABLE IV")));
        assert_eq!(page(Kind::Figure, "1"), Some((1, "Figure 1: The model.")));
        assert_eq!(page(Kind::Figure, "3"), Some((2, "Fig. 3. More")));
        // Only spoken of, never shown.
        assert_eq!(page(Kind::Figure, "2"), None);
        assert_eq!(page(Kind::Section, "1"), Some((0, "1 Introduction")));
        assert_eq!(page(Kind::Section, "2"), Some((1, "2 Method")));
        assert_eq!(page(Kind::Section, "2.1"), Some((1, "2.1 The setting")));
        assert_eq!(page(Kind::Section, "A.1"), Some((2, "A.1 Proofs")));
        assert_eq!(page(Kind::Equation, "4"), Some((1, "L = a + b (4)")));
        assert_eq!(page(Kind::Equation, "5"), Some((2, "(5)")));
        assert_eq!(page(Kind::Page, "3"), Some((2, "")));
        assert_eq!(page(Kind::Page, "4"), None);
    }

    #[test]
    fn counts_the_matches_before_a_line() {
        let p = pages(&["as in (4)\nx (4) = y and\n(4)"]);
        let place = p.find(Kind::Equation, "4").unwrap();
        assert_eq!((place.quote.as_str(), place.occurrence), ("(4)", 2));
    }

    #[test]
    fn links_what_an_answer_names() {
        assert_eq!(
            links("**Table 1** (p. 3) and Fig. 1a; see Section 2.1, Eq. (4)."),
            [
                "Table 1>table/1",
                "p. 3>page/3",
                "Fig. 1a>figure/1",
                "Section 2.1>section/2.1",
                "Eq. (4)>equation/4"
            ]
        );
        assert_eq!(
            links("Tables 1, 2 and IV"),
            ["Tables 1>table/1", "2>table/2", "IV>table/IV"]
        );
        assert_eq!(links("pp. 2–3"), ["pp. 2–3>page/2"]);
        assert_eq!(
            links("如表1和图 1所示（第 2 页），见Table 2中的式(4)"),
            [
                "表1>table/1",
                "图 1>figure/1",
                "第 2 页>page/2",
                "Table 2>table/2",
                "式(4)>equation/4"
            ]
        );
        assert_eq!(
            links("Tabelle 1 (S. 3)"),
            ["Tabelle 1>table/1", "S. 3>page/3"]
        );
    }

    #[test]
    fn links_nothing_else() {
        for answer in [
            "Table 9 and p. 40",
            "Table 10 and Table 1b2",
            "Hyp. 3, vegetable 1, page in",
            "`Table 1` and ``a ` Table 1``",
            "```\nTable 1\n```",
            "[Table 1](https://example.org) https://example.org/Table 1",
            "形式 4",
        ] {
            let out = links(answer);
            // The address ends at the space; "1" alone names nothing.
            assert!(out.is_empty(), "{answer}: {out:?}");
        }
        assert_eq!(links("a ` b Table 1"), ["Table 1>table/1"]);
    }

    #[test]
    fn several_papers_are_told_apart() {
        let (a, b) = (sample(), pages(&["Table 1: Other", "Table 7: Only here"]));
        let (ia, ib) = (Uuid::from_u128(1 << 100), Uuid::from_u128(2 << 100));
        let sources = [
            Source {
                paper: ia,
                places: &a,
            },
            Source {
                paper: ib,
                places: &b,
            },
        ];
        // Both have the first; only one the other.
        let out = link("Table 1 and Table 7", &sources);
        assert_eq!(out, format!("Table 1 and [Table 7](place:{ib}/table/7)"));
        let r = reference(ib);
        let out = link(
            &format!("[Table 1, p. 1]({r}), [there]({r}), [x](ref:99999999)"),
            &sources,
        );
        assert_eq!(
            out,
            format!("[Table 1, p. 1](place:{ib}/table/1), [there](place:{ib}), x")
        );
        let arriving = link(&format!("See [Table 1]({}", &r[..7]), &sources);
        assert_eq!(arriving, "See Table 1");
        assert_eq!(
            unlinked(&format!("See [Table 1]({r}) [a](b)")),
            "See Table 1 [a](b)"
        );
        assert_eq!(
            read_link(&format!("place:{ib}/table/1")),
            Some((ib, Some((Kind::Table, "1"))))
        );
        assert_eq!(read_link(&format!("place:{ib}")), Some((ib, None)));
        assert_eq!(read_link("https://example.org"), None);
    }
}
