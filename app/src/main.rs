// A GUI app: release builds have no console.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

extern crate gpui_kit as gpui;

#[macro_use]
mod i18n;
mod actions;
mod dialogs;
mod highlights;
mod inspector;
mod jobs;
mod journal_impact;
mod library;
mod menus;
mod pdf_progress;
mod picker;
mod reader;
mod settings_window;
mod sync;
mod table;
mod theme;
mod util;
mod window_state;
mod workspace;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    App, AppContext, Bounds, Entity, Global, Size, TitlebarOptions, WindowBounds, WindowHandle,
    WindowOptions, point, px, size,
};
use gpui_component::text::TextView;
use gpui_component::{Root, WindowExt};
use trellis_core::settings::data_dir;
use trellis_core::store::Store;
use uuid::Uuid;

use crate::actions::*;
use crate::library::Library;
use crate::workspace::Workspace;

const HELP: &str = include_str!("../../assets/help.md");

struct MainWindow(WindowHandle<Root>, Entity<Workspace>);

impl Global for MainWindow {}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("TRELLIS_LOG")
                .unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    let args: Vec<String> = std::env::args().collect();
    let pick = args.iter().any(|a| a == "--pick");
    // Linux and Windows have no trellis:// handler; `trellis open` passes the
    // link as an argument instead.
    for url in args.iter().filter(|a| a.starts_with("trellis://")) {
        handle_url(url.clone());
    }
    let pick_annotations = args.iter().any(|a| a == "--annotations");

    let dir = data_dir();
    let store = match Store::open(&dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!(
                "Trellis could not open its library at {}: {e}",
                dir.display()
            );
            std::process::exit(1);
        }
    };

    let app = gpui::application().with_assets(gpui::assets::AllAssets);
    app.on_open_urls(|urls| {
        for url in urls {
            handle_url(url);
        }
    });
    app.run(move |cx: &mut App| {
        gpui::init(cx);
        theme::load_system_fonts(cx);
        theme::apply(&store.settings.general, None, cx);
        i18n::set(&store.settings.general.language);
        trellis_reader::set_translator(i18n::lookup);
        if pick {
            picker::run(store, pick_annotations, cx);
            return;
        }

        cx.bind_keys(actions::bindings());
        actions::install_app_actions(cx);
        cx.set_menus(actions::menus());
        cx.on_action(|_: &OpenSettings, cx| settings_window::open(cx));
        cx.on_action(|_: &About, cx| show_about(cx));
        cx.on_action(|_: &ShowHelp, cx| open_help(cx));

        let library = Library::install(store, cx);
        sync::SyncState::install(&library, cx);
        journal_impact::JournalLookups::install(&library, cx);
        open_main_window(library, cx);

        cx.activate(true);
    });
}

thread_local! {
    static PENDING_URLS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// URLs arrive outside any app context; they are queued and handled on the
/// next frame of the main window.
fn handle_url(url: String) {
    PENDING_URLS.with(|q| q.borrow_mut().push(url));
}

fn drain_urls(cx: &mut App) {
    let urls: Vec<String> = PENDING_URLS.with(|q| std::mem::take(&mut *q.borrow_mut()));
    if urls.is_empty() {
        return;
    }
    let Some(MainWindow(handle, ws)) = cx
        .try_global::<MainWindow>()
        .map(|m| MainWindow(m.0, m.1.clone()))
    else {
        return;
    };
    let mut files = Vec::new();
    for url in urls {
        if let Some(rest) = url.strip_prefix("trellis://paper/") {
            if let Ok(id) = Uuid::parse_str(rest.trim_end_matches('/')) {
                ws.update(cx, |ws, cx| ws.select_paper(id, cx));
                handle
                    .update(cx, |_, window, _| window.activate_window())
                    .ok();
            }
        } else if let Some(path) = url.strip_prefix("file://") {
            files.push(PathBuf::from(percent_decode(path)));
        }
    }
    if !files.is_empty() {
        handle
            .update(cx, |_, window, cx| {
                ws.update(cx, |ws, cx| ws.import_paths(files, window, cx))
            })
            .ok();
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

fn open_main_window(library: Entity<Library>, cx: &mut App) {
    let (window_bounds, display_id) = window_state::restore(
        library.read(cx).store.settings.interface.window.as_ref(),
        cx,
    );
    let options = WindowOptions {
        // On macOS the tabs share the title bar with the traffic lights; Linux
        // and Windows keep their own title bar above the tabs.
        titlebar: Some(TitlebarOptions {
            title: Some("Trellis".into()),
            appears_transparent: cfg!(target_os = "macos"),
            // Centred in the tab title bar (`reader::TITLE_BAR_H`).
            traffic_light_position: Some(point(px(16.), px(13.))),
        }),
        window_bounds: Some(window_bounds),
        display_id,
        window_min_size: Some(Size {
            width: px(window_state::MIN_SIZE.0),
            height: px(window_state::MIN_SIZE.1),
        }),
        ..Default::default()
    };
    // The window opens on the app's next turn; its builder hands the
    // workspace back through this slot.
    let workspace: Rc<RefCell<Option<Entity<Workspace>>>> = Rc::default();
    let built = workspace.clone();
    let opening = cx.open_window(options, move |window, cx| {
        theme::reapply(window, cx);
        window.observe_window_appearance(theme::reapply).detach();
        let ws = cx.new(|cx| Workspace::new(library.clone(), window, cx));
        *built.borrow_mut() = Some(ws.clone());
        let focus = gpui::Focusable::focus_handle(ws.read(cx), cx);
        window.focus(&focus, cx);
        cx.new(|cx| Root::new(ws, window, cx))
    });
    cx.spawn(async move |cx| {
        let handle = match opening.await {
            Ok(h) => h,
            Err(e) => {
                eprintln!("Trellis could not open its window: {e}");
                std::process::exit(1);
            }
        };
        let ws = workspace.borrow_mut().take().expect("window built");
        cx.update(|cx| cx.set_global(MainWindow(handle, ws)));
    })
    .detach();
    // Poll for queued URL opens; cheap, and keeps URL handling on the main thread.
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(250))
                .await;
            cx.update(drain_urls);
        }
    })
    .detach();
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}

/// Runs `f` in the main window, if it is open.
pub(crate) fn with_main_window(cx: &mut App, f: impl FnOnce(&mut gpui::Window, &mut App)) {
    if let Some(handle) = cx.try_global::<MainWindow>().map(|m| m.0) {
        handle.update(cx, |_, window, cx| f(window, cx)).ok();
    }
}

fn show_about(cx: &mut App) {
    let Some(handle) = cx.try_global::<MainWindow>().map(|m| m.0) else {
        return;
    };
    handle
        .update(cx, |_, window, cx| {
            window.open_dialog(cx, |dialog, _, cx| {
                let p = theme::palette(cx);
                use gpui::{ParentElement, Styled, div};
                dialog.w(px(320.)).child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .py_4()
                        .child(util::icon("library").size(px(48.)).text_color(p.accent))
                        .child(
                            div()
                                .text_size(theme::scaled(18.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("Trellis"),
                        )
                        .child(div().text_color(p.text_secondary).child(tf!(
                            "Version {version}",
                            version = env!("CARGO_PKG_VERSION")
                        )))
                        .child(
                            div()
                                .text_size(theme::scaled(12.))
                                .text_color(p.text_secondary)
                                .child(t!("A lightweight reference manager, in Rust and GPUI.")),
                        ),
                )
            });
        })
        .ok();
}

fn open_help(cx: &mut App) {
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(t!("Trellis Help").into()),
            appears_transparent: false,
            traffic_light_position: None,
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(720.), px(760.)),
            cx,
        ))),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        let view = cx.new(|_| HelpView);
        cx.new(|cx| Root::new(view, window, cx))
    })
    .detach();
}

struct HelpView;

impl gpui::Render for HelpView {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div};
        let p = theme::palette(cx);
        div()
            .id("help")
            .size_full()
            .bg(p.window)
            .text_color(p.text)
            .overflow_y_scroll()
            .px_8()
            .py_6()
            .child(TextView::markdown("help-md", HELP))
    }
}
