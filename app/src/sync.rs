//! Syncs the library in the background while sync is on: a few seconds after
//! a change here, and every so often to pick up other computers'.

use std::path::PathBuf;

use trellis_core::db::Database;
use trellis_core::settings::{self, Settings};
use trellis_core::sync;

use crate::state::Trellis;

/// How often to look for other computers' changes, in seconds.
const POLL: f64 = 15.0;
/// How long after a change here to sync it.
const SETTLE: f64 = 3.0;

#[derive(Default)]
pub struct SyncState {
    pub running: bool,
    pub last: Option<chrono::DateTime<chrono::Local>>,
    pub error: Option<String>,
    pub devices: Vec<sync::Device>,
    /// A run asked for while one was running.
    again: bool,
    /// When the next run is due, in poll seconds.
    next: Option<f64>,
}

/// The folder this library syncs through, if there is one.
pub fn folder(s: &Settings) -> Option<PathBuf> {
    s.sync.folder.clone().or_else(sync::default_folder)
}

impl Trellis {
    /// Schedules a sync shortly, after a change here.
    pub fn sync_soon(&mut self) {
        if !self.store.settings.sync.enabled {
            return;
        }
        let due = self.now + SETTLE;
        if self.sync.next.is_none_or(|n| n > due) {
            self.sync.next = Some(due);
        }
    }

    /// Runs a sync when one is due. Called from `poll`.
    pub fn sync_tick(&mut self) -> Option<f64> {
        if !self.store.settings.sync.enabled {
            return None;
        }
        let next = *self.sync.next.get_or_insert(self.now);
        if self.now >= next {
            self.sync.next = Some(self.now + POLL);
            self.start_sync();
        }
        self.sync.next
    }

    /// Syncs now, or right after the run in progress.
    pub fn start_sync(&mut self) {
        if !self.store.settings.sync.enabled {
            return;
        }
        if self.sync.running {
            self.sync.again = true;
            return;
        }
        let Some(folder) = folder(&self.store.settings) else {
            self.sync.error = Some(
                t!("iCloud Drive is not turned on on this Mac. Turn it on in System Settings, or choose another folder.")
                    .to_string(),
            );
            return;
        };
        let db_path = settings::database_path(&self.store.dir);
        self.sync.running = true;
        self.sync.again = false;
        self.spawn(
            "sync",
            move || {
                // Its own connection: the app's keeps working meanwhile.
                let mut db = Database::open(&db_path)?;
                sync::run(&mut db, &folder)
            },
            |s, result, _| {
                s.sync.running = false;
                match result {
                    Ok(report) => {
                        tracing::debug!("sync: {report:?}");
                        s.sync.last = Some(chrono::Local::now());
                        s.sync.error = None;
                        s.sync.devices = report.devices;
                        // The poll's reload picks up what arrived.
                    }
                    Err(e) => {
                        tracing::warn!("sync failed: {e}");
                        s.sync.error = Some(e.to_string());
                    }
                }
                if s.sync.again {
                    s.start_sync();
                }
            },
        );
    }
}
