//! The center pane's paper list, on rune-kit's virtualized table.

use std::borrow::Cow;

use rune::{Align, DragPayload, El, PointerPress, Tx, el, icon, row, text};
use rune_kit::{Cell, SortDir, Table, TableColumn};
use trellis_core::library::{Filter, SortKey};
use trellis_core::model::{CollectionId, Paper, PaperId, PaperType};

use crate::icons;
use crate::state::Trellis;
use crate::theme::{Look, type_color, type_icon};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Col {
    Title,
    Authors,
    Year,
    Source,
    Rating,
    ReadingProgress,
    Note,
    DateAdded,
    Impact,
}

impl Col {
    pub const ALL: [Col; 9] = [
        Col::Title,
        Col::Authors,
        Col::Year,
        Col::Source,
        Col::Rating,
        Col::ReadingProgress,
        Col::Note,
        Col::DateAdded,
        Col::Impact,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Col::Title => "title",
            Col::Authors => "authors",
            Col::Year => "year",
            Col::Source => "source",
            Col::Rating => "rating",
            Col::ReadingProgress => "reading_progress",
            Col::Note => "note",
            Col::DateAdded => "date_added",
            Col::Impact => "impact_factor",
        }
    }

    pub fn from_key(key: &str) -> Option<Col> {
        Col::ALL.into_iter().find(|c| c.key() == key)
    }

    pub fn name(self) -> &'static str {
        match self {
            Col::Title => t!("Title"),
            Col::Authors => t!("Authors"),
            Col::Year => t!("Year"),
            Col::Source => t!("Source"),
            Col::Rating => t!("Rating"),
            Col::ReadingProgress => t!("Reading Progress"),
            Col::Note => t!("Note"),
            Col::DateAdded => t!("Date Added"),
            // The usual abbreviation, the same in every language.
            Col::Impact => "IF",
        }
    }

    fn default_width(self) -> f32 {
        match self {
            Col::Title => 240.,
            Col::Authors => 134.,
            Col::Year => 56.,
            Col::Source => 124.,
            Col::Rating => 80.,
            Col::ReadingProgress => 160.,
            Col::Note => 180.,
            Col::DateAdded => 110.,
            Col::Impact => 64.,
        }
    }

    /// How narrow the column may get.
    fn min_width(self) -> f32 {
        match self {
            Col::Title => 140.,
            Col::Year => 48.,
            Col::Rating => 76.,
            Col::ReadingProgress => 96.,
            Col::DateAdded => 84.,
            Col::Impact => 48.,
            Col::Authors | Col::Source | Col::Note => 72.,
        }
    }

    pub fn sort_key(self) -> SortKey {
        match self {
            Col::Title => SortKey::Title,
            Col::Authors => SortKey::Authors,
            Col::Year => SortKey::Year,
            Col::Source => SortKey::Source,
            Col::Rating => SortKey::Rating,
            Col::ReadingProgress => SortKey::ReadingProgress,
            Col::Note => SortKey::Note,
            Col::DateAdded => SortKey::DateAdded,
            Col::Impact => SortKey::Impact,
        }
    }

    fn column(self) -> TableColumn {
        let c = TableColumn::new(self.key(), self.name()).sortable();
        let c = match self {
            // Title takes the room the others leave.
            Col::Title => c.flex(1.0).min(self.min_width()),
            _ => c.width(self.default_width()).min(self.min_width()),
        };
        match self {
            Col::Year | Col::Impact => c.align(Align::End),
            _ => c,
        }
    }
}

#[derive(Clone)]
pub struct Row {
    pub id: PaperId,
    /// The id as the table keys rows.
    pub key: String,
    pub title: String,
    pub authors: String,
    pub year: String,
    pub source: String,
    pub rating: u8,
    pub reading_percent: u32,
    pub note: String,
    pub added: String,
    pub has_pdf: bool,
    pub paper_type: PaperType,
    /// The journal's impact (see `trellis_core::journals`), when known.
    pub impact: Option<f64>,
}

impl Row {
    pub fn from_paper(p: &Paper, reading_percent: u32, impact: Option<f64>) -> Self {
        let added = chrono::DateTime::from_timestamp(p.date_added, 0)
            .map(|d| {
                d.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d")
                    .to_string()
            })
            .unwrap_or_default();
        Row {
            id: p.id,
            key: p.id.to_string(),
            title: p.title.clone(),
            authors: p.authors_short(),
            year: p.year.map(|y| y.to_string()).unwrap_or_default(),
            source: p.journal.clone(),
            rating: p.rating,
            reading_percent,
            note: p.note.lines().next().unwrap_or("").to_string(),
            added,
            has_pdf: p.has_pdf(),
            paper_type: p.paper_type,
            impact,
        }
    }
}

/// Papers dragged from the table, onto a collection or tag in the sidebar.
pub struct PaperDrag {
    pub papers: Vec<PaperId>,
    /// The collection shown when the drag began: dropped on another, the
    /// papers move out of it.
    pub from: Option<CollectionId>,
}

/// The papers an action on row `i` applies to: the whole selection when the
/// row is part of it, otherwise just that row.
pub fn targets(s: &Trellis, i: usize) -> Vec<PaperId> {
    match s.rows.get(i) {
        Some(r) if s.selection.contains(&r.id) => s.selection.clone(),
        Some(r) => vec![r.id],
        None => Vec::new(),
    }
}

pub fn view(s: &Trellis, look: &Look) -> El {
    if s.rows.is_empty() {
        return empty(look);
    }
    let p = look.p;
    let mut table = Table::new(
        |s: &Trellis| &s.table,
        |s: &mut Trellis| &mut s.table,
        |s: &Trellis| s.rows.len(),
        |s: &Trellis, i| Cow::Borrowed(s.rows[i].key.as_str()),
    )
    .name(t!("Papers"));
    for col in &s.columns {
        table = table.column(col.column());
    }
    let dark = p.dark;
    let star = p.star;
    let faint = p.text_tertiary;
    let accent = p.accent;
    let small = look.small();
    // Custom cells set their colour: only plain text cells get the table's.
    let ink = p.text;
    let secondary = p.text_secondary;
    table
        .cell(move |s: &Trellis, i, col| {
            let Some(r) = s.rows.get(i) else {
                return Cell::text("");
            };
            match Col::from_key(col) {
                Some(Col::Title) => {
                    let tint = type_color(r.paper_type, dark);
                    let tint = if r.has_pdf { tint } else { tint.alpha(0.4) };
                    let tip = if r.has_pdf {
                        crate::i18n::t(r.paper_type.label()).to_string()
                    } else {
                        tf!("{type} · no PDF", type = crate::i18n::t(r.paper_type.label()))
                    };
                    Cell::el(
                        row()
                            .w_full()
                            .gap(8.0)
                            .items_center()
                            .child(icon(type_icon(r.paper_type), 14.0).color(tint).help(tip))
                            .child(
                                text(r.title.clone())
                                    .color(ink)
                                    .truncate()
                                    .shrink()
                                    .grow(1.0)
                                    .min_w(0.0),
                            ),
                    )
                    .label(r.title.clone())
                }
                Some(Col::Authors) => Cell::text(r.authors.clone()),
                Some(Col::Year) => Cell::text(r.year.clone()),
                Some(Col::Source) => Cell::text(r.source.clone()),
                Some(Col::Note) => Cell::text(r.note.clone()),
                Some(Col::DateAdded) => Cell::text(r.added.clone()),
                Some(Col::Impact) => Cell::text(
                    r.impact
                        .map(trellis_core::journals::format)
                        .unwrap_or_default(),
                ),
                Some(Col::ReadingProgress) if !r.has_pdf => Cell::text("—"),
                Some(Col::ReadingProgress) => {
                    let percent = r.reading_percent;
                    let id = r.id;
                    Cell::el(
                        row()
                            .key(format!("progress-{}", r.key))
                            .w_full()
                            .gap(8.0)
                            .items_center()
                            .role("button")
                            .label(tf!("Reading progress for {title}", title = r.title))
                            .on_press(move |s: &mut Trellis| s.open_reader(id))
                            .child(el().grow(1.0).child(crate::util::progress_bar(
                                percent as f32 / 100.0,
                                faint.alpha(0.35),
                                accent,
                                4.0,
                            )))
                            .child(text(format!("{percent}%")).font(small).color(secondary)),
                    )
                }
                Some(Col::Rating) => {
                    let rating = r.rating;
                    Cell::el(
                        row()
                            .gap(1.0)
                            .items_center()
                            .label(format!("{rating}/5"))
                            .children((1..=5u8).map(|i| {
                                let on = i <= rating;
                                icon(if on { &icons::STAR_FILL } else { &icons::STAR }, 11.0)
                                    .color(if on { star } else { faint.alpha(0.6) })
                            })),
                    )
                }
                None => Cell::text(""),
            }
        })
        .row(|s: &Trellis, i, row| {
            let ids = targets(s, i);
            let key = s.rows[i].key.clone();
            let id = s.rows[i].id;
            let preview = if ids.len() > 1 {
                tf!("{n} papers", n = ids.len())
            } else {
                s.rows[i].title.clone()
            };
            let drag_key = key.clone();
            // Dragged, a row carries the selection it is part of, or else
            // itself, which it then selects.
            row.on_drag_payload(move |s: &Trellis| {
                let ids = if s.selection.contains(&id) {
                    s.selection.clone()
                } else {
                    vec![id]
                };
                let from = match s.filter {
                    Filter::Collection(c) => Some(c),
                    _ => None,
                };
                Some(DragPayload::new(PaperDrag { papers: ids, from }))
            })
            .drag_preview_label(preview)
            .on_payload_drag_start(move |s: &mut Trellis, _, _| {
                if !s.table.is_selected(&drag_key) {
                    s.table.clear_selection();
                    s.table.select(drag_key.clone());
                    s.sync_selection();
                }
            })
            .on_payload_drag_end(|s: &mut Trellis, _, _| s.drop_target = None)
            .on_secondary_press(
                move |s: &mut Trellis, press: PointerPress, tx: &mut Tx| {
                    if !s.table.is_selected(&key) {
                        s.table.clear_selection();
                        s.table.select(key.clone());
                        s.sync_selection();
                    }
                    let ids = if ids.len() > 1 {
                        ids.clone()
                    } else {
                        s.selection.clone()
                    };
                    crate::menus::paper_menu(s, ids, press.into(), tx);
                },
            )
        })
        .on_sort(|s: &mut Trellis, col, dir, _| {
            if let Some(col) = Col::from_key(col) {
                s.sort_by(col, dir == SortDir::Ascending);
            }
        })
        .on_select(|s: &mut Trellis, _, _| {
            s.sync_selection();
        })
        .on_open(|s: &mut Trellis, key, tx| {
            if let Ok(id) = PaperId::parse_str(key) {
                s.open_pdfs(&[id], tx);
            }
        })
        .on_header_secondary_press(|s: &mut Trellis, _, press, tx| {
            crate::menus::columns_menu(s, press.into(), tx)
        })
        .build(s, &look.kit)
}

fn empty(look: &Look) -> El {
    let p = look.p;
    rune::col()
        .key("no-papers")
        .w_full()
        .h_full()
        .center()
        .gap(8.0)
        .child(icon(&icons::BOOK_OPEN, 32.0).color(p.text_tertiary))
        .child(
            text(t!("No papers"))
                .font(look.body())
                .color(p.text_tertiary),
        )
        .child(
            text(t!(
                "Drop PDFs, folders, .bib or .ris files here, or use + to add."
            ))
            .font(look.small())
            .color(p.text_tertiary),
        )
}
