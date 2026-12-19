//! Looks up the impact of the library's journals in the background, a batch
//! at a time, whenever papers with journals not yet looked up appear. See
//! `trellis_core::journals` for what the number is.

use trellis_core::journals::{self, JournalImpact};

use crate::state::Trellis;

/// Journals looked up per batch; each takes one or two requests to OpenAlex.
const BATCH: usize = 12;
/// How long after a change to look, so an import of many papers is one pass.
const SETTLE: f64 = 2.0;
/// How long to wait after OpenAlex could not be reached, in seconds.
const RETRY: f64 = 10.0 * 60.0;

#[derive(Default)]
pub struct JournalLookups {
    running: bool,
    /// When to look next, in poll seconds.
    next: Option<f64>,
    offline_until: Option<f64>,
}

impl Trellis {
    /// Looks again shortly, after the library changed.
    pub fn journals_soon(&mut self) {
        let due = self.now + SETTLE;
        if self.journals.next.is_none_or(|n| n > due) {
            self.journals.next = Some(due);
        }
    }

    /// Starts a batch when one is due. Called from `poll`; returns when to
    /// call again.
    pub fn journals_tick(&mut self) -> Option<f64> {
        let next = self.journals.next?;
        if self.now < next || self.journals.running {
            return Some(next);
        }
        self.journals.next = None;
        if self.journals.offline_until.is_some_and(|t| self.now < t) {
            self.journals.next = self.journals.offline_until;
            return self.journals.next;
        }
        let now = chrono::Utc::now().timestamp();
        let wanted: Vec<(String, String)> = self
            .store
            .lib
            .journals_to_look_up(now)
            .into_iter()
            .take(BATCH)
            .collect();
        if wanted.is_empty() {
            return None;
        }
        self.journals.running = true;
        self.spawn(
            "journal impact",
            move || {
                let mut found: Vec<JournalImpact> = Vec::new();
                for (journal, doi) in wanted {
                    match journals::lookup(&doi, &journal) {
                        Ok(j) => found.push(j),
                        Err(journals::Unreachable) => return (found, true),
                    }
                }
                (found, false)
            },
            |s, (found, offline), _| {
                s.journals.running = false;
                if offline {
                    s.journals.offline_until = Some(s.now + RETRY);
                }
                if !found.is_empty() {
                    // Saving changes the library, which looks for the next batch.
                    s.mutate(|st| st.save_journal_metrics(&found));
                }
            },
        );
        None
    }
}
