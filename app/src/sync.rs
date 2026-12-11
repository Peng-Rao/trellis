//! Syncs the library in the background while sync is on: every few seconds
//! after a change here, and every so often to pick up other computers'.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{App, AppContext, Context, Entity, Global, Task, WeakEntity};
use trellis_core::db::Database;
use trellis_core::settings::{self, Settings};
use trellis_core::sync;

use crate::library::Library;

/// How often to look for other computers' changes.
const POLL: Duration = Duration::from_secs(15);
/// How long after a change here to sync it.
const SETTLE: Duration = Duration::from_secs(3);

pub struct SyncState {
    pub running: bool,
    pub last: Option<chrono::DateTime<chrono::Local>>,
    pub error: Option<String>,
    pub devices: Vec<sync::Device>,
    /// A run asked for while one was running.
    again: bool,
    soon: Option<Task<()>>,
}

struct SyncHandle(Entity<SyncState>);

impl Global for SyncHandle {}

/// The folder this library syncs through, if there is one.
pub fn folder(s: &Settings) -> Option<PathBuf> {
    s.sync.folder.clone().or_else(sync::default_folder)
}

impl SyncState {
    pub fn install(library: &Entity<Library>, cx: &mut App) {
        let entity = cx.new(|cx: &mut Context<SyncState>| {
            cx.spawn(async move |this: WeakEntity<SyncState>, cx| {
                loop {
                    if this.update(cx, |s, cx| s.start(cx)).is_err() {
                        break;
                    }
                    cx.background_executor().timer(POLL).await;
                }
            })
            .detach();
            // The library notifies on every change, including the reload after
            // a sync; a sync that changes nothing writes nothing, so this settles.
            cx.observe(library, |s: &mut SyncState, _, cx| s.start_soon(cx))
                .detach();
            SyncState {
                running: false,
                last: None,
                error: None,
                devices: Vec::new(),
                again: false,
                soon: None,
            }
        });
        cx.set_global(SyncHandle(entity));
    }

    pub fn global(cx: &App) -> Entity<SyncState> {
        cx.global::<SyncHandle>().0.clone()
    }

    fn start_soon(&mut self, cx: &mut Context<Self>) {
        if self.soon.is_some() || !Library::global(cx).read(cx).store.settings.sync.enabled {
            return;
        }
        self.soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            this.update(cx, |s, cx| {
                s.soon = None;
                s.start(cx);
            })
            .ok();
        }));
    }

    /// Syncs now, or right after the run in progress.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        let store = &Library::global(cx).read(cx).store;
        if !store.settings.sync.enabled {
            return;
        }
        if self.running {
            self.again = true;
            return;
        }
        let Some(folder) = folder(&store.settings) else {
            self.error = Some(
                t!("iCloud Drive is not turned on on this Mac. Turn it on in System Settings, or choose another folder.")
                    .to_string(),
            );
            cx.notify();
            return;
        };
        let db_path = settings::database_path(&store.dir);
        self.running = true;
        self.again = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    // Its own connection: the app's keeps working meanwhile.
                    let mut db = Database::open(&db_path)?;
                    sync::run(&mut db, &folder)
                })
                .await;
            this.update(cx, |s, cx| {
                s.running = false;
                match result {
                    Ok(report) => {
                        tracing::debug!("sync: {report:?}");
                        s.last = Some(chrono::Local::now());
                        s.error = None;
                        s.devices = report.devices;
                        if report.received + report.pdfs_received > 0 {
                            Library::global(cx).update(cx, |l, cx| l.reload_if_changed(cx));
                        }
                    }
                    Err(e) => {
                        tracing::warn!("sync failed: {e}");
                        s.error = Some(e.to_string());
                    }
                }
                cx.notify();
                if s.again {
                    s.start(cx);
                }
            })
            .ok();
        })
        .detach();
    }
}
