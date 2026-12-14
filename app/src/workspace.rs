//! The main window: sidebar, paper table and inspector, and every action
//! that works on the selection.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, AnyElement, App, AppContext, ClipboardItem, Context, Entity, ExternalPaths,
    FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Task, Window,
    WindowControlArea, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_component::table::{DataTable, TableEvent, TableState};
use gpui_component::{
    ElementExt, ResizablePanelEvent, ResizableState, Sizable, Size, h_resizable, resizable_panel,
};
use trellis_core::export;
use trellis_core::library::{Filter, Sort, SortKey};
use trellis_core::model::{CollectionId, PaperId, TagId};

use crate::actions::*;
use crate::inspector::Inspector;
use crate::library::{Library, LibraryError};
use crate::pdf_progress::PdfRead;
use crate::reader::{ReaderTab, SharedPdfStyle};
use crate::table::{Col, DraggedPapers, PaperTable, Row};
use crate::theme::{palette, scaled};
use crate::util::{confirm, icon, notify, notify_error, prompt_text, section_label};

pub struct Progress {
    pub label: String,
    pub done: usize,
    pub total: usize,
}

#[derive(Clone)]
pub struct DraggedCollection(pub CollectionId, pub SharedString);

#[derive(Clone)]
pub struct DraggedTag(pub TagId, pub SharedString);

struct DragLabel(SharedString);

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(p.sidebar)
            .border_1()
            .border_color(p.separator)
            .text_sm()
            .child(self.0.clone())
    }
}

const SIDEBAR_WIDTH: f32 = 260.;
const SIDEBAR_RANGE: (f32, f32) = (200., 380.);
const INSPECTOR_WIDTH: f32 = 320.;
const INSPECTOR_RANGE: (f32, f32) = (260., 520.);

pub struct Workspace {
    pub library: Entity<Library>,
    pub table: Entity<TableState<PaperTable>>,
    search: Entity<InputState>,
    /// The interface language the search placeholder was set in.
    language: usize,
    pub inspector: Entity<Inspector>,
    pub filter: Filter,
    query: String,
    pub selection: Vec<PaperId>,
    sidebar_visible: bool,
    inspector_visible: bool,
    pub progress: Option<Progress>,
    pub(crate) pdf_reads: Vec<Entity<PdfRead>>,
    pub(crate) reader_tabs: Vec<ReaderTab>,
    /// The paper whose tab is shown; `None` shows the library.
    pub(crate) active_reader: Option<PaperId>,
    pub(crate) pdf_style: SharedPdfStyle,
    /// Kept here so panel widths survive while a PDF tab hides the library.
    layout: Entity<ResizableState>,
    /// The panel widths the window opened with.
    sidebar_width: Pixels,
    inspector_width: Pixels,
    /// Saves the window's place once it stops moving.
    save_window: Option<Task<()>>,
    collapsed: HashSet<CollectionId>,
    expected_select: Option<usize>,
    pub tasks: Vec<Task<()>>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Workspace {
    pub fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.weak_entity();
        let table = cx.new(|cx| {
            TableState::new(PaperTable::new(weak.clone()), window, cx)
                .select_on_modifier_click(false)
                .col_movable(false)
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Search Papers")));
        let inspector = cx.new(|cx| Inspector::new(library.clone(), weak.clone(), window, cx));
        let layout = cx.new(|_| ResizableState::default());

        let subs = vec![
            cx.subscribe_in(&table, window, Self::on_table_event),
            cx.subscribe_in(&search, window, |ws, input, ev: &InputEvent, _, cx| {
                if let InputEvent::Change = ev {
                    ws.query = input.read(cx).value().to_string();
                    ws.rebuild(cx);
                }
            }),
            cx.observe_in(&library, window, |ws, _, window, cx| {
                ws.rebuild(cx);
                ws.close_stale_readers(window, cx);
            }),
            cx.subscribe_in(&library, window, |_, _, ev: &LibraryError, window, cx| {
                notify_error(window, cx, ev.0.clone());
            }),
            cx.subscribe(&layout, |ws, _, _: &ResizablePanelEvent, cx| {
                ws.remember_panels(cx)
            }),
            cx.observe_window_bounds(window, |ws, window, cx| ws.remember_window(window, cx)),
        ];

        let interface = library.read(cx).store.settings.interface.clone();
        table.update(cx, |t, _| {
            let d = t.delegate_mut();
            d.columns = Col::ALL
                .into_iter()
                .filter(|c| {
                    *c == Col::Title || !interface.hidden_columns.iter().any(|h| h == c.key())
                })
                .collect();
            d.widths = interface
                .column_widths
                .iter()
                .filter_map(|(k, w)| Col::from_key(k).map(|c| (c, *w)))
                .collect();
            d.sort = Sort {
                key: Col::from_key(&interface.sort_column)
                    .map(Col::sort_key)
                    .unwrap_or(SortKey::Title),
                ascending: interface.sort_ascending,
            };
        });

        let mut ws = Self {
            library,
            table,
            search,
            language: crate::i18n::revision(),
            inspector,
            filter: Filter::All,
            query: String::new(),
            selection: Vec::new(),
            sidebar_visible: interface.sidebar_visible,
            inspector_visible: interface.inspector_visible,
            progress: None,
            pdf_reads: Vec::new(),
            reader_tabs: Vec::new(),
            active_reader: None,
            pdf_style: SharedPdfStyle::default(),
            layout,
            sidebar_width: px(interface
                .sidebar_width
                .unwrap_or(SIDEBAR_WIDTH)
                .clamp(SIDEBAR_RANGE.0, SIDEBAR_RANGE.1)),
            inspector_width: px(interface
                .inspector_width
                .unwrap_or(INSPECTOR_WIDTH)
                .clamp(INSPECTOR_RANGE.0, INSPECTOR_RANGE.1)),
            save_window: None,
            collapsed: HashSet::new(),
            expected_select: None,
            tasks: Vec::new(),
            focus: cx.focus_handle(),
            _subs: subs,
        };
        ws.rebuild(cx);
        ws
    }

    /// Recomputes the table's rows from the library, the filter and the search.
    pub fn rebuild(&mut self, cx: &mut Context<Self>) {
        let lib = &self.library.read(cx).store.lib;
        let sort = self.table.read(cx).delegate().sort;
        let ids = lib.view(self.filter, &self.query, sort);
        let rows: Vec<Row> = ids
            .iter()
            .filter_map(|id| lib.paper(*id))
            .map(|p| {
                Row::from_paper(
                    p,
                    lib.reading_positions
                        .get(&p.id)
                        .copied()
                        .unwrap_or_default()
                        .percent(),
                    lib.impact(p),
                )
            })
            .collect();
        let visible: HashSet<PaperId> = ids.iter().copied().collect();
        let before = self.selection.len();
        self.selection.retain(|id| visible.contains(id));
        let selection = self.selection.clone();
        let primary = selection
            .first()
            .and_then(|id| rows.iter().position(|r| r.id == *id));
        // The table highlights its own selected row by index, so it is moved
        // with the paper whenever the rows change underneath it.
        let table_row = self.table.read(cx).selected_row();
        if let Some(ix) = primary
            && table_row != Some(ix)
        {
            self.expected_select = Some(ix);
        }
        self.table.update(cx, |t, cx| {
            let d = t.delegate_mut();
            d.rows = rows;
            d.selected = selection;
            t.refresh(cx);
            match primary {
                Some(ix) if table_row != Some(ix) => t.set_selected_row(ix, cx),
                Some(_) => {}
                None if table_row.is_some() => t.clear_selection(cx),
                None => {}
            }
            cx.notify();
        });
        if self.selection.len() != before {
            self.publish_selection(cx);
        }
        self.inspector.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn on_table_event(
        &mut self,
        table: &Entity<TableState<PaperTable>>,
        event: &TableEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TableEvent::SelectRow(ix) => {
                if self.expected_select.take() == Some(*ix) {
                    return;
                }
                let ids = table.update(cx, |t, cx| {
                    t.delegate_mut().set_single(*ix);
                    cx.notify();
                    t.delegate().selected.clone()
                });
                self.selection_changed(ids, cx);
            }
            TableEvent::DoubleClickedRow(ix) => {
                if let Some(id) = table.read(cx).delegate().rows.get(*ix).map(|r| r.id) {
                    self.open_pdfs(&[id], window, cx);
                }
            }
            TableEvent::ColumnWidthsChanged(widths) => {
                // Keep only what the user dragged: the table reports every column at
                // its fitted width, and Title always fills the remaining room.
                let pairs: Vec<(Col, f32)> = {
                    let d = table.read(cx).delegate();
                    let mut pairs: Vec<(Col, f32)> = d
                        .columns
                        .iter()
                        .map(|c| (*c, d.preferred_width(*c)))
                        .collect();
                    for ((col, preferred), w) in pairs.iter_mut().zip(widths) {
                        let w = f32::from(*w);
                        if *col != Col::Title && (w - d.width(*col)).abs() >= 0.5 {
                            *preferred = w;
                        }
                    }
                    pairs
                };
                table.update(cx, |t, _| t.delegate_mut().widths = pairs.clone());
                self.library.update(cx, |l, cx| {
                    l.store.settings.interface.column_widths = pairs
                        .iter()
                        .map(|(c, w)| (c.key().to_string(), *w))
                        .collect();
                    l.save_settings(cx);
                });
            }
            _ => {}
        }
    }

    /// Called by the table when its selection changes. Must not update the
    /// table: it may be mid-update when this runs.
    pub fn selection_changed(&mut self, ids: Vec<PaperId>, cx: &mut Context<Self>) {
        self.selection = ids;
        self.publish_selection(cx);
        cx.notify();
    }

    fn publish_selection(&mut self, cx: &mut Context<Self>) {
        let ids = self.selection.clone();
        self.inspector
            .update(cx, |i, cx| i.set_target(ids.clone(), cx));
        if let [id] = ids.as_slice() {
            let id = *id;
            if let Some(path) = self
                .library
                .read(cx)
                .store
                .lib
                .paper(id)
                .and_then(|p| p.pdf_path.clone())
            {
                #[cfg(target_os = "macos")]
                trellis_pdf::quicklook::update_if_visible(&path);
                #[cfg(not(target_os = "macos"))]
                let _ = path;
            }
            self.refresh_annotations_if_stale(id, cx);
        }
    }

    pub fn sort_changed(&mut self, sort: Sort, cx: &mut Context<Self>) {
        let col = Col::ALL
            .into_iter()
            .find(|c| c.sort_key() == sort.key)
            .unwrap_or(Col::Title);
        self.library.update(cx, |l, cx| {
            l.store.settings.interface.sort_column = col.key().to_string();
            l.store.settings.interface.sort_ascending = sort.ascending;
            l.save_settings(cx);
        });
        self.rebuild(cx);
    }

    /// Selects one paper, scrolling it into view.
    pub fn select_paper(&mut self, id: PaperId, cx: &mut Context<Self>) {
        if !self
            .library
            .read(cx)
            .store
            .lib
            .view(self.filter, &self.query, Sort::default())
            .contains(&id)
        {
            self.filter = Filter::All;
            self.query.clear();
        }
        // The paper may have just been added; its row must exist first.
        self.rebuild(cx);
        let ix = self.table.read(cx).delegate().row_index(id);
        if let Some(ix) = ix {
            self.expected_select = Some(ix);
            self.table.update(cx, |t, cx| {
                t.delegate_mut().set_single(ix);
                t.set_selected_row(ix, cx);
            });
        }
        self.selection = vec![id];
        self.publish_selection(cx);
        cx.notify();
    }

    pub fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.rebuild(cx);
    }

    pub fn papers_in(&self, filter: Filter, cx: &App) -> Vec<PaperId> {
        self.library
            .read(cx)
            .store
            .lib
            .view(filter, "", Sort::default())
    }

    /// The collection and tag new papers should land in: the sidebar selection.
    pub fn inherited(&self) -> (Vec<CollectionId>, Vec<TagId>) {
        match self.filter {
            Filter::Collection(c) => (vec![c], vec![]),
            Filter::Tag(t) => (vec![], vec![t]),
            _ => (vec![], vec![]),
        }
    }

    /// Saves the panel widths after a drag.
    fn remember_panels(&mut self, cx: &mut Context<Self>) {
        let sizes = self.layout.read(cx).sizes().clone();
        let width = |visible: bool, ix: usize| {
            visible
                .then(|| sizes.get(ix))
                .flatten()
                .map(|w| w.as_f32())
                .filter(|w| *w > 0.)
        };
        let (sidebar, inspector) = (
            width(self.sidebar_visible, 0),
            width(self.inspector_visible, 2),
        );
        self.library.update(cx, |l, cx| {
            let i = &mut l.store.settings.interface;
            let before = (i.sidebar_width, i.inspector_width);
            i.sidebar_width = sidebar.or(i.sidebar_width);
            i.inspector_width = inspector.or(i.inspector_width);
            if (i.sidebar_width, i.inspector_width) != before {
                l.save_settings(cx);
            }
        });
    }

    /// Saves where the window is, half a second after it stops moving.
    fn remember_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = crate::window_state::capture(window, cx);
        self.save_window = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            this.update(cx, |ws, cx| {
                ws.library.update(cx, |l, cx| {
                    let i = &mut l.store.settings.interface;
                    if i.window.as_ref() != Some(&state) {
                        i.window = Some(state);
                        l.save_settings(cx);
                    }
                })
            })
            .ok();
        }));
    }

    fn save_interface(&mut self, cx: &mut Context<Self>) {
        let (sidebar, inspector) = (self.sidebar_visible, self.inspector_visible);
        let hidden: Vec<String> = {
            let shown = &self.table.read(cx).delegate().columns;
            Col::ALL
                .into_iter()
                .filter(|c| !shown.contains(c))
                .map(|c| c.key().to_string())
                .collect()
        };
        self.library.update(cx, |l, cx| {
            let i = &mut l.store.settings.interface;
            i.sidebar_visible = sidebar;
            i.inspector_visible = inspector;
            i.hidden_columns = hidden;
            l.save_settings(cx);
        });
    }

    pub fn toggle_column(&mut self, col: Col, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            let d = t.delegate_mut();
            if let Some(pos) = d.columns.iter().position(|c| *c == col) {
                if col != Col::Title {
                    d.columns.remove(pos);
                }
            } else {
                let order = |c: &Col| Col::ALL.iter().position(|x| x == c).unwrap_or(0);
                d.columns.push(col);
                d.columns.sort_by_key(order);
            }
            t.refresh(cx);
            cx.notify();
        });
        self.save_interface(cx);
    }

    // Paper operations. Each takes explicit ids, so menus can act on a row
    // that is not selected.

    fn papers(&self, ids: &[PaperId], cx: &App) -> Vec<trellis_core::model::Paper> {
        let lib = &self.library.read(cx).store.lib;
        ids.iter()
            .filter_map(|id| lib.paper(*id).cloned())
            .collect()
    }

    pub fn open_pdfs(&mut self, ids: &[PaperId], window: &mut Window, cx: &mut Context<Self>) {
        let reader = self
            .library
            .read(cx)
            .store
            .settings
            .general
            .pdf_reader
            .clone();
        let mut missing = 0;
        for p in self.papers(ids, cx) {
            match p.pdf_path.as_ref().filter(|path| path.is_file()) {
                Some(path) => {
                    if let Some(app) = &reader {
                        if let Err(e) = open_with(app, path) {
                            notify_error(window, cx, tf!("Could not open the PDF: {e}", e = e));
                        }
                    } else {
                        self.open_reader(p.id, window, cx);
                    }
                    self.refresh_annotations(p.id, cx);
                }
                None => missing += 1,
            }
        }
        if missing > 0 {
            notify_error(
                window,
                cx,
                if missing == 1 && ids.len() == 1 {
                    t!("This paper has no PDF, or its PDF has moved.").to_string()
                } else {
                    tf!(
                        "{n} papers have no PDF, or their PDF has moved.",
                        n = missing
                    )
                },
            );
        }
    }

    pub fn quick_look(&mut self, ids: &[PaperId], window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.papers(ids, cx).into_iter().next() else {
            return;
        };
        match p.pdf_path.as_ref().filter(|path| path.is_file()) {
            #[cfg(target_os = "macos")]
            Some(path) => {
                trellis_pdf::quicklook::toggle(path);
                self.refresh_annotations(p.id, cx);
            }
            // No Quick Look elsewhere: preview in a tab instead.
            #[cfg(not(target_os = "macos"))]
            Some(_) => self.open_reader(p.id, window, cx),
            None => notify_error(
                window,
                cx,
                t!("This paper has no PDF, or its PDF has moved."),
            ),
        }
    }

    pub fn reveal_pdfs(&mut self, ids: &[PaperId], window: &mut Window, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = self
            .papers(ids, cx)
            .into_iter()
            .filter_map(|p| p.pdf_path.filter(|path| path.exists()))
            .collect();
        if paths.is_empty() {
            notify_error(window, cx, t!("No PDF to reveal."));
        }
        for path in paths {
            cx.reveal_path(&path);
        }
    }

    pub fn replace_pdf(&mut self, id: PaperId, _: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("Choose PDF").into()),
        });
        let task = cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            this.update(cx, |ws, cx| {
                ws.library.update(cx, |l, cx| {
                    l.mutate(cx, |s| s.set_pdf(id, Some(path.clone())));
                });
                ws.refresh_annotations(id, cx);
            })
            .ok();
        });
        self.tasks.push(task);
    }

    pub fn set_rating(&mut self, ids: &[PaperId], rating: u8, cx: &mut Context<Self>) {
        let ids = ids.to_vec();
        self.library.update(cx, |l, cx| {
            l.mutate(cx, |s| s.set_rating(&ids, rating));
        });
    }

    pub fn set_collection(
        &mut self,
        ids: &[PaperId],
        c: CollectionId,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let ids = ids.to_vec();
        self.library.update(cx, |l, cx| {
            l.mutate(cx, |s| {
                if on {
                    s.add_to_collection(&ids, c)
                } else {
                    s.remove_from_collection(&ids, c)
                }
            });
        });
    }

    pub fn set_tag(&mut self, ids: &[PaperId], t: TagId, on: bool, cx: &mut Context<Self>) {
        let ids = ids.to_vec();
        self.library.update(cx, |l, cx| {
            l.mutate(cx, |s| {
                if on {
                    s.add_tag(&ids, t)
                } else {
                    s.remove_tag(&ids, t)
                }
            });
        });
    }

    pub fn confirm_delete(
        &mut self,
        ids: Vec<PaperId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ids.is_empty() {
            return;
        }
        let default_delete_pdf = self
            .library
            .read(cx)
            .store
            .settings
            .general
            .delete_pdf_with_paper;
        let any_pdf = self.papers(&ids, cx).iter().any(|p| p.pdf_exists());
        let title = if ids.len() == 1 {
            let t = self
                .papers(&ids, cx)
                .first()
                .map(|p| p.title.clone())
                .unwrap_or_default();
            tf!("Delete “{title}”?", title = t)
        } else {
            tf!("Delete {n} papers?", n = ids.len())
        };
        let ws = cx.entity();
        confirm(
            window,
            cx,
            title,
            t!(
                "The papers are removed from your library. Linked PDFs stay on disk unless you choose otherwise."
            ),
            t!("Delete"),
            any_pdf.then(|| {
                (
                    t!("Also move the PDF files to the Trash").into(),
                    default_delete_pdf,
                )
            }),
            move |delete_pdfs, window, cx| {
                ws.update(cx, |ws, cx| {
                    ws.delete_papers(ids.clone(), delete_pdfs, window, cx)
                });
            },
        );
    }

    fn delete_papers(
        &mut self,
        ids: Vec<PaperId>,
        delete_pdfs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if delete_pdfs {
            // Trash rather than unlink, so a mistaken delete can be recovered.
            for p in self.papers(&ids, cx) {
                if let Some(path) = p.pdf_path.filter(|p| p.exists())
                    && let Err(e) = trash(&path)
                {
                    notify_error(
                        window,
                        cx,
                        tf!("Could not trash {file}: {e}", file = path.display(), e = e),
                    );
                }
            }
        }
        self.library.update(cx, |l, cx| {
            l.mutate(cx, |s| s.delete(&ids, false));
        });
        self.selection.retain(|id| !ids.contains(id));
        self.publish_selection(cx);
    }

    pub fn copy_markdown(&mut self, ids: &[PaperId], window: &mut Window, cx: &mut Context<Self>) {
        let library = self.library.read(cx);
        let store = &library.store;
        let mut parts = Vec::new();
        for p in self.papers(ids, cx) {
            let anns = store.annotations(p.id);
            match export::render(
                &p,
                &store.lib,
                &anns,
                &store.settings,
                store.settings.citation.include_annotations,
                export::Images::Omit,
            ) {
                Ok(r) => parts.push(r.markdown),
                Err(e) => {
                    notify_error(window, cx, tf!("Template error: {e}", e = e));
                    return;
                }
            }
        }
        if parts.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(parts.join("\n\n---\n\n")));
        notify(window, cx, t!("Copied as Markdown"));
    }

    pub fn copy_bibtex(&mut self, ids: &[PaperId], window: &mut Window, cx: &mut Context<Self>) {
        let papers = self.papers(ids, cx);
        let store = &self.library.read(cx).store;
        let refs: Vec<&_> = papers.iter().collect();
        let text = export::bibtex(&refs, &store.lib, &store.settings);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        notify(window, cx, t!("Copied BibTeX"));
    }

    pub fn copy_ris(&mut self, ids: &[PaperId], window: &mut Window, cx: &mut Context<Self>) {
        let papers = self.papers(ids, cx);
        let store = &self.library.read(cx).store;
        let refs: Vec<&_> = papers.iter().collect();
        cx.write_to_clipboard(ClipboardItem::new_string(export::ris(&refs, &store.lib)));
        notify(window, cx, t!("Copied RIS"));
    }

    pub fn copy_citekeys(&mut self, ids: &[PaperId], window: &mut Window, cx: &mut Context<Self>) {
        let keys: Vec<String> = self
            .papers(ids, cx)
            .into_iter()
            .map(|p| p.citekey)
            .filter(|k| !k.is_empty())
            .collect();
        if keys.is_empty() {
            notify_error(window, cx, t!("No citekey to copy."));
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(keys.join(", ")));
        notify(window, cx, t!("Copied citekey"));
    }

    pub fn export_notes(&mut self, ids: Vec<PaperId>, _: &mut Window, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("Export Here").into()),
        });
        let task = cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dirs))) = rx.await else { return };
            let Some(dir) = dirs.into_iter().next() else {
                return;
            };
            this.update(cx, |ws, cx| {
                let library = ws.library.read(cx);
                let store = &library.store;
                let mut written = 0;
                let mut errors = Vec::new();
                for p in ws.papers(&ids, cx) {
                    let anns = store.annotations(p.id);
                    match export::export_note(&dir, &p, &store.lib, &anns, &store.settings) {
                        Ok(_) => written += 1,
                        Err(e) => errors.push(format!("{}: {e}", p.title)),
                    }
                }
                ws.report(
                    if errors.is_empty() {
                        Ok(if written == 1 {
                            t!("Exported 1 note").to_string()
                        } else {
                            tf!("Exported {n} notes", n = written)
                        })
                    } else {
                        Err(tf!(
                            "Exported {written}; {failed} failed: {errors}",
                            written = written,
                            failed = errors.len(),
                            errors = errors.join("; ")
                        ))
                    },
                    cx,
                );
            })
            .ok();
        });
        self.tasks.push(task);
    }

    fn export_text(
        &mut self,
        ids: Vec<PaperId>,
        default_name: &str,
        render: fn(&Workspace, &[PaperId], &App) -> String,
        cx: &mut Context<Self>,
    ) {
        if ids.is_empty() {
            return;
        }
        let dir = dirs_home();
        let rx = cx.prompt_for_new_path(&dir, Some(default_name));
        let task = cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            this.update(cx, |ws, cx| {
                let text = render(ws, &ids, cx);
                let result = std::fs::write(&path, text)
                    .map(|_| {
                        if ids.len() == 1 {
                            t!("Exported 1 paper").to_string()
                        } else {
                            tf!("Exported {n} papers", n = ids.len())
                        }
                    })
                    .map_err(|e| tf!("Export failed: {e}", e = e));
                ws.report(result, cx);
            })
            .ok();
        });
        self.tasks.push(task);
    }

    pub fn export_bibtex(&mut self, ids: Vec<PaperId>, _: &mut Window, cx: &mut Context<Self>) {
        self.export_text(
            ids,
            "library.bib",
            |ws, ids, cx| {
                let papers = ws.papers(ids, cx);
                let store = &ws.library.read(cx).store;
                let refs: Vec<&_> = papers.iter().collect();
                export::bibtex(&refs, &store.lib, &store.settings)
            },
            cx,
        );
    }

    pub fn export_ris(&mut self, ids: Vec<PaperId>, _: &mut Window, cx: &mut Context<Self>) {
        self.export_text(
            ids,
            "library.ris",
            |ws, ids, cx| {
                let papers = ws.papers(ids, cx);
                let store = &ws.library.read(cx).store;
                let refs: Vec<&_> = papers.iter().collect();
                export::ris(&refs, &store.lib)
            },
            cx,
        );
    }

    /// Surfaces the outcome of background work as a notification in this window.
    pub fn report(&mut self, result: Result<String, String>, cx: &mut Context<Self>) {
        self.library.update(cx, |_, cx| cx.notify());
        cx.defer(move |cx| {
            crate::with_main_window(cx, move |window, cx| match result {
                Ok(m) => notify(window, cx, m),
                Err(e) => notify_error(window, cx, e),
            })
        });
    }

    pub fn rename_pdfs(&mut self, ids: &[PaperId], window: &mut Window, cx: &mut Context<Self>) {
        let template = self
            .library
            .read(cx)
            .store
            .settings
            .general
            .rename_template
            .clone();
        let mut updated = Vec::new();
        let mut errors = Vec::new();
        for mut p in self.papers(ids, cx) {
            match trellis_core::files::rename(&p, &template) {
                Ok(path) => {
                    p.pdf_path = Some(path);
                    updated.push(p);
                }
                Err(e) => errors.push(format!("{}: {e}", p.title)),
            }
        }
        self.library.update(cx, |l, cx| {
            l.mutate(cx, |s| s.update_many(&updated));
        });
        if errors.is_empty() {
            notify(
                window,
                cx,
                if updated.len() == 1 {
                    t!("Renamed 1 PDF").to_string()
                } else {
                    tf!("Renamed {n} PDFs", n = updated.len())
                },
            );
        } else {
            notify_error(window, cx, errors.join("\n"));
        }
    }

    pub fn organize_pdfs(&mut self, ids: &[PaperId], window: &mut Window, cx: &mut Context<Self>) {
        let library = self.library.read(cx);
        let general = library.store.settings.general.clone();
        if general.organize_dir.is_none() {
            notify_error(
                window,
                cx,
                t!("Choose an organize folder in Settings → General first."),
            );
            return;
        }
        let mut updated = Vec::new();
        let mut errors = Vec::new();
        for mut p in self.papers(ids, cx) {
            let lib = &self.library.read(cx).store.lib;
            match trellis_core::files::organize(&p, lib, &general) {
                Ok(path) => {
                    p.pdf_path = Some(path);
                    updated.push(p);
                }
                Err(e) => errors.push(format!("{}: {e}", p.title)),
            }
        }
        self.library.update(cx, |l, cx| {
            l.mutate(cx, |s| s.update_many(&updated));
        });
        if errors.is_empty() {
            notify(
                window,
                cx,
                if updated.len() == 1 {
                    t!("Organized 1 PDF").to_string()
                } else {
                    tf!("Organized {n} PDFs", n = updated.len())
                },
            );
        } else {
            notify_error(window, cx, errors.join("\n"));
        }
    }

    // Collections and tags

    pub fn new_collection_for(
        &mut self,
        parent: Option<CollectionId>,
        papers: Vec<PaperId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ws = cx.entity();
        prompt_text(
            window,
            cx,
            t!("New Collection"),
            t!("Collection name"),
            "",
            t!("Create"),
            move |name, _, cx| {
                ws.update(cx, |ws, cx| {
                    let created = ws.library.update(cx, |l, cx| {
                        l.mutate(cx, |s| {
                            let id = s.create_collection(&name, parent)?;
                            if !papers.is_empty() {
                                s.add_to_collection(&papers, id)?;
                            }
                            Ok(id)
                        })
                    });
                    if let Some(parent) = parent {
                        ws.collapsed.remove(&parent);
                    }
                    let _ = created;
                });
            },
        );
    }

    pub fn rename_collection(
        &mut self,
        id: CollectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self
            .library
            .read(cx)
            .store
            .lib
            .collection(id)
            .map(|c| c.name.clone())
            .unwrap_or_default();
        let ws = cx.entity();
        prompt_text(
            window,
            cx,
            t!("Rename Collection"),
            t!("Collection name"),
            name,
            t!("Rename"),
            move |name, _, cx| {
                ws.update(cx, |ws, cx| {
                    ws.library.update(cx, |l, cx| {
                        l.mutate(cx, |s| s.rename_collection(id, &name));
                    })
                });
            },
        );
    }

    pub fn set_include_children(
        &mut self,
        id: CollectionId,
        include: bool,
        cx: &mut Context<Self>,
    ) {
        self.library.update(cx, |l, cx| {
            l.mutate(cx, |s| s.set_include_children(id, include));
        });
    }

    pub fn move_collection(
        &mut self,
        id: CollectionId,
        parent: Option<CollectionId>,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.library.update(cx, |l, cx| {
            l.mutate(cx, |s| s.move_collection(id, parent, index));
        });
    }

    pub fn confirm_delete_collection(
        &mut self,
        id: CollectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self
            .library
            .read(cx)
            .store
            .lib
            .collection(id)
            .map(|c| c.name.clone())
            .unwrap_or_default();
        let ws = cx.entity();
        confirm(
            window,
            cx,
            tf!("Delete the collection “{name}”?", name = name),
            t!("Its subcollections are deleted too. The papers stay in your library."),
            t!("Delete"),
            None,
            move |_, _, cx| {
                ws.update(cx, |ws, cx| {
                    if matches!(ws.filter, Filter::Collection(c) if c == id) {
                        ws.filter = Filter::All;
                    }
                    ws.library.update(cx, |l, cx| {
                        l.mutate(cx, |s| s.delete_collection(id));
                    });
                });
            },
        );
    }

    pub fn new_tag_for(
        &mut self,
        papers: Vec<PaperId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ws = cx.entity();
        prompt_text(
            window,
            cx,
            t!("New Tag"),
            t!("Tag name"),
            "",
            t!("Create"),
            move |name, _, cx| {
                ws.update(cx, |ws, cx| {
                    ws.library.update(cx, |l, cx| {
                        l.mutate(cx, |s| {
                            let id = s.ensure_tag(&name)?;
                            if !papers.is_empty() {
                                s.add_tag(&papers, id)?;
                            }
                            Ok(id)
                        });
                    })
                });
            },
        );
    }

    pub fn rename_tag(&mut self, id: TagId, window: &mut Window, cx: &mut Context<Self>) {
        let name = self
            .library
            .read(cx)
            .store
            .lib
            .tag(id)
            .map(|t| t.name.clone())
            .unwrap_or_default();
        let ws = cx.entity();
        prompt_text(
            window,
            cx,
            t!("Rename Tag"),
            t!("Tag name"),
            name,
            t!("Rename"),
            move |name, _, cx| {
                ws.update(cx, |ws, cx| {
                    ws.library.update(cx, |l, cx| {
                        l.mutate(cx, |s| s.rename_tag(id, &name));
                    })
                });
            },
        );
    }

    pub fn set_tag_color(&mut self, id: TagId, color: Option<String>, cx: &mut Context<Self>) {
        self.library.update(cx, |l, cx| {
            l.mutate(cx, |s| s.set_tag_color(id, color));
        });
    }

    pub fn confirm_delete_tag(&mut self, id: TagId, window: &mut Window, cx: &mut Context<Self>) {
        let name = self
            .library
            .read(cx)
            .store
            .lib
            .tag(id)
            .map(|t| t.name.clone())
            .unwrap_or_default();
        let ws = cx.entity();
        confirm(
            window,
            cx,
            tf!("Delete the tag “{name}”?", name = name),
            t!("It is removed from every paper. The papers stay in your library."),
            t!("Delete"),
            None,
            move |_, _, cx| {
                ws.update(cx, |ws, cx| {
                    if matches!(ws.filter, Filter::Tag(t) if t == id) {
                        ws.filter = Filter::All;
                    }
                    ws.library.update(cx, |l, cx| {
                        l.mutate(cx, |s| s.delete_tag(id));
                    });
                });
            },
        );
    }

    fn primary(&self) -> Option<PaperId> {
        self.selection.first().copied()
    }

    // Rendering

    #[allow(clippy::too_many_arguments)]
    fn sidebar_row(
        &self,
        id: impl Into<gpui::ElementId>,
        leading: AnyElement,
        label: SharedString,
        count: usize,
        filter: Filter,
        depth: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = palette(cx);
        let active = self.filter == filter;
        div()
            .id(id)
            .h(px(30.))
            .mx_2()
            .pl(px(8. + 16. * depth as f32))
            .pr_2()
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap_2()
            .cursor_default()
            .when(active, |d| d.bg(p.sidebar_item_active))
            .when(!active, |d| d.hover(|s| s.bg(p.hover)))
            .text_color(if active { p.accent_text } else { p.text })
            .child(leading)
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(label),
            )
            .when(count > 0, |d| {
                d.child(
                    div()
                        .text_size(scaled(11.))
                        .text_color(p.text_tertiary)
                        .child(count.to_string()),
                )
            })
            .on_click(cx.listener(move |ws, _, _, cx| ws.set_filter(filter, cx)))
            .on_drop(cx.listener(move |ws, paths: &ExternalPaths, window, cx| {
                let (colls, tags) = match filter {
                    Filter::Collection(c) => (vec![c], vec![]),
                    Filter::Tag(t) => (vec![], vec![t]),
                    _ => (vec![], vec![]),
                };
                ws.import_paths_into(paths.paths().to_vec(), colls, tags, window, cx);
                cx.stop_propagation();
            }))
    }

    fn render_collection(
        &self,
        id: CollectionId,
        depth: usize,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let p = palette(cx);
        let lib = &self.library.read(cx).store.lib;
        let Some(c) = lib.collection(id).cloned() else {
            return;
        };
        let children: Vec<CollectionId> = lib
            .child_collections(Some(id))
            .iter()
            .map(|c| c.id)
            .collect();
        let count = lib.count(Filter::Collection(id));
        let collapsed = self.collapsed.contains(&id);
        let active = self.filter == Filter::Collection(id);
        let has_children = !children.is_empty();
        let ws = cx.entity();
        let chevron = div()
            .id(("chev", id.as_u128() as u64))
            .w(px(12.))
            .flex()
            .justify_center()
            .when(has_children, |d| {
                d.child(
                    icon(if collapsed {
                        "chevron-right"
                    } else {
                        "chevron-down"
                    })
                    .size(px(11.))
                    .text_color(p.text_tertiary),
                )
                .on_click(cx.listener(move |ws, _, _, cx| {
                    if !ws.collapsed.remove(&id) {
                        ws.collapsed.insert(id);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }))
            });
        let leading = div()
            .flex()
            .items_center()
            .gap_1()
            .child(chevron)
            .child(
                icon(if active { "folder-open" } else { "folder" })
                    .size(px(15.))
                    .text_color(if active {
                        p.accent_text
                    } else {
                        p.text_secondary
                    }),
            )
            .into_any_element();
        let name: SharedString = c.name.clone().into();
        // A slim drop zone above each row places a dragged collection before it.
        let before = div()
            .id(("before", id.as_u128() as u64))
            .h(px(3.))
            .mx_3()
            .rounded_full()
            .drag_over::<DraggedCollection>(move |s, _, _, _| s.bg(p.accent))
            .on_drop(cx.listener(move |ws, dragged: &DraggedCollection, _, cx| {
                if dragged.0 == id {
                    return;
                }
                let lib = &ws.library.read(cx).store.lib;
                let parent = lib.collection(id).and_then(|c| c.parent);
                let index = lib
                    .child_collections(parent)
                    .iter()
                    .filter(|c| c.id != dragged.0)
                    .position(|c| c.id == id)
                    .unwrap_or(0);
                ws.move_collection(dragged.0, parent, index, cx);
            }));
        out.push(before.into_any_element());
        let drag_name = name.clone();
        let row = self
            .sidebar_row(
                ("coll", id.as_u128() as u64),
                leading,
                name,
                count,
                Filter::Collection(id),
                depth,
                cx,
            )
            .on_drag(DraggedCollection(id, drag_name), |d, _, _, cx| {
                cx.new(|_| DragLabel(d.1.clone()))
            })
            .drag_over::<DraggedPapers>(move |s, _, _, _| s.bg(p.drop))
            .drag_over::<DraggedCollection>(move |s, _, _, _| s.bg(p.drop))
            .on_drop(cx.listener(move |ws, papers: &DraggedPapers, _, cx| {
                ws.set_collection(&papers.0, id, true, cx);
            }))
            .on_drop(cx.listener(move |ws, dragged: &DraggedCollection, _, cx| {
                if dragged.0 != id {
                    ws.move_collection(dragged.0, Some(id), usize::MAX, cx);
                }
            }))
            .context_menu(move |menu, _, cx| {
                crate::menus::collection_menu(menu, ws.clone(), id, cx)
            });
        out.push(row.into_any_element());
        if !collapsed {
            for child in children {
                self.render_collection(child, depth + 1, out, cx);
            }
        }
    }

    fn section_header(
        &self,
        title: &'static str,
        add: Option<gpui::ClickEvent>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let _ = add;
        div()
            .px_4()
            .pt_4()
            .pb_1()
            .flex()
            .items_center()
            .justify_between()
            .child(section_label(title, cx))
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let lib = self.library.read(cx).store.lib.clone();
        let smart = [
            ("all", "library", t!("All Papers"), Filter::All),
            ("unfiled", "inbox", t!("Unfiled"), Filter::Unfiled),
            (
                "nodoi",
                "file-search",
                t!("Missing DOI"),
                Filter::MissingDoi,
            ),
            ("nopdf", "paperclip", t!("Missing PDF"), Filter::MissingPdf),
        ];
        let mut library_rows = Vec::new();
        for (id, ic, label, filter) in smart {
            let active = self.filter == filter;
            let leading = icon(ic)
                .size(px(15.))
                .text_color(if active {
                    p.accent_text
                } else {
                    p.text_secondary
                })
                .into_any_element();
            library_rows.push(
                self.sidebar_row(id, leading, label.into(), lib.count(filter), filter, 0, cx)
                    .drag_over::<DraggedPapers>(|s, _, _, _| s)
                    .into_any_element(),
            );
        }

        let mut collection_rows = Vec::new();
        let roots: Vec<CollectionId> = lib.child_collections(None).iter().map(|c| c.id).collect();
        for id in roots {
            self.render_collection(id, 0, &mut collection_rows, cx);
        }

        let mut tag_rows = Vec::new();
        for (index, tag) in lib.tags.iter().enumerate() {
            let tid = tag.id;
            let color = tag
                .color
                .as_deref()
                .and_then(parse_hex)
                .unwrap_or(p.text_tertiary);
            let leading = div()
                .w(px(15.))
                .flex()
                .justify_center()
                .child(div().size(px(8.)).rounded_full().bg(color))
                .into_any_element();
            let ws = cx.entity();
            let name: SharedString = tag.name.clone().into();
            let row = self
                .sidebar_row(
                    ("tag", tid.as_u128() as u64),
                    leading,
                    name.clone(),
                    lib.count(Filter::Tag(tid)),
                    Filter::Tag(tid),
                    0,
                    cx,
                )
                .on_drag(DraggedTag(tid, name), |d, _, _, cx| {
                    cx.new(|_| DragLabel(d.1.clone()))
                })
                .drag_over::<DraggedPapers>(move |s, _, _, _| s.bg(p.drop))
                .drag_over::<DraggedTag>(move |s, _, _, _| s.border_t_2().border_color(p.accent))
                .on_drop(cx.listener(move |ws, papers: &DraggedPapers, _, cx| {
                    ws.set_tag(&papers.0, tid, true, cx)
                }))
                .on_drop(cx.listener(move |ws, dragged: &DraggedTag, _, cx| {
                    if dragged.0 != tid {
                        let target = index.min(ws.library.read(cx).store.lib.tags.len());
                        ws.library.update(cx, |l, cx| {
                            l.mutate(cx, |s| s.move_tag(dragged.0, target));
                        });
                    }
                }))
                .context_menu(move |menu, _, cx| crate::menus::tag_menu(menu, ws.clone(), tid, cx));
            tag_rows.push(row.into_any_element());
        }

        let add_button =
            |id: &'static str,
             cx: &mut Context<Self>,
             f: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
                Button::new(id)
                    .ghost()
                    .xsmall()
                    .icon(icon("plus"))
                    .on_click(cx.listener(move |ws, _, window, cx| f(ws, window, cx)))
            };

        div().size_full().p_2().child(
            div()
                .size_full()
                .rounded(px(12.))
                .bg(p.sidebar)
                .border_1()
                .border_color(p.separator.opacity(0.5))
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .h(px(40.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_end()
                        .px_2()
                        .window_control_area(WindowControlArea::Drag)
                        .child(
                            Button::new("toggle-sidebar")
                                .ghost()
                                .small()
                                .icon(icon("panel-left"))
                                .on_click(
                                    cx.listener(|ws, _, window, cx| ws.toggle_sidebar(window, cx)),
                                ),
                        ),
                )
                .child(
                    div().px_3().pb_1().child(
                        Input::new(&self.search)
                            .small()
                            .prefix(icon("search").small().text_color(p.text_tertiary))
                            .cleanable(true),
                    ),
                )
                .child(
                    div()
                        .id("sidebar-scroll")
                        .flex_1()
                        .overflow_y_scroll()
                        .pb_2()
                        .child(self.section_header(t!("Library"), None, cx))
                        .children(library_rows)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .pr_3()
                                .child(self.section_header(t!("Collections"), None, cx))
                                .child(div().pt_3().child(add_button(
                                    "add-collection",
                                    cx,
                                    |ws, window, cx| {
                                        ws.new_collection_for(None, Vec::new(), window, cx)
                                    },
                                ))),
                        )
                        .children(collection_rows)
                        .child(
                            // Dropping a collection here moves it to the top level.
                            div()
                                .id("collections-end")
                                .h(px(6.))
                                .mx_3()
                                .rounded_full()
                                .drag_over::<DraggedCollection>(move |s, _, _, _| s.bg(p.accent))
                                .on_drop(cx.listener(|ws, dragged: &DraggedCollection, _, cx| {
                                    ws.move_collection(dragged.0, None, usize::MAX, cx)
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .pr_3()
                                .child(self.section_header(t!("Tags"), None, cx))
                                .child(div().pt_3().child(add_button(
                                    "add-tag",
                                    cx,
                                    |ws, window, cx| ws.new_tag_for(Vec::new(), window, cx),
                                ))),
                        )
                        .children(tag_rows),
                )
                .when_some(self.progress.as_ref(), |d, prog| {
                    let fraction = if prog.total == 0 {
                        0.
                    } else {
                        prog.done as f32 / prog.total as f32
                    };
                    d.child(
                        div()
                            .flex_none()
                            .px_4()
                            .py_3()
                            .border_t_1()
                            .border_color(p.separator)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(scaled(11.))
                                    .text_color(p.text_secondary)
                                    .child(format!("{} {}/{}", prog.label, prog.done, prog.total)),
                            )
                            .child(
                                div()
                                    .h(px(4.))
                                    .w_full()
                                    .rounded_full()
                                    .bg(p.separator)
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded_full()
                                            .bg(p.accent)
                                            .w(gpui::relative(fraction.clamp(0.02, 1.0))),
                                    ),
                            ),
                    )
                }),
        )
    }

    pub(crate) fn view_title(&self, cx: &App) -> String {
        let lib = &self.library.read(cx).store.lib;
        match self.filter {
            Filter::All => t!("All Papers").into(),
            Filter::Unfiled => t!("Unfiled").into(),
            Filter::MissingDoi => t!("Missing DOI").into(),
            Filter::MissingPdf => t!("Missing PDF").into(),
            Filter::Collection(c) => lib
                .collection(c)
                .map(|c| c.name.clone())
                .unwrap_or_default(),
            Filter::Tag(t) => lib.tag(t).map(|t| t.name.clone()).unwrap_or_default(),
        }
    }

    fn render_center(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let count = self.table.read(cx).delegate().rows.len();
        let shown: Vec<Col> = self.table.read(cx).delegate().columns.clone();
        let ws = cx.entity();
        div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .bg(p.content)
            .child(
                div()
                    .h(px(52.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .window_control_area(WindowControlArea::Drag)
                    .when(!self.sidebar_visible, |d| {
                        d.child(
                            Button::new("show-sidebar")
                                .ghost()
                                .small()
                                .icon(icon("panel-left"))
                                .on_click(
                                    cx.listener(|ws, _, window, cx| ws.toggle_sidebar(window, cx)),
                                ),
                        )
                    })
                    .child(
                        div()
                            .text_size(scaled(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(self.view_title(cx)),
                    )
                    .child(
                        div()
                            .text_size(scaled(11.))
                            .text_color(p.text_tertiary)
                            .child(format!("{count}")),
                    ),
            )
            .child(
                div()
                    .id("paper-table")
                    .on_prepaint({
                        let table = self.table.clone();
                        move |bounds, _, cx| {
                            // Columns are fitted to the table's width (see `PaperTable::width`).
                            let width = f32::from(bounds.size.width);
                            let known = table.read(cx).delegate().available;
                            if known.is_none_or(|w| (w - width).abs() >= 1.) {
                                table.update(cx, |t, cx| {
                                    t.delegate_mut().available = Some(width);
                                    t.refresh(cx);
                                    cx.notify();
                                });
                            }
                        }
                    })
                    .key_context("PaperTable")
                    .flex_1()
                    .min_h_0()
                    .context_menu(move |menu, _, cx| {
                        // Right-clicking the header or empty space offers columns.
                        let mut menu = menu.item(PopupMenuItem::label(t!("Columns")));
                        for col in Col::ALL.into_iter().filter(|c| *c != Col::Title) {
                            let ws = ws.clone();
                            menu = menu.item(
                                PopupMenuItem::new(col.name())
                                    .checked(shown.contains(&col))
                                    .on_click(move |_, _, cx| {
                                        ws.update(cx, |ws, cx| ws.toggle_column(col, cx))
                                    }),
                            );
                        }
                        let _ = cx;
                        menu
                    })
                    .child(
                        DataTable::new(&self.table)
                            .with_size(Size::Small)
                            .bordered(false)
                            .stripe(false),
                    ),
            )
            // PDFs being read float over the foot of the table, so they come
            // and go without moving the list.
            .when(!self.pdf_reads.is_empty(), |d| {
                d.child(
                    div()
                        .id("pdf-reads")
                        .absolute()
                        .left_3()
                        .right_3()
                        .bottom_3()
                        .max_h(px(144.))
                        .overflow_y_scroll()
                        .py_1()
                        .rounded_lg()
                        .bg(p.capsule)
                        .border_1()
                        .border_color(p.separator.opacity(0.6))
                        .shadow_lg()
                        .children(self.pdf_reads.iter().cloned()),
                )
            })
    }

    fn render_toolbar(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let ws = cx.entity();
        let ws2 = cx.entity();
        div()
            .absolute()
            .top(px(9.))
            .right(px(12.))
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded_full()
            .bg(p.capsule)
            .border_1()
            .border_color(p.separator.opacity(0.6))
            .shadow_sm()
            .child(
                Button::new("add-reference")
                    .ghost()
                    .small()
                    .rounded(px(999.))
                    .icon(icon("plus"))
                    .tooltip(t!("Add Reference"))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                        crate::dialogs::add_reference_menu(menu, ws.clone(), window, cx)
                    }),
            )
            .child(
                Button::new("share")
                    .ghost()
                    .small()
                    .rounded(px(999.))
                    .icon(icon("share"))
                    .tooltip(t!("Export"))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                        crate::dialogs::share_menu(menu, ws2.clone(), window, cx)
                    }),
            )
            .child(
                Button::new("toggle-inspector")
                    .ghost()
                    .small()
                    .rounded(px(999.))
                    .icon(icon("panel-right"))
                    .tooltip(t!("Toggle Inspector"))
                    .on_click(cx.listener(|ws, _, window, cx| ws.toggle_inspector(window, cx))),
            )
    }

    pub fn toggle_sidebar(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_visible = !self.sidebar_visible;
        self.save_interface(cx);
        cx.notify();
    }

    pub fn toggle_inspector(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.inspector_visible = !self.inspector_visible;
        self.save_interface(cx);
        cx.notify();
    }
}

fn dirs_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Opens `path` with the reader the user chose: an app bundle on macOS, a
/// program elsewhere.
fn open_with(app: &std::path::Path, path: &std::path::Path) -> std::io::Result<()> {
    let mut cmd = if cfg!(target_os = "macos") {
        let mut cmd = std::process::Command::new("open");
        cmd.arg("-a").arg(app);
        cmd
    } else {
        std::process::Command::new(app)
    };
    cmd.arg(path).spawn().map(|_| ())
}

/// Moves a file to the Recycle Bin or the desktop's trash.
#[cfg(not(target_os = "macos"))]
fn trash(path: &std::path::Path) -> std::io::Result<()> {
    trash::delete(path).map_err(std::io::Error::other)
}

/// Moves a file to the Trash through Finder, so it can be put back.
#[cfg(target_os = "macos")]
fn trash(path: &std::path::Path) -> std::io::Result<()> {
    let script = format!(
        "tell application \"Finder\" to delete POSIX file \"{}\"",
        path.display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    );
    let status = std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .stdout(std::process::Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(t!(
            "Finder refused to move it to the Trash"
        )))
    }
}

pub fn parse_hex(hex: &str) -> Option<gpui::Hsla> {
    let h = hex.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).ok()?;
    (h.len() == 6).then(|| gpui::rgb(v).into())
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if self.language != crate::i18n::revision() {
            self.language = crate::i18n::revision();
            self.search.update(cx, |s, cx| {
                s.set_placeholder(t!("Search Papers"), window, cx)
            });
        }
        self.pdf_style.update(&p);
        let strip = self.render_tab_strip(cx).into_any_element();
        let body = match self.active_reader_tab() {
            Some(tab) => self.render_reader(tab, cx).into_any_element(),
            None => self.render_library(window, cx).into_any_element(),
        };
        let sel = self.selection.clone();
        let one = self.primary();
        div()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(p.window)
            .text_color(p.text)
            .text_size(scaled(13.))
            .on_action(
                cx.listener(|ws, _: &CloseTab, window, cx| ws.close_active_reader(window, cx)),
            )
            .on_action(cx.listener(|ws, _: &NextTab, window, cx| ws.cycle_reader(true, window, cx)))
            .on_action(
                cx.listener(|ws, _: &PrevTab, window, cx| ws.cycle_reader(false, window, cx)),
            )
            .on_action(
                cx.listener(|ws, _: &ShowLibrary, window, cx| ws.activate_reader(None, window, cx)),
            )
            .on_action(
                cx.listener(|ws, _: &ImportFiles, window, cx| ws.import_files_prompt(window, cx)),
            )
            .on_action(cx.listener(|ws, _: &AddByDoi, window, cx| {
                crate::dialogs::add_by_doi(ws, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &ManualAdd, window, cx| {
                crate::dialogs::manual_add(ws, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &NewCollection, window, cx| {
                ws.new_collection_for(None, Vec::new(), window, cx)
            }))
            .on_action(
                cx.listener(|ws, _: &NewTag, window, cx| ws.new_tag_for(Vec::new(), window, cx)),
            )
            .on_action(cx.listener({
                let sel = sel.clone();
                move |ws, _: &ExportNotes, window, cx| {
                    let ids = if sel.is_empty() {
                        ws.papers_in(ws.filter, cx)
                    } else {
                        sel.clone()
                    };
                    ws.export_notes(ids, window, cx)
                }
            }))
            .on_action(cx.listener({
                let sel = sel.clone();
                move |ws, _: &ExportBibtex, window, cx| {
                    let ids = if sel.is_empty() {
                        ws.papers_in(ws.filter, cx)
                    } else {
                        sel.clone()
                    };
                    ws.export_bibtex(ids, window, cx)
                }
            }))
            .on_action(cx.listener({
                let sel = sel.clone();
                move |ws, _: &ExportRis, window, cx| {
                    let ids = if sel.is_empty() {
                        ws.papers_in(ws.filter, cx)
                    } else {
                        sel.clone()
                    };
                    ws.export_ris(ids, window, cx)
                }
            }))
            .on_action(cx.listener(|ws, _: &CopyMarkdown, window, cx| {
                let ids = ws.selection.clone();
                ws.copy_markdown(&ids, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &CopyBibtex, window, cx| {
                let ids = ws.selection.clone();
                ws.copy_bibtex(&ids, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &CopyRis, window, cx| {
                let ids = ws.selection.clone();
                ws.copy_ris(&ids, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &CopyCitekey, window, cx| {
                let ids = ws.selection.clone();
                ws.copy_citekeys(&ids, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &OpenPdf, window, cx| {
                let ids = ws.selection.clone();
                ws.open_pdfs(&ids, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &QuickLook, window, cx| {
                let ids = ws.selection.clone();
                ws.quick_look(&ids, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &RevealPdf, window, cx| {
                let ids = ws.selection.clone();
                ws.reveal_pdfs(&ids, window, cx)
            }))
            .on_action(cx.listener(move |ws, _: &ReplacePdf, window, cx| {
                if let Some(id) = one {
                    ws.replace_pdf(id, window, cx)
                }
            }))
            .on_action(cx.listener(|ws, _: &RefreshMetadata, window, cx| {
                let ids = ws.selection.clone();
                ws.refresh_metadata(ids, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &RenamePdf, window, cx| {
                let ids = ws.selection.clone();
                ws.rename_pdfs(&ids, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &OrganizePdf, window, cx| {
                let ids = ws.selection.clone();
                ws.organize_pdfs(&ids, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &DeletePapers, window, cx| {
                let ids = ws.selection.clone();
                ws.confirm_delete(ids, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &SelectAllPapers, _, cx| {
                let ids: Vec<PaperId> = ws
                    .table
                    .read(cx)
                    .delegate()
                    .rows
                    .iter()
                    .map(|r| r.id)
                    .collect();
                ws.table.update(cx, |t, cx| {
                    t.delegate_mut().selected = ids.clone();
                    cx.notify();
                });
                ws.selection_changed(ids, cx);
            }))
            .on_action(cx.listener(|ws, _: &FocusSearch, window, cx| {
                // In a PDF tab, ⌘F searches the PDF.
                if let Some(view) = ws.active_reader_tab().map(|t| t.view.clone()) {
                    view.update(cx, |v, cx| v.toggle_search(cx));
                    return;
                }
                if !ws.sidebar_visible {
                    ws.sidebar_visible = true;
                }
                ws.search.update(cx, |s, cx| s.focus(window, cx));
            }))
            .on_action(
                cx.listener(|ws, _: &ToggleSidebar, window, cx| ws.toggle_sidebar(window, cx)),
            )
            .on_action(
                cx.listener(|ws, _: &ToggleInspector, window, cx| ws.toggle_inspector(window, cx)),
            )
            .on_drop(cx.listener(|ws, paths: &ExternalPaths, window, cx| {
                ws.import_paths(paths.paths().to_vec(), window, cx);
            }))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(p.drop.opacity(0.3)))
            .child(strip)
            .child(div().flex_1().min_h_0().relative().child(body))
    }
}

impl Workspace {
    /// Sidebar, paper table and inspector, with the toolbar floating over them.
    fn render_library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = self.render_sidebar(cx).into_any_element();
        let center = self.render_center(window, cx).into_any_element();
        let toolbar = self.render_toolbar(window, cx).into_any_element();
        div()
            .size_full()
            .relative()
            .child(
                h_resizable("main")
                    .with_state(&self.layout)
                    .child(
                        resizable_panel()
                            .size(self.sidebar_width)
                            .size_range(px(SIDEBAR_RANGE.0)..px(SIDEBAR_RANGE.1))
                            .visible(self.sidebar_visible)
                            .child(sidebar),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(360.)..Pixels::MAX)
                            .child(center),
                    )
                    .child(
                        resizable_panel()
                            .size(self.inspector_width)
                            .size_range(px(INSPECTOR_RANGE.0)..px(INSPECTOR_RANGE.1))
                            .visible(self.inspector_visible)
                            .child(self.inspector.clone()),
                    ),
            )
            .child(toolbar)
    }
}
