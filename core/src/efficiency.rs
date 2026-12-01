//! The efficiency estimate: what a minute spent reviewing a card not yet due buys in long-run knowledge, relative to a review at the recall threshold (design section 15, "The indicator"; plan stage 4b). It is the model's estimate, from the part of the model the history cannot pin down, and every display of a number from it says so.
//!
//! **The table** (`efficiency_table_build`) is a per-card policy simulation over a grid of card states, built from the model alone as stage 0 of the indicator plan settled it (the scratch program `value-probe`, `learn.rs`: `stage0b_round`, `card_policy`, `ETab`).
//!
//! - *The grid* (`efficiency_grid`): a deck of `EfficiencyRecipe::deck_cards` new cards learned under the threshold rule of the scheduler before the paced one (each day one sitting at the same hour, or when the sitting before ends if that is later, running until nothing is on offer however long that takes: the due card of highest predicted recall first, a new card only when none is due and only up to the day's new cards, waiting at most one re-show gap for a card to come back; outcomes drawn from the model's own recall, a pass split into Hard, Good and Easy by the owner's shares by gap, a first showing's grade by the owner's first-showing shares; answer times the owner's mean seconds by grade). After the sittings of each of `EfficiencyRecipe::sample_days` every card's state joins a pool; the pool is binned 14 × 6 by (ln stability over 0.05 to 100 days, difficulty at 4, 6, 8, 9 and 9.5) and at most `EfficiencyRecipe::cell_states_max` states are kept per cell, each pooled state in pool order kept with probability `EfficiencyRecipe::cell_draw_share` while its cell has room.
//! - *The policies* (`efficiency_policy`): for each grid state and each recall `r` of `EFFICIENCY_RECALL_GRID`, the state is followed alone, freshly reviewed, for `EfficiencyRecipe::horizon_days` days with one sitting a day starting a day later, in which it is reviewed whenever its predicted recall is below `r` (again after each review once the re-show gap has passed, at most 60 times a sitting). Its knowledge (recall summed over the horizon, card-days) and minutes (at `EFFICIENCY_SECONDS_REVIEW` or `EFFICIENCY_SECONDS_SAME_DAY` by grade) are averaged over `EfficiencyRecipe::replicates` replicates with fixed draws.
//!
//! **The lookup** (`EfficiencyTable::slope_parts`): the `EFFICIENCY_NEIGHBOURS` grid states nearest a card in (ln S / 0.35, D / 1), weighted 1 / (distance + 0.1); the slope is the weighted sum of their knowledge differences over the weighted sum of their minute differences, across the recall grid from two steps below the card's predicted recall to one above, and there is none when the minute differences average less than `EFFICIENCY_MINUTES_DIFFERENCE_MIN`. **The reference minute** (`efficiency_reference`) is the same pooled slope at the recall threshold over a set of card states (the collection's, or for a small collection the table's own grid states: the session chooses); a card's efficiency is its slope divided by it, so 1 is as good as a review at the threshold.
//!
//! **The thresholds supported** are `EFFICIENCY_RECALL_THRESHOLD_RANGE`: a table is refused for any other (`EfficiencyKey::unsupported`).
//!
//! **Determinism.** Every draw is a hash of fixed seeds and indices (`efficiency_draw`), every order is by index, and each grid state's row is computed by itself, so the table is the same whatever the number of threads. It is the same on another machine only under the same floating-point maths: fsrs-rs works the model out in `f32` with `exp`, `ln` and `powf`, and the table's own `ln` (the place, the stability bin) is `f64`, all going to the platform's maths library, so on another platform (glibc against the MSVC runtime, say) the model's recalls may differ in their last bits, and with them the table's figures, by more should a draw or a bin boundary fall that close.
//!
//! **Where it lives.** In the index (`anki_index::AnkiIndex::efficiency_table_read`), a cache keyed by everything it depends on (`EfficiencyKey`); a table for another key is stale, and a missing, stale or unreadable one leaves efficiency unknown ("estimating"), never a stand-in value (`EfficiencyNotReady`).

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::history::{Grade, HistoryInstance, HistoryReview};
use crate::indicator::indicator_integrate;
use crate::model::{
    MODEL_DAY_MS, MODEL_DIFFICULTY_RANGE, MODEL_FSRS_REVISION, Model, ModelError, ModelState,
};

/// Bump whenever the simulation, the grid or what the table holds changes: a table built by another version is stale.
pub const EFFICIENCY_TABLE_VERSION: u32 = 1;

/// The recall thresholds each grid state's policy is simulated at.
pub const EFFICIENCY_RECALL_GRID: [f64; 16] = [
    0.30, 0.50, 0.60, 0.70, 0.75, 0.80, 0.82, 0.84, 0.85, 0.86, 0.88, 0.90, 0.92, 0.95, 0.97, 0.99,
];

/// The recall thresholds a table is built for, both ends included (on purpose: each end is a recall of the grid that a slope can be taken at): from the grid's lowest recall to its highest but one, the highest with a grid step above it, which a slope at the threshold reaches up to (`efficiency_bracket`). Above it the grid's deck reviews without end.
pub const EFFICIENCY_RECALL_THRESHOLD_RANGE: [f64; 2] = [
    EFFICIENCY_RECALL_GRID[0],
    EFFICIENCY_RECALL_GRID[EFFICIENCY_RECALL_GRID.len() - 2],
];

/// **[measured 2026-11-11, owner's log]** Mean answer seconds by grade (Again, Hard, Good, Easy) of Anki's Review rows, the reference times of a review a day or more after the one before. Fixed, so that the table does not change with every review; a card's own expected minutes use the live medians (`answer_time`).
pub const EFFICIENCY_SECONDS_REVIEW: [f64; 4] = [
    8.905131636048042,
    9.975237367021284,
    4.62035890671942,
    3.017858221838583,
];

/// **[measured 2026-11-11, owner's log]** The same of Anki's Relearning rows, for a review less than a day after the one before.
pub const EFFICIENCY_SECONDS_SAME_DAY: [f64; 4] = [
    7.973774317492412,
    9.076202985074632,
    3.8530916618245135,
    2.513176470588236,
];

/// **[measured 2026-11-11, owner's log]** The same of first showings (Anki's Learning rows that were a card's first), used only to time the grid's deck.
pub const EFFICIENCY_SECONDS_FIRST_SIGHT: [f64; 4] = [
    4.1736826783115015,
    2.24475,
    3.572224637681161,
    3.2593846153846155,
];

/// **[measured 2026-11-11, owner's log]** How 1,667 cards were graded at their first showing (Again, Hard, Good, Easy): the grid's deck draws first grades from these shares.
pub const EFFICIENCY_FIRST_SIGHT_COUNTS: [u64; 4] = [1374, 4, 276, 13];

/// **[measured 2026-11-11, owner's log]** How passes were split into Hard, Good and Easy, by the gap since the review before: under a day, under `EFFICIENCY_PASS_STRATA_DAYS[1]` days, longer.
pub const EFFICIENCY_PASS_COUNTS: [[u64; 3]; 3] =
    [[1425, 13122, 248], [1193, 11332, 3289], [14, 532, 1135]];

/// The gaps, in days, that separate the strata of `EFFICIENCY_PASS_COUNTS`.
pub const EFFICIENCY_PASS_STRATA_DAYS: [f64; 2] = [1.0, 21.0];

/// How many grid states a card's slope is taken over.
pub const EFFICIENCY_NEIGHBOURS: usize = 8;

/// The lookup's distance: ln stability over this, difficulty over `EFFICIENCY_DISTANCE_DIFFICULTY`.
pub const EFFICIENCY_DISTANCE_LN_STABILITY: f64 = 0.35;
pub const EFFICIENCY_DISTANCE_DIFFICULTY: f64 = 1.0;

/// A neighbour's weight is 1 / (distance + this).
pub const EFFICIENCY_WEIGHT_OFFSET: f64 = 0.1;

/// The least stability the lookup takes the log of, in days.
pub const EFFICIENCY_STABILITY_FLOOR_DAYS: f64 = 1e-4;

/// **[guess]** A slope needs its neighbours' minute differences to average more than this share of the minutes of a review graded Good (`EFFICIENCY_SECONDS_REVIEW`): less, and the knowledge it buys is the simulation's noise over next to no work.
pub const EFFICIENCY_MINUTES_DIFFERENCE_MIN_SHARE: f64 = 0.01;

/// The least average minute difference a slope is taken over (`EFFICIENCY_MINUTES_DIFFERENCE_MIN_SHARE`), in minutes.
pub const EFFICIENCY_MINUTES_DIFFERENCE_MIN: f64 =
    EFFICIENCY_MINUTES_DIFFERENCE_MIN_SHARE * EFFICIENCY_SECONDS_REVIEW[2] / 60.0;

/// The most reviews a policy sitting makes of its one card.
pub const EFFICIENCY_SITTING_REVIEWS_MAX: usize = 60;

/// The grid's bins of stability: this many, of equal width in ln stability between the two bounds (days), the outer ones open.
pub const EFFICIENCY_BINS_STABILITY: usize = 14;
pub const EFFICIENCY_BINS_STABILITY_DAYS: [f64; 2] = [0.05, 100.0];

/// The grid's bins of difficulty: the edges between them.
pub const EFFICIENCY_BINS_DIFFICULTY_EDGES: [f64; 5] = [4.0, 6.0, 8.0, 9.0, 9.5];

/// How a table is built. `EFFICIENCY_RECIPE` is the one the program uses; a test builds smaller ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EfficiencyRecipe {
    pub deck_cards: usize,
    /// Days of sittings.
    pub deck_days: i64,
    /// New cards a sitting may introduce, on each of the first `deck_new_days` days.
    pub deck_new_per_day: usize,
    pub deck_new_days: i64,
    pub deck_seed: u64,
    /// After the sittings of these days (0 is the first), the deck's states join the pool.
    pub sample_days: Vec<i64>,
    pub cell_states_max: usize,
    pub cell_draw_seed: u64,
    pub cell_draw_share: f64,
    pub replicates: u64,
    pub replicate_seed: u64,
    pub horizon_days: i64,
}

/// **[measured]** in simulation (stage 0 of the indicator plan, design section 15): the recipe whose table reproduced whole-collection results within 10% under the frozen fit; 64 replicates halved the run-to-run difference of 16 (a median relative difference in efficiency of 8%).
pub fn efficiency_recipe() -> EfficiencyRecipe {
    EfficiencyRecipe {
        deck_cards: 1500,
        deck_days: 400,
        deck_new_per_day: 30,
        deck_new_days: 50,
        deck_seed: 777,
        sample_days: vec![1, 3, 7, 15, 30, 60, 120, 240, 399],
        cell_states_max: 4,
        cell_draw_seed: 6,
        cell_draw_share: 0.3,
        replicates: 64,
        replicate_seed: 11,
        horizon_days: 365,
    }
}

/// The reference answer seconds a table is built with (`EFFICIENCY_SECONDS_REVIEW` and the rest).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EfficiencySeconds {
    pub review: [f64; 4],
    pub same_day: [f64; 4],
    pub first_sight: [f64; 4],
}

impl EfficiencySeconds {
    pub fn reference() -> EfficiencySeconds {
        EfficiencySeconds {
            review: EFFICIENCY_SECONDS_REVIEW,
            same_day: EFFICIENCY_SECONDS_SAME_DAY,
            first_sight: EFFICIENCY_SECONDS_FIRST_SIGHT,
        }
    }
}

/// Everything a table depends on: a table is ready only for the key it was built for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EfficiencyKey {
    /// The `model-fit` event of the model it simulates (the defaults have one too).
    pub model_fit_event_id: String,
    /// The fsrs-rs revision that ran the model (`model::MODEL_FSRS_REVISION`).
    pub fsrs_revision: String,
    /// The threshold of the grid's deck, and the one the reference minute is taken at.
    pub recall_threshold: f32,
    /// The re-show gap of the grid's deck and of the policies.
    pub reshow_gap_ms: i64,
    pub seconds: EfficiencySeconds,
    pub version: u32,
    pub recipe: EfficiencyRecipe,
}

impl EfficiencyKey {
    /// The key of a table built now by this version with `recipe`.
    pub fn new(
        model_fit_event_id: &str,
        recall_threshold: f32,
        reshow_gap_ms: i64,
        recipe: EfficiencyRecipe,
    ) -> EfficiencyKey {
        EfficiencyKey {
            model_fit_event_id: model_fit_event_id.to_string(),
            fsrs_revision: MODEL_FSRS_REVISION.to_string(),
            recall_threshold,
            reshow_gap_ms,
            seconds: EfficiencySeconds::reference(),
            version: EFFICIENCY_TABLE_VERSION,
            recipe,
        }
    }

    /// Why no table can be built for this key, if none can: its recall threshold is outside `EFFICIENCY_RECALL_THRESHOLD_RANGE`. Compared in `f32`, as the bracket is.
    pub fn unsupported(&self) -> Option<EfficiencyUnsupported> {
        let [low, high] = EFFICIENCY_RECALL_THRESHOLD_RANGE.map(|end| end as f32);
        // on purpose: both ends are supported (`EFFICIENCY_RECALL_THRESHOLD_RANGE`).
        (!(low..=high).contains(&self.recall_threshold)).then_some(
            EfficiencyUnsupported::RecallThreshold {
                threshold: self.recall_threshold,
            },
        )
    }
}

/// Why no efficiency table can be built for a key.
#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
pub enum EfficiencyUnsupported {
    #[error(
        "the efficiency table is built only for a recall threshold from {:.2} to {:.2}, and the threshold is {threshold}",
        EFFICIENCY_RECALL_THRESHOLD_RANGE[0],
        EFFICIENCY_RECALL_THRESHOLD_RANGE[1]
    )]
    RecallThreshold { threshold: f32 },
}

/// A part of an efficiency table's key, by its field (`EfficiencyKey`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EfficiencyKeyPart {
    ModelFit,
    FsrsRevision,
    RecallThreshold,
    ReshowGap,
    Seconds,
    Version,
    Recipe,
    /// A field this version does not have, by its name: the key was written by another version.
    Unknown(String),
}

impl EfficiencyKeyPart {
    fn of_field(name: &str) -> EfficiencyKeyPart {
        match name {
            "model_fit_event_id" => EfficiencyKeyPart::ModelFit,
            "fsrs_revision" => EfficiencyKeyPart::FsrsRevision,
            "recall_threshold" => EfficiencyKeyPart::RecallThreshold,
            "reshow_gap_ms" => EfficiencyKeyPart::ReshowGap,
            "seconds" => EfficiencyKeyPart::Seconds,
            "version" => EfficiencyKeyPart::Version,
            "recipe" => EfficiencyKeyPart::Recipe,
            other => EfficiencyKeyPart::Unknown(other.to_string()),
        }
    }
}

/// One grid state and what its policies came to: by `EFFICIENCY_RECALL_GRID`'s recalls, its mean knowledge over the horizon (card-days) and mean minutes.
#[derive(Clone, Debug, PartialEq)]
pub struct EfficiencyEntry {
    pub state: ModelState,
    pub knowledge: [f64; 16],
    pub minutes: [f64; 16],
}

/// The table: the grid's states in grid order, and the key it was built for.
#[derive(Clone, Debug, PartialEq)]
pub struct EfficiencyTable {
    key: EfficiencyKey,
    entries: Vec<EfficiencyEntry>,
    /// Each entry's place in the lookup's space (ln stability, difficulty), worked out once.
    places: Vec<(f64, f64)>,
}

/// A pooled slope's sums: weighted knowledge differences over weighted minute differences, and the weights.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EfficiencySlopeParts {
    pub knowledge: f64,
    pub minutes: f64,
    pub weight: f64,
}

impl EfficiencySlopeParts {
    /// Card-days per minute; None unless the minute differences average more than `EFFICIENCY_MINUTES_DIFFERENCE_MIN` (so never for fewer minutes at the higher recall, whose quotient would read as a slope of the wrong sign).
    pub fn slope(self) -> Option<f64> {
        (self.minutes > self.weight * EFFICIENCY_MINUTES_DIFFERENCE_MIN)
            .then(|| self.knowledge / self.minutes)
    }

    fn add(&mut self, other: EfficiencySlopeParts) {
        self.knowledge += other.knowledge;
        self.minutes += other.minutes;
        self.weight += other.weight;
    }
}

fn efficiency_place(state: &ModelState) -> (f64, f64) {
    (
        f64::from(state.stability())
            .max(EFFICIENCY_STABILITY_FLOOR_DAYS)
            .ln(),
        f64::from(state.difficulty()),
    )
}

/// The bracket of `EFFICIENCY_RECALL_GRID` a slope at `recall` is taken across: from two steps below the first grid recall at or above it to one step above, within the grid; a recall outside the grid is taken at its nearer end. Compared in `f32`, the model's own precision, so that a threshold of 0.85 is the grid's 0.85 and not the 0.8500000238 its widening to `f64` would give.
pub fn efficiency_bracket(recall: f32) -> (usize, usize) {
    let grid = EFFICIENCY_RECALL_GRID.map(|grid| grid as f32);
    let last = grid.len() - 1;
    let recall = recall.clamp(grid[0], grid[last]);
    let at = grid.iter().position(|&grid| grid >= recall).unwrap_or(last);
    (at.saturating_sub(2), (at + 1).min(last))
}

impl EfficiencyTable {
    /// A table of `entries` (at least one) built for `key`: every state one the model can hold (stabilities positive and finite, difficulty within `MODEL_DIFFICULTY_RANGE`), every knowledge and minutes finite and not negative.
    pub fn new(
        key: EfficiencyKey,
        entries: Vec<EfficiencyEntry>,
    ) -> Result<EfficiencyTable, EfficiencyError> {
        if entries.is_empty() {
            return Err(EfficiencyError::Empty);
        }
        let [difficulty_min, difficulty_max] = MODEL_DIFFICULTY_RANGE;
        for (index, entry) in entries.iter().enumerate() {
            let state = &entry.state;
            let state_valid = [state.stability(), state.stability_fast()]
                .iter()
                .all(|&stability| stability.is_finite() && stability > 0.0)
                // on purpose: the library holds difficulty to both ends included.
                && (difficulty_min..=difficulty_max).contains(&state.difficulty());
            let amounts_valid = entry
                .knowledge
                .iter()
                .chain(&entry.minutes)
                .all(|&value| value.is_finite() && value >= 0.0);
            if !(state_valid && amounts_valid) {
                return Err(EfficiencyError::EntryInvalid { index });
            }
        }
        let places = entries
            .iter()
            .map(|entry| efficiency_place(&entry.state))
            .collect();
        Ok(EfficiencyTable {
            key,
            entries,
            places,
        })
    }

    pub fn key(&self) -> &EfficiencyKey {
        &self.key
    }

    pub fn entries(&self) -> &[EfficiencyEntry] {
        &self.entries
    }

    /// The pooled slope's sums for a card in `state` whose predicted recall now is `recall` (see the module documentation). Nearest first, ties in grid order.
    pub fn slope_parts(&self, state: &ModelState, recall: f32) -> EfficiencySlopeParts {
        let (ln_stability, difficulty) = efficiency_place(state);
        // The nearest kept in order as the grid is walked, a partial selection: a card is looked up at every decision, and sorting the whole grid each time was most of a decision's cost.
        let before = |a: &(f64, usize), b: &(f64, usize)| {
            a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)) == std::cmp::Ordering::Less
        };
        let mut nearest = [(f64::INFINITY, usize::MAX); EFFICIENCY_NEIGHBOURS];
        let mut kept = 0;
        for (index, &(entry_ln_stability, entry_difficulty)) in self.places.iter().enumerate() {
            let along_stability =
                (ln_stability - entry_ln_stability) / EFFICIENCY_DISTANCE_LN_STABILITY;
            let along_difficulty = (difficulty - entry_difficulty) / EFFICIENCY_DISTANCE_DIFFICULTY;
            let candidate = (
                (along_stability.powi(2) + along_difficulty.powi(2)).sqrt(),
                index,
            );
            if kept == EFFICIENCY_NEIGHBOURS && !before(&candidate, &nearest[kept - 1]) {
                continue;
            }
            let at = nearest[..kept].partition_point(|kept| before(kept, &candidate));
            kept = (kept + 1).min(EFFICIENCY_NEIGHBOURS);
            nearest.copy_within(at..kept - 1, at + 1);
            nearest[at] = candidate;
        }
        let (below, above) = efficiency_bracket(recall);
        let mut parts = EfficiencySlopeParts::default();
        for &(distance, index) in &nearest[..kept] {
            let weight = 1.0 / (distance + EFFICIENCY_WEIGHT_OFFSET);
            let entry = &self.entries[index];
            parts.add(EfficiencySlopeParts {
                knowledge: weight * (entry.knowledge[above] - entry.knowledge[below]),
                minutes: weight * (entry.minutes[above] - entry.minutes[below]),
                weight,
            });
        }
        parts
    }

    /// The table for `key` from what the index holds (`stored`: nothing, or a stored table), or why there is none.
    pub fn read(
        stored: Option<&EfficiencyStored>,
        key: &EfficiencyKey,
    ) -> Result<EfficiencyTable, EfficiencyNotReady> {
        if let Some(reason) = key.unsupported() {
            return Err(EfficiencyNotReady::Unsupported { reason });
        }
        let Some(stored) = stored else {
            return Err(EfficiencyNotReady::Absent);
        };
        EfficiencyTable::from_stored(stored, key).map_err(|error| match error {
            EfficiencyError::StoredKeyOther { changes } => EfficiencyNotReady::Stale { changes },
            error => EfficiencyNotReady::Unreadable {
                detail: error.to_string(),
            },
        })
    }

    /// Reads a table built for `key` back from its stored form (`EfficiencyTable::stored`); refused if it was stored for another key.
    pub fn from_stored(
        stored: &EfficiencyStored,
        key: &EfficiencyKey,
    ) -> Result<EfficiencyTable, EfficiencyError> {
        let changes = key.changes_from(&stored.key)?;
        if !changes.is_empty() {
            return Err(EfficiencyError::StoredKeyOther { changes });
        }
        let entries: Vec<EfficiencyStoredEntry> =
            serde_json::from_str(&stored.entries).map_err(|error| {
                EfficiencyError::StoredUnreadable {
                    detail: error.to_string(),
                }
            })?;
        let entries = entries
            .into_iter()
            .map(|entry| EfficiencyEntry {
                state: ModelState::new(
                    f32::from_bits(entry.stability),
                    f32::from_bits(entry.difficulty),
                    f32::from_bits(entry.stability_fast),
                ),
                knowledge: entry.knowledge.map(f64::from_bits),
                minutes: entry.minutes.map(f64::from_bits),
            })
            .collect();
        EfficiencyTable::new(key.clone(), entries)
    }

    /// The table as the index stores it.
    pub fn stored(&self) -> Result<EfficiencyStored, EfficiencyError> {
        let entries: Vec<EfficiencyStoredEntry> = self
            .entries
            .iter()
            .map(|entry| EfficiencyStoredEntry {
                stability: entry.state.stability().to_bits(),
                difficulty: entry.state.difficulty().to_bits(),
                stability_fast: entry.state.stability_fast().to_bits(),
                knowledge: entry.knowledge.map(f64::to_bits),
                minutes: entry.minutes.map(f64::to_bits),
            })
            .collect();
        Ok(EfficiencyStored {
            key: self.key.stored()?,
            entries: serde_json::to_string(&entries).map_err(|error| {
                EfficiencyError::StoredUnreadable {
                    detail: error.to_string(),
                }
            })?,
        })
    }
}

impl EfficiencyKey {
    /// The key as JSON text, as a stored table records it. Serialising is exact and deterministic, so two keys match exactly when their texts do. A stored key is compared as text, never read back to compare (`EfficiencyKey::changes_from`): the text is what was stored, and it stays what decides even should a field's reading change.
    pub fn stored(&self) -> Result<String, EfficiencyError> {
        serde_json::to_string(self).map_err(|error| EfficiencyError::StoredUnreadable {
            detail: error.to_string(),
        })
    }

    /// The SHA-256, in lower-case hex, of the key as JSON text (`EfficiencyKey::stored`): what a review record names the table by (`event::EventSchedulerEfficiency`).
    pub fn digest(&self) -> Result<String, EfficiencyError> {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(self.stored()?.as_bytes());
        Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// The parts in which the key a table was stored with (`stored_key`, as `EfficiencyKey::stored` wrote it) differs from this one, by field name; a field is compared as the text each key holds for it, and one only one of them has differs. Empty when the stored table is this key's.
    pub fn changes_from(
        &self,
        stored_key: &str,
    ) -> Result<Vec<EfficiencyKeyPart>, EfficiencyError> {
        let fields = |text: &str| {
            serde_json::from_str::<BTreeMap<String, Box<RawValue>>>(text).map_err(|error| {
                EfficiencyError::StoredUnreadable {
                    detail: format!("its key: {error}"),
                }
            })
        };
        let ours = fields(&self.stored()?)?;
        let theirs = fields(stored_key)?;
        let names: BTreeSet<&String> = ours.keys().chain(theirs.keys()).collect();
        Ok(names
            .into_iter()
            .filter(|&name| {
                ours.get(name).map(|value| value.get()) != theirs.get(name).map(|value| value.get())
            })
            .map(|name| EfficiencyKeyPart::of_field(name))
            .collect())
    }
}

/// A table as the index stores it: its key as JSON text (`EfficiencyKey::stored`), and its entries as JSON with every number as its bit pattern, so that they read back exactly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EfficiencyStored {
    pub key: String,
    pub entries: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EfficiencyStoredEntry {
    stability: u32,
    difficulty: u32,
    stability_fast: u32,
    knowledge: [u64; 16],
    minutes: [u64; 16],
}

/// Why there is no table for a key.
#[derive(Clone, Debug, PartialEq)]
pub enum EfficiencyNotReady {
    /// None has been built (or the index was rebuilt since, missing, unreadable or of another version).
    Absent,
    /// The one there was built for another key: the parts that differ, in field order of their names.
    Stale { changes: Vec<EfficiencyKeyPart> },
    /// The one there cannot be read: why.
    Unreadable { detail: String },
    /// None can be built for the key: why.
    Unsupported { reason: EfficiencyUnsupported },
}

/// Where the table for a key stands in the index.
#[derive(Clone, Debug, PartialEq)]
pub enum EfficiencyStatus {
    /// Built for this key, with this many grid states.
    Ready {
        states: usize,
    },
    NotReady(EfficiencyNotReady),
}

impl EfficiencyStatus {
    /// The status of a table as read (`EfficiencyTable::read`).
    pub fn of(read: &Result<EfficiencyTable, EfficiencyNotReady>) -> EfficiencyStatus {
        match read {
            Ok(table) => EfficiencyStatus::Ready {
                states: table.entries().len(),
            },
            Err(not_ready) => EfficiencyStatus::NotReady(not_ready.clone()),
        }
    }
}

/// The reference minute: card-days per minute of a review at the recall threshold, pooled over a set of card states.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EfficiencyReference {
    pub card_days_per_minute: f64,
    /// The card states it was pooled over.
    pub states: usize,
}

/// Why a set of card states gives no reference minute.
#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
pub enum EfficiencyReferenceNone {
    #[error("there is nothing to pool it over")]
    Empty,
    /// The pooled minute differences, over `states` states, average `minutes_mean`, no more than `EFFICIENCY_MINUTES_DIFFERENCE_MIN`.
    #[error(
        "the reviews it is pooled over differ by {minutes_mean:.1e} minutes on average, too few to divide by"
    )]
    MinutesTooFew { states: usize, minutes_mean: f64 },
    /// The pooled slope over `states` states is `slope`, not positive (it would turn every efficiency's sign).
    #[error("it comes to {slope:.3} card-days a minute, not a positive number")]
    NotPositive { states: usize, slope: f64 },
}

/// The reference minute over `states` at `recall_threshold`, or why there is none.
pub fn efficiency_reference<'a>(
    table: &EfficiencyTable,
    states: impl IntoIterator<Item = &'a ModelState>,
    recall_threshold: f32,
) -> Result<EfficiencyReference, EfficiencyReferenceNone> {
    let mut pooled = EfficiencySlopeParts::default();
    let mut count = 0;
    for state in states {
        pooled.add(table.slope_parts(state, recall_threshold));
        count += 1;
    }
    if count == 0 {
        return Err(EfficiencyReferenceNone::Empty);
    }
    match pooled.slope() {
        None => Err(EfficiencyReferenceNone::MinutesTooFew {
            states: count,
            minutes_mean: pooled.minutes / pooled.weight,
        }),
        Some(slope) if slope > 0.0 && slope.is_finite() => Ok(EfficiencyReference {
            card_days_per_minute: slope,
            states: count,
        }),
        Some(slope) => Err(EfficiencyReferenceNone::NotPositive {
            states: count,
            slope,
        }),
    }
}

/// A card's efficiency: its slope over the reference minute; None when its slope cannot be taken, or the quotient is not a finite number (a reference minute so small that it overflows), as a value that is not one orders no card and cannot be recorded.
pub fn efficiency_of(
    table: &EfficiencyTable,
    reference: &EfficiencyReference,
    state: &ModelState,
    recall: f32,
) -> Option<f64> {
    table
        .slope_parts(state, recall)
        .slope()
        .map(|slope| slope / reference.card_days_per_minute)
        .filter(|efficiency| efficiency.is_finite())
}

// The simulation.

const EFFICIENCY_GRADES: [Grade; 4] = [Grade::Again, Grade::Hard, Grade::Good, Grade::Easy];

fn efficiency_splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A draw uniform in [0, 1) for item `item`'s `n`th review in stream `stream` under `seed`: a hash, so the same arguments always give the same draw, whatever else is drawn.
pub fn efficiency_draw(seed: u64, item: usize, n: u32, stream: u64) -> f64 {
    let hash = efficiency_splitmix(
        efficiency_splitmix(efficiency_splitmix(seed ^ 0xA5A5) ^ item as u64)
            ^ ((u64::from(n) << 8) | stream),
    );
    (hash >> 11) as f64 / (1u64 << 53) as f64
}

fn efficiency_shares(counts: &[u64]) -> Vec<f64> {
    let total = counts.iter().sum::<u64>() as f64;
    counts.iter().map(|&count| count as f64 / total).collect()
}

/// The simulation's fixed inputs, worked out once.
struct EfficiencySim<'a> {
    model: &'a Model,
    reshow_gap_ms: i64,
    seconds: EfficiencySeconds,
    first_sight: Vec<f64>,
    passes: [Vec<f64>; 3],
}

/// An elapsed time as the model takes it; an error if it is negative, which would mean the simulation's clock ran backwards.
fn efficiency_elapsed(elapsed_ms: i64) -> Result<u64, EfficiencyError> {
    u64::try_from(elapsed_ms).map_err(|_| EfficiencyError::ElapsedNegative { elapsed_ms })
}

impl EfficiencySim<'_> {
    fn recall(&self, state: &ModelState, elapsed_ms: i64) -> Result<f64, EfficiencyError> {
        Ok(f64::from(
            self.model.recall(state, efficiency_elapsed(elapsed_ms)?),
        ))
    }

    /// The grade of a review `elapsed_ms` after the last whose predicted recall is `recall`, for the draw `draw`: not recalled with probability `1 − recall`, a pass split by the owner's shares for the gap.
    fn grade(&self, draw: f64, recall: f64, elapsed_ms: i64) -> usize {
        if draw < 1.0 - recall {
            return 0;
        }
        let days = elapsed_ms as f64 / MODEL_DAY_MS as f64;
        let stratum = EFFICIENCY_PASS_STRATA_DAYS
            .iter()
            .position(|&edge| days < edge)
            .unwrap_or(EFFICIENCY_PASS_STRATA_DAYS.len());
        let shares = &self.passes[stratum];
        let within = (draw - (1.0 - recall)) / recall;
        if within < shares[0] {
            1
        } else if within < shares[0] + shares[1] {
            2
        } else {
            3
        }
    }

    /// The seconds of a review graded `grade` `elapsed_ms` after the last.
    fn seconds(&self, grade: usize, elapsed_ms: i64) -> f64 {
        if elapsed_ms < MODEL_DAY_MS {
            self.seconds.same_day[grade]
        } else {
            self.seconds.review[grade]
        }
    }

    fn after(
        &self,
        state: &ModelState,
        elapsed_ms: i64,
        grade: usize,
    ) -> Result<ModelState, EfficiencyError> {
        Ok(self.model.state_after(
            state,
            efficiency_elapsed(elapsed_ms)?,
            EFFICIENCY_GRADES[grade],
        )?)
    }

    /// Recall summed over `[from_ms, to_ms)` (card-days), for a card in `state` last reviewed at `last_ms`; 0 for an empty span.
    fn knowledge(&self, state: &ModelState, last_ms: i64, from_ms: i64, to_ms: i64) -> f64 {
        if to_ms <= from_ms {
            return 0.0;
        }
        let day = MODEL_DAY_MS as f64;
        let offset_days = (from_ms - last_ms) as f64 / day;
        indicator_integrate(
            |days| {
                let elapsed_ms = ((offset_days + days) * day).round() as u64;
                f64::from(self.model.recall(state, elapsed_ms))
            },
            (to_ms - from_ms) as f64 / day,
        )
    }
}

/// A card of the grid's deck that has been shown.
#[derive(Clone, Copy)]
struct EfficiencyDeckCard {
    state: ModelState,
    last_ms: i64,
    /// When it falls below the threshold; None if never within the model's horizon.
    due_ms: Option<i64>,
    reviews: u32,
}

/// The pool of the grid's deck (see the module documentation): its cards' states after the sittings of each sample day, in order. `on_answer` is told when each answer starts and ends.
fn efficiency_deck(
    model: &Model,
    key: &EfficiencyKey,
    mut on_answer: impl FnMut(i64, i64),
) -> Result<Vec<ModelState>, EfficiencyError> {
    if let Some(reason) = key.unsupported() {
        return Err(EfficiencyError::Unsupported(reason));
    }
    let sim = efficiency_sim(model, key);
    let recipe = &key.recipe;
    let threshold = key.recall_threshold;
    let gap_ms = key.reshow_gap_ms;
    let mut cards: Vec<Option<EfficiencyDeckCard>> = vec![None; recipe.deck_cards];
    let mut next_new = 0;
    let mut pool: Vec<ModelState> = Vec::new();
    let due_of =
        |state: &ModelState, last_ms: i64| model.crossing_time(state, threshold).moment_ms(last_ms);
    // When the sitting before ended: a sitting starts no sooner.
    let mut now_ms = 0;
    for day in 0..recipe.deck_days {
        let new_max = if day < recipe.deck_new_days {
            recipe.deck_new_per_day
        } else {
            0
        };
        let mut new_shown = 0;
        now_ms = now_ms.max(day * MODEL_DAY_MS);
        loop {
            // The due card out of its re-show gap with the highest predicted recall, ties to the lowest index.
            let mut best: Option<(f64, usize)> = None;
            for (index, card) in cards.iter().enumerate() {
                let Some(card) = card else { continue };
                if card.due_ms.is_some_and(|due_ms| due_ms <= now_ms)
                    && card.last_ms + gap_ms <= now_ms
                {
                    let recall = sim.recall(&card.state, now_ms - card.last_ms)?;
                    if best.is_none_or(|(highest, _)| recall > highest) {
                        best = Some((recall, index));
                    }
                }
            }
            let pick = match best {
                Some((_, index)) => Some(index),
                None if new_shown < new_max && next_new < cards.len() => {
                    next_new += 1;
                    new_shown += 1;
                    Some(next_new - 1)
                }
                None => None,
            };
            let Some(index) = pick else {
                // Wait for the next card to come back, at most one re-show gap.
                let next_ms = cards
                    .iter()
                    .flatten()
                    .filter_map(|card| card.due_ms.map(|due_ms| due_ms.max(card.last_ms + gap_ms)))
                    .filter(|&at_ms| at_ms > now_ms)
                    .min();
                match next_ms {
                    Some(at_ms) if at_ms <= now_ms + gap_ms => {
                        now_ms = at_ms;
                        continue;
                    }
                    _ => break,
                }
            };
            let seconds = match cards[index] {
                None => {
                    let draw = efficiency_draw(recipe.deck_seed, index, 0, 0);
                    let mut cumulative = 0.0;
                    let mut grade = 3;
                    for (candidate, share) in sim.first_sight.iter().enumerate() {
                        cumulative += share;
                        if draw < cumulative {
                            grade = candidate;
                            break;
                        }
                    }
                    let state = model.state(
                        HistoryInstance::new(HistoryReview {
                            time_ms: now_ms,
                            grade: EFFICIENCY_GRADES[grade],
                        })
                        .run(),
                    )?;
                    cards[index] = Some(EfficiencyDeckCard {
                        state,
                        last_ms: now_ms,
                        due_ms: due_of(&state, now_ms),
                        reviews: 1,
                    });
                    sim.seconds.first_sight[grade]
                }
                Some(card) => {
                    let elapsed_ms = now_ms - card.last_ms;
                    let recall = sim.recall(&card.state, elapsed_ms)?;
                    let grade = sim.grade(
                        efficiency_draw(recipe.deck_seed, index, card.reviews, 0),
                        recall,
                        elapsed_ms,
                    );
                    let state = sim.after(&card.state, elapsed_ms, grade)?;
                    cards[index] = Some(EfficiencyDeckCard {
                        state,
                        last_ms: now_ms,
                        due_ms: due_of(&state, now_ms),
                        reviews: card.reviews + 1,
                    });
                    sim.seconds(grade, elapsed_ms)
                }
            };
            let end_ms = now_ms + (seconds * 1000.0).round() as i64;
            on_answer(now_ms, end_ms);
            now_ms = end_ms;
        }
        if recipe.sample_days.contains(&day) {
            pool.extend(cards.iter().flatten().map(|card| card.state));
        }
    }
    Ok(pool)
}

/// The grid's states, in grid order (see the module documentation).
pub fn efficiency_grid(
    model: &Model,
    key: &EfficiencyKey,
) -> Result<Vec<ModelState>, EfficiencyError> {
    let pool = efficiency_deck(model, key, |_, _| {})?;
    let recipe = &key.recipe;
    let [low, high] = EFFICIENCY_BINS_STABILITY_DAYS;
    let bin_stability = |stability: f64| {
        ((stability.max(low).ln() - low.ln()) / (high.ln() - low.ln())
            * EFFICIENCY_BINS_STABILITY as f64)
            .floor()
            .clamp(0.0, (EFFICIENCY_BINS_STABILITY - 1) as f64) as usize
    };
    let bin_difficulty = |difficulty: f64| {
        EFFICIENCY_BINS_DIFFICULTY_EDGES
            .iter()
            .position(|&edge| difficulty < edge)
            .unwrap_or(EFFICIENCY_BINS_DIFFICULTY_EDGES.len())
    };
    let mut counts =
        vec![0usize; EFFICIENCY_BINS_STABILITY * (EFFICIENCY_BINS_DIFFICULTY_EDGES.len() + 1)];
    let mut grid = Vec::new();
    for (index, state) in pool.iter().enumerate() {
        let cell = bin_stability(f64::from(state.stability()))
            * (EFFICIENCY_BINS_DIFFICULTY_EDGES.len() + 1)
            + bin_difficulty(f64::from(state.difficulty()));
        if counts[cell] < recipe.cell_states_max
            && efficiency_draw(recipe.cell_draw_seed, index, 0, 3) < recipe.cell_draw_share
        {
            counts[cell] += 1;
            grid.push(*state);
        }
    }
    Ok(grid)
}

fn efficiency_sim<'a>(model: &'a Model, key: &EfficiencyKey) -> EfficiencySim<'a> {
    EfficiencySim {
        model,
        reshow_gap_ms: key.reshow_gap_ms,
        seconds: key.seconds.clone(),
        first_sight: efficiency_shares(&EFFICIENCY_FIRST_SIGHT_COUNTS),
        passes: EFFICIENCY_PASS_COUNTS.map(|counts| efficiency_shares(&counts)),
    }
}

/// The policy "review whenever predicted recall is below `recall`" for grid state `item` in `state`, freshly reviewed: mean knowledge (card-days) and minutes over the horizon (see the module documentation).
pub fn efficiency_policy(
    model: &Model,
    key: &EfficiencyKey,
    item: usize,
    state: &ModelState,
    recall: f64,
) -> Result<(f64, f64), EfficiencyError> {
    let sim = efficiency_sim(model, key);
    efficiency_policy_run(&sim, &key.recipe, item, state, recall)
}

fn efficiency_policy_run(
    sim: &EfficiencySim,
    recipe: &EfficiencyRecipe,
    item: usize,
    start: &ModelState,
    recall_below: f64,
) -> Result<(f64, f64), EfficiencyError> {
    let end_ms = recipe.horizon_days * MODEL_DAY_MS;
    let (mut knowledge_sum, mut minutes_sum) = (0.0, 0.0);
    for replicate in 0..recipe.replicates {
        let seed = recipe
            .replicate_seed
            .wrapping_mul(1_000_003)
            .wrapping_add(replicate);
        let mut state = *start;
        let mut last_ms = 0_i64;
        let mut reviews = 0_u32;
        let (mut knowledge, mut minutes) = (0.0, 0.0);
        let mut sitting_ms = MODEL_DAY_MS;
        while sitting_ms < end_ms {
            let mut now_ms = sitting_ms;
            for _ in 0..EFFICIENCY_SITTING_REVIEWS_MAX {
                if sim.recall(&state, now_ms - last_ms)? >= recall_below {
                    break;
                }
                if last_ms + sim.reshow_gap_ms > now_ms {
                    now_ms = last_ms + sim.reshow_gap_ms;
                    if sim.recall(&state, now_ms - last_ms)? >= recall_below {
                        break;
                    }
                }
                let elapsed_ms = now_ms - last_ms;
                let recall = sim.recall(&state, elapsed_ms)?;
                let grade = sim.grade(efficiency_draw(seed, item, reviews, 0), recall, elapsed_ms);
                let seconds = sim.seconds(grade, elapsed_ms);
                knowledge += sim.knowledge(&state, last_ms, last_ms, now_ms.min(end_ms));
                state = sim.after(&state, elapsed_ms, grade)?;
                last_ms = now_ms;
                reviews += 1;
                if now_ms < end_ms {
                    minutes += seconds / 60.0;
                }
                now_ms += (seconds * 1000.0).round() as i64;
            }
            sitting_ms += MODEL_DAY_MS;
        }
        knowledge += sim.knowledge(&state, last_ms, last_ms, end_ms);
        knowledge_sum += knowledge;
        minutes_sum += minutes;
    }
    let replicates = recipe.replicates as f64;
    Ok((knowledge_sum / replicates, minutes_sum / replicates))
}

/// Builds the table for `key` from `model` on `threads` threads (see the module documentation): the same table whatever the number of threads. Every thread it spawns calls `worker_start` before any work: the caller's per-thread setup, such as a priority the platform does not pass on to new threads.
pub fn efficiency_table_build(
    model: &Model,
    key: EfficiencyKey,
    threads: NonZeroUsize,
    worker_start: &(dyn Fn() + Sync),
) -> Result<EfficiencyTable, EfficiencyError> {
    if key.recipe.replicates == 0 {
        return Err(EfficiencyError::Empty);
    }
    // Refused by the grid for a key it does not support.
    let grid = efficiency_grid(model, &key)?;
    let sim = efficiency_sim(model, &key);
    let next = AtomicUsize::new(0);
    let rows: Mutex<Vec<Option<Result<EfficiencyEntry, EfficiencyError>>>> =
        Mutex::new(vec![None; grid.len()]);
    std::thread::scope(|scope| {
        for _ in 0..threads.get().min(grid.len().max(1)) {
            scope.spawn(|| {
                worker_start();
                loop {
                    let item = next.fetch_add(1, Ordering::Relaxed);
                    let Some(state) = grid.get(item) else { break };
                    let row = efficiency_row(&sim, &key.recipe, item, state);
                    // A poisoned lock means another worker panicked; the scope re-raises that panic.
                    if let Ok(mut rows) = rows.lock() {
                        rows[item] = Some(row);
                    }
                }
            });
        }
    });
    let rows = rows
        .into_inner()
        .map_err(|_| EfficiencyError::WorkerPanicked)?;
    let entries = rows
        .into_iter()
        .map(|row| row.unwrap_or(Err(EfficiencyError::WorkerPanicked)))
        .collect::<Result<Vec<EfficiencyEntry>, EfficiencyError>>()?;
    EfficiencyTable::new(key, entries)
}

fn efficiency_row(
    sim: &EfficiencySim,
    recipe: &EfficiencyRecipe,
    item: usize,
    state: &ModelState,
) -> Result<EfficiencyEntry, EfficiencyError> {
    let mut knowledge = [0.0; 16];
    let mut minutes = [0.0; 16];
    for (index, &recall) in EFFICIENCY_RECALL_GRID.iter().enumerate() {
        (knowledge[index], minutes[index]) =
            efficiency_policy_run(sim, recipe, item, state, recall)?;
    }
    Ok(EfficiencyEntry {
        state: *state,
        knowledge,
        minutes,
    })
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EfficiencyError {
    #[error("the table has no grid states")]
    Empty,
    #[error("grid state {index} holds a number that is not finite")]
    EntryInvalid { index: usize },
    #[error("the stored table cannot be read: {detail}")]
    StoredUnreadable { detail: String },
    #[error("the stored table was built for another key")]
    StoredKeyOther { changes: Vec<EfficiencyKeyPart> },
    #[error("{0}")]
    Unsupported(EfficiencyUnsupported),
    #[error("the model gave no next state: {0}")]
    Model(#[from] ModelError),
    #[error("internal error: a simulated review came {elapsed_ms} ms before the one before it")]
    ElapsedNegative { elapsed_ms: i64 },
    #[error("internal error: a worker building the table stopped")]
    WorkerPanicked,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MODEL_DEFAULT_PARAMETERS;

    /// A table over a grid of states with many ties in distance, each entry's amounts telling it apart.
    fn table_tied() -> EfficiencyTable {
        let mut entries = Vec::new();
        for stability in [1.0_f32, 2.0, 4.0, 8.0, 16.0] {
            for difficulty in [2.0_f32, 4.0, 6.0, 8.0] {
                let index = entries.len() as f64;
                entries.push(EfficiencyEntry {
                    state: ModelState::new(stability, difficulty, stability),
                    knowledge: std::array::from_fn(|at| index * 10.0 + at as f64),
                    minutes: std::array::from_fn(|at| index + at as f64 * 0.5),
                });
            }
        }
        EfficiencyTable::new(
            EfficiencyKey::new("test", 0.85, 60_000, efficiency_recipe()),
            entries,
        )
        .unwrap()
    }

    #[test]
    fn the_lookup_takes_the_nearest_states_as_a_full_sort_would() {
        let table = table_tied();
        for state in [
            ModelState::new(2.0, 4.0, 2.0),
            ModelState::new(2.828, 5.0, 2.828),
            ModelState::new(0.01, 9.0, 0.01),
            ModelState::new(100.0, 1.0, 100.0),
        ] {
            let (ln_stability, difficulty) = efficiency_place(&state);
            let mut sorted: Vec<(f64, usize)> = table
                .places
                .iter()
                .enumerate()
                .map(|(index, &(s, d))| {
                    let along_s = (ln_stability - s) / EFFICIENCY_DISTANCE_LN_STABILITY;
                    let along_d = (difficulty - d) / EFFICIENCY_DISTANCE_DIFFICULTY;
                    ((along_s.powi(2) + along_d.powi(2)).sqrt(), index)
                })
                .collect();
            sorted.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let (below, above) = efficiency_bracket(0.9);
            let mut expected = EfficiencySlopeParts::default();
            for &(distance, index) in sorted.iter().take(EFFICIENCY_NEIGHBOURS) {
                let weight = 1.0 / (distance + EFFICIENCY_WEIGHT_OFFSET);
                let entry = &table.entries[index];
                expected.add(EfficiencySlopeParts {
                    knowledge: weight * (entry.knowledge[above] - entry.knowledge[below]),
                    minutes: weight * (entry.minutes[above] - entry.minutes[below]),
                    weight,
                });
            }
            assert_eq!(table.slope_parts(&state, 0.9), expected, "{state:?}");
        }
    }

    #[test]
    fn an_efficiency_that_overflows_is_none() {
        let table = table_tied();
        let state = ModelState::new(2.0, 4.0, 2.0);
        let reference = |card_days_per_minute| EfficiencyReference {
            card_days_per_minute,
            states: 1,
        };
        assert!(efficiency_of(&table, &reference(1.0), &state, 0.9).is_some_and(f64::is_finite));
        assert_eq!(
            efficiency_of(&table, &reference(f64::MIN_POSITIVE / 1e10), &state, 0.9),
            None
        );
    }

    #[test]
    fn a_review_before_the_one_before_is_an_error_not_a_review_at_no_interval() {
        let model = Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap();
        let key = EfficiencyKey::new("test", 0.85, 60_000, efficiency_recipe());
        let sim = efficiency_sim(&model, &key);
        let state = ModelState::new(5.0, 5.0, 5.0);
        let negative = Err(EfficiencyError::ElapsedNegative { elapsed_ms: -1 });
        assert_eq!(sim.recall(&state, -1), negative);
        assert_eq!(sim.after(&state, -1, 2), negative.map(|_: f64| state));
        assert!(sim.recall(&state, 0).is_ok() && sim.after(&state, 0, 2).is_ok());
    }

    /// The answers the grid's deck gives under `key`, in order: when each starts and ends.
    fn answers(key: &EfficiencyKey) -> Vec<(i64, i64)> {
        let model = Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap();
        let mut answers = Vec::new();
        efficiency_deck(&model, key, |start_ms, end_ms| {
            answers.push((start_ms, end_ms))
        })
        .unwrap();
        answers
    }

    #[test]
    fn a_sitting_that_overruns_its_day_runs_on_and_the_next_starts_after_it() {
        let mut key = EfficiencyKey::new(
            "test",
            0.85,
            60_000,
            EfficiencyRecipe {
                deck_cards: 4,
                deck_days: 3,
                deck_new_per_day: 3,
                deck_new_days: 3,
                sample_days: vec![2],
                ..efficiency_recipe()
            },
        );
        // Each first showing takes 0.6 days: the first sitting shows three cards and ends on the second day, whose sitting has the fourth to show.
        key.seconds.first_sight = [0.6 * MODEL_DAY_MS as f64 / 1000.0; 4];
        let overrun = answers(&key);
        assert!(
            overrun[..3]
                .iter()
                .all(|&(start_ms, _)| start_ms < MODEL_DAY_MS + 1)
        );
        assert!(overrun[2].1 > MODEL_DAY_MS, "{overrun:?}");
        // No answer starts before the one before it has ended, so time never runs backwards.
        assert!(overrun.len() > 3, "{overrun:?}");
        for pair in overrun.windows(2) {
            assert!(pair[1].0 >= pair[0].1, "{overrun:?}");
        }
        // And under the program's recipe, every sitting starts at its day's start or after the last.
        let program = answers(&EfficiencyKey::new(
            "test",
            0.85,
            60_000,
            efficiency_recipe(),
        ));
        for pair in program.windows(2) {
            assert!(pair[1].0 >= pair[0].1);
        }
    }
}
