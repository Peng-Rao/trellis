use quick_xml::Reader;
use quick_xml::events::Event;

use super::{Record, get_text, year_of};
use crate::model::{Author, PaperType};

pub fn by_id(agent: &ureq::Agent, id: &str) -> Option<Record> {
    let url = format!("https://export.arxiv.org/api/query?id_list={id}");
    parse(&get_text(agent, &url)?)
}

/// Reads the first `<entry>` of an arXiv Atom feed.
pub fn parse(xml: &str) -> Option<Record> {
    let mut reader = Reader::from_str(xml);
    let mut path: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut r = Record {
        source: "arxiv",
        paper_type: Some(PaperType::Preprint),
        ..Default::default()
    };
    let mut in_entry = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                in_entry |= name == "entry";
                path.push(name);
                text.clear();
            }
            Ok(Event::Text(t)) => {
                text.push_str(&t.decode().map(|c| c.into_owned()).unwrap_or_default())
            }
            Ok(Event::GeneralRef(e)) => {
                let name = String::from_utf8_lossy(&e).into_owned();
                let decoded = crate::text_clean::decode_entities(&format!("&{name};"));
                text.push_str(&decoded);
            }
            Ok(Event::End(e)) => {
                if e.local_name().as_ref() == b"entry" && in_entry {
                    break;
                }
                if in_entry {
                    let value = crate::text_clean::collapse_whitespace(&text);
                    let leaf = path.last().map(String::as_str).unwrap_or("");
                    let parent = path.iter().rev().nth(1).map(String::as_str).unwrap_or("");
                    match (parent, leaf) {
                        ("entry", "title") => r.title = value,
                        ("entry", "summary") => r.abstract_text = value,
                        ("entry", "published") => r.year = year_of(&value),
                        ("author", "name") => r.authors.push(Author::parse(&value)),
                        ("entry", "doi") => r.doi = value,
                        ("entry", "journal_ref") => r.journal = value,
                        ("entry", "id") => {
                            if let Some(id) = crate::identifiers::find_arxiv(&value) {
                                r.arxiv_id = id;
                            }
                            r.url = value;
                        }
                        _ => {}
                    }
                }
                text.clear();
                path.pop();
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    // An id-only query for a missing paper returns an entry titled "Error".
    (in_entry && !r.title.is_empty() && r.title != "Error").then_some(r)
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_feed() {
        let xml = r#"<feed xmlns="http://www.w3.org/2005/Atom" xmlns:arxiv="http://arxiv.org/schemas/atom"><entry><id>http://arxiv.org/abs/1706.03762v7</id><published>2017-06-12T17:57:34Z</published><title>Attention Is All
 You Need</title><summary>The dominant &amp; sequence</summary><author><name>Ashish Vaswani</name></author><author><name>Noam Shazeer</name></author><arxiv:doi>10.1000/x</arxiv:doi></entry></feed>"#;
        let r = super::parse(xml).unwrap();
        assert_eq!(r.title, "Attention Is All You Need");
        assert_eq!(r.authors.len(), 2);
        assert_eq!(r.authors[0].family, "Vaswani");
        assert_eq!(r.year, Some(2017));
        assert_eq!(r.arxiv_id, "1706.03762");
        assert_eq!(r.abstract_text, "The dominant & sequence");
        assert_eq!(r.doi, "10.1000/x");
    }
}
