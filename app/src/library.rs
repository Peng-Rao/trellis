//! The one library every window shows: a GPUI entity around the core store.

use std::time::Duration;

use gpui::{App, AppContext, Context, Entity, EventEmitter, Global};
use trellis_core::db;
use trellis_core::store::Store;

pub struct Library {
    pub store: Store,
    /// The database's `data_version` when last loaded.
    seen_version: i64,
}

/// A failure the user should hear about.
pub struct LibraryError(pub String);

impl EventEmitter<LibraryError> for Library {}

#[derive(Clone)]
pub struct LibraryHandle(pub Entity<Library>);

impl Global for LibraryHandle {}

impl Library {
    pub fn install(store: Store, cx: &mut App) -> Entity<Library> {
        let seen_version = store.db().data_version().unwrap_or(0);
        let entity = cx.new(|cx| {
            // AI assistants (`trellis mcp`) and scripts write to the database
            // too; reload when they do.
            cx.spawn(async move |this: gpui::WeakEntity<Library>, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(1500))
                        .await;
                    if this
                        .update(cx, |lib: &mut Library, cx| lib.reload_if_changed(cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            Library {
                store,
                seen_version,
            }
        });
        cx.set_global(LibraryHandle(entity.clone()));
        entity
    }

    pub fn reload_if_changed(&mut self, cx: &mut Context<Self>) {
        let Ok(version) = self.store.db().data_version() else {
            return;
        };
        if version == self.seen_version {
            return;
        }
        self.seen_version = version;
        let _ = self.mutate(cx, |store| store.reload());
    }

    pub fn global(cx: &App) -> Entity<Library> {
        cx.global::<LibraryHandle>().0.clone()
    }

    /// Runs a change against the store, notifying observers on success and
    /// reporting the error otherwise.
    pub fn mutate<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Store) -> db::Result<R>,
    ) -> Option<R> {
        match f(&mut self.store) {
            Ok(r) => {
                cx.notify();
                Some(r)
            }
            Err(e) => {
                tracing::warn!("library change failed: {e}");
                cx.emit(LibraryError(e.to_string()));
                cx.notify();
                None
            }
        }
    }

    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.store.save_settings() {
            cx.emit(LibraryError(format!("Could not save settings: {e}")));
        }
        cx.notify();
    }
}
