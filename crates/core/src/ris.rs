//! RIS import and export.

use std::path::PathBuf;

use crate::model::{Author, Paper, PaperType};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Record {
    pub fields: Vec<(String, String)>,
}

impl Record {
    fn get(&self, tag: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(t, v)| t == tag && !v.trim().is_empty())
            .map(|(_, v)| v.as_str())
    }

    fn all(&self, tag: &str) -> impl Iterator<Item = &str> {
        self.fields
            .iter()
            .filter(move |(t, _)| t == tag)
            .map(|(_, v)| v.as_str())
    }

    fn first(&self, tags: &[&str]) -> Option<&str> {
        tags.iter().find_map(|t| self.get(t))
    }
}

pub fn parse(source: &str) -> Vec<Record> {
    let mut out = Vec::new();
    let mut current: Option<Record> = None;
    for line in source.lines() {
        let line = line.trim_start_matches('\u{feff}').trim_end();
        // "TY  - JOUR": a two-character tag, two spaces, a dash.
        let tagged = line.len() >= 5 && line.is_char_boundary(2) && line[2..].starts_with("  -");
        if !tagged {
            // Continuation of the previous field's value.
            if let Some(rec) = current.as_mut()
                && let Some(last) = rec.fields.last_mut()
                && !line.trim().is_empty()
            {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
            continue;
        }
        let tag = line[..2].to_string();
        let value = line[5.min(line.len())..].trim().to_string();
        match tag.as_str() {
            "TY" => {
                current = Some(Record {
                    fields: vec![(tag, value)],
                })
            }
            "ER" => {
                if let Some(rec) = current.take() {
                    out.push(rec);
                }
            }
            _ => {
                if let Some(rec) = current.as_mut() {
                    rec.fields.push((tag, value));
                }
            }
        }
    }
    if let Some(rec) = current {
        out.push(rec);
    }
    out
}

fn type_from_ris(ty: &str) -> PaperType {
    match ty.trim() {
        "JOUR" | "JFULL" | "MGZN" | "NEWS" | "EJOUR" => PaperType::Article,
        "BOOK" | "EBOOK" | "EDBOOK" => PaperType::Book,
        "CHAP" | "ECHAP" => PaperType::InBook,
        "CONF" | "CPAPER" => PaperType::InProceedings,
        "THES" => PaperType::Thesis,
        "RPRT" => PaperType::Report,
        "ELEC" | "WEB" | "BLOG" => PaperType::Online,
        "DATA" => PaperType::Dataset,
        "COMP" => PaperType::Software,
        "PAT" => PaperType::Patent,
        "UNPB" | "MANSCPT" => PaperType::Manuscript,
        _ => PaperType::Misc,
    }
}

fn type_to_ris(t: PaperType) -> &'static str {
    match t {
        PaperType::Article => "JOUR",
        PaperType::Book => "BOOK",
        PaperType::InBook | PaperType::InCollection => "CHAP",
        PaperType::InProceedings | PaperType::Proceedings => "CPAPER",
        PaperType::Thesis => "THES",
        PaperType::Report => "RPRT",
        PaperType::Online => "ELEC",
        PaperType::Dataset => "DATA",
        PaperType::Software => "COMP",
        PaperType::Patent => "PAT",
        PaperType::Manuscript | PaperType::Preprint => "UNPB",
        PaperType::Misc => "GEN",
    }
}

/// Builds a paper and its keywords from a record.
pub fn to_paper(r: &Record) -> (Paper, Vec<String>) {
    let mut p = Paper::new(r.first(&["TI", "T1", "CT"]).unwrap_or("Untitled"));
    p.paper_type = type_from_ris(r.get("TY").unwrap_or("GEN"));
    p.authors = ["AU", "A1"]
        .iter()
        .flat_map(|t| r.all(t))
        .filter(|a| !a.trim().is_empty())
        .map(Author::parse)
        .collect();
    if p.authors.is_empty() {
        p.authors = ["A2", "ED"]
            .iter()
            .flat_map(|t| r.all(t))
            .map(Author::parse)
            .collect();
    }
    p.year = r.first(&["PY", "Y1", "DA"]).and_then(|y| {
        y.chars()
            .filter(|c| c.is_ascii_digit())
            .take(4)
            .collect::<String>()
            .parse()
            .ok()
    });
    p.journal = r
        .first(&["JO", "JF", "T2", "BT", "JA", "J2", "T3"])
        .unwrap_or("")
        .to_string();
    p.publisher = r.get("PB").unwrap_or("").to_string();
    if p.journal.is_empty() && p.paper_type == PaperType::Book {
        p.journal = p.publisher.clone();
    }
    p.volume = r.get("VL").unwrap_or("").to_string();
    p.issue = r.first(&["IS", "CP"]).unwrap_or("").to_string();
    p.pages = match (r.get("SP"), r.get("EP")) {
        (Some(s), Some(e)) => format!("{s}-{e}"),
        (Some(s), None) => s.to_string(),
        _ => String::new(),
    };
    p.doi = r
        .get("DO")
        .map(crate::identifiers::normalize_doi)
        .unwrap_or_default();
    p.abstract_text = r.first(&["AB", "N2"]).unwrap_or("").to_string();
    p.isbn = r.get("SN").unwrap_or("").to_string();
    p.url = r.get("UR").unwrap_or("").to_string();
    p.note = r.get("N1").unwrap_or("").to_string();
    p.citekey = r.get("ID").unwrap_or("").to_string();
    p.pdf_path = r
        .all("L1")
        .chain(r.all("L4"))
        .map(|l| l.trim().trim_start_matches("file://"))
        .find(|l| l.to_ascii_lowercase().ends_with(".pdf") && l.starts_with('/'))
        .map(PathBuf::from);
    let keywords = r
        .all("KW")
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .collect();
    (p, keywords)
}

pub fn write_record(p: &Paper, keywords: &[String]) -> String {
    let mut lines = vec![format!("TY  - {}", type_to_ris(p.paper_type))];
    let mut push = |tag: &str, value: &str| {
        let value = value.replace(['\n', '\r'], " ");
        if !value.trim().is_empty() {
            lines.push(format!("{tag}  - {}", value.trim()));
        }
    };
    push("TI", &p.title);
    for a in &p.authors {
        push("AU", &a.last_first());
    }
    if let Some(y) = p.year {
        push("PY", &y.to_string());
    }
    let venue_tag = match p.paper_type {
        PaperType::Article => "JO",
        _ => "T2",
    };
    if p.paper_type != PaperType::Book {
        push(venue_tag, &p.journal);
    }
    push(
        "PB",
        if p.publisher.is_empty() && p.paper_type == PaperType::Book {
            &p.journal
        } else {
            &p.publisher
        },
    );
    push("VL", &p.volume);
    push("IS", &p.issue);
    if let Some((s, e)) = p.pages.split_once(['-', '–']) {
        push("SP", s.trim_end_matches('-'));
        push("EP", e.trim_start_matches('-'));
    } else {
        push("SP", &p.pages);
    }
    push("DO", &p.doi);
    push("SN", &p.isbn);
    push("UR", &p.url);
    push("AB", &p.abstract_text);
    push("N1", &p.note);
    push("ID", &p.citekey);
    for k in keywords {
        push("KW", k);
    }
    if let Some(path) = &p.pdf_path {
        push("L1", &format!("file://{}", path.display()));
    }
    lines.push("ER  - ".to_string());
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "TY  - JOUR\nTI  - A Mathematical Theory of\n  Communication\nAU  - Shannon, C. E.\nPY  - 1948/07//\nJO  - Bell System Technical Journal\nVL  - 27\nIS  - 3\nSP  - 379\nEP  - 423\nDO  - 10.1002/j.1538-7305.1948.tb01338.x\nKW  - information\nER  - \n\nTY  - BOOK\nTI  - Book\nPB  - MIT Press\nER  - \n";

    #[test]
    fn parses_and_round_trips() {
        let records = parse(SAMPLE);
        assert_eq!(records.len(), 2);
        let (p, kw) = to_paper(&records[0]);
        assert_eq!(p.title, "A Mathematical Theory of Communication");
        assert_eq!(p.authors[0], Author::new("Shannon", "C. E."));
        assert_eq!(p.year, Some(1948));
        assert_eq!(p.pages, "379-423");
        assert_eq!(kw, vec!["information"]);
        let (book, _) = to_paper(&records[1]);
        assert_eq!(book.paper_type, PaperType::Book);
        assert_eq!(book.journal, "MIT Press");

        let again = to_paper(&parse(&write_record(&p, &kw))[0]).0;
        assert_eq!(again.title, p.title);
        assert_eq!(again.authors, p.authors);
        assert_eq!(again.pages, p.pages);
        assert_eq!(again.doi, p.doi);
    }
}
