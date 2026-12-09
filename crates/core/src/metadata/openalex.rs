use serde_json::Value;

use super::{Record, enc, get_json, s};
use crate::model::{Author, PaperType};

pub fn by_doi(agent: &ureq::Agent, doi: &str) -> Option<Record> {
    let v = get_json(
        agent,
        &format!("https://api.openalex.org/works/doi:{}", enc(doi)),
    )?;
    parse(&v)
}

pub fn search(agent: &ureq::Agent, title: &str) -> Vec<Record> {
    let url = format!(
        "https://api.openalex.org/works?per-page=5&search={}",
        enc(title)
    );
    get_json(agent, &url)
        .and_then(|v| v["results"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(parse)
        .collect()
}

/// OpenAlex ships abstracts as word → positions; this puts the words back.
pub fn abstract_from_index(index: &Value) -> String {
    let Some(map) = index.as_object() else {
        return String::new();
    };
    let mut words: Vec<(u64, &str)> = Vec::new();
    for (word, positions) in map {
        for p in positions.as_array().into_iter().flatten() {
            if let Some(p) = p.as_u64() {
                words.push((p, word));
            }
        }
    }
    words.sort_by_key(|(p, _)| *p);
    words
        .into_iter()
        .map(|(_, w)| w)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn parse(v: &Value) -> Option<Record> {
    let title = s(&v["title"]);
    let title = if title.is_empty() {
        s(&v["display_name"])
    } else {
        title
    };
    if title.is_empty() {
        return None;
    }
    let authors = v["authorships"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| Author::parse(&s(&x["author"]["display_name"])))
                .collect()
        })
        .unwrap_or_default();
    let biblio = &v["biblio"];
    let pages = match (biblio["first_page"].as_str(), biblio["last_page"].as_str()) {
        (Some(f), Some(l)) if f != l => format!("{f}-{l}"),
        (Some(f), _) => f.to_string(),
        _ => String::new(),
    };
    let paper_type = match v["type"].as_str() {
        Some("article") => Some(PaperType::Article),
        Some("book") => Some(PaperType::Book),
        Some("book-chapter") => Some(PaperType::InBook),
        Some("dissertation") => Some(PaperType::Thesis),
        Some("preprint") => Some(PaperType::Preprint),
        Some("dataset") => Some(PaperType::Dataset),
        Some("report") => Some(PaperType::Report),
        _ => None,
    };
    Some(Record {
        source: "openalex",
        title,
        authors,
        year: v["publication_year"].as_i64().map(|y| y as i32),
        journal: s(&v["primary_location"]["source"]["display_name"]),
        doi: s(&v["doi"]),
        abstract_text: abstract_from_index(&v["abstract_inverted_index"]),
        volume: s(&biblio["volume"]),
        issue: s(&biblio["issue"]),
        pages,
        paper_type,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn rebuilds_inverted_abstract() {
        let v: serde_json::Value =
            serde_json::from_str(r#"{"The":[0],"dominant":[1],"models":[2,4],"many":[3]}"#)
                .unwrap();
        assert_eq!(
            super::abstract_from_index(&v),
            "The dominant models many models"
        );
    }
}
