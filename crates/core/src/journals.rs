//! Journal impact, shown in the paper table's Impact Factor column.
//!
//! The impact factor proper is Clarivate's, published in Journal Citation
//! Reports under licence. Trellis shows OpenAlex's open equivalent instead:
//! a journal's two-year mean citedness, the citations its works of the two
//! previous years received last year, per work, which is how the impact
//! factor is defined too. The numbers come out close but not identical.
//!
//! Values are cached per journal in the local database (`journal_metrics`,
//! not synced) and looked up again after [`STALE_AFTER`].

use serde_json::Value;

use crate::metadata::{agent, enc};
use crate::model::{Paper, PaperType};
use crate::text_clean::{normalize_for_match, title_similarity};

/// OpenAlex updates its statistics about monthly.
pub const STALE_AFTER: i64 = 60 * 60 * 24 * 30;

/// What is known about one journal.
#[derive(Debug, Clone, PartialEq)]
pub struct JournalImpact {
    /// [`key`] of the journal name papers carry.
    pub key: String,
    /// The name OpenAlex gives the journal.
    pub name: String,
    /// Two-year mean citedness; `None` when OpenAlex has no such journal.
    pub impact: Option<f64>,
    pub h_index: Option<i64>,
    /// OpenAlex's id for the journal, such as `S103482838`.
    pub source: String,
    /// When it was looked up, in seconds since 1970.
    pub fetched: i64,
}

impl JournalImpact {
    pub fn is_stale(&self, now: i64) -> bool {
        now - self.fetched > STALE_AFTER
    }
}

/// The cache key for a journal name: case, accents and punctuation ignored.
pub fn key(journal: &str) -> String {
    normalize_for_match(journal)
}

/// Whether a paper's source is a journal or proceedings with an impact to
/// show: not a book's publisher, a thesis's university or a preprint server.
pub fn has_impact(p: &Paper) -> bool {
    matches!(
        p.paper_type,
        PaperType::Article | PaperType::InProceedings | PaperType::Proceedings
    ) && !p.journal.trim().is_empty()
        && !matches!(
            key(&p.journal).as_str(),
            "arxiv" | "biorxiv" | "medrxiv" | "ssrn"
        )
}

/// A failed request, as opposed to an answer that the journal is unknown:
/// only the second is worth remembering.
#[derive(Debug)]
pub struct Unreachable;

fn get(agent: &ureq::Agent, url: &str) -> Result<Option<Value>, Unreachable> {
    match agent.get(url).call() {
        Ok(mut resp) => Ok(resp.body_mut().read_json::<Value>().ok()),
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(e) => {
            tracing::debug!("journal lookup failed: {e}");
            Err(Unreachable)
        }
    }
}

/// `S103482838` from `https://openalex.org/S103482838`.
fn source_id(v: &Value) -> Option<String> {
    let id = v.as_str()?;
    let id = id.rsplit('/').next()?;
    id.starts_with('S').then(|| id.to_string())
}

fn from_source(journal: &str, v: &Value, now: i64) -> JournalImpact {
    let stats = &v["summary_stats"];
    JournalImpact {
        key: key(journal),
        name: v["display_name"].as_str().unwrap_or(journal).to_string(),
        impact: stats["2yr_mean_citedness"].as_f64(),
        h_index: stats["h_index"].as_i64(),
        source: source_id(&v["id"]).unwrap_or_default(),
        fetched: now,
    }
}

fn unknown(journal: &str, now: i64) -> JournalImpact {
    JournalImpact {
        key: key(journal),
        name: journal.to_string(),
        impact: None,
        h_index: None,
        source: String::new(),
        fetched: now,
    }
}

const SOURCE_FIELDS: &str = "id,display_name,summary_stats,type";

/// Looks up the journal `journal` names: through the paper's DOI when there
/// is one, which says exactly where it was published, else by name.
pub fn lookup(doi: &str, journal: &str) -> Result<JournalImpact, Unreachable> {
    let agent = agent();
    let now = chrono::Utc::now().timestamp();
    let doi = crate::identifiers::normalize_doi(doi);
    if !doi.is_empty() && crate::identifiers::arxiv_from_doi(&doi).is_none() {
        let work = get(
            &agent,
            &format!(
                "https://api.openalex.org/works/doi:{}?select=primary_location",
                enc(&doi)
            ),
        )?;
        if let Some(id) = work
            .as_ref()
            .and_then(|w| source_id(&w["primary_location"]["source"]["id"]))
            && let Some(source) = get(
                &agent,
                &format!("https://api.openalex.org/sources/{id}?select={SOURCE_FIELDS}"),
            )?
        {
            return Ok(from_source(journal, &source, now));
        }
    }
    let found = get(
        &agent,
        &format!(
            "https://api.openalex.org/sources?per_page=5&select={SOURCE_FIELDS}&search={}",
            enc(journal)
        ),
    )?;
    let best = found
        .as_ref()
        .and_then(|v| v["results"].as_array())
        .into_iter()
        .flatten()
        .filter(|s| matches!(s["type"].as_str(), Some("journal" | "conference")))
        .map(|s| {
            (
                title_similarity(s["display_name"].as_str().unwrap_or(""), journal),
                s,
            )
        })
        .filter(|(score, _)| *score >= 0.9)
        .max_by(|a, b| a.0.total_cmp(&b.0));
    Ok(match best {
        Some((_, source)) => from_source(journal, source, now),
        None => unknown(journal, now),
    })
}

/// The impact as the table shows it: one decimal, none from 100 up.
pub fn format(impact: f64) -> String {
    if impact >= 100.0 {
        format!("{impact:.0}")
    } else {
        format!("{impact:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_openalex_sources() {
        let v: Value = serde_json::from_str(
            r#"{"id":"https://openalex.org/S103482838","display_name":"Communications of the ACM",
                "summary_stats":{"2yr_mean_citedness":5.39,"h_index":489},"type":"journal"}"#,
        )
        .unwrap();
        let j = from_source("Commun. ACM", &v, 7);
        assert_eq!(j.key, "communacm");
        assert_eq!(j.name, "Communications of the ACM");
        assert_eq!(j.impact, Some(5.39));
        assert_eq!(j.h_index, Some(489));
        assert_eq!(j.source, "S103482838");
        assert!(j.is_stale(7 + STALE_AFTER + 1));
        assert!(!j.is_stale(8));
    }

    #[test]
    fn only_journals_and_proceedings_have_an_impact() {
        let mut p = Paper::new("T");
        p.journal = "Nature".into();
        assert!(has_impact(&p));
        p.journal = "arXiv".into();
        assert!(!has_impact(&p));
        p.journal = "MIT Press".into();
        p.paper_type = PaperType::Book;
        assert!(!has_impact(&p));
        assert_eq!(format(20.814), "20.8");
        assert_eq!(format(123.4), "123");
    }

    #[test]
    fn looks_up_each_journal_once_and_sorts_by_impact() {
        use crate::library::{Filter, Sort, SortKey};
        let mut store = crate::store::Store::in_memory().unwrap();
        let add = |title: &str, journal: &str, doi: &str| {
            let mut p = Paper::new(title);
            p.journal = journal.into();
            p.doi = doi.into();
            store.db().insert_paper(&p).unwrap();
            p.id
        };
        let a = add("A", "Nature", "");
        let b = add("B", "nature", "10.1038/x");
        let c = add("C", "Commun. ACM", "");
        let d = add("D", "", "");
        store.reload().unwrap();
        let wanted = store.lib.journals_to_look_up(100);
        assert_eq!(
            wanted,
            [
                ("Nature".to_string(), "10.1038/x".to_string()),
                ("Commun. ACM".to_string(), String::new())
            ]
        );
        let found = |journal: &str, impact: Option<f64>| JournalImpact {
            key: key(journal),
            name: journal.into(),
            impact,
            h_index: None,
            source: String::new(),
            fetched: 100,
        };
        store
            .save_journal_metrics(&[found("Nature", Some(40.0)), found("Commun. ACM", None)])
            .unwrap();
        assert!(store.lib.journals_to_look_up(100).is_empty());
        assert_eq!(store.lib.impact(store.lib.paper(b).unwrap()), Some(40.0));
        let sort = Sort {
            key: SortKey::Impact,
            ascending: false,
        };
        let order = store.lib.view(Filter::All, "", sort);
        assert!(
            order[..2].contains(&a) && order[..2].contains(&b),
            "known impact first"
        );
        assert!(order.contains(&c) && order.contains(&d));
        // Survives a reload from the database.
        store.reload().unwrap();
        assert_eq!(store.lib.impact(store.lib.paper(a).unwrap()), Some(40.0));
    }

    #[test]
    #[ignore = "live network"]
    fn live_finds_a_journal_by_doi_and_by_name() {
        let by_doi = lookup("10.1145/359340.359342", "Commun. ACM").unwrap();
        assert_eq!(by_doi.name, "Communications of the ACM");
        assert!(by_doi.impact.is_some_and(|i| i > 1.0));
        let by_name = lookup("", "Nature Communications").unwrap();
        assert!(by_name.impact.is_some_and(|i| i > 5.0));
    }
}
