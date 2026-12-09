use serde_json::Value;

use super::{Record, enc, get_json, s, year_of};
use crate::model::{Author, PaperType};

pub fn by_doi(agent: &ureq::Agent, doi: &str) -> Option<Record> {
    let v = get_json(
        agent,
        &format!("https://api.crossref.org/works/{}", enc(doi)),
    )?;
    parse(&v["message"])
}

pub fn search(agent: &ureq::Agent, title: &str) -> Vec<Record> {
    let url = format!(
        "https://api.crossref.org/works?rows=5&query.bibliographic={}",
        enc(title)
    );
    get_json(agent, &url)
        .and_then(|v| v["message"]["items"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(parse)
        .collect()
}

fn paper_type(t: &str) -> Option<PaperType> {
    Some(match t {
        "journal-article" => PaperType::Article,
        "proceedings-article" => PaperType::InProceedings,
        "book" | "monograph" | "edited-book" | "reference-book" => PaperType::Book,
        "book-chapter" | "book-section" | "book-part" => PaperType::InBook,
        "posted-content" => PaperType::Preprint,
        "dissertation" => PaperType::Thesis,
        "report" => PaperType::Report,
        "dataset" => PaperType::Dataset,
        "proceedings" => PaperType::Proceedings,
        _ => return None,
    })
}

pub fn parse(m: &Value) -> Option<Record> {
    let title = s(&m["title"]);
    if title.is_empty() {
        return None;
    }
    let subtitle = s(&m["subtitle"]);
    let title = if subtitle.is_empty() || title.contains(&subtitle) {
        title
    } else {
        format!("{title}: {subtitle}")
    };
    let authors = m["author"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| match (x["family"].as_str(), x["given"].as_str()) {
                    (Some(f), g) => Author::new(f, g.unwrap_or("")),
                    (None, _) => Author::new(s(&x["name"]), ""),
                })
                .filter(|a| !a.family.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let year = ["published-print", "published-online", "issued", "created"]
        .iter()
        .find_map(|k| m[*k]["date-parts"][0][0].as_i64())
        .map(|y| y as i32)
        .or_else(|| year_of(&s(&m["issued"])));
    let isbn = m["ISBN"]
        .as_array()
        .and_then(|a| a.first())
        .map(s)
        .unwrap_or_default();
    Some(Record {
        source: "crossref",
        title,
        authors,
        year,
        journal: s(&m["container-title"]),
        doi: s(&m["DOI"]),
        abstract_text: s(&m["abstract"]),
        volume: s(&m["volume"]),
        issue: s(&m["issue"]),
        pages: s(&m["page"]),
        isbn,
        url: s(&m["URL"]),
        publisher: s(&m["publisher"]),
        paper_type: paper_type(m["type"].as_str().unwrap_or("")),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_work() {
        let v: serde_json::Value = serde_json::from_str(r#"{"title":["How to construct random functions"],"author":[{"given":"Oded","family":"Goldreich"}],"issued":{"date-parts":[[1986,10]]},"container-title":["Journal of the ACM"],"DOI":"10.1145/6490.6503","volume":"33","issue":"4","page":"792-807","type":"journal-article","abstract":"<jats:p>A constructive theory</jats:p>"}"#).unwrap();
        let r = super::parse(&v).unwrap();
        assert_eq!(r.year, Some(1986));
        assert_eq!(r.authors[0].family, "Goldreich");
        assert_eq!(r.journal, "Journal of the ACM");
        assert_eq!(r.paper_type, Some(crate::model::PaperType::Article));
    }
}
