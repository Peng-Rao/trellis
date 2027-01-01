//! Cleanup for text that arrives from metadata services and PDFs.

use std::sync::LazyLock;

use regex::Regex;

static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]{0,200}>").unwrap());
static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t\u{a0}]+").unwrap());

/// Strips HTML and JATS markup and decodes entities, keeping paragraph breaks.
pub fn strip_markup(text: &str) -> String {
    let text = text
        .replace("</jats:p>", "\n\n")
        .replace("</p>", "\n\n")
        .replace("<br>", "\n")
        .replace("<br/>", "\n");
    let text = TAG.replace_all(&text, "");
    let text = decode_entities(&text);
    let paragraphs: Vec<String> = text
        .split("\n\n")
        .map(collapse_whitespace)
        .filter(|p| !p.is_empty())
        .collect();
    let joined = paragraphs.join("\n\n");
    joined
        .strip_prefix("Abstract ")
        .or_else(|| joined.strip_prefix("Abstract\n\n"))
        .or_else(|| joined.strip_prefix("ABSTRACT "))
        .unwrap_or(&joined)
        .trim()
        .to_string()
}

pub fn clean_title(title: &str) -> String {
    let t = strip_markup(title);
    let t = collapse_whitespace(&t);
    t.trim_end_matches('.').trim().to_string()
}

pub fn collapse_whitespace(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    SPACE.replace_all(&joined, " ").trim().to_string()
}

/// Light cleanup for text lifted from a PDF selection: rejoins words split by a
/// line-end hyphen and turns line breaks inside a paragraph into spaces.
pub fn clean_annotation_text(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(text.len());
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    for (i, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(line);
            continue;
        }
        let prev_hyphen = out.ends_with('-')
            && out.chars().rev().nth(1).is_some_and(|c| c.is_alphabetic())
            && line.chars().next().is_some_and(|c| c.is_lowercase());
        if prev_hyphen {
            out.pop();
        } else {
            out.push(' ');
        }
        out.push_str(line);
        let _ = i;
    }
    collapse_whitespace(&out.replace('\u{ad}', ""))
}

pub fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        let Some(end) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            "hellip" => Some('…'),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => entity[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Lowercase ASCII letters and digits only: the shape two titles are compared in.
pub fn normalize_for_match(text: &str) -> String {
    deunicode::deunicode(text)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// Similarity of two titles in 0..=1, insensitive to case, accents and punctuation.
pub fn title_similarity(a: &str, b: &str) -> f64 {
    let a = normalize_for_match(a);
    let b = normalize_for_match(b);
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    strsim::normalized_levenshtein(&a, &b)
}

/// A name safe for a file: no path separators or colons, nor on Windows what
/// else it refuses, trimmed.
pub fn sanitize_filename(name: &str, max_chars: usize) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | ':' | '\\' | '\0' => '-',
            '?' | '*' | '"' | '<' | '>' | '|' if cfg!(windows) => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let cleaned = collapse_whitespace(&cleaned);
    let cleaned = cleaned.trim_matches(['.', ' ']).to_string();
    let truncated: String = cleaned.chars().take(max_chars).collect();
    let truncated = truncated.trim().to_string();
    if truncated.is_empty() {
        "Untitled".to_string()
    } else {
        truncated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_jats_abstract() {
        let s = "<jats:p>The dominant sequence &amp; transduction</jats:p>";
        assert_eq!(strip_markup(s), "The dominant sequence & transduction");
        assert_eq!(
            clean_title("Attention <i>Is</i> All You Need."),
            "Attention Is All You Need"
        );
    }

    #[test]
    fn dehyphenates_annotation_text() {
        let s = "the Transformer gener-\nalizes well to\nother tasks";
        assert_eq!(
            clean_annotation_text(s),
            "the Transformer generalizes well to other tasks"
        );
        assert_eq!(clean_annotation_text("state-\nOf"), "state- Of");
    }

    #[test]
    fn similarity_ignores_case_and_punctuation() {
        assert!(title_similarity("Attention is all you need", "Attention Is All You Need.") > 0.99);
        assert!(title_similarity("Attention is all you need", "Diffusion maps") < 0.5);
    }
}
