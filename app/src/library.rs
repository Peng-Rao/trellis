//! The one library every window shows: a GPUI entity around the core store.

use gpui::{App, AppContext, Context, Entity, EventEmitter, Global};
use lattice_core::db;
use lattice_core::store::Store;

pub struct Library {
    pub store: Store,
}

/// A failure the user should hear about.
pub struct LibraryError(pub String);

impl EventEmitter<LibraryError> for Library {}

#[derive(Clone)]
pub struct LibraryHandle(pub Entity<Library>);

impl Global for LibraryHandle {}

impl Library {
    pub fn install(store: Store, cx: &mut App) -> Entity<Library> {
        let entity = cx.new(|_| Library { store });
        cx.set_global(LibraryHandle(entity.clone()));
        entity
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
