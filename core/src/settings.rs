//! The scheduler's settings: the latest usable `settings` event, or the defaults when there is none. Every review records the values it was scheduled with, so a default is never implicit in the log. A settings event with values this version's scheduler refuses (a later version may allow them) is skipped and reported, and the one before it stays in force.

use crate::event::{EventClient, EventSettings};
use crate::event_ledger::EventLedger;
use crate::scheduler::SchedulerThreshold;

/// **[guess]** The owner's Anki target is 0.90, and the model is overconfident near there (design section 7).
pub const SETTINGS_RECALL_THRESHOLD_DEFAULT: f32 = 0.85;

/// **[guess]** A minute keeps a failed card from coming straight back.
pub const SETTINGS_RESHOW_GAP_MS_DEFAULT: i64 = 60_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub recall_threshold: f32,
    pub reshow_gap_ms: i64,
    /// The settings event they come from; None for the defaults.
    pub event_id: Option<String>,
}

/// An event of the log this version skips, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventUnusable {
    pub event_id: String,
    pub reason: String,
}

impl Settings {
    pub fn current(ledger: &EventLedger) -> Settings {
        ledger
            .settings
            .iter()
            .rev()
            .find(|entry| Settings::usable(&entry.payload).is_ok())
            .map_or(
                Settings {
                    recall_threshold: SETTINGS_RECALL_THRESHOLD_DEFAULT,
                    reshow_gap_ms: SETTINGS_RESHOW_GAP_MS_DEFAULT,
                    event_id: None,
                },
                |entry| Settings {
                    recall_threshold: entry.payload.recall_threshold,
                    reshow_gap_ms: entry.payload.reshow_gap_ms,
                    event_id: Some(entry.event_id.clone()),
                },
            )
    }

    /// Settings events this version skips, in log order.
    pub fn unusable(ledger: &EventLedger) -> Vec<EventUnusable> {
        ledger
            .settings
            .iter()
            .filter_map(|entry| {
                Settings::usable(&entry.payload)
                    .err()
                    .map(|reason| EventUnusable {
                        event_id: entry.event_id.clone(),
                        reason,
                    })
            })
            .collect()
    }

    fn usable(settings: &EventSettings) -> Result<SchedulerThreshold, String> {
        SchedulerThreshold::new(settings.recall_threshold, settings.reshow_gap_ms)
            .map_err(|error| error.to_string())
    }

    pub fn scheduler(&self) -> SchedulerThreshold {
        SchedulerThreshold::new(self.recall_threshold, self.reshow_gap_ms)
            .expect("only usable settings are in force, and the defaults are in range")
    }

    pub(crate) fn event(&self) -> EventSettings {
        EventSettings {
            recall_threshold: self.recall_threshold,
            reshow_gap_ms: self.reshow_gap_ms,
            client: None::<EventClient>,
            extra: Default::default(),
        }
    }
}
