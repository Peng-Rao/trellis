use serde_json::Value;

use super::{Record, get_json, s};
use crate::model::Author;

/// `id` is `DOI:…` or `arXiv:…`. Unauthenticated requests are rate limited, so
/// a failure here only means a field stays for another service to fill.
pub fn by_id(agent: &ureq::Agent, id: &str) -> Option<Record> {
    let url = format!(
        "https://api.semanticscholar.org/graph/v1/paper/{id}?fields=title,authors,year,venue,abstract,externalIds,journal"
    );
    parse(&get_json(agent, &url)?)
}

pub fn parse(v: &Value) -> Option<Record> {
    let title = s(&v["title"]);
    if title.is_empty() {
        return None;
    }
    let journal = s(&v["journal"]["name"]);
    let journal = if journal.is_empty() {
        s(&v["venue"])
    } else {
        journal
    };
    Some(Record {
        source: "semanticscholar",
        title,
        authors: v["authors"]
            .as_array()
            .map(|a| a.iter().map(|x| Author::parse(&s(&x["name"]))).collect())
            .unwrap_or_default(),
        year: v["year"].as_i64().map(|y| y as i32),
        journal,
        doi: s(&v["externalIds"]["DOI"]),
        abstract_text: s(&v["abstract"]),
        volume: s(&v["journal"]["volume"]),
        pages: s(&v["journal"]["pages"]).trim().to_string(),
        arxiv_id: s(&v["externalIds"]["ArXiv"]),
        ..Default::default()
    })
}
