//! Looks up the impact of the library's journals in the background, a batch
//! at a time, whenever papers with journals not yet looked up appear. See
//! `trellis_core::journals` for what the number is.

use std::time::Duration;

use gpui::{App, AppContext, Context, Entity, Global, Task, WeakEntity};
use trellis_core::journals::{self, JournalImpact};

use crate::library::Library;

/// Journals looked up per batch; each takes one or two requests to OpenAlex.
const BATCH: usize = 12;
/// How long after a change to look, so an import of many papers is one pass.
const SETTLE: Duration = Duration::from_secs(2);
/// How long to wait after OpenAlex could not be reached.
const RETRY: Duration = Duration::from_secs(10 * 60);

struct LookupsHandle(#[allow(dead_code)] Entity<JournalLookups>);

/// Keeps the lookups alive for as long as the app runs.
impl Global for LookupsHandle {}

pub struct JournalLookups {
    library: Entity<Library>,
    running: bool,
    /// Asked to look again while a batch was running.
    again: bool,
    soon: Option<Task<()>>,
    offline_until: Option<std::time::Instant>,
}

impl JournalLookups {
    pub fn install(library: &Entity<Library>, cx: &mut App) {
        let entity = cx.new(|cx: &mut Context<JournalLookups>| {
            cx.observe(library, |this: &mut JournalLookups, _, cx| {
                this.start_soon(cx)
            })
            .detach();
            let mut this = JournalLookups {
                library: library.clone(),
                running: false,
                again: false,
                soon: None,
                offline_until: None,
            };
            this.start_soon(cx);
            this
        });
        cx.set_global(LookupsHandle(entity));
    }

    fn start_soon(&mut self, cx: &mut Context<Self>) {
        if self.soon.is_some() {
            return;
        }
        self.soon = Some(cx.spawn(async move |this: WeakEntity<Self>, cx| {
            cx.background_executor().timer(SETTLE).await;
            this.update(cx, |this, cx| {
                this.soon = None;
                this.start(cx);
            })
            .ok();
        }));
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.running {
            self.again = true;
            return;
        }
        if self
            .offline_until
            .is_some_and(|t| std::time::Instant::now() < t)
        {
            return;
        }
        let now = chrono::Utc::now().timestamp();
        let wanted: Vec<(String, String)> = self
            .library
            .read(cx)
            .store
            .lib
            .journals_to_look_up(now)
            .into_iter()
            .take(BATCH)
            .collect();
        if wanted.is_empty() {
            return;
        }
        self.running = true;
        self.again = false;
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let (found, offline) = blocking::unblock(move || {
                let mut found: Vec<JournalImpact> = Vec::new();
                for (journal, doi) in wanted {
                    match journals::lookup(&doi, &journal) {
                        Ok(j) => found.push(j),
                        Err(journals::Unreachable) => return (found, true),
                    }
                }
                (found, false)
            })
            .await;
            this.update(cx, |this, cx| {
                this.running = false;
                if offline {
                    this.offline_until = Some(std::time::Instant::now() + RETRY);
                }
                if !found.is_empty() {
                    // Saving notifies the library, which starts the next batch.
                    this.library.update(cx, |l, cx| {
                        l.mutate(cx, |s| s.save_journal_metrics(&found));
                    });
                } else if this.again {
                    this.start_soon(cx);
                }
            })
            .ok();
        })
        .detach();
    }
}
