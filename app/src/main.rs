// A GUI app: release builds have no console.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

#[macro_use]
mod i18n;
mod actions;
mod assistant;
mod dialogs;
mod icons;
mod inspector;
mod jobs;
mod journal_impact;
mod menus;
mod ops;
mod pdf_copies;
mod picker;
mod reader;
mod settings_window;
mod sidebar;
mod state;
mod sync;
mod table;
mod theme;
mod util;
mod window_state;

use std::path::PathBuf;

use rune::{
    App, AppSpec, Chrome, Cx, El, SharedWindowSpec, Tx, WindowPlacement, col, el, row, spacer, text,
};
use rune_kit::shell::SplitView;
use trellis_core::settings::data_dir;
use trellis_core::store::Store;
use uuid::Uuid;

use crate::state::Trellis;
use crate::theme::Look;

const HELP: &str = include_str!("../../assets/help.md");

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("TRELLIS_LOG")
                .unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    rune::set_app_id("app.trellis.Trellis");
    rune::url_schemes(["trellis"]);

    let args: Vec<String> = std::env::args().collect();
    // Linux and Windows have no trellis:// handler; `trellis open` passes the
    // link as an argument instead.
    let urls: Vec<String> = args
        .iter()
        .filter(|a| a.starts_with("trellis://"))
        .cloned()
        .collect();

    // Headless runs (snapshots, scripted checks) use a throwaway library
    // with sample papers, never the user's, unless TRELLIS_DATA_DIR names
    // one (the README's screenshots come from a demo library).
    let store = if rune::is_headless() && std::env::var_os("TRELLIS_DATA_DIR").is_none() {
        sample_store()
    } else {
        let dir = data_dir();
        match Store::open(&dir) {
            Ok(s) => s,
            Err(e) => {
                eprintln!(
                    "Trellis could not open its library at {}: {e}",
                    dir.display()
                );
                std::process::exit(1);
            }
        }
    };
    i18n::set(&store.settings.general.language);
    trellis_reader::set_translator(i18n::lookup);
    if args.iter().any(|a| a == "--pick") {
        let annotations = args.iter().any(|a| a == "--annotations");
        picker::run(store, annotations);
    }
    let placement = window_state::restore(store.settings.interface.window.as_ref());

    let spec = AppSpec::<Trellis> {
        min_size: Some(window_state::MIN_SIZE),
        poll: Some(poll),
        setup: Some(|s: &mut Trellis, wake| s.assistant.math.set_waker(wake)),
        on_key: Some(actions::on_key),
        scenes: &[
            ("library", |_| {}),
            ("selected", |s| {
                snap_select(s);
            }),
            ("annotations", |s| {
                snap_select(s);
                s.inspector.tab = 1;
            }),
            ("assistant", |s| {
                snap_select(s);
                let paper = snap_paper(s);
                s.assistant.sample(paper);
            }),
            ("assistant-history", |s| {
                s.assistant.sample(None);
                s.assistant.show_history();
            }),
            ("assistant-reader", |s| {
                if let Some(id) = snap_paper(s) {
                    s.open_reader(id);
                    s.assistant.sample(Some(id));
                }
            }),
            // Not connected yet, or as TRELLIS_DATA_DIR has it.
            ("assistant-empty", |s| {
                snap_select(s);
                s.assistant.pane.set_open(true);
            }),
            // `TRELLIS_SAMPLE_PDF=paper.pdf TrellisApp --snap … --scene reader`
            ("reader", |s| {
                if let Some(id) = snap_paper(s) {
                    s.open_reader(id);
                }
            }),
            ("settings-template", |s| {
                s.settings.section = settings_window::Section::Template
            }),
            ("settings-citation", |s| {
                s.settings.section = settings_window::Section::Citation
            }),
            ("settings-ai", |s| {
                s.settings.section = settings_window::Section::Ai
            }),
            ("settings-sync", |s| {
                s.settings.section = settings_window::Section::Sync
            }),
            ("settings-backup", |s| {
                s.settings.section = settings_window::Section::Backup
            }),
            ("dark", |s| {
                s.store.settings.general.appearance = trellis_core::settings::Appearance::Dark
            }),
            ("about", |s| s.modal = Some(state::Modal::About)),
            ("manual-add", |s| s.open_manual_add()),
            ("new-collection", |s| s.new_collection_for(None, Vec::new())),
        ],
        ..AppSpec::new(
            "Trellis",
            window_state::DEFAULT_SIZE,
            || unreachable!(),
            view,
        )
    };
    let chrome = Chrome {
        full_size_content: true,
        // Centred in the tab title bar (`reader::TITLE_BAR_H`); the position
        // is the close button's top left.
        traffic_lights: Some((16.0, (reader::TITLE_BAR_H - Chrome::TRAFFIC_LIGHT) / 2.0)),
        drag_regions: true,
    };
    let mut app = App::new(spec)
        .chrome(chrome)
        .standard_menus()
        .on_placement(on_placement)
        .on_open_url(|s: &mut Trellis, url: &str, tx: &mut Tx| s.handle_url(url, tx))
        .on_open_files(|s: &mut Trellis, paths: &[PathBuf], _: &mut Tx| {
            s.import_paths(paths.to_vec())
        });
    if let Some(p) = placement {
        app = app.window_placement(p);
    }
    let app = actions::menu_items().into_iter().fold(app, App::menu_item);
    let handle = app.handle();
    app.init(move || {
        let mut s = Trellis::new(store);
        s.handle = Some(handle);
        s.pending_urls = urls;
        s.copy_all_pdfs();
        s
    })
    .run();
}

/// A library in a temporary folder with a few made-up papers, for headless
/// snapshots and tests.
fn sample_store() -> Store {
    use trellis_core::import::Incoming;
    use trellis_core::model::{Author, Paper};
    use trellis_core::store::Duplicate;
    let dir = std::env::temp_dir().join(format!("trellis-sample-{}", Uuid::new_v4()));
    let mut store = Store::open(&dir).expect("a sample library");
    let samples = [
        (
            "Attention Is All You Need",
            "Vaswani, Ashish; Shazeer, Noam",
            2017,
            "NeurIPS",
            5,
        ),
        (
            "Deep Residual Learning for Image Recognition",
            "He, Kaiming; Zhang, Xiangyu",
            2016,
            "CVPR",
            4,
        ),
        (
            "A Mathematical Theory of Communication",
            "Claude E. Shannon",
            1948,
            "Bell System Technical Journal",
            5,
        ),
        (
            "Generative Adversarial Nets",
            "Goodfellow, Ian; Pouget-Abadie, Jean",
            2014,
            "NeurIPS",
            3,
        ),
        (
            "Language Models are Few-Shot Learners",
            "Brown, Tom B.; Mann, Benjamin",
            2020,
            "NeurIPS",
            0,
        ),
    ];
    let coll = store.create_collection("Machine Learning", None).ok();
    let tag = store.create_tag("to-read", Some("#FF9500".into())).ok();
    for (title, authors, year, journal, rating) in samples {
        let mut p = Paper::new(title.to_string());
        p.authors = Author::parse_list(authors);
        p.year = Some(year);
        p.journal = journal.to_string();
        p.rating = rating;
        let inc = Incoming {
            paper: p,
            tags: Vec::new(),
        };
        let colls: Vec<_> = coll.into_iter().filter(|_| year > 2000).collect();
        let tags: Vec<_> = tag.into_iter().filter(|_| rating == 0).collect();
        let _ = store.add(inc, &colls, &tags, Duplicate::Skip);
    }
    if let Some(pdf) = std::env::var_os("TRELLIS_SAMPLE_PDF").map(PathBuf::from)
        && let Some(id) = store
            .lib
            .view(trellis_core::library::Filter::All, "", Default::default())
            .first()
            .copied()
    {
        let _ = store.set_pdf(id, Some(pdf));
        // Now, so that no snapshot shows it being copied.
        let (lib, dir, settings) = (&store.lib, &store.dir, &store.settings);
        trellis_core::files::store_outside(store.db(), lib, dir, settings, &[id], |_| {});
        let _ = store.reload();
        // `TRELLIS_SAMPLE_PAGE=7`: the PDF was last left at that page.
        if let Some(page) = std::env::var("TRELLIS_SAMPLE_PAGE")
            .ok()
            .and_then(|p| p.parse().ok())
        {
            let pos = trellis_core::model::ReadingPosition { page, total: page };
            let _ = store.save_reading_position(id, pos);
        }
    }
    store
}

/// The paper snapshot scenes show: the first whose title contains
/// `TRELLIS_SNAP_PAPER`, or else the first row.
fn snap_paper(s: &Trellis) -> Option<Uuid> {
    let wanted = std::env::var("TRELLIS_SNAP_PAPER").ok();
    s.rows
        .iter()
        .find(|r| wanted.as_deref().is_none_or(|w| r.title.contains(w)))
        .map(|r| r.id)
}

fn snap_select(s: &mut Trellis) {
    if let Some(id) = snap_paper(s) {
        s.table.select(id.to_string());
        s.sync_selection();
        s.inspector.sync(&s.store, &s.selection);
    }
}

/// macOS's window buttons, drawn into headless snapshots for screenshots
/// (`TRELLIS_SNAP_LIGHTS=1`), where the system draws none.
fn snap_lights(at: (f32, f32)) -> Option<El> {
    if !rune::is_headless() || std::env::var_os("TRELLIS_SNAP_LIGHTS").is_none() {
        return None;
    }
    let colors = [0xFF5F57, 0xFEBC2E, 0x28C840];
    Some(
        row()
            .pin(Some(at.0), Some(at.1), None, None)
            .gap(Chrome::TRAFFIC_PITCH - Chrome::TRAFFIC_LIGHT)
            .children(colors.into_iter().map(|c| {
                el().size(Chrome::TRAFFIC_LIGHT, Chrome::TRAFFIC_LIGHT)
                    .radius(Chrome::TRAFFIC_LIGHT / 2.0)
                    .fill(rune::Color::srgb(c))
                    .border(0.5, rune::Color::BLACK.alpha(0.12))
            })),
    )
}

fn poll(s: &mut Trellis, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    for url in std::mem::take(&mut s.pending_urls) {
        s.handle_url(&url, tx);
        changed = true;
    }
    changed | s.poll(now, tx)
}

fn on_placement(s: &mut Trellis, placement: WindowPlacement, tx: &mut Tx) -> bool {
    if matches!(tx.window_key(), Some("settings" | "help")) {
        return false;
    }
    let state = window_state::capture(&placement);
    let i = &mut s.store.settings.interface;
    if i.window.as_ref() != Some(&state) {
        i.window = Some(state);
        s.save_settings();
    }
    false
}

impl Trellis {
    fn handle_url(&mut self, url: &str, tx: &mut Tx) {
        if let Some(rest) = url.strip_prefix("trellis://paper/") {
            if let Ok(id) = Uuid::parse_str(rest.trim_end_matches('/')) {
                // The library, over any PDF tab.
                self.activate_reader(None);
                self.select_paper(id, tx);
                tx.focus_window("main");
            }
        } else if let Some(path) = url.strip_prefix("file://") {
            self.import_paths(vec![PathBuf::from(percent_decode(path))]);
        }
    }

    pub fn open_settings(&mut self, tx: &mut Tx) {
        self.show_settings_section(self.settings.section);
        tx.open_shared_window(
            SharedWindowSpec::new("settings", t!("Trellis Settings"), (820.0, 640.0), view)
                .min_size((680.0, 480.0))
                .chrome(Chrome {
                    full_size_content: true,
                    traffic_lights: Some((14.0, 22.0)),
                    drag_regions: true,
                }),
        );
    }

    pub fn open_help(&mut self, tx: &mut Tx) {
        tx.open_shared_window(SharedWindowSpec::new(
            "help",
            t!("Trellis Help"),
            (720.0, 760.0),
            view,
        ));
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Every window's view: the window's key says which it is.
fn view(s: &Trellis, cx: &mut Cx<Trellis>) -> El {
    let look = Look::new(&s.store.settings.general, cx.system_dark());
    // Headless snapshots of the Settings window: `TRELLIS_SNAP_WINDOW=settings`.
    let snap = rune::is_headless()
        .then(|| std::env::var("TRELLIS_SNAP_WINDOW").ok())
        .flatten();
    match snap.as_deref().or(cx.window_key()) {
        Some("settings") => {
            let window = settings_window::view(s, &look, cx.titlebar_inset());
            match snap_lights((14.0, 22.0)) {
                Some(lights) => window.child(lights),
                None => window,
            }
        }
        Some("help") => help_view(&look),
        _ => main_view(s, &look, cx),
    }
}

fn help_view(look: &Look) -> El {
    let p = look.p;
    col()
        .key("help")
        .w_full()
        .h_full()
        .fill(p.window)
        .scroll(rune::ScrollSpec::default())
        .child(
            el().w_full()
                .px(32.0)
                .py(24.0)
                .child(rune_kit::Markdown::new(HELP).build(&look.kit)),
        )
}

fn main_view(s: &Trellis, look: &Look, cx: &mut Cx<Trellis>) -> El {
    let p = look.p;
    let inset = cx.titlebar_inset();
    let strip = reader::tab_strip(s, look, inset);
    let titlebar = strip.is_none();
    let body = match s.active_reader_tab() {
        Some(tab) => reader::view(look, tab),
        None => library_view(s, look, inset, titlebar),
    };
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(p.window)
        .on_drop_files(|s: &mut Trellis, paths: &[PathBuf], _: &mut Tx| {
            s.import_paths(paths.to_vec())
        });
    if let Some(strip) = strip {
        root = root.child(strip);
    }
    let body = SplitView::new(body)
        .key("assistant-shell")
        .titlebar(false)
        .flat_main(true)
        .pane_keys("", "assistant-main", "assistant-pane")
        .grip_keys("", "assistant-grip")
        .region_labels("", t!("Assistant"))
        .inspector(
            &s.assistant.pane,
            |s: &mut Trellis| &mut s.assistant.pane,
            assistant::view(s, look, titlebar),
        )
        .build(&look.kit);
    root = root.child(el().key("body").w_full().grow(1.0).min_h(0.0).child(body));
    root = root.child(sync::assistant_button(s, look));
    root = root.child(sync::button(s, look));
    if let Some(n) = dialogs::notices_view(s, look) {
        root = root.child(n);
    }
    if let Some(lights) = snap_lights((16.0, (reader::TITLE_BAR_H - Chrome::TRAFFIC_LIGHT) / 2.0)) {
        root = root.child(lights);
    }
    if let Some(m) = dialogs::modal_view(s, look) {
        root = root.child(m);
    }
    root
}

/// Sidebar, paper table and inspector.
/// `titlebar`: the library draws the window's title row, with the sidebar
/// button past the traffic lights; without it the tab strip above holds them.
fn library_view(s: &Trellis, look: &Look, inset: f32, titlebar: bool) -> El {
    let p = look.p;
    let count = s.rows.len();
    let toolbar = row()
        .key("toolbar")
        .w_full()
        .h(52.0)
        .px(16.0)
        .gap(8.0)
        .items_center()
        .window_drag()
        .child(
            text(s.view_title())
                .font(look.ty(15.0, 600.0))
                .color(p.text)
                .truncate()
                .shrink(),
        )
        .child(
            text(count.to_string())
                .font(look.ty(11.0, 400.0))
                .color(p.text_tertiary),
        )
        .child(spacer())
        .child(
            row()
                .key("toolbar-capsule")
                .gap(2.0)
                .padding(3.0)
                .radius(16.0)
                .fill(p.capsule)
                .border(1.0, p.separator)
                .child(util::icon_button(
                    look,
                    "add-reference",
                    &icons::PLUS,
                    t!("Add Reference"),
                    |_, tx| dialogs::add_reference_menu("add-reference".into(), tx),
                ))
                .child(util::icon_button(
                    look,
                    "share",
                    &icons::SHARE,
                    t!("Export"),
                    |s, tx| dialogs::share_menu(s, "share".into(), tx),
                ))
                .child(util::icon_button(
                    look,
                    "toggle-inspector",
                    &icons::PANEL_RIGHT,
                    t!("Toggle Inspector"),
                    |s, _| s.toggle_inspector(),
                )),
        );
    let mut center = col()
        .key("center")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(p.content)
        .child(toolbar)
        .child(
            el().key("table-host")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(table::view(s, look)),
        );
    if !s.pdf_reads.is_empty() {
        center = center.child(jobs::pdf_reads_view(s, look));
    }
    let mut shell = SplitView::new(center);
    if s.assistant.pane.is_open() {
        // In a narrow window the inspector makes way for the assistant.
        shell = shell.main_min_width(assistant::MAIN_MIN);
    }
    shell
        .sidebar(
            &s.sidebar,
            |s: &mut Trellis| &mut s.sidebar,
            sidebar::view(s, look),
        )
        .inspector(
            &s.inspector_pane,
            |s: &mut Trellis| &mut s.inspector_pane,
            inspector::view(s, look),
        )
        .titlebar_inset(if titlebar { inset } else { 0.0 })
        .titlebar(titlebar)
        .build(&look.kit)
}
