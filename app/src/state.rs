//! The state of the whole app: the library store and everything the windows
//! show of it. Every handler gets `&mut Trellis`; views read `&Trellis`.

use std::collections::HashSet;
use std::rc::Rc;

use rune::{AppHandle, TextEdit, Tx};
use rune_kit::shell::PaneState;
use rune_kit::{SortDir, TableState};
use trellis_core::db;
use trellis_core::library::{Filter, Sort, SortKey};
use trellis_core::model::{CollectionId, Paper, PaperId, TagId};
use trellis_core::settings::Interface;
use trellis_core::store::Store;
use trellis_core::undo::{Snapshot, Step};

use crate::inspector::InspectorState;
use crate::reader::ReaderTab;
use crate::settings_window::SettingsState;
use crate::table::{Col, Row};

pub const SIDEBAR_WIDTH: f32 = 260.;
pub const SIDEBAR_RANGE: (f32, f32) = (200., 380.);
pub const INSPECTOR_WIDTH: f32 = 320.;
pub const INSPECTOR_RANGE: (f32, f32) = (260., 520.);

/// How often the database is checked for changes made by the `trellis` CLI
/// (AI agents and scripts), in seconds.
const RELOAD_EVERY: f64 = 1.5;
/// How many changes ⌘Z can take back.
const UNDO_LIMIT: usize = 100;

pub struct Progress {
    pub label: String,
    pub done: usize,
    pub total: usize,
}

/// A message that shows for a few seconds in the window's corner.
pub struct Notice {
    pub id: u64,
    pub text: String,
    pub error: bool,
    /// When it goes, in poll seconds.
    pub until: f64,
}

pub type OnText = Rc<dyn Fn(&mut Trellis, String, &mut Tx)>;
pub type OnConfirm = Rc<dyn Fn(&mut Trellis, bool, &mut Tx)>;

/// The one dialog the main window can show at a time. There is only ever one,
/// so its size doesn't matter.
#[allow(clippy::large_enum_variant)]
pub enum Modal {
    /// A one-field prompt; `on_ok` gets the trimmed text, never empty.
    Prompt {
        title: String,
        field: TextEdit,
        placeholder: String,
        ok: String,
        on_ok: OnText,
    },
    /// A question with an optional checkbox; `on_ok` gets the checkbox.
    Confirm {
        title: String,
        body: String,
        ok: String,
        check: Option<(String, bool)>,
        on_ok: OnConfirm,
    },
    /// A form of several fields (Manual Add, Add via DOI and the like).
    Form(Box<crate::dialogs::Form>),
    /// An import found a paper already in the library: skip or replace it,
    /// and maybe for the rest of the import too.
    Duplicate {
        title: String,
        all: bool,
    },
    /// A highlight in a PDF, open to change its colour or note.
    Highlight(Box<crate::reader::HighlightEdit>),
    /// PDFs that could not be copied into Trellis's folder.
    NotCopied(Vec<trellis_core::files::NotStored>),
    About,
}

pub struct Trellis {
    pub store: Store,
    /// The database's `data_version` when last loaded.
    seen_version: i64,
    next_reload_check: f64,
    /// The poll clock, in seconds.
    pub now: f64,
    pub handle: Option<AppHandle<Trellis>>,

    pub filter: Filter,
    pub search: TextEdit,
    pub sort: Sort,
    pub columns: Vec<Col>,
    pub rows: Vec<Row>,
    pub table: TableState,
    /// The selected papers in table order; the first is the inspector's.
    pub selection: Vec<PaperId>,
    pub collapsed: HashSet<CollectionId>,
    /// Changes ⌘Z takes back, the latest last, and those ⇧⌘Z makes again.
    pub undo: Vec<trellis_core::undo::Step>,
    pub redo: Vec<trellis_core::undo::Step>,
    /// Where what is being dragged in the sidebar would land.
    pub drop_target: Option<crate::sidebar::DropAt>,
    pub sidebar: PaneState,
    pub inspector_pane: PaneState,
    pub inspector: InspectorState,

    pub notices: Vec<Notice>,
    next_notice: u64,
    pub modal: Option<Modal>,
    pub progress: Option<Progress>,

    pub tabs: Vec<ReaderTab>,
    /// The paper whose tab is shown; `None` shows the library.
    pub active_tab: Option<PaperId>,

    pub settings: SettingsState,
    /// Papers whose annotations are being read from their PDF.
    pub annotations_reading: HashSet<PaperId>,
    pub sync: crate::sync::SyncState,
    pub copies: crate::pdf_copies::PdfCopies,
    pub assistant: crate::assistant::AssistantState,
    pub journals: crate::journal_impact::JournalLookups,
    pub import: Option<crate::jobs::ImportJob>,
    pub refresh: Option<crate::jobs::RefreshJob>,
    pub pdf_reads: Vec<crate::jobs::PdfRead>,
    pub next_pdf_read: u64,
    /// trellis:// links given on the command line, handled on the first frame.
    pub pending_urls: Vec<String>,
}

impl Trellis {
    pub fn new(store: Store) -> Self {
        let seen_version = store.db().data_version().unwrap_or(0);
        let interface = store.settings.interface.clone();
        let columns: Vec<Col> = Col::ALL
            .into_iter()
            .filter(|c| *c == Col::Title || !interface.hidden_columns.iter().any(|h| h == c.key()))
            .collect();
        let sort = Sort {
            key: Col::from_key(&interface.sort_column)
                .map(Col::sort_key)
                .unwrap_or(SortKey::Title),
            ascending: interface.sort_ascending,
        };
        let mut table = TableState::new().key("papers").multi_select(true);
        let sort_col = Col::ALL
            .into_iter()
            .find(|c| c.sort_key() == sort.key)
            .unwrap_or(Col::Title);
        table.set_sort(
            sort_col.key(),
            if sort.ascending {
                SortDir::Ascending
            } else {
                SortDir::Descending
            },
        );
        for (k, w) in &interface.column_widths {
            if Col::from_key(k).is_some_and(|c| c != Col::Title) {
                table.set_column_width(k.clone(), *w);
            }
        }
        let mut sidebar = PaneState::new(SIDEBAR_WIDTH)
            .range(SIDEBAR_RANGE.0, SIDEBAR_RANGE.1)
            .auto_collapse(false);
        if let Some(w) = interface.sidebar_width {
            sidebar = sidebar.with_width(w);
        }
        if !interface.sidebar_visible {
            sidebar = sidebar.collapsed();
        }
        let mut inspector_pane = PaneState::new(INSPECTOR_WIDTH)
            .range(INSPECTOR_RANGE.0, INSPECTOR_RANGE.1)
            .auto_collapse(false);
        if let Some(w) = interface.inspector_width {
            inspector_pane = inspector_pane.with_width(w);
        }
        if !interface.inspector_visible {
            inspector_pane = inspector_pane.collapsed();
        }
        // What was selected last time, unless it was deleted since.
        let filter = Filter::from_key(&interface.selected)
            .filter(|f| match f {
                Filter::Collection(id) => store.lib.collection(*id).is_some(),
                Filter::Tag(id) => store.lib.tags.iter().any(|t| t.id == *id),
                _ => true,
            })
            .unwrap_or(Filter::All);
        let inspector_tab = interface.inspector_tab.min(1);
        let collapsed = interface
            .collapsed
            .iter()
            .copied()
            .filter(|id| store.lib.collection(*id).is_some())
            .collect();
        let settings = SettingsState::new(&store.settings);
        let assistant = crate::assistant::AssistantState::new(&store);
        let mut s = Self {
            store,
            seen_version,
            next_reload_check: 0.0,
            now: 0.0,
            handle: None,
            filter,
            search: TextEdit::new(""),
            sort,
            columns,
            rows: Vec::new(),
            table,
            selection: Vec::new(),
            collapsed,
            undo: Vec::new(),
            redo: Vec::new(),
            drop_target: None,
            sidebar,
            inspector_pane,
            inspector: InspectorState::default(),
            notices: Vec::new(),
            next_notice: 0,
            modal: None,
            progress: None,
            tabs: Vec::new(),
            active_tab: None,
            settings,
            annotations_reading: HashSet::new(),
            sync: Default::default(),
            copies: Default::default(),
            assistant,
            journals: Default::default(),
            import: None,
            refresh: None,
            pdf_reads: Vec::new(),
            next_pdf_read: 0,
            pending_urls: Vec::new(),
        };
        s.inspector.tab = inspector_tab;
        s.reopen_tabs();
        s.journals_soon();
        s.rebuild();
        s
    }

    /// Recomputes the table's rows from the library, the filter and the search.
    pub fn rebuild(&mut self) {
        let lib = &self.store.lib;
        let ids = lib.view(self.filter, &self.search.text, self.sort);
        self.rows = ids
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
        // Papers that left the view leave the selection too.
        let gone: Vec<String> = self
            .table
            .selected()
            .filter(|k| PaperId::parse_str(k).map_or(true, |id| !visible.contains(&id)))
            .map(str::to_string)
            .collect();
        if !gone.is_empty() {
            let keep: Vec<String> = self
                .table
                .selected()
                .filter(|k| !gone.iter().any(|g| g == k))
                .map(str::to_string)
                .collect();
            self.table.clear_selection();
            for k in keep {
                self.table.select(k);
            }
        }
        self.sync_selection();
    }

    /// Reads the table's selection into `selection`, in table order with the
    /// cursor's row first. True when it changed.
    pub fn sync_selection(&mut self) -> bool {
        let cursor = self.table.cursor().and_then(|k| PaperId::parse_str(k).ok());
        let mut ids: Vec<PaperId> = self
            .rows
            .iter()
            .filter(|r| self.table.is_selected(&r.key))
            .map(|r| r.id)
            .collect();
        if let Some(c) = cursor
            && let Some(i) = ids.iter().position(|id| *id == c)
        {
            ids.swap(0, i);
        }
        if ids == self.selection {
            return false;
        }
        self.selection = ids;
        if let [id] = self.selection.as_slice() {
            let id = *id;
            self.refresh_annotations_if_stale(id);
        }
        true
    }

    /// Selects one paper, showing every paper if it is filtered out.
    pub fn select_paper(&mut self, id: PaperId, tx: &mut Tx) {
        if !self
            .store
            .lib
            .view(self.filter, &self.search.text, Sort::default())
            .contains(&id)
        {
            self.set_filter(Filter::All);
            self.search = TextEdit::new("");
        }
        self.rebuild();
        self.table.clear_selection();
        let key = id.to_string();
        self.table.select(key.clone());
        self.table.reveal(key, tx);
        self.sync_selection();
    }

    pub fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
        self.store.settings.interface.selected = filter.key();
        self.save_settings();
        self.rebuild();
    }

    pub fn papers_in(&self, filter: Filter) -> Vec<PaperId> {
        self.store.lib.view(filter, "", Sort::default())
    }

    /// The selection, or every paper in view when nothing is selected.
    pub fn selection_or_view(&self) -> Vec<PaperId> {
        if self.selection.is_empty() {
            self.papers_in(self.filter)
        } else {
            self.selection.clone()
        }
    }

    /// The collection and tag new papers should land in: the sidebar selection.
    pub fn inherited(&self) -> (Vec<CollectionId>, Vec<TagId>) {
        match self.filter {
            Filter::Collection(c) => (vec![c], vec![]),
            Filter::Tag(t) => (vec![], vec![t]),
            _ => (vec![], vec![]),
        }
    }

    pub fn papers(&self, ids: &[PaperId]) -> Vec<Paper> {
        ids.iter()
            .filter_map(|id| self.store.lib.paper(*id).cloned())
            .collect()
    }

    pub fn primary(&self) -> Option<PaperId> {
        self.selection.first().copied()
    }

    /// Runs a change against the store, refreshing the views on success and
    /// reporting the error otherwise.
    pub fn mutate<R>(&mut self, f: impl FnOnce(&mut Store) -> db::Result<R>) -> Option<R> {
        let out = match f(&mut self.store) {
            Ok(r) => Some(r),
            Err(e) => {
                tracing::warn!("library change failed: {e}");
                self.error(e.to_string());
                None
            }
        };
        self.seen_version = self.store.db().data_version().unwrap_or(self.seen_version);
        self.rebuild();
        self.sync_soon();
        self.journals_soon();
        self.copy_pdfs();
        out
    }

    /// [`Self::mutate`] for what the user does: ⌘Z takes it back.
    pub fn change<R>(&mut self, f: impl FnOnce(&mut Store) -> db::Result<R>) -> Option<R> {
        let before = Snapshot::take(&self.store).ok();
        let out = self.mutate(f);
        if out.is_some()
            && let Some(before) = before
            && let Ok(after) = Snapshot::take(&self.store)
            && let Some(step) = Step::between(&before, &after)
        {
            self.undo.push(step);
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        out
    }

    /// ⌘Z: takes back the last change.
    pub fn undo(&mut self) {
        let Some(step) = self.undo.pop() else { return };
        if self.mutate(|s| s.undo(&step)).is_some() {
            self.redo.push(step);
            self.after_undo();
        }
    }

    /// ⇧⌘Z: makes again the change last taken back.
    pub fn redo(&mut self) {
        let Some(step) = self.redo.pop() else { return };
        if self.mutate(|s| s.redo(&step)).is_some() {
            self.undo.push(step);
            self.after_undo();
        }
    }

    /// Open PDFs show their highlights as they are now; a paper gone closes.
    fn after_undo(&mut self) {
        self.sync_readers();
        self.close_stale_readers();
        self.selection
            .retain(|id| self.store.lib.paper(*id).is_some());
    }

    pub fn save_settings(&mut self) {
        if let Err(e) = self.store.save_settings() {
            self.error(tf!("Could not save settings: {e}", e = e));
        }
    }

    /// Reloads the library if something else wrote to the database.
    fn reload_if_changed(&mut self) -> bool {
        let Ok(version) = self.store.db().data_version() else {
            return false;
        };
        if version == self.seen_version {
            return false;
        }
        self.seen_version = version;
        self.mutate(|s| s.reload());
        // An agent may have highlighted something, or another computer.
        self.sync_readers();
        true
    }

    // Notices

    pub fn notify(&mut self, text: impl Into<String>) {
        self.push_notice(text.into(), false);
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.push_notice(text.into(), true);
    }

    fn push_notice(&mut self, text: String, error: bool) {
        self.next_notice += 1;
        let until = self.now + if error { 6.0 } else { 3.0 };
        self.notices.push(Notice {
            id: self.next_notice,
            text,
            error,
            until,
        });
        if self.notices.len() > 4 {
            self.notices.remove(0);
        }
    }

    /// Surfaces the outcome of background work.
    pub fn report(&mut self, result: Result<String, String>) {
        match result {
            Ok(m) => self.notify(m),
            Err(e) => self.error(e),
        }
    }

    // Dialogs

    pub fn prompt(
        &mut self,
        title: &str,
        placeholder: &str,
        initial: &str,
        ok: &str,
        on_ok: impl Fn(&mut Trellis, String, &mut Tx) + 'static,
    ) {
        let mut field = TextEdit::new(initial);
        field.anchor = 0;
        field.focused = true;
        self.modal = Some(Modal::Prompt {
            title: title.to_string(),
            field,
            placeholder: placeholder.to_string(),
            ok: ok.to_string(),
            on_ok: Rc::new(on_ok),
        });
    }

    pub fn confirm(
        &mut self,
        title: String,
        body: &str,
        ok: &str,
        check: Option<(String, bool)>,
        on_ok: impl Fn(&mut Trellis, bool, &mut Tx) + 'static,
    ) {
        self.modal = Some(Modal::Confirm {
            title,
            body: body.to_string(),
            ok: ok.to_string(),
            check,
            on_ok: Rc::new(on_ok),
        });
    }

    // Panels and columns

    pub fn toggle_sidebar(&mut self) {
        self.sidebar.toggle();
    }

    pub fn toggle_inspector(&mut self) {
        self.inspector_pane.toggle();
    }

    pub fn toggle_column(&mut self, col: Col) {
        if let Some(pos) = self.columns.iter().position(|c| *c == col) {
            if col != Col::Title {
                self.columns.remove(pos);
            }
        } else {
            let order = |c: &Col| Col::ALL.iter().position(|x| x == c).unwrap_or(0);
            self.columns.push(col);
            self.columns.sort_by_key(order);
        }
    }

    pub fn sort_by(&mut self, col: Col, ascending: bool) {
        self.sort = Sort {
            key: col.sort_key(),
            ascending,
        };
        let i = &mut self.store.settings.interface;
        i.sort_column = col.key().to_string();
        i.sort_ascending = ascending;
        self.save_settings();
        self.rebuild();
    }

    /// The settings with the window's layout as it is now.
    fn layout(&self) -> Interface {
        let mut i = self.store.settings.interface.clone();
        i.sidebar_visible = self.sidebar.is_open();
        i.inspector_visible = self.inspector_pane.is_open();
        i.assistant_visible = self.assistant.pane.is_open();
        i.sidebar_width = Some(self.sidebar.width());
        i.inspector_width = Some(self.inspector_pane.width());
        i.assistant_width = Some(self.assistant.pane.width());
        i.inspector_tab = self.inspector.tab;
        i.hidden_columns = Col::ALL
            .into_iter()
            .filter(|c| !self.columns.contains(c))
            .map(|c| c.key().to_string())
            .collect();
        i.column_widths = Col::ALL
            .into_iter()
            .filter(|c| *c != Col::Title)
            .filter_map(|c| Some((c.key().to_string(), self.table.column_width(c.key())?)))
            .collect();
        i.collapsed = self.collapsed.iter().copied().collect();
        i.collapsed.sort_unstable();
        i.open_tabs = self.tabs.iter().map(|t| t.id).collect();
        i.active_tab = self.active_tab;
        i
    }

    /// Saves the layout when it changed, whatever changed it: Rune's own
    /// controls move the panes too. A drag is saved once it ends.
    fn save_layout_if_changed(&mut self) {
        if self.sidebar.is_resizing()
            || self.inspector_pane.is_resizing()
            || self.assistant.pane.is_resizing()
        {
            return;
        }
        let now = self.layout();
        if now != self.store.settings.interface {
            self.store.settings.interface = now;
            self.save_settings();
        }
    }

    /// Called at the start of every frame. True when something visible changed.
    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.now = now;
        let mut changed = false;
        if now >= self.next_reload_check {
            self.next_reload_check = now + RELOAD_EVERY;
            changed |= self.reload_if_changed();
            tx.wake_after(std::time::Duration::from_secs_f64(RELOAD_EVERY));
        }
        let before = self.notices.len();
        self.notices.retain(|n| n.until > now);
        changed |= self.notices.len() != before;
        if let Some(next) = self.notices.iter().map(|n| n.until).min_by(f64::total_cmp) {
            tx.wake_after(std::time::Duration::from_secs_f64((next - now).max(0.05)));
        }
        if self.sync_selection() {
            changed = true;
        }
        changed |= self.poll_readers(tx);
        self.inspector.sync(&self.store, &self.selection);
        self.sync_preview();
        self.assistant_tick();
        changed |= self.assistant.math.changed();
        self.save_layout_if_changed();
        for due in [self.sync_tick(), self.journals_tick()]
            .into_iter()
            .flatten()
        {
            tx.wake_after(std::time::Duration::from_secs_f64((due - now).max(0.05)));
        }
        changed
    }

    pub fn view_title(&self) -> String {
        let lib = &self.store.lib;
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

    /// Runs `work` on the blocking pool and `done` with its result back on
    /// the UI thread. Without a handle (headless tests) both run here.
    pub fn spawn<T: Send + 'static>(
        &self,
        name: &'static str,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Trellis, T, &mut Tx) + Send + 'static,
    ) {
        let Some(handle) = self.handle.clone() else {
            tracing::warn!("{name}: no app handle, dropped");
            return;
        };
        let spawned = rune::task::spawn(name, move || {
            let out = work();
            handle.update(move |s: &mut Trellis, tx: &mut Tx| done(s, out, tx));
        });
        if let Err(e) = spawned {
            tracing::warn!("{name}: could not start: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopens_with_the_layout_it_was_left_with() {
        let dir = std::env::temp_dir().join(format!("trellis-layout-{}", uuid::Uuid::new_v4()));
        let open = || Trellis::new(Store::open(&dir).unwrap());
        let mut s = open();
        let folder = s.store.create_collection("Folder", None).unwrap();
        let deleted = uuid::Uuid::new_v4();
        // Two PDFs in tabs, one of them gone by the next time.
        let [kept, gone] = ["kept", "gone"].map(|name| {
            let pdf = dir.join(name).with_extension("pdf");
            std::fs::write(&pdf, "").unwrap();
            let incoming = trellis_core::import::Incoming {
                paper: trellis_core::model::Paper::new(name),
                tags: Vec::new(),
            };
            let skip = trellis_core::store::Duplicate::Skip;
            s.store.add(incoming, &[], &[], skip).unwrap();
            let id = s.store.lib.view(Filter::All, name, Default::default())[0];
            s.store.set_pdf(id, Some(pdf.clone())).unwrap();
            s.open_reader(id);
            (id, pdf)
        });
        s.activate_reader(Some(kept.0));
        // As Rune's own controls do, without telling Trellis.
        s.sidebar.set_open(false);
        s.inspector_pane.set_width(300.0);
        s.assistant.pane.set_open(true);
        s.inspector.tab = 1;
        s.collapsed.extend([folder, deleted]);
        s.save_layout_if_changed();
        drop(s);
        std::fs::remove_file(&gone.1).unwrap();

        let mut s = open();
        assert!(!s.sidebar.is_open());
        assert!(s.inspector_pane.is_open() && s.assistant.pane.is_open());
        assert_eq!(s.inspector_pane.width(), 300.0);
        assert_eq!(s.inspector.tab, 1);
        assert_eq!(s.collapsed, HashSet::from([folder]));
        assert_eq!(s.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [kept.0]);
        assert_eq!(s.active_tab, Some(kept.0));
        assert!(s.notices.is_empty());

        // Left in the library, with the tab still open.
        s.activate_reader(None);
        s.save_layout_if_changed();
        drop(s);
        let s = open();
        assert_eq!((s.tabs.len(), s.active_tab), (1, None));
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
