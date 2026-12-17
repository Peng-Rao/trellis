//! Finding your way around a document: page labels, the outline (bookmarks),
//! link annotations, and the destinations they point to.
//!
//! Every walk here is bounded by a visited set and caps on items and depth,
//! so a cyclic or enormous structure cannot hang the reader.

use std::collections::{HashMap, HashSet};

use hayro::hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, ObjRef, Object, Rect as PdfRect, String as PdfString,
};
use hayro::kurbo::Rect;

use crate::{Document, strings};

/// Names in a name or number tree, and nodes visited in any one walk.
const MAX_NODES: usize = 100_000;
const MAX_DEPTH: usize = 64;

/// One bookmark, flattened depth-first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    pub title: String,
    /// 0 for the top level.
    pub level: usize,
    /// The 0-based page it opens, when it could be resolved.
    pub page: Option<usize>,
}

/// Where a link leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Page(usize),
    /// As written in the PDF: the caller decides which schemes to open.
    Uri(String),
}

/// A link annotation: its box in display points and its target.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub rect: Rect,
    pub target: LinkTarget,
}

impl Document {
    fn catalog(&self) -> Option<Dict<'_>> {
        let xref = self.pdf.xref();
        xref.get::<Dict<'_>>(xref.root_id())
    }

    /// The document's bookmarks, depth-first, at most `max_items` of them
    /// and `max_depth` levels deep.
    pub fn outline(&self, max_items: usize, max_depth: usize) -> Vec<OutlineItem> {
        let mut out = Vec::new();
        let Some(first) = self
            .catalog()
            .and_then(|c| c.get::<Dict<'_>>("Outlines"))
            .and_then(|o| o.get_ref("First"))
        else {
            return out;
        };
        let names = NamedDests::new(self);
        let mut visited = HashSet::new();
        // Depth-first with an explicit stack of "next sibling" pointers.
        let mut stack: Vec<(ObjRef, usize)> = vec![(first, 0)];
        while let Some((r, level)) = stack.pop() {
            if out.len() >= max_items || !visited.insert(r) {
                continue;
            }
            let Some(item) = self.pdf.xref().get::<Dict<'_>>(r.into()) else {
                continue;
            };
            if let Some(next) = item.get_ref("Next") {
                stack.push((next, level));
            }
            if level + 1 < max_depth
                && let Some(child) = item.get_ref("First")
            {
                stack.push((child, level + 1));
            }
            let title = item
                .get::<PdfString<'_>>("Title")
                .map(|t| strings::decode(t.as_bytes()).trim().to_string())
                .unwrap_or_default();
            let page = item
                .get::<Object<'_>>("Dest")
                .and_then(|d| self.dest_page(&d, &names))
                .or_else(|| {
                    item.get::<Dict<'_>>("A")
                        .and_then(|a| self.action_target(&a, &names))
                        .and_then(|t| match t {
                            LinkTarget::Page(p) => Some(p),
                            LinkTarget::Uri(_) => None,
                        })
                });
            out.push(OutlineItem { title, level, page });
        }
        out
    }

    /// Page `index`'s link annotations. Links whose target cannot be
    /// resolved are left out.
    pub fn links(&self, index: usize) -> Vec<Link> {
        let Some(page) = self.page(index) else {
            return Vec::new();
        };
        let Some(annots) = page.raw().get::<Array<'_>>("Annots") else {
            return Vec::new();
        };
        let names = NamedDests::new(self);
        annots
            .iter::<Dict<'_>>()
            .filter(|a| {
                a.get::<Name<'_>>("Subtype")
                    .is_some_and(|n| n.as_str() == "Link")
            })
            .filter_map(|a| {
                let rect = a.get::<PdfRect>("Rect")?;
                let target = match a.get::<Object<'_>>("Dest") {
                    Some(d) => LinkTarget::Page(self.dest_page(&d, &names)?),
                    None => self.action_target(&a.get::<Dict<'_>>("A")?, &names)?,
                };
                let r = Rect::new(rect.x0, rect.y0, rect.x1, rect.y1).abs();
                Some(Link {
                    rect: Self::display_rect(page, r),
                    target,
                })
            })
            .collect()
    }

    /// A `/GoTo` or `/URI` action's target.
    fn action_target(&self, action: &Dict<'_>, names: &NamedDests<'_>) -> Option<LinkTarget> {
        match action.get::<Name<'_>>("S")?.as_str() {
            "URI" => {
                let uri = action.get::<PdfString<'_>>("URI")?;
                // URIs are ASCII by the standard; be lenient with the rest.
                Some(LinkTarget::Uri(
                    String::from_utf8_lossy(uri.as_bytes()).trim().to_string(),
                ))
            }
            "GoTo" => Some(LinkTarget::Page(
                self.dest_page(&action.get::<Object<'_>>("D")?, names)?,
            )),
            _ => None,
        }
    }

    /// The page a destination opens: an explicit `[page /XYZ …]` array, a
    /// named destination, or a dictionary wrapping one in `/D`.
    fn dest_page(&self, dest: &Object<'_>, names: &NamedDests<'_>) -> Option<usize> {
        match dest {
            Object::Array(a) => self.array_page(a),
            Object::Name(n) => names.page(self, n.as_str().as_bytes()),
            Object::String(s) => names.page(self, s.as_bytes()),
            Object::Dict(d) => self.dest_page(&d.get::<Object<'_>>("D")?, names),
            _ => None,
        }
    }

    fn array_page(&self, dest: &Array<'_>) -> Option<usize> {
        match dest.raw_iter().next()? {
            MaybeRef::Ref(r) => self.page_index.get(&r).copied(),
            // Some writers give the page number itself.
            MaybeRef::NotRef(Object::Number(n)) => usize::try_from(n.as_i64()).ok(),
            MaybeRef::NotRef(_) => None,
        }
        .filter(|p| *p < self.page_count())
    }
}

/// Named destinations, from the catalog's `/Dests` dictionary (PDF 1.1) and
/// the `/Names /Dests` name tree, read once per outline or page of links.
struct NamedDests<'a> {
    old: Option<Dict<'a>>,
    tree: HashMap<Vec<u8>, Object<'a>>,
}

impl<'a> NamedDests<'a> {
    fn new(doc: &'a Document) -> Self {
        let catalog = doc.catalog();
        let old = catalog.as_ref().and_then(|c| c.get::<Dict<'a>>("Dests"));
        let mut tree = HashMap::new();
        if let Some(root) = catalog
            .and_then(|c| c.get::<Dict<'a>>("Names"))
            .and_then(|n| n.get::<Dict<'a>>("Dests"))
        {
            walk_tree(&root, "Names", 0, &mut HashSet::new(), &mut |k, v| {
                if let Object::String(s) = k {
                    tree.insert(s.as_bytes().to_vec(), v);
                }
            });
        }
        Self { old, tree }
    }

    fn page(&self, doc: &Document, name: &[u8]) -> Option<usize> {
        let dest = self
            .tree
            .get(name)
            .cloned()
            .or_else(|| self.old.as_ref()?.get::<Object<'_>>(name))?;
        match dest {
            // A name resolving to another name would loop; stop at one level.
            Object::Array(a) => doc.array_page(&a),
            Object::Dict(d) => doc.array_page(&d.get::<Array<'_>>("D")?),
            _ => None,
        }
    }
}

/// Visits every `(key, value)` pair of a name tree (`entries = "Names"`) or
/// number tree (`"Nums"`), in key order.
fn walk_tree<'a>(
    node: &Dict<'a>,
    entries: &str,
    depth: usize,
    seen: &mut HashSet<Vec<u8>>,
    visit: &mut impl FnMut(Object<'a>, Object<'a>),
) {
    // A node's bytes identify it well enough to break cycles between kids.
    if depth > MAX_DEPTH || seen.len() > MAX_NODES || !seen.insert(node.data().to_vec()) {
        return;
    }
    if let Some(pairs) = node.get::<Array<'a>>(entries) {
        let mut it = pairs.iter::<Object<'a>>();
        while let (Some(k), Some(v)) = (it.next(), it.next()) {
            visit(k, v);
        }
    }
    if let Some(kids) = node.get::<Array<'a>>("Kids") {
        for kid in kids.iter::<Dict<'a>>() {
            walk_tree(&kid, entries, depth + 1, seen, visit);
        }
    }
}

/// Every page's label from the catalog's `/PageLabels` number tree, or an
/// empty list when there is none.
pub(crate) fn page_labels(doc: &Document) -> Vec<String> {
    let Some(root) = doc.catalog().and_then(|c| c.get::<Dict<'_>>("PageLabels")) else {
        return Vec::new();
    };
    // (first page index, style, prefix, first number)
    let mut ranges: Vec<(usize, Option<char>, String, u32)> = Vec::new();
    walk_tree(&root, "Nums", 0, &mut HashSet::new(), &mut |k, v| {
        let (Object::Number(start), Object::Dict(d)) = (k, v) else {
            return;
        };
        let Ok(start) = usize::try_from(start.as_i64()) else {
            return;
        };
        let style = d
            .get::<Name<'_>>("S")
            .and_then(|n| n.as_str().chars().next());
        let prefix = d
            .get::<PdfString<'_>>("P")
            .map(|p| strings::decode(p.as_bytes()))
            .unwrap_or_default();
        let first = d
            .get::<i64>("St")
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .unwrap_or(1);
        ranges.push((start, style, prefix, first));
    });
    ranges.sort_by_key(|r| r.0);
    let count = doc.page_count();
    let mut labels = Vec::with_capacity(count);
    for page in 0..count {
        let Some((start, style, prefix, first)) = ranges.iter().rev().find(|r| r.0 <= page) else {
            labels.push(String::new());
            continue;
        };
        let n = first.saturating_add((page - start) as u32);
        let number = match style {
            Some('D') => n.to_string(),
            Some('R') => roman(n).to_uppercase(),
            Some('r') => roman(n),
            Some('A') => letters(n).to_uppercase(),
            Some('a') => letters(n),
            _ => String::new(),
        };
        labels.push(format!("{prefix}{number}"));
    }
    labels
}

fn roman(mut n: u32) -> String {
    const NUMERALS: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (value, numeral) in NUMERALS {
        while n >= value && out.len() < 64 {
            out.push_str(numeral);
            n -= value;
        }
    }
    out
}

/// a…z, then aa…zz, then aaa…: the letter repeated, as the standard says.
fn letters(n: u32) -> String {
    let n = n.max(1) - 1;
    let letter = char::from(b'a' + (n % 26) as u8);
    std::iter::repeat_n(letter, (n / 26 + 1).min(64) as usize).collect()
}

#[cfg(test)]
mod tests {
    use super::{letters, roman};

    #[test]
    fn label_styles() {
        assert_eq!(roman(4), "iv");
        assert_eq!(roman(1994), "mcmxciv");
        assert_eq!(letters(1), "a");
        assert_eq!(letters(27), "aa");
        assert_eq!(letters(53), "aaa");
    }
}
