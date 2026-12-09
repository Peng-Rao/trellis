//! PDF outline (bookmarks / "table of contents") and link extraction.
//!
//! Trellis patch: read through PDFium (see `engine`), which resolves explicit
//! and named destinations and decodes titles itself. The outline is flattened
//! to `(title, nesting depth, target page index)`, capped so a cyclic or huge
//! outline can't hang us.

use crate::Document;
use crate::engine::{self, RawLinkTarget};

/// One entry in a PDF's outline, flattened depth-first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineItem {
    /// The bookmark label.
    pub title: String,
    /// Nesting depth, 0 = top level.
    pub level: usize,
    /// 0-based target page index, or `None` if the destination couldn't be resolved.
    pub page: Option<usize>,
}

/// Hard caps so a malformed/hostile outline can't hang or OOM us.
const MAX_ITEMS: usize = 10_000;
const MAX_DEPTH: usize = 32;

/// Extract the document outline (bookmarks), flattened depth-first. Returns an
/// empty vec when the PDF has none.
pub fn outline(doc: &Document) -> Vec<OutlineItem> {
    engine::bookmarks(doc, MAX_ITEMS, MAX_DEPTH)
        .into_iter()
        .map(|(title, level, page)| OutlineItem { title, level, page })
        .collect()
}

/// Where a clickable PDF link points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// A 0-based page index within this document.
    Page(usize),
    /// An external URI.
    Uri(String),
}

/// A clickable `/Link` annotation: its rectangle in normalized page coordinates
/// (0..1 of the displayed page, top-left origin, matching the rendered image)
/// and target.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfLink {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub target: LinkTarget,
}

/// Extract the clickable link annotations for every page, indexed by page;
/// pages with none get an empty vec. Rotated pages are handled: rectangles are
/// mapped onto the page as displayed.
pub fn page_links(doc: &Document) -> Vec<Vec<PdfLink>> {
    engine::links(doc)
        .into_iter()
        .map(|links| {
            links
                .into_iter()
                .filter_map(|((x, y, w, h), target)| {
                    let target = match target {
                        RawLinkTarget::Page(page) => LinkTarget::Page(page),
                        RawLinkTarget::Uri(uri) if is_safe_external_uri(&uri) => {
                            LinkTarget::Uri(uri)
                        }
                        RawLinkTarget::Uri(_) => {
                            // Dropped here rather than at the click: no overlay, so a
                            // hostile URI never even reads as clickable.
                            log::warn!("pdf: dropped link annotation with unsupported URI scheme");
                            return None;
                        }
                    };
                    Some(PdfLink { x, y, w, h, target })
                })
                .collect()
        })
        .collect()
}

/// Whether a `/URI` action may reach the OS URL opener (`NSWorkspace openURL:`
/// / `ShellExecute`). A PDF is entirely attacker-authored — including the
/// clickable overlay's position and size — so this is an allowlist: only
/// `http://` and `https://`, schemes compared case-insensitively per RFC 3986.
/// Everything else is rejected (`file:` launches local content, `smb:` leaks
/// NTLM hashes on Windows, `javascript:`/`data:`/app-registered schemes like
/// `ms-msdt:` run handlers). Whitespace and control characters anywhere are a
/// rejection, not something to trim: openers strip them, so ` javascript:…`
/// would otherwise walk past the prefix check.
///
/// Deliberately duplicated from `zorite_markdown::syntax::is_safe_external_url`
/// — five lines is cheaper than the cross-crate dependency the crates rule
/// forbids. Keep the two in step.
fn is_safe_external_uri(uri: &str) -> bool {
    !uri.chars().any(|c| c.is_whitespace() || c.is_control())
        && ["http://", "https://"].iter().any(|scheme| {
            uri.as_bytes()
                .get(..scheme.len())
                .is_some_and(|got| got.eq_ignore_ascii_case(scheme.as_bytes()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_uris_survive() {
        assert!(is_safe_external_uri("https://example.com"));
        assert!(is_safe_external_uri("HTTP://EXAMPLE.COM"));
        for bad in [
            "file:///etc/passwd",
            "smb://evil/share",
            "javascript:alert(1)",
            "mailto:a@b.c",
            "//evil.com",
            r"\\evil\share",
            " javascript:alert(1)",
            "java\tscript:x",
            "",
        ] {
            assert!(!is_safe_external_uri(bad), "should reject {bad:?}");
        }
    }
}
