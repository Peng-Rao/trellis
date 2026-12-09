//! The export template language: `{{name}}` substitutes, `{{#name}}…{{/name}}`
//! renders its body only when `name` is non-empty, `{{^name}}…{{/name}}` only
//! when it is empty. As in Mustache, a section tag alone on its line takes the
//! whole line with it, so conditional blocks leave no blank lines behind.

use std::collections::HashMap;

pub const DEFAULT_METADATA_TEMPLATE: &str = r#"# {{title}}

> Authors: {{authors}}
> Journal: {{#journal}}{{journal}}{{/journal}}{{#year}} ({{year}}){{/year}}
> Citekey: {{bibtexKey}}
> Source: {{#doi}}[DOI Link](https://doi.org/{{doi}}){{/doi}}{{#pdfurl}} · [PDF]({{pdfurl}}){{/pdfurl}} · [Open in Trellis]({{trellisurl}})
{{#collections}}
> Collections: {{collections}}
{{/collections}}
{{#tags}}
> Tags: {{tags}}
{{/tags}}
{{#abstract}}

## Abstract
{{abstract}}
{{/abstract}}
{{#notes}}

## Notes
{{notes}}
{{/notes}}
{{#annotations}}

## Annotations
{{annotations}}
{{/annotations}}
"#;

pub const DEFAULT_ANNOTATION_TEMPLATE: &str = r#"> **{{type}}** – Page {{page}}
{{#text}}
> {{text}}
{{/text}}
{{#image}}
> {{image}}
{{/image}}
{{#comment}}
> *{{comment}}*
{{/comment}}
"#;

pub const METADATA_VARIABLES: &[&str] = &[
    "title",
    "authors",
    "year",
    "journal",
    "doi",
    "abstract",
    "volume",
    "issue",
    "pages",
    "bibtexKey",
    "rating",
    "paperType",
    "notes",
    "collections",
    "tags",
    "annotations",
    "trellisurl",
    "pdfurl",
];

pub const ANNOTATION_VARIABLES: &[&str] = &["type", "page", "text", "comment", "color", "image"];

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Text(String),
    Var(String),
    Section {
        name: String,
        inverted: bool,
        body: Vec<Node>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    nodes: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateError(pub String);

impl std::fmt::Display for TemplateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum TagKind {
    Var,
    Open,
    Inverted,
    Close,
}

struct Tag {
    start: usize,
    end: usize,
    kind: TagKind,
    name: String,
}

impl Template {
    pub fn parse(source: &str) -> Result<Self, TemplateError> {
        let mut tags = Vec::new();
        let mut pos = 0;
        while let Some(rel) = source[pos..].find("{{") {
            let start = pos + rel;
            let Some(close_rel) = source[start + 2..].find("}}") else {
                break;
            };
            let end = start + 2 + close_rel + 2;
            let inner = source[start + 2..end - 2].trim();
            let (kind, name) = match inner.chars().next() {
                Some('#') => (TagKind::Open, inner[1..].trim()),
                Some('^') => (TagKind::Inverted, inner[1..].trim()),
                Some('/') => (TagKind::Close, inner[1..].trim()),
                _ => (TagKind::Var, inner),
            };
            tags.push(Tag {
                start,
                end,
                kind,
                name: name.to_string(),
            });
            pos = end;
        }
        // A section tag alone on its line swallows the line.
        for tag in tags.iter_mut().filter(|t| t.kind != TagKind::Var) {
            let line_start = source[..tag.start].rfind('\n').map_or(0, |i| i + 1);
            let line_end = source[tag.end..]
                .find('\n')
                .map_or(source.len(), |i| tag.end + i);
            let before_blank = source[line_start..tag.start].trim().is_empty();
            let after_blank = source[tag.end..line_end].trim().is_empty();
            // Another tag sharing the line means it is not standalone; that is
            // detected by the line holding "{{" outside this tag.
            let others = source[line_start..tag.start].contains("{{")
                || source[tag.end..line_end].contains("{{");
            if before_blank && after_blank && !others {
                tag.start = line_start;
                tag.end = if line_end < source.len() {
                    line_end + 1
                } else {
                    line_end
                };
            }
        }

        let mut stack: Vec<(String, bool, Vec<Node>)> = vec![(String::new(), false, Vec::new())];
        let mut cursor = 0;
        for tag in &tags {
            if tag.start > cursor {
                stack
                    .last_mut()
                    .unwrap()
                    .2
                    .push(Node::Text(source[cursor..tag.start].to_string()));
            }
            cursor = tag.end.max(cursor);
            match tag.kind {
                TagKind::Var => stack
                    .last_mut()
                    .unwrap()
                    .2
                    .push(Node::Var(tag.name.clone())),
                TagKind::Open => stack.push((tag.name.clone(), false, Vec::new())),
                TagKind::Inverted => stack.push((tag.name.clone(), true, Vec::new())),
                TagKind::Close => {
                    if stack.len() < 2 || stack.last().unwrap().0 != tag.name {
                        return Err(TemplateError(format!(
                            "{{{{/{}}}}} does not close an open section",
                            tag.name
                        )));
                    }
                    let (name, inverted, body) = stack.pop().unwrap();
                    stack.last_mut().unwrap().2.push(Node::Section {
                        name,
                        inverted,
                        body,
                    });
                }
            }
        }
        if cursor < source.len() {
            stack
                .last_mut()
                .unwrap()
                .2
                .push(Node::Text(source[cursor..].to_string()));
        }
        if stack.len() != 1 {
            return Err(TemplateError(format!(
                "{{{{#{}}}}} is never closed",
                stack.last().unwrap().0
            )));
        }
        Ok(Template {
            nodes: stack.pop().unwrap().2,
        })
    }

    pub fn render(&self, vars: &HashMap<String, String>) -> String {
        let mut out = String::new();
        render_nodes(&self.nodes, vars, &mut out);
        out
    }
}

fn render_nodes(nodes: &[Node], vars: &HashMap<String, String>, out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(t) => out.push_str(t),
            Node::Var(name) => {
                if let Some(v) = vars.get(name) {
                    out.push_str(v);
                }
            }
            Node::Section {
                name,
                inverted,
                body,
            } => {
                let truthy = vars.get(name).is_some_and(|v| !v.trim().is_empty());
                if truthy != *inverted {
                    render_nodes(body, vars, out);
                }
            }
        }
    }
}

/// Renders `source`, or reports why it cannot be parsed.
pub fn render(source: &str, vars: &HashMap<String, String>) -> Result<String, TemplateError> {
    Ok(Template::parse(source)?.render(vars))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn substitution_and_conditionals() {
        let t = "{{#journal}}{{journal}}{{/journal}}{{#year}} ({{year}}){{/year}}";
        assert_eq!(
            render(t, &vars(&[("journal", "arXiv"), ("year", "2017")])).unwrap(),
            "arXiv (2017)"
        );
        assert_eq!(render(t, &vars(&[("year", "2017")])).unwrap(), " (2017)");
        assert_eq!(render("{{^doi}}none{{/doi}}", &vars(&[])).unwrap(), "none");
    }

    #[test]
    fn standalone_sections_leave_no_blank_lines() {
        let t = "a\n{{#x}}\nX\n{{/x}}\nb\n";
        assert_eq!(render(t, &vars(&[])).unwrap(), "a\nb\n");
        assert_eq!(render(t, &vars(&[("x", "1")])).unwrap(), "a\nX\nb\n");
    }

    #[test]
    fn unbalanced_sections_are_errors() {
        assert!(Template::parse("{{#a}}x").is_err());
        assert!(Template::parse("x{{/a}}").is_err());
    }

    #[test]
    fn default_templates_parse() {
        Template::parse(DEFAULT_METADATA_TEMPLATE).unwrap();
        Template::parse(DEFAULT_ANNOTATION_TEMPLATE).unwrap();
    }
}
