//! The settings: per group, the values of the latest settings event this version can use for that group, or the defaults when there is none. Every review records the scheduler's values it was scheduled with, so a default is never implicit in the log.
//!
//! **Groups.** The settings fall in two groups checked apart: the scheduler's (the recall threshold, the re-show gap and how the confirmation delay is chosen) and the rest: the usefulness indicator's, and when the app refits the model by itself, which every count of reviews passes, so that it never makes an event's other values unusable. A settings event whose values for one group this version refuses (a later version may allow them) is reported, and for that group only the values before it stay in force; its values for the other group are used if they pass. So an indicator value this version cannot use never discards the scheduler's settings.
//!
//! **Absent fields.** A field a settings event leaves out (one written before the field existed) means this version's default.
//!
//! **Checks.** `Settings::scheduler_check` and `indicator_check` decide what the reader uses; the writer applies both and, through `write_check`, bounds of its own that the reader does not enforce (a later version may write larger values).
//!
//! **One table.** `settings_table!` below is the one list of the settings: `Settings`, `SettingsChange`, the defaults, the mapping to and from `EventSettings` and the named values (`Settings::values`, `SETTINGS_NAMES`) are built from it. `EventSettings`, the CLI's flags and the app's DTOs, which cannot be built from it, are pinned to it by tests that set each name.

use crate::event::{EventClient, EventLearningConfirm, EventSettings};
use crate::event_ledger::EventLedger;
use crate::scheduler::{SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES, SchedulerPaced};

/// **[guess]** The owner's Anki target is 0.90, and the model is overconfident near there (design section 7).
pub const SETTINGS_RECALL_THRESHOLD_DEFAULT: f32 = 0.85;

/// **[guess]** A minute keeps a failed card from coming straight back. It is also how long a learner waits before it is shown again (`scheduler::SchedulerPhase::Learning`).
pub const SETTINGS_RESHOW_GAP_MS_DEFAULT: i64 = 60_000;

/// The confirmation delay is an experiment until the owner decides otherwise (design section 15, "Decisions for the build").
pub const SETTINGS_LEARNING_CONFIRM_DEFAULT: EventLearningConfirm =
    EventLearningConfirm::Randomised;

/// The owner's choices for the usefulness indicator (design section 15, "The indicator").
pub const SETTINGS_AMOUNT_MIN_MINUTES_DEFAULT: f64 = 2.0;
pub const SETTINGS_AMOUNT_MAX_MINUTES_DEFAULT: f64 = 30.0;
pub const SETTINGS_URGENT_REFERENCE_MULTIPLE_DEFAULT: f64 = 1.5;
pub const SETTINGS_DAILY_TARGET_MINUTES_DEFAULT: f64 = 20.0;
pub const SETTINGS_EFFICIENCY_GOOD_DEFAULT: f64 = 0.9;
pub const SETTINGS_EFFICIENCY_FAIR_DEFAULT: f64 = 0.7;
pub const SETTINGS_EFFICIENCY_LOW_DEFAULT: f64 = 0.4;

/// **[guess]** About ten days of the owner's reviews (53 Anki rows a day in the last 60 days, design section 15): often enough that the model follows the history, rarely enough that the fit in use does not change every few days by chance (each refit can switch between near-equal fits, which the damping only partly prevents).
pub const SETTINGS_REFIT_AFTER_REVIEWS_DEFAULT: u64 = 500;

/// The most minutes this writer writes for an amount of work: a day.
pub const SETTINGS_MINUTES_WRITE_MAX: f64 = 1_440.0;

macro_rules! settings_table {
    (
        scheduler { $($(#[$scheduler_meta:meta])* $scheduler:ident: $scheduler_type:ty = $scheduler_default:expr,)* }
        scheduler_added { $($(#[$added_meta:meta])* $added:ident: $added_type:ty = $added_default:expr,)* }
        indicator { $($(#[$indicator_meta:meta])* $indicator:ident: $indicator_type:ty = $indicator_default:expr,)* }
    ) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct Settings {
            $($(#[$scheduler_meta])* pub $scheduler: $scheduler_type,)*
            $($(#[$added_meta])* pub $added: $added_type,)*
            $($(#[$indicator_meta])* pub $indicator: $indicator_type,)*
            /// The settings event the scheduler's values come from; None for the defaults.
            pub scheduler_event_id: Option<String>,
            /// The settings event the indicator's values come from; None for the defaults.
            pub indicator_event_id: Option<String>,
        }

        /// New values for some settings; each one given replaces the one in force, the rest stay.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct SettingsChange {
            $(pub $scheduler: Option<$scheduler_type>,)*
            $(pub $added: Option<$added_type>,)*
            $(pub $indicator: Option<$indicator_type>,)*
        }

        /// Every setting's name, as `EventSettings`, the CLI's flags and the app's DTOs spell it, in table order.
        pub const SETTINGS_NAMES: &[&str] = &[$(stringify!($scheduler),)* $(stringify!($added),)* $(stringify!($indicator),)*];

        impl Settings {
            pub fn defaults() -> Settings {
                Settings {
                    $($scheduler: $scheduler_default,)*
                    $($added: $added_default,)*
                    $($indicator: $indicator_default,)*
                    scheduler_event_id: None,
                    indicator_event_id: None,
                }
            }

            /// These settings with the scheduler's values an event states, a value added later that it leaves out taking this version's default.
            fn scheduler_from(&self, event: &EventSettings) -> Settings {
                Settings {
                    $($scheduler: event.$scheduler,)*
                    $($added: event.$added.clone().unwrap_or($added_default),)*
                    ..self.clone()
                }
            }

            /// These settings with the indicator's values an event states, a value it leaves out taking this version's default.
            fn indicator_from(&self, event: &EventSettings) -> Settings {
                Settings {
                    $($indicator: event.$indicator.unwrap_or($indicator_default),)*
                    ..self.clone()
                }
            }

            /// These settings with `change` applied; not checked, and no longer those of any event.
            pub fn changed(&self, change: &SettingsChange) -> Settings {
                Settings {
                    $($scheduler: change.$scheduler.unwrap_or(self.$scheduler),)*
                    $($added: change.$added.clone().unwrap_or_else(|| self.$added.clone()),)*
                    $($indicator: change.$indicator.unwrap_or(self.$indicator),)*
                    scheduler_event_id: None,
                    indicator_event_id: None,
                }
            }

            /// The event stating these settings in full.
            pub(crate) fn event(&self) -> EventSettings {
                EventSettings {
                    $($scheduler: self.$scheduler,)*
                    $($added: Some(self.$added.clone()),)*
                    $($indicator: Some(self.$indicator),)*
                    client: None::<EventClient>,
                    extra: Default::default(),
                }
            }

            /// Every setting's name and value, as text, in table order.
            pub fn values(&self) -> Vec<(&'static str, String)> {
                vec![
                    $((stringify!($scheduler), self.$scheduler.to_string()),)*
                    $((stringify!($added), self.$added.to_string()),)*
                    $((stringify!($indicator), self.$indicator.to_string()),)*
                ]
            }
        }
    };
}

settings_table! {
    scheduler {
        recall_threshold: f32 = SETTINGS_RECALL_THRESHOLD_DEFAULT,
        reshow_gap_ms: i64 = SETTINGS_RESHOW_GAP_MS_DEFAULT,
    }
    scheduler_added {
        /// How a new card's confirmation delay is chosen: randomised per card, or fixed. The setting in force at each decision governs; under `randomised` a card's delay is its own draw (`scheduler::scheduler_confirm_draw`), so it is the same each time the setting is `randomised`.
        learning_confirm: EventLearningConfirm = SETTINGS_LEARNING_CONFIRM_DEFAULT,
    }
    indicator {
        /// The least amount of work, in minutes, worth sitting down for.
        amount_min_minutes: f64 = SETTINGS_AMOUNT_MIN_MINUTES_DEFAULT,
        /// More memory-saving work than this waiting, in minutes, means work now.
        amount_max_minutes: f64 = SETTINGS_AMOUNT_MAX_MINUTES_DEFAULT,
        /// The urgent cut-off for memory saved per minute, as a multiple of the indicator's reference rate.
        urgent_reference_multiple: f64 = SETTINGS_URGENT_REFERENCE_MULTIPLE_DEFAULT,
        /// Study minutes per rolling 24 hours; 0 for no new cards by themselves.
        daily_target_minutes: f64 = SETTINGS_DAILY_TARGET_MINUTES_DEFAULT,
        /// The cut-offs of the model's estimate of work efficiency: good above fair above low.
        efficiency_good: f64 = SETTINGS_EFFICIENCY_GOOD_DEFAULT,
        efficiency_fair: f64 = SETTINGS_EFFICIENCY_FAIR_DEFAULT,
        efficiency_low: f64 = SETTINGS_EFFICIENCY_LOW_DEFAULT,
        /// How many reviews the last fit attempt did not see (`model_source::model_refit_due`) make the app refit the model by itself; 0 for no refits, though a first fit is still made while no fitted model is in use.
        refit_after_reviews: u64 = SETTINGS_REFIT_AFTER_REVIEWS_DEFAULT,
    }
}

impl SettingsChange {
    pub fn is_empty(&self) -> bool {
        *self == SettingsChange::default()
    }
}

/// An event of the log this version skips, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventUnusable {
    pub event_id: String,
    pub reason: String,
}

impl Settings {
    /// Whether this version's scheduler can use the scheduler's values.
    pub fn scheduler_check(&self) -> Result<(), String> {
        SchedulerPaced::new(self.recall_threshold, self.reshow_gap_ms)
            .map_err(|error| error.to_string())?;
        self.learning_confirm.known()
    }

    /// Whether this version can use the indicator's values.
    pub fn indicator_check(&self) -> Result<(), String> {
        for (what, minutes) in self.indicator_minutes() {
            if !(minutes.is_finite() && minutes > 0.0) {
                return Err(format!(
                    "{what} must be a positive number of minutes, got {minutes}"
                ));
            }
        }
        // No target is a target of 0: no new cards by themselves.
        let target = self.daily_target_minutes;
        if !(target.is_finite() && target >= 0.0) {
            return Err(format!(
                "the target daily work must be 0 or a positive number of minutes, got {target}"
            ));
        }
        if self.amount_min_minutes > self.amount_max_minutes {
            return Err(format!(
                "the minimum amount ({} minutes) must not exceed the maximum ({} minutes)",
                self.amount_min_minutes, self.amount_max_minutes
            ));
        }
        let multiple = self.urgent_reference_multiple;
        if !(multiple.is_finite() && multiple > 0.0) {
            return Err(format!(
                "the urgent cut-off must be a positive multiple of the reference, got {multiple}"
            ));
        }
        let (good, fair, low) = (
            self.efficiency_good,
            self.efficiency_fair,
            self.efficiency_low,
        );
        if !(good.is_finite() && 0.0 < low && low < fair && fair < good) {
            return Err(format!(
                "the efficiency cut-offs must be above 0 and rise from low to fair to good, got low {low}, fair {fair}, good {good}"
            ));
        }
        Ok(())
    }

    /// What this version writes: values both groups can use, within the writer's own bounds.
    pub fn write_check(&self) -> Result<(), String> {
        self.scheduler_check()?;
        self.indicator_check()?;
        let target = self.daily_target_minutes;
        if target > 0.0 && target < SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES {
            return Err(format!(
                "the target daily work must be 0 (no new cards by themselves) or at least {SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES} minutes, a new card's first day; got {target}"
            ));
        }
        if target > SETTINGS_MINUTES_WRITE_MAX {
            return Err(format!(
                "the target daily work must be at most {SETTINGS_MINUTES_WRITE_MAX} minutes (a day), got {target}"
            ));
        }
        for (what, minutes) in self.indicator_minutes() {
            if minutes > SETTINGS_MINUTES_WRITE_MAX {
                return Err(format!(
                    "{what} must be at most {SETTINGS_MINUTES_WRITE_MAX} minutes (a day), got {minutes}"
                ));
            }
        }
        Ok(())
    }

    fn indicator_minutes(&self) -> [(&'static str, f64); 2] {
        [
            ("the minimum amount", self.amount_min_minutes),
            ("the maximum amount", self.amount_max_minutes),
        ]
    }

    /// The settings an event states in full, as this version's writer would write them: checked as the writer checks.
    pub(crate) fn from_event_written(event: &EventSettings) -> Result<Settings, String> {
        let settings = Settings::defaults()
            .scheduler_from(event)
            .indicator_from(event);
        settings.write_check()?;
        Ok(settings)
    }

    /// The settings in force after the log's settings events, and the events (with why) whose values this version skips: each group from the latest event whose values for it this version can use.
    fn read(ledger: &EventLedger) -> (Settings, Vec<EventUnusable>) {
        let mut settings = Settings::defaults();
        let mut unusable = Vec::new();
        for entry in &ledger.settings {
            let event_id = Some(entry.event_id.clone());
            let scheduler = settings.scheduler_from(&entry.payload);
            match scheduler.scheduler_check() {
                Ok(()) => {
                    settings = Settings {
                        scheduler_event_id: event_id.clone(),
                        ..scheduler
                    }
                }
                Err(reason) => unusable.push(EventUnusable {
                    event_id: entry.event_id.clone(),
                    reason: format!("its scheduler values are not used: {reason}"),
                }),
            }
            let indicator = settings.indicator_from(&entry.payload);
            match indicator.indicator_check() {
                Ok(()) => {
                    settings = Settings {
                        indicator_event_id: event_id,
                        ..indicator
                    }
                }
                Err(reason) => unusable.push(EventUnusable {
                    event_id: entry.event_id.clone(),
                    reason: format!("its indicator values are not used: {reason}"),
                }),
            }
        }
        (settings, unusable)
    }

    pub fn current(ledger: &EventLedger) -> Settings {
        Settings::read(ledger).0
    }

    /// Settings events this version skips, wholly or for one group, in log order.
    pub fn unusable(ledger: &EventLedger) -> Vec<EventUnusable> {
        Settings::read(ledger).1
    }

    pub fn scheduler(&self) -> SchedulerPaced {
        SchedulerPaced::new(self.recall_threshold, self.reshow_gap_ms)
            .expect("only usable settings are in force, and the defaults are in range")
    }
}
