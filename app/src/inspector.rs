//! The right-hand inspector: editable metadata and extracted annotations.

use std::path::{Path, PathBuf};

use rune::{
    Color, El, Pixels, PopupAnchor, PopupItem, PopupMenu, ScrollSpec, TextEdit, TextStyle, Tx, col,
    el, icon, row, spacer, text, text_input,
};
use trellis_core::model::{Annotation, Author, Paper, PaperId, PaperType};
use trellis_core::store::Store;

use crate::icons;
use crate::state::Trellis;
use crate::theme::{Look, parse_hex, type_color, type_icon};
use crate::util::{icon_button, section_label};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Title,
    Authors,
    Year,
    Journal,
    Doi,
    Volume,
    Issue,
    Pages,
    Isbn,
    Citekey,
    Abstract,
    Note,
}

impl Field {
    const ALL: [Field; 12] = [
        Field::Title,
        Field::Authors,
        Field::Year,
        Field::Journal,
        Field::Doi,
        Field::Volume,
        Field::Issue,
        Field::Pages,
        Field::Isbn,
        Field::Citekey,
        Field::Abstract,
        Field::Note,
    ];

    fn key(self) -> &'static str {
        match self {
            Field::Title => "f-title",
            Field::Authors => "f-authors",
            Field::Year => "f-year",
            Field::Journal => "f-journal",
            Field::Doi => "f-doi",
            Field::Volume => "f-volume",
            Field::Issue => "f-issue",
            Field::Pages => "f-pages",
            Field::Isbn => "f-isbn",
            Field::Citekey => "f-citekey",
            Field::Abstract => "f-abstract",
            Field::Note => "f-note",
        }
    }

    /// The hint an empty field shows.
    fn placeholder(self) -> &'static str {
        match self {
            Field::Title => t!("Title"),
            Field::Authors => t!("Authors"),
            Field::Citekey => "citekey",
            Field::Abstract => t!("No abstract"),
            Field::Note => t!("Add a note…"),
            _ => "—",
        }
    }

    fn multi_line(self) -> bool {
        matches!(
            self,
            Field::Title | Field::Authors | Field::Abstract | Field::Note
        )
    }
}

fn value_of(p: &Paper, f: Field) -> String {
    match f {
        Field::Title => p.title.clone(),
        Field::Authors => p.authors_full(),
        Field::Year => p.year.map(|y| y.to_string()).unwrap_or_default(),
        Field::Journal => p.journal.clone(),
        Field::Doi => p.doi.clone(),
        Field::Volume => p.volume.clone(),
        Field::Issue => p.issue.clone(),
        Field::Pages => p.pages.clone(),
        Field::Isbn => p.isbn.clone(),
        Field::Citekey => p.citekey.clone(),
        Field::Abstract => p.abstract_text.clone(),
        Field::Note => p.note.clone(),
    }
}

pub struct InspectorState {
    fields: Vec<TextEdit>,
    /// The paper and its modification stamp the fields were last filled from.
    loaded: Option<(PaperId, i64)>,
    pub tab: usize,
    abstract_open: bool,
    notes_open: bool,
    annotations: Vec<(Annotation, Option<Pixels>)>,
    annotations_for: Option<(PaperId, Option<i64>, usize, u64)>,
    preview: Option<Preview>,
}

/// The first page of the inspected paper's PDF.
struct Preview {
    /// The file and its modification time it was drawn from.
    of: (PathBuf, Option<i64>),
    /// `None` while it is being drawn, or when it could not be.
    page: Option<(Pixels, f32)>,
}

impl InspectorState {
    /// Keeps the preview of a PDF that moved.
    pub fn pdf_moved(&mut self, from: &Path, to: &Path) {
        if let Some(preview) = &mut self.preview {
            crate::pdf_copies::follow(&mut preview.of, from, to);
        }
    }
}

/// The preview's longer edge in pixels: sharp at 2x in a wide inspector.
const PREVIEW_EDGE: u32 = 900;
/// The tallest the preview is drawn, in points.
const PREVIEW_MAX_H: f32 = 300.0;

impl Default for InspectorState {
    fn default() -> Self {
        Self {
            fields: Field::ALL.iter().map(|_| TextEdit::new("")).collect(),
            loaded: None,
            tab: 0,
            abstract_open: true,
            notes_open: true,
            annotations: Vec::new(),
            annotations_for: None,
            preview: None,
        }
    }
}

impl InspectorState {
    fn field(&self, f: Field) -> &TextEdit {
        &self.fields[f as usize]
    }

    fn field_mut(&mut self, f: Field) -> &mut TextEdit {
        &mut self.fields[f as usize]
    }

    /// Fills the fields from the paper when the selection or the paper
    /// changed, leaving a field the user is typing in alone; and reads its
    /// annotations when they changed.
    pub fn sync(&mut self, store: &Store, selection: &[PaperId]) {
        let paper = match selection {
            [id] => store.lib.paper(*id),
            _ => None,
        };
        let Some(p) = paper else {
            self.loaded = None;
            self.annotations.clear();
            self.annotations_for = None;
            return;
        };
        let stamp = (p.id, p.date_modified);
        if self.loaded != Some(stamp) {
            let same_paper = self.loaded.is_some_and(|(id, _)| id == p.id);
            self.loaded = Some(stamp);
            for f in Field::ALL {
                let edit = self.field_mut(f);
                if same_paper && edit.focused {
                    continue;
                }
                let value = value_of(p, f);
                if edit.text != value {
                    let focused = edit.focused && same_paper;
                    *edit = TextEdit::new(value);
                    edit.focused = focused;
                }
            }
        }
        let count = store.lib.annotation_counts.get(&p.id).copied().unwrap_or(0);
        let key = (p.id, p.pdf_mtime, count, store.lib.highlights_revision);
        if self.annotations_for != Some(key) {
            self.annotations_for = Some(key);
            self.annotations = store
                .annotations(p.id)
                .into_iter()
                .map(|a| {
                    let image = a.image_png.as_deref().and_then(decode_png);
                    (a, image)
                })
                .collect();
        }
    }
}

impl Trellis {
    /// Draws the inspected paper's first page when the paper or its PDF
    /// changed. Runs every frame, so it only compares until there is work.
    pub fn sync_preview(&mut self) {
        let of = match self.selection.as_slice() {
            [id] => self
                .store
                .lib
                .paper(*id)
                .and_then(|p| Some((p.pdf_path.clone()?, p.pdf_mtime))),
            _ => None,
        };
        let Some(of) = of else {
            self.inspector.preview = None;
            return;
        };
        if self.inspector.preview.as_ref().is_some_and(|p| p.of == of) {
            return;
        }
        self.inspector.preview = Some(Preview {
            of: of.clone(),
            page: None,
        });
        let path = of.0.clone();
        self.spawn(
            "preview first page",
            move || trellis_reader::first_page(&path, PREVIEW_EDGE),
            move |s, drawn, _| {
                // Dropped when the selection moved on meanwhile.
                let Some(preview) = s.inspector.preview.as_mut().filter(|p| p.of == of) else {
                    return;
                };
                match drawn {
                    Ok(b) => {
                        let aspect = b.height as f32 / b.width.max(1) as f32;
                        preview.page = Some((
                            // With a copy in memory: Rune lets go of a picture
                            // out of sight, as while a PDF's tab is shown, and
                            // one only the GPU had would come back blank.
                            Pixels::from_rgba(b.width, b.height, b.rgba),
                            aspect,
                        ));
                    }
                    Err(e) => tracing::debug!("no preview for {}: {e}", of.0.display()),
                }
            },
        );
    }

    fn inspected(&self) -> Option<Paper> {
        match self.selection.as_slice() {
            [id] => self.store.lib.paper(*id).cloned(),
            _ => None,
        }
    }

    /// Saves a field the user edited, when it loses focus or Return is
    /// pressed in a one-line field.
    fn commit(&mut self, field: Field) {
        let Some(mut p) = self.inspected() else {
            return;
        };
        let value = self.inspector.field(field).text.clone();
        if value == value_of(&p, field) {
            return;
        }
        let v = value.trim().to_string();
        match field {
            Field::Title => p.title = v.replace('\n', " "),
            Field::Authors => p.authors = Author::parse_list(&v),
            Field::Year => {
                if v.is_empty() {
                    p.year = None;
                } else if let Ok(y) = v.parse() {
                    p.year = Some(y);
                } else {
                    *self.inspector.field_mut(field) = TextEdit::new(value_of(&p, field));
                    return;
                }
            }
            Field::Journal => p.journal = v,
            Field::Doi => p.doi = trellis_core::identifiers::normalize_doi(&v),
            Field::Volume => p.volume = v,
            Field::Issue => p.issue = v,
            Field::Pages => p.pages = v,
            Field::Isbn => p.isbn = v.replace(char::is_whitespace, ""),
            Field::Citekey => p.citekey = v.replace(char::is_whitespace, ""),
            Field::Abstract => p.abstract_text = v,
            Field::Note => {
                let id = p.id;
                self.change(|s| s.set_note(id, value.trim_end(), false));
                return;
            }
        }
        self.change(|s| s.update(&p));
    }

    fn set_paper_type(&mut self, id: PaperId, t: PaperType) {
        if let Some(mut p) = self.store.lib.paper(id).cloned() {
            p.paper_type = t;
            self.change(|s| s.update(&p));
        }
    }
}

fn field_input(s: &Trellis, look: &Look, f: Field, style: TextStyle, ink: Color) -> El {
    let p = look.p;
    let mut input = text_input(s.inspector.field(f), style)
        .key(f.key())
        .label(f.placeholder())
        .placeholder(f.placeholder(), p.text_tertiary)
        .color(ink)
        .w_full()
        .shrink()
        .radius(4.0)
        .hover(p.hover)
        .on_edit(move |s: &mut Trellis| s.inspector.field_mut(f))
        .on_focus_lost(move |s: &mut Trellis, _: &mut Tx| s.commit(f));
    if f.multi_line() {
        input = input.wrap();
        if matches!(f, Field::Abstract | Field::Note) {
            input = input.return_inserts_newline(true);
        } else {
            input = input.on_submit(move |s: &mut Trellis, _: &mut Tx| s.commit(f));
        }
    } else {
        input = input
            .single_line()
            .align_y(rune::Align::Center)
            .on_submit(move |s: &mut Trellis, _: &mut Tx| s.commit(f));
    }
    input
}

fn line(s: &Trellis, look: &Look, f: Field, mono: bool) -> El {
    let style = if mono {
        look.ty(12.0, 400.0).mono()
    } else {
        look.body()
    };
    field_input(s, look, f, style, look.p.text)
}

fn labelled(look: &Look, label: &str, content: El) -> El {
    row()
        .w_full()
        .min_h(look.px(28.0))
        .items_center()
        .child(
            text(label.to_string())
                .w(74.0)
                .font(look.ty(11.0, 400.0))
                .color(look.p.text_secondary)
                .wrap(),
        )
        .child(el().grow(1.0).shrink().child(content))
}

fn chip(
    look: &Look,
    key: String,
    label: &str,
    color: Option<Color>,
    on_remove: impl Fn(&mut Trellis) + 'static,
) -> El {
    let p = look.p;
    let mut c = row()
        .key(key.clone())
        .h(look.px(22.0))
        .px(8.0)
        .gap(4.0)
        .items_center()
        .radius(6.0)
        .fill(p.chip);
    if let Some(color) = color {
        c = c.child(el().size(7.0, 7.0).radius(3.5).fill(color));
    }
    c.child(
        text(label.to_string())
            .font(look.ty(12.0, 400.0))
            .color(p.text),
    )
    .child(
        el().key(format!("{key}-remove"))
            .role("button")
            .label(tf!("Remove {name}", name = label))
            .size(14.0, 14.0)
            .center()
            .radius(7.0)
            .hover(p.hover)
            .on_press(move |s: &mut Trellis| on_remove(s))
            .child(icon(&icons::X, 10.0).color(p.text_secondary)),
    )
}

fn disclosure(look: &Look, key: &str, title: &str, open: bool, toggle: fn(&mut Trellis)) -> El {
    let p = look.p;
    row()
        .key(key.to_string())
        .role("button")
        .label(title.to_string())
        .expanded(open)
        .focusable(true)
        .gap(4.0)
        .py(4.0)
        .items_center()
        .on_press(move |s: &mut Trellis| toggle(s))
        .child(
            icon(
                if open {
                    &icons::CHEVRON_DOWN
                } else {
                    &icons::CHEVRON_RIGHT
                },
                12.0,
            )
            .color(p.text_secondary),
        )
        .child(
            text(title.to_string())
                .font(look.ty(13.0, 500.0))
                .color(p.text),
        )
}

/// A Unix time as the date and time here, to read and copy.
fn moment(look: &Look, seconds: i64) -> El {
    let shown = chrono::DateTime::from_timestamp(seconds, 0)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default();
    text(shown)
        .font(look.body())
        .color(look.p.text)
        .selectable(true)
}

fn metadata(s: &Trellis, look: &Look, paper: &Paper) -> El {
    let p = look.p;
    let lib = &s.store.lib;
    let id = paper.id;
    let dark = p.dark;
    let kind = paper.paper_type;
    let type_button = row()
        .key("paper-type")
        .role("button")
        .label(crate::i18n::t(kind.label()))
        .h(24.0)
        .px(6.0)
        .ml(-6.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .hover(p.hover)
        .on_press(move |s: &mut Trellis, tx: &mut Tx| type_menu(s, id, "paper-type".into(), tx))
        .child(icon(type_icon(kind), 14.0).color(type_color(kind, dark)))
        .child(
            text(crate::i18n::t(kind.label()).to_uppercase())
                .font(look.ty(11.0, 600.0))
                .color(p.text_secondary),
        );
    let header = row()
        .w_full()
        .items_center()
        .child(type_button)
        .child(spacer())
        .child(icon_button(
            look,
            "open-pdf-top",
            &icons::FILE_TEXT,
            t!("Open PDF"),
            move |s, tx| s.open_pdfs(&[id], tx),
        ));
    let collections: Vec<El> = lib
        .collections_of(id)
        .iter()
        .map(|c| {
            let cid = c.id;
            chip(
                look,
                format!("coll-chip-{cid}"),
                &lib.collection_path(cid),
                None,
                move |s| s.set_collection(&[id], cid, false),
            )
        })
        .collect();
    let tags: Vec<El> = lib
        .tags_of(id)
        .iter()
        .map(|t| {
            let tid = t.id;
            chip(
                look,
                format!("tag-chip-{tid}"),
                &t.name,
                t.color.as_deref().and_then(parse_hex),
                move |s| s.set_tag(&[id], tid, false),
            )
        })
        .collect();
    let add = |key: &'static str, menu: fn(&mut Trellis, PaperId, PopupAnchor, &mut Tx)| {
        icon_button(look, key, &icons::PLUS, t!("Add"), move |s, tx| {
            menu(s, id, key.into(), tx)
        })
    };
    let rating = paper.rating;
    let stars =
        row()
            .key("rating")
            .gap(2.0)
            .items_center()
            .children((1..=5u8).map(|i| {
                let on = i <= rating;
                el().key(format!("star-{i}"))
                    .role("button")
                    .label(format!("{i}/5"))
                    .on_press(move |s: &mut Trellis| {
                        let new = if i == rating { 0 } else { i };
                        s.set_rating(&[id], new)
                    })
                    .child(
                        icon(if on { &icons::STAR_FILL } else { &icons::STAR }, 14.0)
                            .color(if on { p.star } else { p.text_tertiary }),
                    )
            }));
    let stars = if rating == 0 {
        stars.child(
            text(t!("Unrated"))
                .font(look.ty(11.0, 400.0))
                .color(p.text_tertiary)
                .ml(6.0),
        )
    } else {
        stars
    };
    let pdf_line = match &paper.pdf_path {
        Some(path) => {
            let exists = path.is_file();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let ink = if exists {
                p.accent_text
            } else {
                p.text_tertiary
            };
            row()
                .key("pdf-link")
                .role("link")
                .label(name.clone())
                .gap(4.0)
                .items_center()
                .shrink()
                .on_press(move |s: &mut Trellis, tx: &mut Tx| s.open_pdfs(&[id], tx))
                .child(icon(&icons::FILE_TEXT, 12.0).color(ink))
                .child(
                    text(if exists {
                        name
                    } else {
                        tf!("{name} (missing)", name = name)
                    })
                    .font(look.ty(12.0, 400.0))
                    .color(ink)
                    .truncate(),
                )
        }
        None => crate::util::button(
            look,
            "attach-pdf",
            t!("Attach PDF…"),
            false,
            move |s, tx| s.replace_pdf(id, tx),
        ),
    };
    // The journal's impact, once looked up (see `trellis_core::journals`).
    let impact = trellis_core::journals::has_impact(paper)
        .then(|| lib.journals.get(&trellis_core::journals::key(&paper.journal)))
        .flatten()
        .and_then(|j| j.impact.map(|v| (trellis_core::journals::format(v), j.name.clone(), j.h_index)))
        .map(|(value, journal, h_index)| {
            let tip = format!(
                "{journal}\n{}",
                t!("OpenAlex's two-year mean citedness: last year's citations per work the journal published in the two years before. Close to, but not the same as, Clarivate's Journal Impact Factor.")
            );
            let mut r = row()
                .key("impact")
                .gap(8.0)
                .items_center()
                .help(tip)
                .child(text(value).font(look.body()).color(p.text));
            if let Some(h) = h_index {
                r = r.child(
                    text(tf!("h-index {n}", n = h))
                        .font(look.ty(11.0, 400.0))
                        .color(p.text_secondary),
                );
            }
            r
        });
    // Books and their chapters are found by ISBN; other papers rarely have one.
    let show_isbn = !paper.isbn.is_empty()
        || matches!(
            kind,
            PaperType::Book | PaperType::InBook | PaperType::InCollection | PaperType::Proceedings
        );
    let mut doi_row = row()
        .w_full()
        .items_center()
        .child(
            el().grow(1.0)
                .shrink()
                .child(line(s, look, Field::Doi, true)),
        );
    if !paper.doi.is_empty() {
        let doi = paper.doi.clone();
        doi_row = doi_row.child(icon_button(
            look,
            "open-doi",
            &icons::EXTERNAL_LINK,
            "doi.org",
            move |_, tx| {
                let _ = tx.open_url(&format!("https://doi.org/{doi}"));
            },
        ));
    }
    let gap = || el().h(14.0);
    let mut c = col().key("metadata").w_full().gap(4.0).child(header);
    if let Some(preview) = preview(s, look, id) {
        c = c.child(preview).child(el().h(8.0));
    }
    c = c
        .child(field_input(
            s,
            look,
            Field::Title,
            look.ty(18.0, 700.0).lh(look.px(24.0)),
            p.text,
        ))
        .child(field_input(
            s,
            look,
            Field::Authors,
            look.ty(12.5, 400.0).lh(look.px(19.0)),
            p.text_secondary,
        ))
        .child(field_input(
            s,
            look,
            Field::Citekey,
            look.ty(12.0, 400.0).mono(),
            p.text_tertiary,
        ))
        .child(gap())
        .child(
            row()
                .w_full()
                .items_center()
                .child(section_label(look, t!("CITATION")))
                .child(spacer())
                .child(icon_button(
                    look,
                    "refresh-metadata",
                    &icons::ROTATE_CW,
                    t!("Refresh Metadata"),
                    move |s, _| s.refresh_metadata(vec![id]),
                )),
        )
        .child(labelled(
            look,
            t!("Year"),
            line(s, look, Field::Year, false),
        ))
        .child(labelled(
            look,
            t!("Source"),
            line(s, look, Field::Journal, false),
        ));
    if let Some(impact) = impact {
        c = c.child(labelled(look, "IF", impact));
    }
    c = c
        .child(labelled(look, t!("DOI"), doi_row))
        // One row each: sharing a row squeezed the values out of sight in a
        // narrow inspector.
        .child(labelled(
            look,
            t!("Volume"),
            line(s, look, Field::Volume, false),
        ))
        .child(labelled(
            look,
            t!("Issue"),
            line(s, look, Field::Issue, false),
        ))
        .child(labelled(
            look,
            t!("Pages"),
            line(s, look, Field::Pages, false),
        ));
    if show_isbn {
        c = c.child(labelled(look, t!("ISBN"), line(s, look, Field::Isbn, true)));
    }
    c = c
        .child(gap())
        .child(section_label(look, t!("LIBRARY")))
        .child(labelled(look, t!("Rating"), stars))
        .child(labelled(
            look,
            t!("Collections"),
            row()
                .w_full()
                .flex_wrap()
                .gap(4.0)
                .children(collections)
                .child(add("add-coll-to-paper", collections_menu)),
        ))
        .child(labelled(
            look,
            t!("Tags"),
            row()
                .w_full()
                .flex_wrap()
                .gap(4.0)
                .children(tags)
                .child(add("add-tag-to-paper", tags_menu)),
        ))
        .child(labelled(look, t!("PDF"), pdf_line))
        .child(labelled(
            look,
            t!("Date Added"),
            moment(look, paper.date_added),
        ))
        .child(labelled(
            look,
            t!("Modified"),
            moment(look, paper.date_modified),
        ))
        .child(gap())
        .child(section_label(look, t!("CONTENT")))
        .child(disclosure(
            look,
            "abstract-toggle",
            t!("Abstract"),
            s.inspector.abstract_open,
            |s| s.inspector.abstract_open = !s.inspector.abstract_open,
        ));
    if s.inspector.abstract_open {
        c = c.child(el().w_full().pl(12.0).child(field_input(
            s,
            look,
            Field::Abstract,
            look.ty(13.5, 400.0).lh(look.px(22.0)),
            p.text,
        )));
    }
    c = c.child(disclosure(
        look,
        "notes-toggle",
        t!("Notes"),
        s.inspector.notes_open,
        |s| s.inspector.notes_open = !s.inspector.notes_open,
    ));
    if s.inspector.notes_open {
        c = c.child(el().w_full().pl(12.0).child(field_input(
            s,
            look,
            Field::Note,
            look.body().lh(look.px(20.0)),
            p.text,
        )));
    }
    c
}

/// The PDF's first page, as wide as the inspector allows and at most
/// [`PREVIEW_MAX_H`] tall; a click opens the PDF.
fn preview(s: &Trellis, look: &Look, id: PaperId) -> Option<El> {
    let (pixels, aspect) = s.inspector.preview.as_ref()?.page.as_ref()?;
    // The inspector's width less its padding.
    let room = (s.inspector_pane.width() - 40.0).max(80.0);
    let h = (room * aspect).min(PREVIEW_MAX_H);
    let w = h / aspect.max(0.01);
    Some(
        row().w_full().justify_center().child(
            el().key("pdf-preview")
                .role("button")
                .label(t!("Open PDF"))
                .help(t!("Open PDF"))
                .size(w, h)
                .radius(4.0)
                .fill(Color::WHITE)
                .border(1.0, look.p.separator)
                .shadow(2.0, 8.0, Color::BLACK.alpha(0.18))
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut Trellis, tx: &mut Tx| s.open_pdfs(&[id], tx))
                .child(
                    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .radius(4.0)
                        .pixels(pixels),
                ),
        ),
    )
}

fn type_menu(_: &mut Trellis, id: PaperId, anchor: PopupAnchor, tx: &mut Tx) {
    let mut menu = PopupMenu::new();
    for t in PaperType::ALL {
        menu = menu.item(PopupItem::new(t.label(), crate::i18n::t(t.label())));
    }
    tx.popup_menu(menu, anchor, move |s: &mut Trellis, picked, _| {
        if let Some(t) = picked.and_then(|k| PaperType::ALL.into_iter().find(|t| t.label() == k)) {
            s.set_paper_type(id, t);
        }
    });
}

fn collections_menu(s: &mut Trellis, id: PaperId, anchor: PopupAnchor, tx: &mut Tx) {
    let menu = crate::menus::collections_submenu(s, &[id]);
    tx.popup_menu(menu, anchor, move |s: &mut Trellis, picked, _| {
        if let Some(picked) = picked {
            crate::menus::apply_filing(s, &[id], picked);
        }
    });
}

fn tags_menu(s: &mut Trellis, id: PaperId, anchor: PopupAnchor, tx: &mut Tx) {
    let menu = crate::menus::tags_submenu(s, &[id]);
    tx.popup_menu(menu, anchor, move |s: &mut Trellis, picked, _| {
        if let Some(picked) = picked {
            crate::menus::apply_filing(s, &[id], picked);
        }
    });
}

fn annotations(s: &Trellis, look: &Look, paper: &Paper) -> El {
    let p = look.p;
    let id = paper.id;
    let header = col()
        .w_full()
        .gap(4.0)
        .pb(12.0)
        .child(
            text(paper.title.clone())
                .font(look.ty(17.0, 700.0).lh(look.px(23.0)))
                .color(p.text)
                .wrap(),
        )
        .child(
            text(paper.authors_full())
                .font(look.ty(12.5, 400.0))
                .color(p.text_secondary)
                .wrap(),
        )
        .child(crate::util::separator(look));
    let refresh = crate::util::button(
        look,
        "refresh-annotations",
        t!("Refresh"),
        false,
        move |s, _| s.refresh_annotations(id),
    );
    let empty = |msg: &str| {
        col().w_full().py(24.0).gap(8.0).items_center().child(
            text(msg.to_string())
                .font(look.body())
                .color(p.text_tertiary),
        )
    };
    let body = if paper.pdf_path.is_none() {
        empty(t!("No PDF attached"))
    } else if s.inspector.annotations.is_empty() {
        empty(t!("No annotations found in this PDF")).child(refresh)
    } else {
        let mut cards = col().w_full();
        for (i, (a, img)) in s.inspector.annotations.iter().enumerate() {
            let color = parse_hex(&a.color).unwrap_or(p.text_tertiary);
            let mut card = col()
                .key(format!("ann-{i}"))
                .w_full()
                .gap(4.0)
                .py(12.0)
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(el().size(8.0, 8.0).radius(4.0).fill(color))
                        .child(
                            text(crate::i18n::t(a.kind.label()))
                                .font(look.ty(12.0, 400.0).mono())
                                .color(p.text),
                        )
                        .child(
                            text(tf!("– Page {page}", page = a.page_display()))
                                .font(look.ty(12.0, 400.0).mono())
                                .color(p.text_tertiary),
                        ),
                );
            if !a.text.is_empty() {
                card = card.child(
                    text(a.text.clone())
                        .font(look.ty(13.5, 400.0).lh(look.px(22.0)))
                        .color(p.text)
                        .wrap(),
                );
            }
            if let Some(img) = img {
                let (w, h) = img.size();
                let (w, h) = (w.max(1) as f32, h.max(1) as f32);
                card = card.child(
                    el().pixels(img)
                        .w_full()
                        .aspect_ratio(w / h.max(1.0))
                        .radius(3.0)
                        .border(1.0, color),
                );
            }
            if !a.comment.is_empty() {
                card = card.child(
                    text(a.comment.clone())
                        .font(look.body().lh(look.px(20.0)))
                        .color(p.text)
                        .wrap()
                        .pl(12.0),
                );
            }
            cards = cards.child(card).child(crate::util::separator(look));
        }
        cards.child(el().pt(8.0).child(refresh))
    };
    col().w_full().gap(8.0).child(header).child(body)
}

fn multi(look: &Look, ids: &[PaperId]) -> El {
    let p = look.p;
    let ids = ids.to_vec();
    let rate_ids = ids.clone();
    col()
        .w_full()
        .pt(40.0)
        .gap(12.0)
        .items_center()
        .child(icon(&icons::FILES, 36.0).color(p.text_tertiary))
        .child(
            text(tf!("{n} papers selected", n = ids.len()))
                .font(look.body())
                .color(p.text_secondary),
        )
        .child(
            row()
                .key("multi-rating")
                .gap(2.0)
                .children((1..=5u8).map(move |i| {
                    let ids = rate_ids.clone();
                    el().key(format!("mstar-{i}"))
                        .role("button")
                        .label(format!("{i}/5"))
                        .on_press(move |s: &mut Trellis| s.set_rating(&ids, i))
                        .child(icon(&icons::STAR, 18.0).color(p.star))
                })),
        )
        .child(crate::util::button(
            look,
            "multi-refresh",
            t!("Refresh Metadata"),
            false,
            move |s, _| s.refresh_metadata(ids.clone()),
        ))
}

pub fn view(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let paper = s.inspected();
    let tab = s.inspector.tab;
    let tabs = row().key("inspector-tabs").w_full().px(20.0).children(
        [t!("Metadata"), t!("Annotations")]
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                let active = i == tab;
                col()
                    .key(format!("inspector-tab-{i}"))
                    .role("tab")
                    .label(name)
                    .checked(active)
                    .grow(1.0)
                    .items_center()
                    .on_press(move |s: &mut Trellis| s.inspector.tab = i)
                    .child(
                        text(name)
                            .font(look.ty(13.0, if active { 600.0 } else { 400.0 }))
                            .color(if active { p.text } else { p.text_secondary })
                            .py(8.0),
                    )
                    .child(el().w_full().h(2.0).fill(if active {
                        p.accent
                    } else {
                        Color::TRANSPARENT
                    }))
            }),
    );
    let body = match (&paper, s.selection.len()) {
        (Some(paper), _) if tab == 0 => metadata(s, look, paper),
        (Some(paper), _) => annotations(s, look, paper),
        (None, n) if n > 1 => multi(look, &s.selection),
        _ => col().w_full().pt(64.0).items_center().child(
            text(t!("No Selection"))
                .font(look.body())
                .color(p.text_tertiary),
        ),
    };
    col()
        .key("inspector")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(p.inspector)
        .child(tabs)
        .child(
            col()
                .key("inspector-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(el().w_full().px(20.0).pt(16.0).pb(32.0).child(body)),
        )
}

/// A PNG's pixels, for an area annotation's picture.
fn decode_png(png: &[u8]) -> Option<Pixels> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (w, h) = img.dimensions();
    Some(Pixels::from_rgba(w, h, img.into_raw()))
}
