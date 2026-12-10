//! BibTeX import and export.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::{Author, Paper, PaperType};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub entry_type: String,
    pub key: String,
    /// Lowercased field names, values with LaTeX already decoded.
    pub fields: Vec<(String, String)>,
}

impl Entry {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.trim().is_empty())
    }
}

/// Parses every entry it can; a malformed entry is skipped, not fatal.
pub fn parse(source: &str) -> Vec<Entry> {
    let mut p = Parser {
        s: source.as_bytes(),
        src: source,
        i: 0,
        strings: default_strings(),
    };
    let mut out = Vec::new();
    while let Some(at) = p.src[p.i..].find('@') {
        p.i += at + 1;
        let kind = p.ident().to_ascii_lowercase();
        p.ws();
        let Some(open) = p.peek() else { break };
        if open != b'{' && open != b'(' {
            continue;
        }
        let close = if open == b'{' { b'}' } else { b')' };
        p.i += 1;
        match kind.as_str() {
            "comment" | "preamble" => {
                p.skip_balanced(open, close);
            }
            "string" => {
                p.ws();
                let name = p.ident().to_ascii_lowercase();
                p.ws();
                if p.peek() == Some(b'=') {
                    p.i += 1;
                    let value = p.value();
                    p.strings.insert(name, value);
                }
                p.skip_until(close);
            }
            _ => {
                if let Some(entry) = p.entry(&kind, close) {
                    out.push(entry);
                }
            }
        }
    }
    out
}

fn default_strings() -> HashMap<String, String> {
    [
        ("jan", "January"),
        ("feb", "February"),
        ("mar", "March"),
        ("apr", "April"),
        ("may", "May"),
        ("jun", "June"),
        ("jul", "July"),
        ("aug", "August"),
        ("sep", "September"),
        ("oct", "October"),
        ("nov", "November"),
        ("dec", "December"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
    strings: HashMap<String, String>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn ws(&mut self) {
        while self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    fn ident(&mut self) -> String {
        let start = self.i;
        while self
            .peek()
            .is_some_and(|c| !c.is_ascii_whitespace() && !b"{}(),=#\"".contains(&c))
        {
            self.i += 1;
        }
        self.src[start..self.i].to_string()
    }

    fn skip_until(&mut self, close: u8) {
        while let Some(c) = self.peek() {
            self.i += 1;
            if c == close {
                break;
            }
        }
    }

    fn skip_balanced(&mut self, open: u8, close: u8) {
        let mut depth = 1;
        while let Some(c) = self.peek() {
            self.i += 1;
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
        }
    }

    fn entry(&mut self, kind: &str, close: u8) -> Option<Entry> {
        self.ws();
        let key = self.ident();
        self.ws();
        let mut entry = Entry {
            entry_type: kind.to_string(),
            key,
            fields: Vec::new(),
        };
        if self.peek() == Some(b',') {
            self.i += 1;
        }
        loop {
            self.ws();
            match self.peek() {
                None => return Some(entry),
                Some(c) if c == close => {
                    self.i += 1;
                    return Some(entry);
                }
                Some(b',') => {
                    self.i += 1;
                    continue;
                }
                Some(b'@') => return Some(entry),
                _ => {}
            }
            let name = self.ident().to_ascii_lowercase();
            if name.is_empty() {
                self.i += 1;
                continue;
            }
            self.ws();
            if self.peek() != Some(b'=') {
                continue;
            }
            self.i += 1;
            let raw = self.value();
            // Names are decoded after splitting, so braces can still protect
            // a corporate author such as {Google Brain}.
            let value = if matches!(name.as_str(), "file" | "url" | "doi" | "author" | "editor") {
                raw
            } else {
                decode_latex(&raw)
            };
            entry.fields.push((name, value));
        }
    }

    /// One field value: braced, quoted, number or macro, joined with `#`.
    fn value(&mut self) -> String {
        let mut out = String::new();
        loop {
            self.ws();
            match self.peek() {
                Some(b'{') => {
                    self.i += 1;
                    let start = self.i;
                    let mut depth = 1;
                    while let Some(c) = self.peek() {
                        if c == b'\\' {
                            self.i += 2;
                            continue;
                        }
                        if c == b'{' {
                            depth += 1;
                        } else if c == b'}' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        self.i += 1;
                    }
                    out.push_str(&self.src[start..self.i.min(self.s.len())]);
                    self.i += 1;
                }
                Some(b'"') => {
                    self.i += 1;
                    let start = self.i;
                    let mut depth = 0;
                    while let Some(c) = self.peek() {
                        if c == b'\\' {
                            self.i += 2;
                            continue;
                        }
                        match c {
                            b'{' => depth += 1,
                            b'}' => depth -= 1,
                            b'"' if depth == 0 => break,
                            _ => {}
                        }
                        self.i += 1;
                    }
                    out.push_str(&self.src[start..self.i.min(self.s.len())]);
                    self.i += 1;
                }
                Some(_) => {
                    let word = self.ident();
                    if word.is_empty() {
                        break;
                    }
                    match self.strings.get(&word.to_ascii_lowercase()) {
                        Some(v) => out.push_str(v),
                        None => out.push_str(&word),
                    }
                }
                None => break,
            }
            self.ws();
            if self.peek() == Some(b'#') {
                self.i += 1;
            } else {
                break;
            }
        }
        out
    }
}

fn accent(cmd: char, base: char) -> Option<char> {
    let table: &[(char, &str, &str)] = &[
        ('"', "aeiouyAEIOU", "äëïöüÿÄËÏÖÜ"),
        ('\'', "aeiouyAEIOUYcnszCNSZ", "áéíóúýÁÉÍÓÚÝćńśźĆŃŚŹ"),
        ('`', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
        ('^', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
        ('~', "anoANO", "ãñõÃÑÕ"),
        ('c', "csCS", "çşÇŞ"),
        ('v', "cszrnCSZRNe", "čšžřňČŠŽŘŇě"),
        ('H', "ouOU", "őűŐŰ"),
        ('u', "agAG", "ăğĂĞ"),
        ('=', "aeiouAEIOU", "āēīōūĀĒĪŌŪ"),
        ('.', "zZI", "żŻİ"),
        ('k', "aeAE", "ąęĄĘ"),
        ('r', "aAuU", "åÅůŮ"),
    ];
    table
        .iter()
        .find(|(c, ..)| *c == cmd)
        .and_then(|(_, from, to)| {
            from.chars()
                .position(|c| c == base)
                .and_then(|i| to.chars().nth(i))
        })
}

/// Turns common LaTeX markup into plain Unicode text.
pub fn decode_latex(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' if i + 1 < chars.len() => {
                let cmd = chars[i + 1];
                if "\"'`^~=.".contains(cmd)
                    || (cmd.is_ascii_alphabetic()
                        && "cvHukr".contains(cmd)
                        && i + 2 < chars.len()
                        && !chars[i + 2].is_ascii_alphabetic())
                {
                    // \"o, \"{o}, \c{c}, \v s
                    let mut j = i + 2;
                    while j < chars.len() && chars[j] == ' ' && cmd.is_ascii_alphabetic() {
                        j += 1;
                    }
                    let (base, next) = if chars.get(j) == Some(&'{') {
                        let base = chars.get(j + 1).copied();
                        let skip = if chars.get(j + 2) == Some(&'}') {
                            j + 3
                        } else {
                            j + 2
                        };
                        (base, skip)
                    } else {
                        (chars.get(j).copied(), j + 1)
                    };
                    let base = match base {
                        Some('\\')
                            if chars.get(j + 1) == Some(&'i') || chars.get(j + 2) == Some(&'i') =>
                        {
                            Some('i')
                        }
                        b => b,
                    };
                    if let Some(b) = base
                        && let Some(a) = accent(cmd, b)
                    {
                        out.push(a);
                        i = next;
                        continue;
                    }
                    i += 2;
                    continue;
                }
                // Named commands: \ss, \o, \aa, \&, \%, ...
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_ascii_alphabetic() {
                    j += 1;
                }
                if j == i + 1 {
                    // \& \% \_ \$ \# \{ \}
                    out.push(cmd);
                    i += 2;
                    continue;
                }
                let name: String = chars[i + 1..j].iter().collect();
                let replacement = match name.as_str() {
                    "ss" => Some("ß"),
                    "o" => Some("ø"),
                    "O" => Some("Ø"),
                    "aa" => Some("å"),
                    "AA" => Some("Å"),
                    "ae" => Some("æ"),
                    "AE" => Some("Æ"),
                    "oe" => Some("œ"),
                    "OE" => Some("Œ"),
                    "l" => Some("ł"),
                    "L" => Some("Ł"),
                    "i" => Some("ı"),
                    "textendash" => Some("–"),
                    "textemdash" => Some("—"),
                    "ldots" | "dots" => Some("…"),
                    "LaTeX" => Some("LaTeX"),
                    "TeX" => Some("TeX"),
                    _ => None,
                };
                // \emph{x}, \textit{x}: no replacement drops the command and
                // keeps the argument.
                if let Some(r) = replacement {
                    out.push_str(r);
                }
                i = j;
                if chars.get(i) == Some(&' ') && replacement.is_some() {
                    i += 1;
                }
            }
            '{' | '}' => i += 1,
            '~' => {
                out.push(' ');
                i += 1;
            }
            '-' if chars.get(i + 1) == Some(&'-') => {
                if chars.get(i + 2) == Some(&'-') {
                    out.push('—');
                    i += 3;
                } else {
                    out.push('–');
                    i += 2;
                }
            }
            c if c.is_whitespace() => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out.trim().to_string()
}

/// Splits a BibTeX `author` field on top-level `and`.
pub fn split_authors(raw: &str) -> Vec<Author> {
    let mut names = Vec::new();
    let mut depth = 0;
    let mut current = String::new();
    let words: Vec<&str> = raw.split_whitespace().collect();
    for w in words {
        if depth == 0 && w.eq_ignore_ascii_case("and") {
            names.push(std::mem::take(&mut current));
            continue;
        }
        depth += w.matches('{').count() as i32 - w.matches('}').count() as i32;
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(w);
    }
    if !current.is_empty() {
        names.push(current);
    }
    names
        .into_iter()
        .filter(|n| !n.trim().eq_ignore_ascii_case("others"))
        .map(|n| {
            // "{Google Brain}" is one corporate name.
            let trimmed = n.trim();
            if trimmed.starts_with('{') && trimmed.ends_with('}') && !trimmed[1..].contains('{') {
                Author::new(decode_latex(trimmed), "")
            } else {
                Author::parse(&decode_latex(&n))
            }
        })
        .collect()
}

fn paper_type_of(entry_type: &str) -> PaperType {
    PaperType::from_key(entry_type)
}

/// Builds a paper from an entry. Returns the paper and its keyword list, which
/// the importer turns into tags.
pub fn to_paper(entry: &Entry) -> (Paper, Vec<String>) {
    let mut p = Paper::new(entry.get("title").unwrap_or("Untitled"));
    if let Some(a) = entry.fields.iter().find(|(k, _)| k == "author") {
        p.authors = split_authors(&a.1);
    } else if let Some(e) = entry.get("editor") {
        p.authors = split_authors(e);
    }
    p.year = entry
        .get("year")
        .or_else(|| entry.get("date"))
        .and_then(|y| {
            y.chars()
                .filter(|c| c.is_ascii_digit())
                .take(4)
                .collect::<String>()
                .parse()
                .ok()
        });
    p.paper_type = paper_type_of(&entry.entry_type);
    p.journal = entry
        .get("journal")
        .or_else(|| entry.get("journaltitle"))
        .or_else(|| entry.get("booktitle"))
        .or_else(|| entry.get("school"))
        .or_else(|| entry.get("institution"))
        .or_else(|| entry.get("howpublished"))
        .or_else(|| {
            if p.paper_type == PaperType::Book {
                entry.get("publisher")
            } else {
                None
            }
        })
        .unwrap_or("")
        .to_string();
    p.publisher = entry.get("publisher").unwrap_or("").to_string();
    p.volume = entry.get("volume").unwrap_or("").to_string();
    p.issue = entry
        .get("number")
        .or_else(|| entry.get("issue"))
        .unwrap_or("")
        .to_string();
    p.pages = entry.get("pages").unwrap_or("").replace('–', "-");
    p.doi = entry
        .get("doi")
        .map(crate::identifiers::normalize_doi)
        .unwrap_or_default();
    p.abstract_text = entry.get("abstract").unwrap_or("").to_string();
    p.isbn = entry.get("isbn").unwrap_or("").to_string();
    p.url = entry.get("url").unwrap_or("").to_string();
    p.note = entry
        .get("note")
        .or_else(|| entry.get("annote"))
        .unwrap_or("")
        .to_string();
    if entry
        .get("archiveprefix")
        .or_else(|| entry.get("eprinttype"))
        .is_some_and(|a| a.eq_ignore_ascii_case("arxiv"))
    {
        p.arxiv_id = entry.get("eprint").unwrap_or("").to_string();
    }
    p.citekey = entry.key.clone();
    p.pdf_path = entry.get("file").and_then(pdf_from_file_field);
    let keywords = entry
        .get("keywords")
        .map(|k| {
            k.split([',', ';'])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    (p, keywords)
}

/// Reads JabRef/Zotero (`description:path:type`, with `\:` and `\\` escaped)
/// and plain path forms, including Windows paths with a drive letter.
fn pdf_from_file_field(field: &str) -> Option<PathBuf> {
    split_unescaped(field, ';').into_iter().find_map(|entry| {
        let entry = entry.trim();
        // A plain path, e.g. `C:\papers\a.pdf` or `/papers/a.pdf`.
        std::iter::once(unescape(entry))
            .chain(
                split_unescaped(entry, ':')
                    .iter()
                    .map(|s| unescape(s.trim())),
            )
            .filter(|s| s.to_ascii_lowercase().ends_with(".pdf"))
            .map(PathBuf::from)
            .find(|p| p.is_absolute())
    })
}

/// Splits on `sep` where it is not escaped with a backslash.
fn split_unescaped(s: &str, sep: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut escaped) = (0, false);
    for (i, c) in s.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == sep {
            parts.push(&s[start..i]);
            start = i + c.len_utf8();
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Undoes JabRef's `\:`, `\;` and `\\` escapes. Other backslashes, such as
/// those in an unescaped Windows path, stay.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next @ (':' | ';' | '\\')) = chars.peek()
        {
            out.push(next);
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

/// Which optional fields a BibTeX export writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportFields {
    pub doi: bool,
    pub url: bool,
    pub abstract_text: bool,
    pub isbn: bool,
    pub note: bool,
    pub keywords: bool,
    pub file: bool,
    pub eprint: bool,
}

impl Default for ExportFields {
    fn default() -> Self {
        Self {
            doi: true,
            url: true,
            abstract_text: false,
            isbn: true,
            note: false,
            keywords: false,
            file: false,
            eprint: true,
        }
    }
}

fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' | '%' | '#' | '_' | '$' => {
                out.push('\\');
                out.push(c);
            }
            '{' | '}' => {}
            c => out.push(c),
        }
    }
    out
}

fn bibtex_type(t: PaperType) -> &'static str {
    match t {
        PaperType::Thesis => "phdthesis",
        PaperType::Report => "techreport",
        PaperType::Manuscript => "unpublished",
        PaperType::Preprint
        | PaperType::Dataset
        | PaperType::Software
        | PaperType::Online
        | PaperType::Patent => "misc",
        t => t.key(),
    }
}

/// Writes one entry. `key` is the citekey to use (already made unique).
pub fn write_entry(p: &Paper, key: &str, keywords: &[String], fields: &ExportFields) -> String {
    let mut f: Vec<(&str, String)> = Vec::new();
    f.push(("title", format!("{{{}}}", escape(&p.title))));
    if !p.authors.is_empty() {
        let names: Vec<String> = p.authors.iter().map(|a| escape(&a.last_first())).collect();
        f.push(("author", names.join(" and ")));
    }
    if let Some(y) = p.year {
        f.push(("year", y.to_string()));
    }
    let venue_field = match p.paper_type {
        PaperType::InProceedings | PaperType::InCollection | PaperType::InBook => "booktitle",
        PaperType::Thesis => "school",
        PaperType::Report => "institution",
        PaperType::Book => "",
        PaperType::Online
        | PaperType::Misc
        | PaperType::Dataset
        | PaperType::Software
        | PaperType::Preprint
        | PaperType::Patent => "howpublished",
        PaperType::Manuscript => "note",
        _ => "journal",
    };
    if !venue_field.is_empty() && !p.journal.is_empty() {
        f.push((venue_field, escape(&p.journal)));
    }
    let publisher = if p.publisher.is_empty() && p.paper_type == PaperType::Book {
        &p.journal
    } else {
        &p.publisher
    };
    if !publisher.is_empty() {
        f.push(("publisher", escape(publisher)));
    }
    for (name, value) in [("volume", &p.volume), ("number", &p.issue)] {
        if !value.is_empty() {
            f.push((name, escape(value)));
        }
    }
    if !p.pages.is_empty() {
        f.push((
            "pages",
            escape(
                &p.pages
                    .replace(['–', '—'], "-")
                    .replace('-', "--")
                    .replace("----", "--"),
            ),
        ));
    }
    if fields.doi && !p.doi.is_empty() {
        f.push(("doi", p.doi.clone()));
    }
    if fields.isbn && !p.isbn.is_empty() {
        f.push(("isbn", p.isbn.clone()));
    }
    if fields.url && !p.url.is_empty() {
        f.push(("url", p.url.clone()));
    }
    if fields.eprint && !p.arxiv_id.is_empty() {
        f.push(("eprint", p.arxiv_id.clone()));
        f.push(("archiveprefix", "arXiv".into()));
    }
    if fields.abstract_text && !p.abstract_text.is_empty() {
        f.push(("abstract", escape(&p.abstract_text)));
    }
    if fields.note && !p.note.is_empty() {
        f.push(("note", escape(&p.note)));
    }
    if fields.keywords && !keywords.is_empty() {
        f.push(("keywords", escape(&keywords.join(", "))));
    }
    if fields.file
        && let Some(path) = &p.pdf_path
    {
        f.push(("file", format!(":{}:application/pdf", path.display())));
    }
    let width = f.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    let body: Vec<String> = f
        .into_iter()
        .map(|(k, v)| {
            let bare =
                (v.starts_with('{') && v.ends_with('}')) || v.chars().all(|c| c.is_ascii_digit());
            let v = if bare { v } else { format!("{{{v}}}") };
            format!("  {k:<width$} = {v}")
        })
        .collect();
    format!(
        "@{}{{{},\n{}\n}}\n",
        bibtex_type(p.paper_type),
        key,
        body.join(",\n")
    )
}

/// Gives each paper a key, keeping existing ones and suffixing duplicates.
pub fn export_keys(papers: &[&Paper], pattern: &str) -> Vec<String> {
    let mut taken: HashSet<String> = HashSet::new();
    papers
        .iter()
        .map(|p| {
            let key = if !p.citekey.is_empty() && !taken.contains(&p.citekey) {
                p.citekey.clone()
            } else {
                crate::citekey::unique(pattern, p, &taken)
            };
            taken.insert(key.clone());
            key
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
@string{nips = "Advances in Neural Information Processing Systems"}
@comment{ignored {nested} }
@inproceedings{vaswani:2017,
  title = {Attention Is {All} You Need},
  author = {Vaswani, Ashish and Shazeer, Noam and Parmar, Niki and others},
  booktitle = nips # " 30",
  year = 2017,
  pages = {5998--6008},
  keywords = {attention, transformers},
}
@article{godel1931,
  title = "{\"U}ber formal unentscheidbare S{\"a}tze",
  author = "G\"{o}del, Kurt",
  journal = {Monatshefte f\"ur Mathematik und Physik},
  volume = {38}, number = {1},
  doi = {10.1007/BF01700692},
  file = {:/Users/me/papers/godel.pdf:application/pdf}
}
"#;

    #[test]
    fn parses_entries_strings_and_accents() {
        let entries = parse(SAMPLE);
        assert_eq!(entries.len(), 2);
        let (p, kw) = to_paper(&entries[0]);
        assert_eq!(p.title, "Attention Is All You Need");
        assert_eq!(p.authors.len(), 3);
        assert_eq!(p.authors[0], Author::new("Vaswani", "Ashish"));
        assert_eq!(
            p.journal,
            "Advances in Neural Information Processing Systems 30"
        );
        assert_eq!(p.year, Some(2017));
        assert_eq!(p.paper_type, PaperType::InProceedings);
        assert_eq!(kw, vec!["attention", "transformers"]);
        let (g, _) = to_paper(&entries[1]);
        assert_eq!(g.title, "Über formal unentscheidbare Sätze");
        assert_eq!(g.authors[0], Author::new("Gödel", "Kurt"));
        assert_eq!(g.journal, "Monatshefte für Mathematik und Physik");
        // A Unix path is not absolute on Windows, so it isn't linked there.
        #[cfg(not(windows))]
        assert_eq!(
            g.pdf_path.as_deref(),
            Some(std::path::Path::new("/Users/me/papers/godel.pdf"))
        );
    }

    #[test]
    fn file_fields_unescape_and_drop_relative_paths() {
        assert_eq!(split_unescaped(r"a\:b:c", ':'), [r"a\:b", "c"]);
        assert_eq!(unescape(r"C\:\\Users\\a.pdf"), r"C:\Users\a.pdf");
        // Relative paths can't be resolved, so they're dropped.
        assert_eq!(pdf_from_file_field("papers/a.pdf"), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_paths_in_jabref_and_plain_form() {
        assert_eq!(
            pdf_from_file_field(":/Users/me/a.pdf:application/pdf"),
            Some(PathBuf::from("/Users/me/a.pdf"))
        );
        assert_eq!(
            pdf_from_file_field("/Users/me/a b.pdf"),
            Some(PathBuf::from("/Users/me/a b.pdf"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_keep_their_drive_letter() {
        // Zotero and JabRef escape the drive colon and backslashes.
        assert_eq!(
            pdf_from_file_field(r"Full Text PDF:C\:\\Users\\me\\a.pdf:application/pdf"),
            Some(PathBuf::from(r"C:\Users\me\a.pdf"))
        );
        // A plain path, as some tools write it.
        assert_eq!(
            pdf_from_file_field(r"C:\Users\me\a.pdf"),
            Some(PathBuf::from(r"C:\Users\me\a.pdf"))
        );
    }

    #[test]
    fn round_trips_through_writer() {
        let (p, kw) = to_paper(&parse(SAMPLE)[0]);
        let out = write_entry(&p, "vaswani:2017", &kw, &ExportFields::default());
        assert!(out.starts_with("@inproceedings{vaswani:2017,"));
        assert!(out.contains("pages     = {5998--6008}"));
        let (again, _) = to_paper(&parse(&out)[0]);
        assert_eq!(again.title, p.title);
        assert_eq!(again.authors, p.authors);
        assert_eq!(again.pages, "5998-6008");
    }

    #[test]
    fn export_keys_suffix_duplicates() {
        let mut a = Paper::new("A");
        a.authors = vec![Author::new("Smith", "J")];
        a.year = Some(2020);
        let b = a.clone();
        let keys = export_keys(&[&a, &b], "{auth}{year}");
        assert_eq!(keys, vec!["smith2020", "smith2020a"]);
    }
}
