use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type PaperId = Uuid;
pub type CollectionId = Uuid;
pub type TagId = Uuid;

/// Collections nest at most this deep (a root collection is depth 1).
pub const MAX_COLLECTION_DEPTH: usize = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    pub family: String,
    pub given: String,
}

impl Author {
    pub fn new(family: impl Into<String>, given: impl Into<String>) -> Self {
        Self {
            family: family.into(),
            given: given.into(),
        }
    }

    /// Reads one person's name. "Last, First" keeps the comma as the split, so
    /// editing an author written that way never turns them into two people.
    pub fn parse(name: &str) -> Self {
        let name = name.trim();
        if let Some((family, given)) = name.split_once(',') {
            return Self::new(family.trim(), given.trim());
        }
        match name.rsplit_once(char::is_whitespace) {
            Some((given, family)) => Self::new(family.trim(), given.trim()),
            None => Self::new(name, ""),
        }
    }

    /// Splits a display list. Semicolons and newlines always separate people;
    /// commas do only when no entry is in "Last, First" form, which is
    /// detected by every comma-separated part being a single word.
    pub fn parse_list(text: &str) -> Vec<Author> {
        let text = text.trim();
        if text.is_empty() {
            return Vec::new();
        }
        let parts: Vec<&str> = if text.contains(';') || text.contains('\n') {
            text.split([';', '\n']).collect()
        } else if text.contains(" and ") {
            text.split(" and ").collect()
        } else {
            let comma_parts: Vec<&str> = text.split(',').map(str::trim).collect();
            let single_words = comma_parts.iter().all(|p| !p.contains(char::is_whitespace));
            if comma_parts.len() == 2 && single_words {
                // "Vaswani, Ashish": one person.
                vec![text]
            } else {
                comma_parts
            }
        };
        parts
            .into_iter()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(Author::parse)
            .collect()
    }

    pub fn display(&self) -> String {
        if self.given.is_empty() {
            self.family.clone()
        } else {
            format!("{} {}", self.given, self.family)
        }
    }

    pub fn last_first(&self) -> String {
        if self.given.is_empty() {
            self.family.clone()
        } else {
            format!("{}, {}", self.family, self.given)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaperType {
    #[default]
    Article,
    Book,
    InBook,
    InCollection,
    InProceedings,
    Proceedings,
    Thesis,
    Report,
    Online,
    Dataset,
    Software,
    Patent,
    Manuscript,
    Preprint,
    Misc,
}

impl PaperType {
    pub const ALL: [PaperType; 15] = [
        PaperType::Article,
        PaperType::Book,
        PaperType::InBook,
        PaperType::InCollection,
        PaperType::InProceedings,
        PaperType::Proceedings,
        PaperType::Thesis,
        PaperType::Report,
        PaperType::Online,
        PaperType::Dataset,
        PaperType::Software,
        PaperType::Patent,
        PaperType::Manuscript,
        PaperType::Preprint,
        PaperType::Misc,
    ];

    pub fn key(self) -> &'static str {
        match self {
            PaperType::Article => "article",
            PaperType::Book => "book",
            PaperType::InBook => "inbook",
            PaperType::InCollection => "incollection",
            PaperType::InProceedings => "inproceedings",
            PaperType::Proceedings => "proceedings",
            PaperType::Thesis => "thesis",
            PaperType::Report => "report",
            PaperType::Online => "online",
            PaperType::Dataset => "dataset",
            PaperType::Software => "software",
            PaperType::Patent => "patent",
            PaperType::Manuscript => "manuscript",
            PaperType::Preprint => "preprint",
            PaperType::Misc => "misc",
        }
    }

    pub fn from_key(key: &str) -> Self {
        let key = key.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|t| t.key() == key)
            .unwrap_or(match key.as_str() {
                "phdthesis" | "mastersthesis" => PaperType::Thesis,
                "techreport" => PaperType::Report,
                "conference" => PaperType::InProceedings,
                "unpublished" => PaperType::Manuscript,
                "electronic" | "www" | "webpage" => PaperType::Online,
                _ => PaperType::Misc,
            })
    }

    /// The inspector's small caps label.
    pub fn label(self) -> &'static str {
        match self {
            PaperType::Article => "Journal Article",
            PaperType::Book => "Book",
            PaperType::InBook => "Book Chapter",
            PaperType::InCollection => "Book Section",
            PaperType::InProceedings => "Conference Paper",
            PaperType::Proceedings => "Proceedings",
            PaperType::Thesis => "Thesis",
            PaperType::Report => "Report",
            PaperType::Online => "Web Page",
            PaperType::Dataset => "Dataset",
            PaperType::Software => "Software",
            PaperType::Patent => "Patent",
            PaperType::Manuscript => "Manuscript",
            PaperType::Preprint => "Preprint",
            PaperType::Misc => "Document",
        }
    }
}

/// The one-based physical page currently displayed in the built-in reader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadingPosition {
    pub page: u32,
    pub total: u32,
}

impl ReadingPosition {
    pub fn percent(self) -> u32 {
        (100 * u64::from(self.page))
            .checked_div(u64::from(self.total))
            .unwrap_or(0) as u32
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Paper {
    pub id: PaperId,
    pub title: String,
    pub authors: Vec<Author>,
    pub year: Option<i32>,
    /// Journal, venue, publisher or other primary source.
    pub journal: String,
    pub doi: String,
    pub volume: String,
    pub issue: String,
    pub pages: String,
    pub abstract_text: String,
    pub isbn: String,
    pub url: String,
    pub arxiv_id: String,
    pub publisher: String,
    pub paper_type: PaperType,
    pub citekey: String,
    pub rating: u8,
    pub note: String,
    pub pdf_path: Option<PathBuf>,
    /// The PDF's modification time when its annotations were last read.
    pub pdf_mtime: Option<i64>,
    pub date_added: i64,
    pub date_modified: i64,
}

impl Paper {
    pub fn new(title: impl Into<String>) -> Self {
        let now = chrono::Utc::now().timestamp();
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            date_added: now,
            date_modified: now,
            ..Default::default()
        }
    }

    /// The table's author column: one name, "A & B", or "A et al.".
    pub fn authors_short(&self) -> String {
        match self.authors.as_slice() {
            [] => String::new(),
            [a] => a.display(),
            [a, b] => format!("{} & {}", a.display(), b.display()),
            [a, ..] => format!("{} et al.", a.display()),
        }
    }

    pub fn authors_full(&self) -> String {
        self.authors
            .iter()
            .map(Author::display)
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn has_pdf(&self) -> bool {
        self.pdf_path.is_some()
    }

    pub fn pdf_exists(&self) -> bool {
        self.pdf_path.as_ref().is_some_and(|p| p.is_file())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub id: CollectionId,
    pub name: String,
    pub parent: Option<CollectionId>,
    pub sort_order: i64,
    /// Whether selecting this collection also lists its subcollections' papers.
    pub include_children: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tag {
    pub id: TagId,
    pub name: String,
    /// `#RRGGBB`, or `None` for an uncolored tag.
    pub color: Option<String>,
    pub sort_order: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnnotationKind {
    Highlight,
    Underline,
    StrikeOut,
    Text,
    FreeText,
    Square,
    Circle,
}

impl AnnotationKind {
    pub const ALL: [AnnotationKind; 7] = [
        AnnotationKind::Highlight,
        AnnotationKind::Underline,
        AnnotationKind::StrikeOut,
        AnnotationKind::Text,
        AnnotationKind::FreeText,
        AnnotationKind::Square,
        AnnotationKind::Circle,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AnnotationKind::Highlight => "Highlight",
            AnnotationKind::Underline => "Underline",
            AnnotationKind::StrikeOut => "Strikethrough",
            AnnotationKind::Text => "Text",
            AnnotationKind::FreeText => "Free Text",
            AnnotationKind::Square => "Square",
            AnnotationKind::Circle => "Circle",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            AnnotationKind::Highlight => "highlight",
            AnnotationKind::Underline => "underline",
            AnnotationKind::StrikeOut => "strikeout",
            AnnotationKind::Text => "text",
            AnnotationKind::FreeText => "freetext",
            AnnotationKind::Square => "square",
            AnnotationKind::Circle => "circle",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key.to_ascii_lowercase().as_str() {
            "highlight" => AnnotationKind::Highlight,
            "underline" => AnnotationKind::Underline,
            "strikeout" | "strikethrough" => AnnotationKind::StrikeOut,
            "text" | "note" => AnnotationKind::Text,
            "freetext" => AnnotationKind::FreeText,
            "square" => AnnotationKind::Square,
            "circle" => AnnotationKind::Circle,
            _ => return None,
        })
    }

    /// Square and circle mark a region, which is exported as an image.
    pub fn is_region(self) -> bool {
        matches!(self, AnnotationKind::Square | AnnotationKind::Circle)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    pub kind: AnnotationKind,
    pub page_index: u32,
    pub page_label: String,
    /// x, y, width, height in PDF page space.
    pub rect: [f64; 4],
    pub text: String,
    pub comment: String,
    /// `#RRGGBB`.
    pub color: String,
    pub image_png: Option<Vec<u8>>,
}

impl Annotation {
    /// The page as a reader shows it: the PDF's label when it has one.
    pub fn page_display(&self) -> String {
        if self.page_label.is_empty() {
            (self.page_index + 1).to_string()
        } else {
            self.page_label.clone()
        }
    }
}

/// The highlight colours, as Zotero offers them: `(#RRGGBB, name)`.
pub const HIGHLIGHT_COLORS: [(&str, &str); 8] = [
    ("#ffd400", "Yellow"),
    ("#ff6666", "Red"),
    ("#5fb236", "Green"),
    ("#2ea8e5", "Blue"),
    ("#a28ae5", "Purple"),
    ("#e56eee", "Magenta"),
    ("#f19837", "Orange"),
    ("#aaaaaa", "Gray"),
];

/// The highlight colour called `name`, in English, or written as its `#RRGGBB`.
pub fn highlight_color(name: &str) -> Option<&'static str> {
    let name = name.trim();
    let name = if name.eq_ignore_ascii_case("grey") {
        "gray"
    } else {
        name
    };
    HIGHLIGHT_COLORS
        .iter()
        .find(|(hex, n)| n.eq_ignore_ascii_case(name) || hex.eq_ignore_ascii_case(name))
        .map(|(hex, _)| *hex)
}

/// An entry of the outline (table of contents) a paper was given in Trellis.
/// Like highlights, outlines live in the library, never in the PDF.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineEntry {
    pub title: String,
    /// 0 for the top level.
    #[serde(default)]
    pub level: u32,
    /// The 0-based page it opens.
    pub page: u32,
}

/// A highlight made in Trellis's PDF viewer, with an optional note. It lives in
/// the library, never in the PDF; the viewer finds it again by its quote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Highlight {
    pub id: i64,
    pub paper_id: PaperId,
    pub page_index: u32,
    pub quote: String,
    /// Which occurrence of `quote` on the page, counting from 0.
    pub occurrence: u32,
    /// `#RRGGBB`.
    pub color: String,
    pub note: String,
    pub created: i64,
}

impl Highlight {
    /// The highlight as the inspector and note export see annotations.
    pub fn to_annotation(&self) -> Annotation {
        Annotation {
            kind: AnnotationKind::Highlight,
            page_index: self.page_index,
            page_label: String::new(),
            rect: [0.0; 4],
            text: self.quote.clone(),
            comment: self.note.clone(),
            color: self.color.clone(),
            image_png: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_first_stays_one_person() {
        let authors = Author::parse_list("Vaswani, Ashish");
        assert_eq!(authors, vec![Author::new("Vaswani", "Ashish")]);
        let authors = Author::parse_list("Vaswani, Ashish; Shazeer, Noam");
        assert_eq!(authors.len(), 2);
        assert_eq!(authors[1], Author::new("Shazeer", "Noam"));
        let authors = Author::parse_list("Ashish Vaswani, Noam Shazeer, Niki Parmar");
        assert_eq!(authors.len(), 3);
        assert_eq!(authors[2].family, "Parmar");
    }

    #[test]
    fn short_author_display() {
        let mut p = Paper::new("t");
        p.authors = vec![Author::new("Leung", "Tim"), Author::new("Nguyen", "Hung")];
        assert_eq!(p.authors_short(), "Tim Leung & Hung Nguyen");
        p.authors.push(Author::new("X", "Y"));
        assert_eq!(p.authors_short(), "Tim Leung et al.");
    }
}
