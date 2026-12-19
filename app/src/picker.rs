//! `TrellisApp --pick`: a small search window for Shortcuts and scripts. The
//! chosen paper, rendered with the user's template, goes to stdout; closing
//! the window without choosing exits with status 1.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{AppSpec, Cx, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, text, text_input};
use trellis_core::library::{Filter, Sort, SortKey};
use trellis_core::model::PaperId;
use trellis_core::store::Store;

use crate::theme::Look;

/// How many papers the list shows.
const SHOWN: usize = 200;

pub struct Picker {
    store: Store,
    annotations: bool,
    query: TextEdit,
    results: Vec<PaperId>,
    selected: usize,
}

/// The library and options for `init`, which takes no arguments.
static START: OnceLock<std::sync::Mutex<Option<(Store, bool)>>> = OnceLock::new();
/// Whether a paper was chosen, for the exit status.
static CHOSEN: AtomicBool = AtomicBool::new(false);

impl Picker {
    fn new(store: Store, annotations: bool) -> Self {
        let mut query = TextEdit::new("");
        query.focused = true;
        let mut results = store.lib.view(
            Filter::All,
            "",
            Sort {
                key: SortKey::DateAdded,
                ascending: false,
            },
        );
        results.truncate(SHOWN);
        Self {
            store,
            annotations,
            query,
            results,
            selected: 0,
        }
    }

    fn search(&mut self) {
        self.results = self
            .store
            .lib
            .view(Filter::All, &self.query.text, Sort::default());
        self.results.truncate(SHOWN);
        self.selected = 0;
    }

    fn choose(&mut self, tx: &mut Tx) {
        let Some(id) = self.results.get(self.selected).copied() else {
            return;
        };
        let Some(p) = self.store.lib.paper(id) else {
            return;
        };
        let anns = self.store.annotations(id);
        match trellis_core::export::render(
            p,
            &self.store.lib,
            &anns,
            &self.store.settings,
            self.annotations,
            trellis_core::export::Images::Omit,
        ) {
            Ok(r) => {
                print!("{}", r.markdown);
                CHOSEN.store(true, Ordering::Relaxed);
                tx.quit();
            }
            Err(e) => {
                eprintln!("template error: {e}");
                std::process::exit(1);
            }
        }
    }
}

fn on_key(s: &mut Picker, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Up => s.selected = s.selected.saturating_sub(1),
        Key::Down => s.selected = (s.selected + 1).min(s.results.len().saturating_sub(1)),
        Key::Enter => s.choose(tx),
        Key::Escape => tx.quit(),
        _ => return false,
    }
    tx.scroll_into_view(format!("pick-{}", s.selected));
    true
}

fn view(s: &Picker, cx: &mut Cx<Picker>) -> El {
    let look = Look::new(&s.store.settings.general, cx.system_dark());
    let p = look.p;
    let mut list = col().key("pick-list").w_full().px(8.0).pb(8.0).gap(1.0);
    for (i, id) in s.results.iter().enumerate() {
        let Some(paper) = s.store.lib.paper(*id) else {
            continue;
        };
        let active = i == s.selected;
        let ink = if active { p.on_selection } else { p.text };
        let secondary = if active {
            p.on_selection
        } else {
            p.text_secondary
        };
        let mut item = col()
            .key(format!("pick-{i}"))
            .role("option")
            .label(paper.title.clone())
            .checked(active)
            .w_full()
            .px(12.0)
            .py(4.0)
            .radius(6.0)
            .on_press(move |s: &mut Picker, tx: &mut Tx| {
                s.selected = i;
                s.choose(tx);
            })
            .child(
                text(paper.title.clone())
                    .font(look.ty(13.0, 500.0))
                    .color(ink)
                    .truncate(),
            )
            .child(
                text(format!(
                    "{}{}",
                    paper.authors_short(),
                    paper.year.map(|y| format!(" · {y}")).unwrap_or_default()
                ))
                .font(look.ty(11.0, 400.0))
                .color(secondary)
                .truncate(),
            );
        item = if active {
            item.fill(p.selection)
        } else {
            item.hover(p.hover)
        };
        list = list.child(item);
    }
    col()
        .key("picker")
        .w_full()
        .h_full()
        .fill(p.window)
        .child(
            row()
                .w_full()
                .h(cx.titlebar_inset().max(8.0) + 20.0)
                .window_drag(),
        )
        .child(
            row().w_full().px(12.0).pb(8.0).child(
                text_input(&s.query, look.body())
                    .key("pick-query")
                    .label(t!("Search papers"))
                    .placeholder(t!("Search papers"), p.text_tertiary)
                    .single_line()
                    .align_y(rune::Align::Center)
                    .color(p.text)
                    .w_full()
                    .h(look.px(30.0))
                    .px(8.0)
                    .radius(6.0)
                    .fill(p.chip)
                    .on_edit(|s: &mut Picker| &mut s.query)
                    .on_input_change(|s: &mut Picker, _: &mut Tx| s.search())
                    .on_submit(|s: &mut Picker, tx: &mut Tx| s.choose(tx)),
            ),
        )
        .child(
            col()
                .key("pick-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list),
        )
}

/// Runs the picker and exits: 0 with a paper printed, 1 without.
pub fn run(store: Store, annotations: bool) -> ! {
    let _ = START.set(std::sync::Mutex::new(Some((store, annotations))));
    rune::run(AppSpec::<Picker> {
        min_size: Some((420.0, 300.0)),
        on_key: Some(on_key),
        ..AppSpec::new(t!("Choose a Paper"), (560.0, 440.0), init, view)
    });
    std::process::exit(if CHOSEN.load(Ordering::Relaxed) { 0 } else { 1 });
}

fn init() -> Picker {
    let (store, annotations) = START
        .get()
        .and_then(|m| m.lock().ok()?.take())
        .expect("the picker's library");
    Picker::new(store, annotations)
}
