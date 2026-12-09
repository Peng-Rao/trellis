use serde_json::Value;

use super::{Record, get_json, s, year_of};
use crate::model::{Author, PaperType};

pub fn open_library(agent: &ureq::Agent, isbn: &str) -> Option<Record> {
    let url =
        format!("https://openlibrary.org/api/books?bibkeys=ISBN:{isbn}&format=json&jscmd=data");
    let v = get_json(agent, &url)?;
    parse_open_library(&v[format!("ISBN:{isbn}")])
}

pub fn parse_open_library(b: &Value) -> Option<Record> {
    let title = s(&b["title"]);
    if title.is_empty() {
        return None;
    }
    let subtitle = s(&b["subtitle"]);
    let publisher = s(&b["publishers"][0]["name"]);
    Some(Record {
        source: "openlibrary",
        title: if subtitle.is_empty() {
            title
        } else {
            format!("{title}: {subtitle}")
        },
        authors: b["authors"]
            .as_array()
            .map(|a| a.iter().map(|x| Author::parse(&s(&x["name"]))).collect())
            .unwrap_or_default(),
        year: year_of(&s(&b["publish_date"])),
        journal: publisher.clone(),
        publisher,
        url: s(&b["url"]),
        paper_type: Some(PaperType::Book),
        ..Default::default()
    })
}

pub fn google_books(agent: &ureq::Agent, isbn: &str) -> Option<Record> {
    let url = format!("https://www.googleapis.com/books/v1/volumes?q=isbn:{isbn}");
    let v = get_json(agent, &url)?;
    parse_google(&v["items"][0]["volumeInfo"])
}

pub fn parse_google(b: &Value) -> Option<Record> {
    let title = s(&b["title"]);
    if title.is_empty() {
        return None;
    }
    let subtitle = s(&b["subtitle"]);
    let publisher = s(&b["publisher"]);
    Some(Record {
        source: "googlebooks",
        title: if subtitle.is_empty() {
            title
        } else {
            format!("{title}: {subtitle}")
        },
        authors: b["authors"]
            .as_array()
            .map(|a| a.iter().map(|x| Author::parse(&s(x))).collect())
            .unwrap_or_default(),
        year: year_of(&s(&b["publishedDate"])),
        journal: publisher.clone(),
        publisher,
        abstract_text: s(&b["description"]),
        paper_type: Some(PaperType::Book),
        ..Default::default()
    })
}
