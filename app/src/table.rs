//! The center pane's paper list: a gpui-component data table whose delegate
//! owns the multi-row selection.

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, Div, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled, WeakEntity,
    Window, div, px,
};
use gpui_component::menu::PopupMenu;
use gpui_component::progress::Progress;
use gpui_component::table::{Column, ColumnSort, TableDelegate, TableState};
use gpui_component::{Icon, Sizable};
use trellis_core::library::{Sort, SortKey};
use trellis_core::model::{Paper, PaperId, PaperType};

use crate::theme::palette;
use crate::util::{icon, type_color, type_icon};
use crate::workspace::Workspace;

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

    /// How narrow the column may get when the table is short of room.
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
}

#[derive(Clone)]
pub struct Row {
    pub id: PaperId,
    pub title: SharedString,
    pub authors: SharedString,
    pub year: SharedString,
    pub source: SharedString,
    pub rating: u8,
    pub reading_percent: u32,
    pub note: SharedString,
    pub added: SharedString,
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
            title: p.title.clone().into(),
            authors: p.authors_short().into(),
            year: p.year.map(|y| y.to_string()).unwrap_or_default().into(),
            source: p.journal.clone().into(),
            rating: p.rating,
            reading_percent,
            note: p.note.lines().next().unwrap_or("").to_string().into(),
            added: added.into(),
            has_pdf: p.has_pdf(),
            paper_type: p.paper_type,
            impact,
        }
    }
}

/// What a drag out of the table carries: the papers to file.
#[derive(Clone)]
pub struct DraggedPapers(pub Vec<PaperId>);

pub struct DragPreview(usize);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(p.accent)
            .text_color(p.on_selection)
            .text_xs()
            .child(if self.0 == 1 {
                "1 paper".to_string()
            } else {
                format!("{} papers", self.0)
            })
    }
}

/// Width the table keeps for itself beside its columns (vertical scrollbar).
const TABLE_CHROME: f32 = 14.;

/// The columns that give up width when the table is short of room.
const SHRINKABLE: [Col; 6] = [
    Col::Title,
    Col::Authors,
    Col::Source,
    Col::Note,
    Col::ReadingProgress,
    Col::DateAdded,
];

pub struct PaperTable {
    /// The table's width at the last layout. Columns are fitted to it (see
    /// `fit_columns`).
    pub available: Option<f32>,
    pub rows: Vec<Row>,
    pub columns: Vec<Col>,
    pub widths: Vec<(Col, f32)>,
    pub selected: Vec<PaperId>,
    anchor: Option<usize>,
    pub sort: Sort,
    workspace: WeakEntity<Workspace>,
}

impl PaperTable {
    pub fn new(workspace: WeakEntity<Workspace>) -> Self {
        Self {
            available: None,
            rows: Vec::new(),
            columns: vec![
                Col::Title,
                Col::Authors,
                Col::Year,
                Col::Source,
                Col::Rating,
                Col::ReadingProgress,
            ],
            widths: Vec::new(),
            selected: Vec::new(),
            anchor: None,
            sort: Sort::default(),
            workspace,
        }
    }

    /// The width the user gave the column, or its default.
    pub fn preferred_width(&self, col: Col) -> f32 {
        self.widths
            .iter()
            .find(|(c, _)| *c == col)
            .map(|(_, w)| *w)
            .unwrap_or_else(|| col.default_width())
    }

    /// The width the column is shown at, fitted to the table's width.
    pub fn width(&self, col: Col) -> f32 {
        let Some(available) = self.available else {
            return self.preferred_width(col);
        };
        fit_columns(
            &self
                .columns
                .iter()
                .map(|c| (*c, self.preferred_width(*c)))
                .collect::<Vec<_>>(),
            available - TABLE_CHROME,
        )
        .into_iter()
        .find(|(c, _)| *c == col)
        .map_or_else(|| self.preferred_width(col), |(_, w)| w)
    }

    pub fn row_index(&self, id: PaperId) -> Option<usize> {
        self.rows.iter().position(|r| r.id == id)
    }

    fn is_selected(&self, ix: usize) -> bool {
        self.rows
            .get(ix)
            .is_some_and(|r| self.selected.contains(&r.id))
    }

    /// The papers an action on row `ix` applies to: the whole selection when
    /// the row is part of it, otherwise just that row.
    pub fn targets(&self, ix: usize) -> Vec<PaperId> {
        match self.rows.get(ix) {
            Some(r) if self.selected.contains(&r.id) => self.selected.clone(),
            Some(r) => vec![r.id],
            None => Vec::new(),
        }
    }

    pub fn set_single(&mut self, ix: usize) {
        if let Some(r) = self.rows.get(ix) {
            self.selected = vec![r.id];
            self.anchor = Some(ix);
        }
    }

    fn report_selection(&self, cx: &mut App) {
        let ids = self.selected.clone();
        if let Some(ws) = self.workspace.upgrade() {
            ws.update(cx, |ws, cx| ws.selection_changed(ids, cx));
        }
    }

    fn on_row_mouse_down(
        &mut self,
        ix: usize,
        event: &MouseDownEvent,
        cx: &mut Context<TableState<Self>>,
    ) {
        let m = event.modifiers;
        if m.secondary(cx) {
            if let Some(r) = self.rows.get(ix) {
                if let Some(pos) = self.selected.iter().position(|id| *id == r.id) {
                    self.selected.remove(pos);
                } else {
                    self.selected.push(r.id);
                }
                self.anchor = Some(ix);
            }
        } else if m.shift {
            let anchor = self.anchor.unwrap_or(ix);
            let (a, b) = if anchor <= ix {
                (anchor, ix)
            } else {
                (ix, anchor)
            };
            self.selected = self.rows[a..=b.min(self.rows.len().saturating_sub(1))]
                .iter()
                .map(|r| r.id)
                .collect();
        } else {
            return;
        }
        self.report_selection(cx);
        cx.notify();
    }

    fn sort_rows(&mut self) {
        let key = self.sort.key;
        let asc = self.sort.ascending;
        let fold = |s: &SharedString| s.to_lowercase();
        self.rows.sort_by(|a, b| {
            let ord = match key {
                SortKey::Title => fold(&a.title).cmp(&fold(&b.title)),
                SortKey::Authors => fold(&a.authors).cmp(&fold(&b.authors)),
                SortKey::Year => a.year.parse::<i32>().ok().cmp(&b.year.parse::<i32>().ok()),
                SortKey::Source => fold(&a.source).cmp(&fold(&b.source)),
                SortKey::Rating => a.rating.cmp(&b.rating),
                SortKey::ReadingProgress => a.reading_percent.cmp(&b.reading_percent),
                SortKey::Note => fold(&a.note).cmp(&fold(&b.note)),
                SortKey::DateAdded => a.added.cmp(&b.added),
                SortKey::Impact => a
                    .impact
                    .unwrap_or(f64::NEG_INFINITY)
                    .total_cmp(&b.impact.unwrap_or(f64::NEG_INFINITY)),
            };
            if asc { ord } else { ord.reverse() }
        });
    }
}

impl TableDelegate for PaperTable {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let col = self.columns[col_ix];
        let mut c = Column::new(col.key(), col.name())
            .width(px(self.width(col)))
            .min_width(px(44.))
            .p_0()
            .sortable();
        if col.sort_key() == self.sort.key {
            c = if self.sort.ascending {
                c.ascending()
            } else {
                c.descending()
            };
        }
        if matches!(col, Col::Year) {
            c = c.text_right();
        }
        c
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let col = self.columns[col_ix];
        self.sort = Sort {
            key: col.sort_key(),
            ascending: !matches!(sort, ColumnSort::Descending),
        };
        self.sort_rows();
        let sort = self.sort;
        let ws = self.workspace.clone();
        cx.defer(move |cx| {
            if let Some(ws) = ws.upgrade() {
                ws.update(cx, |ws, cx| ws.sort_changed(sort, cx));
            }
        });
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let p = palette(cx);
        let selected = self.is_selected(row_ix);
        let targets = self.targets(row_ix);
        div()
            .id(("paper-row", row_ix))
            .when(selected, |d| d.bg(p.selection).text_color(p.on_selection))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |table, ev: &MouseDownEvent, _, cx| {
                    table.delegate_mut().on_row_mouse_down(row_ix, ev, cx);
                }),
            )
            .on_drag(DraggedPapers(targets.clone()), |drag, _, _, cx| {
                cx.stop_propagation();
                let n = drag.0.len();
                cx.new(|_| DragPreview(n))
            })
    }

    fn context_menu(
        &mut self,
        row_ix: usize,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        let ids = self.targets(row_ix);
        if !self.is_selected(row_ix) {
            self.set_single(row_ix);
            self.report_selection(cx);
        }
        match self.workspace.upgrade() {
            Some(ws) => crate::menus::paper_menu(menu, ws, ids, window, cx),
            None => menu,
        }
    }

    /// Headers are padded like the cells under them, so a header lines up
    /// with its column's content and its first letter isn't clipped.
    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .min_w_0()
            .pl(px(8.))
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .child(self.columns[col_ix].name())
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        // Selected rows are painted here, cell by cell: the table keeps the row
        // background for its own single selection.
        let p = palette(cx);
        let selected = self.is_selected(row_ix);
        div()
            .size_full()
            .flex()
            .items_center()
            .px(px(8.))
            .overflow_hidden()
            .when(selected, |d| d.bg(p.selection).text_color(p.on_selection))
            .child(cell_content(self, row_ix, col_ix, cx))
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let p = palette(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .text_color(p.text_tertiary)
            .child(icon("book-open").size(px(32.)).text_color(p.text_tertiary))
            .child(t!("No papers"))
            .child(div().text_xs().child(t!(
                "Drop PDFs, folders, .bib or .ris files here, or use + to add."
            )))
    }
}

fn cell_content(table: &PaperTable, row_ix: usize, col_ix: usize, cx: &App) -> gpui::AnyElement {
    let p = palette(cx);
    let Some(row) = table.rows.get(row_ix) else {
        return div().into_any_element();
    };
    let selected = table.is_selected(row_ix);
    let secondary = if selected { p.on_selection } else { p.text };
    let cell = |text: SharedString| {
        div()
            .w_full()
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .child(text)
    };
    match table.columns[col_ix] {
        Col::Title => div()
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .overflow_hidden()
            .child({
                // The paper's type, dimmed when it has no PDF.
                let tip: SharedString = if row.has_pdf {
                    crate::i18n::t(row.paper_type.label()).into()
                } else {
                    tf!("{type} · no PDF", type = crate::i18n::t(row.paper_type.label())).into()
                };
                div()
                    .id(SharedString::from(format!("type-{}", row.id)))
                    .flex_none()
                    .child(
                        icon(type_icon(row.paper_type))
                            .small()
                            .text_color(if selected {
                                p.on_selection
                            } else if row.has_pdf {
                                type_color(row.paper_type, p.dark)
                            } else {
                                type_color(row.paper_type, p.dark).opacity(0.4)
                            }),
                    )
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
            })
            .child(cell(row.title.clone()))
            .into_any_element(),
        Col::Authors => cell(row.authors.clone())
            .text_color(secondary)
            .into_any_element(),
        Col::Year => cell(row.year.clone())
            .text_right()
            .text_color(secondary)
            .into_any_element(),
        Col::Source => cell(row.source.clone())
            .text_color(secondary)
            .into_any_element(),
        Col::Note => cell(row.note.clone())
            .text_color(secondary)
            .into_any_element(),
        Col::DateAdded => cell(row.added.clone())
            .text_color(secondary)
            .into_any_element(),
        Col::Impact => cell(
            row.impact
                .map(trellis_core::journals::format)
                .unwrap_or_default()
                .into(),
        )
        .text_right()
        .text_color(secondary)
        .into_any_element(),
        Col::ReadingProgress if !row.has_pdf => cell("—".into()).into_any_element(),
        Col::ReadingProgress => {
            let id = row.id;
            let workspace = table.workspace.clone();
            let percent = row.reading_percent;
            div()
                .id(id)
                .w_full()
                .h_full()
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .child(
                    div().flex_1().min_w_0().child(
                        Progress::new("reading-position")
                            .xsmall()
                            .value(percent as f32)
                            .color(if selected { p.on_selection } else { p.accent })
                            .accessibility_label(tf!(
                                "Reading progress for {title}",
                                title = row.title
                            )),
                    ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(secondary)
                        .child(format!("{percent}%")),
                )
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    if let Some(ws) = workspace.upgrade() {
                        ws.update(cx, |ws, cx| ws.open_reader(id, window, cx));
                    }
                })
                .into_any_element()
        }
        Col::Rating => {
            let rating = row.rating;
            div()
                .flex()
                .gap(px(1.))
                .children((1..=5u8).map(|i| {
                    let on = i <= rating;
                    Icon::empty()
                        .path(if on {
                            "icons/star-fill.svg"
                        } else {
                            "icons/star.svg"
                        })
                        .size(px(11.))
                        .text_color(if on {
                            if selected { p.on_selection } else { p.star }
                        } else if selected {
                            p.on_selection.opacity(0.5)
                        } else {
                            p.text_tertiary.opacity(0.6)
                        })
                }))
                .into_any_element()
        }
    }
}

/// Fits columns into `room`. Spare room goes to Title. When room is short,
/// every column that can give shrinks in proportion to what it has above its
/// minimum, so Title, Authors and Source stay balanced. Past every minimum the
/// table scrolls.
fn fit_columns(preferred: &[(Col, f32)], room: f32) -> Vec<(Col, f32)> {
    let mut widths = preferred.to_vec();
    let slack = room - widths.iter().map(|(_, w)| w).sum::<f32>();
    if slack >= 0. {
        if let Some((_, w)) = widths.iter_mut().find(|(c, _)| *c == Col::Title) {
            *w += slack;
        }
        return widths;
    }
    let give: f32 = widths
        .iter()
        .filter(|(c, _)| SHRINKABLE.contains(c))
        .map(|(c, w)| (w - c.min_width()).max(0.))
        .sum();
    if give <= 0. {
        return widths;
    }
    let share = (-slack / give).min(1.);
    for (col, w) in &mut widths {
        if SHRINKABLE.contains(col) {
            *w -= (*w - col.min_width()).max(0.) * share;
        }
    }
    widths
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(widths: &[(Col, f32)]) -> f32 {
        widths.iter().map(|(_, w)| w).sum()
    }

    #[test]
    fn spare_room_goes_to_title() {
        let cols = [(Col::Title, 300.), (Col::Authors, 134.), (Col::Year, 56.)];
        let wide = fit_columns(&cols, 800.);
        assert_eq!(wide[0], (Col::Title, 610.));
        assert_eq!(&wide[1..], &cols[1..]);
    }

    #[test]
    fn short_room_shrinks_text_columns_in_proportion() {
        let cols = [
            (Col::Title, 300.),
            (Col::Authors, 134.),
            (Col::Year, 56.),
            (Col::Source, 124.),
            (Col::Rating, 80.),
            (Col::ReadingProgress, 160.),
        ];
        let fitted = fit_columns(&cols, 700.);
        assert!((total(&fitted) - 700.).abs() < 0.01);
        // Fixed-size columns keep their width; Title stays the widest.
        assert_eq!(fitted[2], (Col::Year, 56.));
        assert_eq!(fitted[4], (Col::Rating, 80.));
        assert!(
            fitted
                .iter()
                .all(|(c, w)| *c == Col::Title || *w < fitted[0].1)
        );
        // Past every minimum, the table scrolls rather than squash further.
        let tiny = fit_columns(&cols, 100.);
        assert!(tiny.iter().all(|(c, w)| *w >= c.min_width() - 0.01));
    }
}
