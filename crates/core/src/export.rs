//! Rendering papers through the user's templates, and writing Markdown,
//! TextBundle, BibTeX and RIS files.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::bibtex;
use crate::library::Library;
use crate::model::{Annotation, Paper, PaperId};
use crate::ris;
use crate::settings::{ExportFormat, Settings};
use crate::template::{Template, TemplateError};
use crate::text_clean::sanitize_filename;

pub fn trellis_url(id: PaperId) -> String {
    format!("trellis://paper/{id}")
}

pub fn pdf_url(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn stars(rating: u8) -> String {
    if rating == 0 {
        return String::new();
    }
    let r = rating.min(5) as usize;
    format!("{}{}", "★".repeat(r), "☆".repeat(5 - r))
}

/// The metadata template's variables for one paper, without `annotations`.
pub fn metadata_vars(p: &Paper, lib: &Library) -> HashMap<String, String> {
    let collections: Vec<String> = lib
        .collections_of(p.id)
        .iter()
        .map(|c| lib.collection_path(c.id))
        .collect();
    let tags: Vec<String> = lib.tags_of(p.id).iter().map(|t| t.name.clone()).collect();
    let mut v = HashMap::new();
    let mut put = |k: &str, val: String| {
        v.insert(k.to_string(), val);
    };
    put("title", p.title.clone());
    put("authors", p.authors_full());
    put("year", p.year.map(|y| y.to_string()).unwrap_or_default());
    put("journal", p.journal.clone());
    put("doi", p.doi.clone());
    put("abstract", p.abstract_text.clone());
    put("volume", p.volume.clone());
    put("issue", p.issue.clone());
    put("pages", p.pages.clone());
    put("bibtexKey", p.citekey.clone());
    put("citekey", p.citekey.clone());
    put("rating", stars(p.rating));
    put("paperType", p.paper_type.label().to_string());
    put("notes", p.note.clone());
    put("collections", collections.join(", "));
    put("tags", tags.join(", "));
    put("trellisurl", trellis_url(p.id));
    // The name templates written for Lattice use.
    put("latticeurl", trellis_url(p.id));
    put(
        "pdfurl",
        p.pdf_path.as_deref().map(pdf_url).unwrap_or_default(),
    );
    put("url", p.url.clone());
    put("isbn", p.isbn.clone());
    v
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Images {
    /// `{{image}}` is empty: for the clipboard and plain `.md`.
    Omit,
    /// `{{image}}` links `assets/…png`, and the PNGs are returned.
    Assets,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rendered {
    pub markdown: String,
    pub assets: Vec<(String, Vec<u8>)>,
}

fn annotation_vars(a: &Annotation, image: String) -> HashMap<String, String> {
    [
        ("type", a.kind.label().to_string()),
        ("page", a.page_display()),
        ("text", a.text.clone()),
        ("comment", a.comment.clone()),
        ("color", a.color.clone()),
        ("image", image),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

pub fn render(
    p: &Paper,
    lib: &Library,
    annotations: &[Annotation],
    settings: &Settings,
    include_annotations: bool,
    images: Images,
) -> Result<Rendered, TemplateError> {
    let meta = Template::parse(&settings.templates.metadata)?;
    let ann_t = Template::parse(&settings.templates.annotation)?;
    let mut vars = metadata_vars(p, lib);
    let mut assets = Vec::new();
    let mut parts = Vec::new();
    if include_annotations {
        let stem = sanitize_filename(
            if p.citekey.is_empty() {
                "annotation"
            } else {
                &p.citekey
            },
            60,
        )
        .replace([' ', ':'], "-");
        for (i, a) in annotations.iter().enumerate() {
            let image = match (&a.image_png, images) {
                (Some(png), Images::Assets) => {
                    let name = format!("{stem}-p{}-{}.png", a.page_index + 1, i + 1);
                    assets.push((name.clone(), png.clone()));
                    format!(
                        "![{} p.{}](assets/{name})",
                        a.kind.label(),
                        a.page_display()
                    )
                }
                _ => String::new(),
            };
            parts.push(
                ann_t
                    .render(&annotation_vars(a, image))
                    .trim_end()
                    .to_string(),
            );
        }
    }
    vars.insert("annotations".into(), parts.join("\n\n"));
    Ok(Rendered {
        markdown: meta.render(&vars),
        assets,
    })
}

/// The citekey if there is one, otherwise the title.
pub fn file_stem(p: &Paper) -> String {
    if !p.citekey.trim().is_empty() {
        sanitize_filename(&p.citekey, 80)
    } else {
        sanitize_filename(&p.title, 80)
    }
}

/// `dir/stem.ext`, or `dir/stem 2.ext`… when taken.
pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let with_ext = |s: &str| {
        if ext.is_empty() {
            dir.join(s)
        } else {
            dir.join(format!("{s}.{ext}"))
        }
    };
    let first = with_ext(stem);
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| with_ext(&format!("{stem} {n}")))
        .find(|p| !p.exists())
        .unwrap()
}

/// Writes one paper's note into `dir`, as `.md` or `.textbundle` per the
/// settings, and returns what was written.
pub fn export_note(
    dir: &Path,
    p: &Paper,
    lib: &Library,
    annotations: &[Annotation],
    settings: &Settings,
) -> io::Result<PathBuf> {
    let include = settings.citation.include_annotations;
    let rendered = render(p, lib, annotations, settings, include, Images::Assets)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.0))?;
    let bundle = match settings.citation.export_format {
        ExportFormat::Markdown => false,
        ExportFormat::TextBundle => true,
        ExportFormat::Auto => !rendered.assets.is_empty(),
    };
    let stem = file_stem(p);
    if !bundle {
        let markdown = if rendered.assets.is_empty() {
            rendered.markdown
        } else {
            render(p, lib, annotations, settings, include, Images::Omit)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.0))?
                .markdown
        };
        let path = unique_path(dir, &stem, "md");
        std::fs::write(&path, markdown)?;
        return Ok(path);
    }
    let path = unique_path(dir, &stem, "textbundle");
    std::fs::create_dir_all(path.join("assets"))?;
    std::fs::write(path.join("text.md"), &rendered.markdown)?;
    std::fs::write(
        path.join("info.json"),
        r#"{"version":2,"type":"net.daringfireball.markdown","transient":false,"creatorIdentifier":"dev.trellis.Trellis"}"#,
    )?;
    for (name, png) in &rendered.assets {
        std::fs::write(path.join("assets").join(name), png)?;
    }
    Ok(path)
}

fn keywords(lib: &Library, id: PaperId) -> Vec<String> {
    lib.tags_of(id).iter().map(|t| t.name.clone()).collect()
}

pub fn bibtex(papers: &[&Paper], lib: &Library, settings: &Settings) -> String {
    let keys = bibtex::export_keys(papers, &settings.citation.citekey_pattern);
    papers
        .iter()
        .zip(keys)
        .map(|(p, key)| {
            bibtex::write_entry(
                p,
                &key,
                &keywords(lib, p.id),
                &settings.citation.bibtex_fields,
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn ris(papers: &[&Paper], lib: &Library) -> String {
    papers
        .iter()
        .map(|p| ris::write_record(p, &keywords(lib, p.id)))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::model::{AnnotationKind, Author};

    fn setup() -> (Library, Paper, Vec<Annotation>) {
        let db = Database::open_in_memory().unwrap();
        let mut p = Paper::new("Attention Is All You Need");
        p.authors = vec![Author::new("Vaswani", "Ashish")];
        p.year = Some(2017);
        p.journal = "arXiv".into();
        p.citekey = "vaswani:2017".into();
        db.insert_paper(&p).unwrap();
        let anns = vec![
            Annotation {
                kind: AnnotationKind::Highlight,
                page_index: 0,
                page_label: String::new(),
                rect: [0.0; 4],
                text: "best models".into(),
                comment: "key".into(),
                color: "#FFFF00".into(),
                image_png: None,
            },
            Annotation {
                kind: AnnotationKind::Square,
                page_index: 3,
                page_label: String::new(),
                rect: [0.0; 4],
                text: String::new(),
                comment: String::new(),
                color: "#00FF00".into(),
                image_png: Some(vec![1, 2, 3]),
            },
        ];
        (Library::load(&db).unwrap(), p, anns)
    }

    #[test]
    fn renders_default_template() {
        let (lib, p, anns) = setup();
        let r = render(&p, &lib, &anns, &Settings::default(), true, Images::Assets).unwrap();
        assert!(r.markdown.starts_with("# Attention Is All You Need\n"));
        assert!(r.markdown.contains("> Journal: arXiv (2017)"));
        assert!(
            r.markdown
                .contains("> **Highlight** – Page 1\n> best models\n> *key*")
        );
        assert!(r.markdown.contains("(assets/vaswani-2017-p4-2.png)"));
        assert_eq!(r.assets.len(), 1);
        assert!(!r.markdown.contains("{{"));
    }

    #[test]
    fn auto_format_picks_bundle_only_with_images() {
        let (lib, p, anns) = setup();
        let dir = tempfile::tempdir().unwrap();
        let s = Settings::default();
        let bundle = export_note(dir.path(), &p, &lib, &anns, &s).unwrap();
        assert_eq!(bundle.extension().unwrap(), "textbundle");
        assert!(bundle.join("assets/vaswani-2017-p4-2.png").exists());
        let md = export_note(dir.path(), &p, &lib, &anns[..1], &s).unwrap();
        assert_eq!(md.file_name().unwrap(), "vaswani-2017.md");
        let md2 = export_note(dir.path(), &p, &lib, &anns[..1], &s).unwrap();
        assert_eq!(md2.file_name().unwrap(), "vaswani-2017 2.md");
    }
}
