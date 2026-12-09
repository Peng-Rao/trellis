use serde_json::Value;

use super::{Record, enc, get_json, s};
use crate::model::{Author, PaperType};

pub fn by_doi(agent: &ureq::Agent, doi: &str) -> Option<Record> {
    let v = get_json(
        agent,
        &format!("https://api.datacite.org/dois/{}", enc(doi)),
    )?;
    parse(&v["data"]["attributes"])
}

pub fn parse(a: &Value) -> Option<Record> {
    let title = s(&a["titles"][0]["title"]);
    if title.is_empty() {
        return None;
    }
    let authors = a["creators"]
        .as_array()
        .map(|c| {
            c.iter()
                .map(|x| match x["familyName"].as_str() {
                    Some(f) => Author::new(f, x["givenName"].as_str().unwrap_or("")),
                    None => Author::parse(&s(&x["name"])),
                })
                .collect()
        })
        .unwrap_or_default();
    let abstract_text = a["descriptions"]
        .as_array()
        .and_then(|d| d.iter().find(|x| x["descriptionType"] == "Abstract"))
        .map(|x| s(&x["description"]))
        .unwrap_or_default();
    let paper_type = match a["types"]["resourceTypeGeneral"].as_str() {
        Some("Preprint") => Some(PaperType::Preprint),
        Some("Dataset") => Some(PaperType::Dataset),
        Some("Software") => Some(PaperType::Software),
        Some("Book") => Some(PaperType::Book),
        Some("JournalArticle") => Some(PaperType::Article),
        Some("Dissertation") => Some(PaperType::Thesis),
        Some("Report") => Some(PaperType::Report),
        _ => None,
    };
    let publisher = match &a["publisher"] {
        Value::Object(o) => o.get("name").map(s).unwrap_or_default(),
        v => s(v),
    };
    Some(Record {
        source: "datacite",
        title,
        authors,
        year: a["publicationYear"]
            .as_i64()
            .map(|y| y as i32)
            .or_else(|| s(&a["publicationYear"]).parse().ok()),
        journal: publisher.clone(),
        doi: s(&a["doi"]),
        abstract_text,
        url: s(&a["url"]),
        publisher,
        paper_type,
        ..Default::default()
    })
}
