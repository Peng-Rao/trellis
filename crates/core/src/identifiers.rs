//! DOI, arXiv and ISBN detection in free text (a PDF's first pages, a pasted string).

use std::sync::LazyLock;

use regex::Regex;

static DOI: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\b(10\.\d{4,9}/[^\s"<>{}]+)"#).unwrap());
static ARXIV_NEW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:arxiv[:\s/]*|arxiv\.org/(?:abs|pdf)/)(\d{4}\.\d{4,5})(?:v\d+)?").unwrap()
});
static ARXIV_OLD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)arxiv[:\s]*([a-z\-]+(?:\.[a-z]{2})?/\d{7})(?:v\d+)?").unwrap()
});
static ARXIV_DOI: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^10\.48550/arxiv\.(.+)$").unwrap());
/// "ISBN 978-0-07-182525-9", "ISBN-13: 978…", "ISBN 13: 978…", "e-ISBN 0-07-…".
static ISBN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)ISBN(?:-1[03]|\s1[03]\s*:)?\s*:?\s*([0-9][0-9\- ]{8,16}[0-9X])").unwrap()
});

/// Lowercased DOI without resolver prefixes or trailing punctuation.
pub fn normalize_doi(doi: &str) -> String {
    let d = doi.trim();
    let lower = d.to_lowercase();
    let stripped = [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi.org/",
        "doi:",
    ]
    .iter()
    .find_map(|p| lower.strip_prefix(p).map(|_| &d[p.len()..]))
    .unwrap_or(d);
    stripped
        .trim()
        .trim_end_matches(['.', ',', ';', ')', ']'])
        .to_lowercase()
}

pub fn find_doi(text: &str) -> Option<String> {
    DOI.captures_iter(text).find_map(|c| {
        let mut doi = c[1].trim_end_matches(['.', ',', ';', ']', '>']).to_string();
        // An unbalanced trailing parenthesis belongs to the surrounding sentence.
        while doi.ends_with(')') && doi.matches('(').count() < doi.matches(')').count() {
            doi.pop();
        }
        (doi.len() > 8).then_some(doi)
    })
}

pub fn find_arxiv(text: &str) -> Option<String> {
    ARXIV_NEW
        .captures(text)
        .or_else(|| ARXIV_OLD.captures(text))
        .map(|c| c[1].to_string())
}

/// The arXiv id carried by an arXiv-registered DOI (10.48550/arXiv.NNNN.NNNNN).
pub fn arxiv_from_doi(doi: &str) -> Option<String> {
    ARXIV_DOI.captures(doi.trim()).map(|c| c[1].to_string())
}

pub fn find_isbn(text: &str) -> Option<String> {
    ISBN.captures_iter(text).find_map(|c| {
        let digits: String = c[1].chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        valid_isbn(&digits).then_some(digits.to_uppercase())
    })
}

pub fn valid_isbn(isbn: &str) -> bool {
    let chars: Vec<char> = isbn.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    match chars.len() {
        10 => {
            let mut sum = 0;
            for (i, c) in chars.iter().enumerate() {
                let v = match c {
                    'X' | 'x' if i == 9 => 10,
                    c => match c.to_digit(10) {
                        Some(d) => d,
                        None => return false,
                    },
                };
                sum += v * (10 - i as u32);
            }
            sum % 11 == 0
        }
        13 => {
            let mut sum = 0;
            for (i, c) in chars.iter().enumerate() {
                let Some(d) = c.to_digit(10) else {
                    return false;
                };
                sum += if i % 2 == 0 { d } else { d * 3 };
            }
            sum % 10 == 0
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_doi_in_text() {
        let t = "Published (doi: 10.1145/359340.359342). Next";
        assert_eq!(find_doi(t).as_deref(), Some("10.1145/359340.359342"));
        assert_eq!(
            normalize_doi("https://doi.org/10.1038/NATURE14539."),
            "10.1038/nature14539"
        );
        assert_eq!(
            find_doi("(see 10.1000/abc(1)23)").as_deref(),
            Some("10.1000/abc(1)23")
        );
    }

    #[test]
    fn finds_arxiv_ids() {
        assert_eq!(
            find_arxiv("arXiv:1706.03762v7 [cs.CL] 6 Dec 2017").as_deref(),
            Some("1706.03762")
        );
        assert_eq!(
            find_arxiv("https://arxiv.org/abs/2106.09685").as_deref(),
            Some("2106.09685")
        );
        assert_eq!(
            find_arxiv("arXiv:hep-th/9711200v3").as_deref(),
            Some("hep-th/9711200")
        );
        assert_eq!(
            arxiv_from_doi("10.48550/arXiv.1706.03762").as_deref(),
            Some("1706.03762")
        );
    }

    #[test]
    fn validates_isbn() {
        assert_eq!(
            find_isbn("ISBN 978-0-262-03384-8").as_deref(),
            Some("9780262033848")
        );
        assert_eq!(
            find_isbn("ISBN 13: 978-0-262-03384-8 (pbk.)").as_deref(),
            Some("9780262033848")
        );
        assert_eq!(
            find_isbn("MHID 0-07-000000-0\ne-ISBN: 978-0-262-03384-8").as_deref(),
            Some("9780262033848")
        );
        assert!(valid_isbn("0306406152"));
        assert!(!valid_isbn("0306406153"));
    }
}
