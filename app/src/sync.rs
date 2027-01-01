//! Syncs the library in the background while sync is on: a few seconds after
//! a change here, and every so often to pick up other computers'.

use std::path::PathBuf;

use trellis_core::db::Database;
use trellis_core::settings::{self, Settings};
use trellis_core::sync;

use rune::{El, Tx, el};

use crate::icons;
use crate::reader::TITLE_BAR_H;
use crate::state::Trellis;
use crate::theme::Look;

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
    /// The user asked for this run, so it shows in the title bar and says
    /// how it went; the ones in the background stay quiet.
    asked: bool,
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

    /// The title bar's button: syncs now, or opens the settings that turn
    /// sync on.
    pub fn sync_now(&mut self, tx: &mut Tx) {
        if !self.store.settings.sync.enabled {
            self.settings.section = crate::settings_window::Section::Sync;
            self.open_settings(tx);
            return;
        }
        self.sync.asked = true;
        self.start_sync();
    }

    /// Tells the user how the run they asked for went.
    fn report_sync(&mut self) {
        if !std::mem::take(&mut self.sync.asked) {
            return;
        }
        match self.sync.error.clone() {
            Some(e) => self.error(tf!("Sync failed: {e}", e = e)),
            None => self.notify(t!("Synced")),
        }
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
            self.report_sync();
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
                s.copy_synced_pdfs();
                if s.sync.again {
                    s.start_sync();
                } else {
                    s.report_sync();
                }
            },
        );
    }
}

/// The sync button's size, and its distance from the window's right edge.
const BUTTON: f32 = 26.0;
const MARGIN: f32 = 8.0;

/// Between it and the assistant's button beside it.
const GAP: f32 = 4.0;

/// The room the two buttons take at the title bar's right end.
pub fn button_room(look: &Look) -> f32 {
    2.0 * look.px(BUTTON) + GAP + 2.0 * MARGIN
}

/// The assistant's button, beside this one.
pub fn assistant_button(s: &Trellis, look: &Look) -> El {
    let size = look.px(BUTTON);
    crate::assistant::toggle_button(s, look, MARGIN + size + GAP, size)
}

/// The button at the title bar's right end, over the library and PDFs alike:
/// red after a failed sync, accented while the sync it started runs.
pub fn button(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let st = &s.sync;
    let running = st.running && st.asked;
    let (help, ink) = if !s.store.settings.sync.enabled {
        (t!("Set Up Sync…").to_string(), p.text_tertiary)
    } else if running {
        (t!("Syncing…").to_string(), p.accent)
    } else if let Some(e) = &st.error {
        (tf!("Sync failed: {e}", e = e), p.danger)
    } else if let Some(at) = st.last {
        let last = tf!("Last synced {time}", time = at.format("%H:%M"));
        (format!("{}\n{last}", t!("Sync Now")), p.text_secondary)
    } else {
        (t!("Sync Now").to_string(), p.text_secondary)
    };
    let size = look.px(BUTTON);
    el().key("sync-button")
        .role("button")
        .label(help.clone())
        .help(help)
        .focusable(true)
        .pin(None, Some((TITLE_BAR_H - size) / 2.0), Some(MARGIN), None)
        .size(size, size)
        .center()
        .radius(size / 2.0)
        .hover(p.hover)
        .on_press(|s: &mut Trellis, tx: &mut Tx| s.sync_now(tx))
        .child(rune::icon(&icons::CLOUD_SYNC, 16.0).color(ink))
}
