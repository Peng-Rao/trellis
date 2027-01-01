//! PDF tabs: the strip above the window, and the reader each tab shows.
//!
//! Highlights and notes made in a PDF are kept in the library, never written
//! into the PDF, and appear beside the PDF's own annotations in the inspector
//! and in exported notes. So are the outlines the assistant and agents make,
//! which show in place of the PDF's own.

use std::path::PathBuf;
use std::rc::Rc;

use rune::{Color, El, TextEdit, Tx, col, el, icon, row, spacer, text, text_input};
pub use trellis_core::model::HIGHLIGHT_COLORS as COLORS;
use trellis_core::model::{Highlight, PaperId, ReadingPosition};
use trellis_core::settings::PdfFit;
use trellis_reader::{Fit, Mark, OutlineItem, PdfReader, ReaderEvent};

use crate::icons;
use crate::state::{Modal, Trellis};
use crate::theme::{Look, parse_hex};
use crate::util::button;

/// The title bar's height; on macOS the traffic lights sit centred in it.
pub const TITLE_BAR_H: f32 = 48.0;

pub struct ReaderTab {
    pub id: PaperId,
    pub title: String,
    pub path: PathBuf,
    pub reader: PdfReader,
    /// The reading position last saved.
    position: Option<ReadingPosition>,
}

/// A highlight open for editing.
pub struct HighlightEdit {
    pub highlight: Highlight,
    pub note: TextEdit,
}

fn color(hex: &str) -> Color {
    parse_hex(hex).unwrap_or(Color::srgb(0xFFD400))
}

impl Trellis {
    pub fn active_reader_tab(&self) -> Option<&ReaderTab> {
        let id = self.active_tab?;
        self.tabs.iter().find(|t| t.id == id)
    }

    fn tab_mut(&mut self, id: PaperId) -> Option<&mut ReaderTab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    /// Opens the paper's PDF in a tab, or brings its tab forward.
    pub fn open_reader(&mut self, id: PaperId) {
        let lib = &self.store.lib;
        let Some(paper) = lib.paper(id) else { return };
        let Some(path) = paper.pdf_path.clone().filter(|p| p.is_file()) else {
            self.error(t!("The PDF file is missing."));
            return;
        };
        let title = if paper.title.trim().is_empty() {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            paper.title.clone()
        };
        let saved = lib.reading_positions.get(&id).copied();
        if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
            if tab.path == path {
                self.active_tab = Some(id);
                return;
            }
            // The paper's PDF was replaced since the tab opened.
            self.close_reader(id);
        }
        let i = &self.store.settings.interface;
        let (zoom, fit) = match i.pdf_fit {
            PdfFit::Width => (None, Some(Fit::Width)),
            PdfFit::Page => (None, Some(Fit::Page)),
            PdfFit::None if i.pdf_zoom.is_finite() && i.pdf_zoom > 0.0 => (Some(i.pdf_zoom), None),
            PdfFit::None => (None, Some(Fit::Width)),
        };
        let page = saved.map_or(0, |p| p.page.saturating_sub(1) as usize);
        let mut reader = PdfReader::new(format!("pdf-{id}"), path.clone(), page, zoom, fit);
        reader.set_palette(
            COLORS
                .iter()
                .map(|(hex, name)| (hex.to_string(), color(hex), crate::i18n::t(name)))
                .collect(),
        );
        self.tabs.push(ReaderTab {
            id,
            title,
            path,
            reader,
            position: saved,
        });
        self.sync_reader(id);
        // Open beside the notes when there are any to show.
        let i = &self.store.settings.interface;
        let outline = i.reader_outline;
        let any = i.reader_notes && !self.store.highlights(id).is_empty();
        if let Some(tab) = self.tab_mut(id) {
            tab.reader.show_notes = any;
            tab.reader.want_outline = outline;
        }
        self.active_tab = Some(id);
    }

    /// Opens the tabs left open last time. A PDF that is gone stays closed;
    /// the others are read once their tab is shown.
    pub fn reopen_tabs(&mut self) {
        let i = &self.store.settings.interface;
        let (open, active) = (i.open_tabs.clone(), i.active_tab);
        for id in open {
            let pdf = self.store.lib.paper(id).and_then(|p| p.pdf_path.as_ref());
            if pdf.is_some_and(|p| p.is_file()) {
                self.open_reader(id);
            }
        }
        self.activate_reader(active);
    }

    /// Shows the paper's highlights and outline in its tab, if it has one
    /// open.
    pub fn sync_reader(&mut self, paper: PaperId) {
        if !self.tabs.iter().any(|t| t.id == paper) {
            return;
        }
        let outline = self.store.outline(paper);
        let marks: Vec<Mark> = self
            .store
            .highlights(paper)
            .iter()
            .map(|h| Mark {
                id: h.id,
                page: h.page_index as usize,
                quote: h.quote.clone(),
                occurrence: h.occurrence as usize,
                color: color(&h.color),
                note: h.note.clone(),
            })
            .collect();
        if let Some(tab) = self.tab_mut(paper) {
            tab.reader.set_highlights(marks);
            tab.reader.set_outline(
                outline
                    .into_iter()
                    .map(|e| OutlineItem {
                        title: e.title,
                        level: e.level as usize,
                        page: Some(e.page as usize),
                    })
                    .collect(),
            );
        }
    }

    /// [`Self::sync_reader`] for every open tab.
    pub fn sync_readers(&mut self) {
        let open: Vec<PaperId> = self.tabs.iter().map(|t| t.id).collect();
        for id in open {
            self.sync_reader(id);
        }
    }

    /// Shows what the assistant made in a paper's tab, if it has one open.
    pub fn show_made(&mut self, paper: PaperId, highlights: bool, outline: bool) {
        self.sync_reader(paper);
        if let Some(tab) = self.tab_mut(paper) {
            tab.reader.show_notes |= highlights;
            if outline {
                tab.reader.open_outline();
            }
        }
    }

    pub fn activate_reader(&mut self, id: Option<PaperId>) {
        self.active_tab = id.filter(|id| self.tabs.iter().any(|t| t.id == *id));
    }

    pub fn close_reader(&mut self, id: PaperId) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.tabs.remove(pos);
        if self.active_tab == Some(id) {
            self.active_tab = self
                .tabs
                .get(pos)
                .or_else(|| self.tabs.get(pos.wrapping_sub(1)))
                .map(|t| t.id);
        }
    }

    pub fn close_active_reader(&mut self) {
        if let Some(id) = self.active_tab {
            self.close_reader(id);
        }
    }

    /// Shows the next (or previous) tab, the library counting as the first.
    pub fn cycle_reader(&mut self, forward: bool) {
        let order: Vec<Option<PaperId>> = std::iter::once(None)
            .chain(self.tabs.iter().map(|t| Some(t.id)))
            .collect();
        let at = order
            .iter()
            .position(|t| *t == self.active_tab)
            .unwrap_or(0);
        let n = order.len();
        let next = if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        };
        self.active_tab = order[next];
    }

    /// Closes tabs whose paper was deleted or lost its PDF.
    pub fn close_stale_readers(&mut self) {
        let stale: Vec<PaperId> = self
            .tabs
            .iter()
            .filter(|t| self.store.lib.paper(t.id).is_none_or(|p| !p.has_pdf()))
            .map(|t| t.id)
            .collect();
        for id in stale {
            self.close_reader(id);
        }
    }

    pub fn toggle_reader_search(&mut self, tx: &mut Tx) {
        if let Some(id) = self.active_tab
            && let Some(tab) = self.tab_mut(id)
        {
            tab.reader.toggle_find(tx);
        }
    }

    /// Runs `f` on the active tab's reader; false without one.
    pub fn with_active_reader(&mut self, f: impl FnOnce(&mut PdfReader)) -> bool {
        let Some(id) = self.active_tab else {
            return false;
        };
        match self.tab_mut(id) {
            Some(tab) => {
                f(&mut tab.reader);
                true
            }
            None => false,
        }
    }

    /// Starts the readers' work, answers what they report, and saves where
    /// each is. Called from `poll`; true when something changed.
    pub fn poll_readers(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        let active = self.active_tab;
        let ids: Vec<PaperId> = self.tabs.iter().map(|t| t.id).collect();
        for id in ids {
            let Some(tab) = self.tab_mut(id) else {
                continue;
            };
            if active != Some(id) {
                // A tab out of sight keeps its place and text, not its pages.
                tab.reader.release();
                continue;
            }
            tab.reader.show();
            tab.reader.apply_scroll(tx);
            let jobs = tab.reader.take_jobs();
            let events = tab.reader.take_events();
            let position = tab.reader.current_page().map(|p| ReadingPosition {
                page: p as u32 + 1,
                total: tab.reader.page_count() as u32,
            });
            let moved = position.is_some() && position != tab.position;
            if moved {
                tab.position = position;
            }
            let path = tab.path.clone();
            let view = (tab.reader.fit(), tab.reader.zoom(), tab.reader.is_ready());
            for job in jobs {
                self.spawn(
                    "pdf",
                    move || job.run(),
                    move |s, done, _| {
                        if let Some(tab) = s.tab_mut(id) {
                            tab.reader.finish(done);
                        }
                    },
                );
            }
            for event in events {
                changed = true;
                self.reader_event(id, event, tx);
            }
            if moved && let Some(pos) = position {
                changed = true;
                self.note_reading_position(id, &path, pos);
            }
            if active == Some(id) && view.2 {
                self.remember_zoom(view.0, view.1);
            }
        }
        changed
    }

    fn note_reading_position(&mut self, id: PaperId, path: &std::path::Path, pos: ReadingPosition) {
        let lib = &self.store.lib;
        if lib.paper(id).and_then(|p| p.pdf_path.as_deref()) == Some(path)
            && lib.reading_positions.get(&id) != Some(&pos)
        {
            self.mutate(|s| s.save_reading_position(id, pos));
        }
    }

    /// Saves the zoom and fit the reader was left at, for the next PDF.
    fn remember_zoom(&mut self, fit: Option<Fit>, zoom: f32) {
        let fit = match fit {
            Some(Fit::Width) => PdfFit::Width,
            Some(Fit::Page) => PdfFit::Page,
            None => PdfFit::None,
        };
        let i = &mut self.store.settings.interface;
        if i.pdf_fit != fit || (fit == PdfFit::None && (i.pdf_zoom - zoom).abs() > 0.001) {
            i.pdf_fit = fit;
            if fit == PdfFit::None {
                i.pdf_zoom = zoom;
            }
            self.save_settings();
        }
    }

    fn reader_event(&mut self, paper: PaperId, event: ReaderEvent, tx: &mut Tx) {
        match event {
            ReaderEvent::Highlight {
                page,
                quote,
                occurrence,
                color,
                note,
            } => {
                let highlight = Highlight {
                    id: 0,
                    paper_id: paper,
                    page_index: page as u32,
                    quote,
                    occurrence: occurrence as u32,
                    color: color.unwrap_or_else(|| COLORS[0].0.to_string()),
                    note: String::new(),
                    created: chrono::Utc::now().timestamp(),
                };
                let Some(saved) = self.change(|s| s.add_highlight(highlight)) else {
                    return;
                };
                self.sync_reader(paper);
                if note {
                    self.edit_highlight(paper, saved.id, true);
                }
            }
            ReaderEvent::HighlightClicked(id) => self.edit_highlight(paper, id, false),
            ReaderEvent::RemoveOutline => {
                self.change(|s| s.set_outline(paper, &[]));
                self.sync_reader(paper);
            }
            ReaderEvent::Copy(text) => tx.copy(text),
            // The next PDF opens the same way.
            ReaderEvent::OutlineShown(shown) => {
                self.store.settings.interface.reader_outline = shown;
                self.save_settings();
            }
            ReaderEvent::NotesShown(shown) => {
                self.store.settings.interface.reader_notes = shown;
                self.save_settings();
            }
            ReaderEvent::OpenUrl(url) => {
                if ["http://", "https://", "mailto:"]
                    .iter()
                    .any(|p| url.starts_with(p))
                {
                    let _ = tx.open_url(&url);
                }
            }
        }
    }

    /// Opens a highlight to change its colour, write its note, or delete it.
    pub fn edit_highlight(&mut self, paper: PaperId, id: i64, focus_note: bool) {
        let Some(highlight) = self
            .store
            .highlights(paper)
            .into_iter()
            .find(|h| h.id == id)
        else {
            return;
        };
        let mut note = TextEdit::new(highlight.note.clone());
        note.focused = focus_note;
        self.modal = Some(Modal::Highlight(Box::new(HighlightEdit {
            highlight,
            note,
        })));
    }

    pub fn save_highlight(&mut self, edit: HighlightEdit) {
        let mut h = edit.highlight;
        h.note = edit.note.text.trim_end().to_string();
        let paper = h.paper_id;
        self.change(|s| s.update_highlight(&h));
        self.sync_reader(paper);
    }

    pub fn delete_highlight(&mut self, h: &Highlight) {
        let paper = h.paper_id;
        self.change(|s| s.delete_highlight(h));
        self.sync_reader(paper);
    }
}

/// The highlight dialog's body.
pub fn highlight_dialog(edit: &HighlightEdit, look: &Look) -> El {
    let p = look.p;
    let current = edit.highlight.color.clone();
    let swatches = row()
        .key("highlight-colors")
        .gap(8.0)
        .children(COLORS.iter().map(|(hex, name)| {
            let hex = hex.to_string();
            let selected = current.eq_ignore_ascii_case(&hex);
            el().key(format!("highlight-color-{hex}"))
                .role("radio")
                .label(crate::i18n::t(name))
                .help(crate::i18n::t(name))
                .checked(selected)
                .size(20.0, 20.0)
                .radius(10.0)
                .fill(color(&hex))
                .border(2.0, if selected { p.text } else { p.separator })
                .on_press(move |s: &mut Trellis| {
                    if let Some(Modal::Highlight(e)) = &mut s.modal {
                        e.highlight.color = hex.clone();
                    }
                })
        }));
    let note = text_input(&edit.note, look.body())
        .key("highlight-note")
        .label(t!("Add a note…"))
        .placeholder(t!("Add a note…"), p.text_tertiary)
        .return_inserts_newline(true)
        .color(p.text)
        .w_full()
        .min_h(look.px(80.0))
        .padding(8.0)
        .radius(6.0)
        .fill(p.window)
        .border(1.0, p.separator)
        .focus_border(p.accent)
        .on_edit(|s: &mut Trellis| match &mut s.modal {
            Some(Modal::Highlight(e)) => &mut e.note,
            _ => unreachable!("the highlight dialog is open"),
        });
    col()
        .w_full()
        .gap(12.0)
        .child(
            text(format!("“{}”", edit.highlight.quote))
                .font(look.body())
                .color(p.text_secondary)
                .wrap(),
        )
        .child(swatches)
        .child(note)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(button(
                    look,
                    "highlight-delete",
                    t!("Delete"),
                    false,
                    |s, _| {
                        if let Some(Modal::Highlight(e)) = s.modal.take() {
                            s.delete_highlight(&e.highlight);
                        }
                    },
                ))
                .child(spacer())
                .child(button(
                    look,
                    "modal-cancel",
                    t!("Cancel"),
                    false,
                    |s, tx| s.close_modal(tx),
                ))
                .child(
                    button(look, "modal-ok", t!("Save"), true, |s, tx| {
                        s.submit_modal(tx)
                    })
                    .default_button(),
                ),
        )
}

fn tab(
    look: &Look,
    key: String,
    label: &str,
    active: bool,
    on_press: impl Fn(&mut Trellis) + 'static,
    close: Option<PaperId>,
) -> El {
    let p = look.p;
    let mut t = row()
        .key(key)
        .role("tab")
        .label(label.to_string())
        .checked(active)
        .h(28.0)
        .max_w(220.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(7.0)
        .on_press(on_press)
        .child(
            text(label.to_string())
                .font(look.ty(12.0, if active { 600.0 } else { 400.0 }))
                .color(if active { p.text } else { p.text_secondary })
                .truncate()
                .shrink(),
        );
    t = if active {
        t.fill(p.chip)
    } else {
        t.hover(p.hover)
    };
    if let Some(id) = close {
        t = t.child(
            el().key(format!("close-{id}"))
                .role("button")
                .label(t!("Close Tab"))
                .size(16.0, 16.0)
                .center()
                .radius(4.0)
                .hover(p.hover)
                .on_press(move |s: &mut Trellis| s.close_reader(id))
                .child(icon(&icons::X, 11.0).color(p.text_secondary)),
        );
    }
    t
}

/// The tab strip, or nothing while no PDF is open.
pub fn tab_strip(s: &Trellis, look: &Look, inset: f32) -> Option<El> {
    if s.tabs.is_empty() {
        return None;
    }
    let mut strip = row()
        .key("tab-strip")
        .w_full()
        .h(TITLE_BAR_H)
        // Clear of the traffic lights, with a gap like the one between tabs.
        .pl(if inset > 0.0 { inset + 12.0 } else { 8.0 })
        // The assistant and sync buttons sit at the right end.
        .pr(crate::sync::button_room(look))
        .gap(4.0)
        .items_center()
        .window_drag();
    // The library's sidebar button moves up here, so the library needs no
    // title row of its own under the tabs.
    if s.active_tab.is_none() {
        strip = strip.child(
            crate::util::icon_button(
                look,
                "strip-sidebar-toggle",
                &icons::PANEL_LEFT,
                t!("Toggle Sidebar"),
                |s, _| s.toggle_sidebar(),
            )
            .mr(4.0),
        );
    }
    strip = strip.child(tab(
        look,
        "tab-library".into(),
        t!("Library"),
        s.active_tab.is_none(),
        |s| s.activate_reader(None),
        None,
    ));
    for t in &s.tabs {
        let id = t.id;
        strip = strip.child(tab(
            look,
            format!("tab-{id}"),
            &t.title,
            s.active_tab == Some(id),
            move |s| s.activate_reader(Some(id)),
            Some(id),
        ));
    }
    Some(strip)
}

/// The reader for the active tab.
pub fn view(look: &Look, tab: &ReaderTab) -> El {
    let p = look.p;
    let style = trellis_reader::Style {
        background: if p.dark {
            Color::srgb(0x161616)
        } else {
            Color::srgb(0xE9E9EA)
        },
        bar: p.window,
        text: p.text,
        secondary: p.text_secondary,
        accent: p.accent,
        hover: p.hover,
        chip: p.chip,
        separator: p.separator,
        danger: p.danger,
        selection: p.accent.alpha(0.35),
        body: look.body(),
        small: look.ty(12.0, 400.0),
    };
    let id = tab.id;
    let access: trellis_reader::Access<Trellis> = Rc::new(move |s: &mut Trellis| {
        s.tabs
            .iter_mut()
            .find(|t| t.id == id)
            .map(|t| &mut t.reader)
    });
    trellis_reader::view(&tab.reader, &style, access)
}
