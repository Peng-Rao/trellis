//! Citation keys from a pattern such as `{auth}{year}` or `{auth}:{shortyear}`.

use std::collections::HashSet;

use crate::model::Paper;

pub const DEFAULT_PATTERN: &str = "{auth}:{year}";

pub const PATTERNS: [&str; 6] = [
    "{auth}:{year}",
    "{auth}{year}",
    "{Auth}{year}",
    "{auth}:{shortyear}",
    "{auth}{title}",
    "{auth}{year}{title}",
];

const STOP_WORDS: [&str; 16] = [
    "a", "an", "the", "on", "of", "in", "for", "to", "and", "with", "at", "by", "from", "is",
    "are", "via",
];

fn ascii_word(text: &str) -> String {
    deunicode::deunicode(text)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn first_title_word(title: &str) -> String {
    deunicode::deunicode(title)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| !w.is_empty() && !STOP_WORDS.contains(&w.to_lowercase().as_str()))
        .unwrap_or("")
        .to_string()
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Expands a pattern for one paper, without making it unique.
pub fn expand(pattern: &str, paper: &Paper) -> String {
    let auth = paper
        .authors
        .first()
        .map(|a| ascii_word(&a.family))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "anon".to_string());
    let year = paper.year.map(|y| y.to_string()).unwrap_or_default();
    let shortyear = year
        .get(year.len().saturating_sub(2)..)
        .unwrap_or("")
        .to_string();
    let title = first_title_word(&paper.title);
    let out = pattern
        .replace("{auth}", &auth.to_lowercase())
        .replace("{Auth}", &capitalize(&auth.to_lowercase()))
        .replace("{AUTH}", &auth.to_uppercase())
        .replace("{year}", &year)
        .replace("{shortyear}", &shortyear)
        .replace("{title}", &title.to_lowercase())
        .replace("{Title}", &capitalize(&title.to_lowercase()));
    out.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_' | '.'))
        .collect()
}

/// A key not in `taken`: the pattern's expansion, then with a, b, c… appended.
pub fn unique(pattern: &str, paper: &Paper, taken: &HashSet<String>) -> String {
    let base = expand(pattern, paper);
    if !taken.contains(&base) {
        return base;
    }
    let mut n = 0usize;
    loop {
        let suffix = suffix(n);
        let key = format!("{base}{suffix}");
        if !taken.contains(&key) {
            return key;
        }
        n += 1;
    }
}

fn suffix(mut n: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push((b'a' + (n % 26) as u8) as char);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    s.iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Author;

    fn paper() -> Paper {
        let mut p = Paper::new("The Attention Is All You Need");
        p.authors = vec![Author::new("Vaswani", "Ashish")];
        p.year = Some(2017);
        p
    }

    #[test]
    fn patterns() {
        let p = paper();
        assert_eq!(expand("{auth}:{year}", &p), "vaswani:2017");
        assert_eq!(expand("{Auth}{year}", &p), "Vaswani2017");
        assert_eq!(expand("{auth}:{shortyear}", &p), "vaswani:17");
        assert_eq!(expand("{auth}{title}", &p), "vaswaniattention");
        let mut g = Paper::new("x");
        g.authors = vec![Author::new("Gödel", "Kurt")];
        assert_eq!(expand("{auth}", &g), "godel");
    }

    #[test]
    fn duplicates_get_letters() {
        let p = paper();
        let taken: HashSet<String> = ["vaswani:2017".into(), "vaswani:2017a".into()].into();
        assert_eq!(unique("{auth}:{year}", &p, &taken), "vaswani:2017b");
        assert_eq!(suffix(26), "aa");
    }
}
