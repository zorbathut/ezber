//! The review session: an in-memory state machine over a `Store` that picks cards with the scheduler, takes the front end's steps through a review, and appends the review events.
//!
//! **Live state.** Built on first use from the log and the index: the model in use, the settings, the store's device id (which a card's confirmation-delay draw is made from), for every eligible card (see `deck_handover`) its history inputs, how its answer stands in its home deck in the latest import (`guessable::GuessableShare`), its memory state with the threshold crossing for the current threshold (cached, so a decision only evaluates each card's recall now), the failure whose lapse return is pending if it has one, where it stands in its first day, when it was last shown and its new-card order, the study that can still count against the day's target (`study::StudyLog`), the efficiency table for the model and settings in use as the index holds it (`efficiency`; read when the live state is built, so building one drops the live state), and the log's showings (`card_history::CardShowing`) since the earliest pending failure, from which each pending return's count of other showings is worked out at each decision (none are kept while no return is pending; a correction that makes an earlier failure pending reads them from the log again). A card whose history cannot be used is left out of decisions and reported (in each decision's `cards_excluded` and in `status`); it never stops the others. A review, correction or abandonment this session appends updates just that card and, for a showing, the list of showings, when it sorts after everything the log held (`event_ledger::EventOrder::append`; otherwise the live state is dropped, as below); anything else this session appends (an import, a handover, settings, a model) drops the live state, which is rebuilt from the log on next use. The live state is only ever a cache of the log: `live_verify` compares it with a fresh build.
//!
//! **Steps.** `review_next` or `review_new` puts a card up (its question); then `review_shown` (the question frame has loaded), `review_reveal` (which gives the answer) and either `review_grade`, or, after a stuck press, `review_continue`. `review_abandon` takes a card down. A step out of order is `Error::SessionTransition`, and nothing is written for it. Each step that can carry focus lapses carries those since the previous step; nothing a step is given is dropped (a step that would have to drop something is refused).
//!
//! **Writing.** A review is written when it ends: at the grade, at the continue after a stuck press, or, for a stuck press, at abandoning the card; an abandonment otherwise writes a `review-abandoned`. Each writing step builds its event from copies, changes the session only after the append succeeded (a failed append leaves the step to be retried), and once the append has succeeded never fails: if bringing the live state up to date fails, the live state is dropped and rebuilt from the log on next use, and the outcome (`SessionWritten`) says so.
//!
//! **Times.** The front end passes its own stamps (`shown_ms` and so on); the core adds its clock's reading when each step arrives. The scheduler and the model use the core's clock only (see `card_history` for how a clock stepping back is handled).
//!
//! **Corrections.** Any review's grade, guess mark or both can be corrected, by its event id, graded or stuck, at any time and in any state; the latest correction in the fold wins. A stuck press is never a guess, so setting or clearing a mark needs a grade in force, given before or in the same correction. A correction that makes or unmakes a lapse of a card's last review starts or ends its pending return, counted from the review's place in the fold. `review_last` gives the latest review this session wrote, and `review_previous` what is needed to show that card again for an undo; both are in memory only, so after a restart there is none.
//!
//! **Changes while a card is up** (an import, a handover, settings, a model): allowed. The card stays up and can be finished; its review records the decision as it was made and the content as it was shown; the next decision uses the change.
//!
//! Nothing is written until a review ends or a card is abandoned: a process that ends with a card up writes nothing for it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::anki_index::IndexMedia;
use crate::anki_read::{ANKI_CARD_KIND_NEW, AnkiCard};
use crate::anki_render::anki_card_render;
use crate::answer_time::{AnswerSeconds, AnswerTimes};
use crate::card_browse::{
    CardBrowseDetail, CardBrowseEntry, CardBrowseField, CardBrowseFound, CardBrowseIndex,
    CardBrowseJob, CardBrowsePrediction, CardBrowseRendered, CardBrowseReview, CardBrowseRow,
    CardBrowseSource, CardBrowseState, CardBrowseStatus, browse_text_short,
};
use crate::card_history::{
    CardInputs, CardNotice, CardProblem, CardShowing, card_showings, collection_inputs,
    fit_instances, reviews_card,
};
use crate::deck_cost::{
    DECK_COST_SHRINK_CARDS, DeckCost, DeckCostCard, deck_cost_card, deck_costs,
};
use crate::deck_handover::{
    CardEligibility, CardLeft, Conflict, ConflictKind, DeckSummary, cards_eligibility,
    cards_left_find, deck_handover_event, decks_missing_find, decks_summary,
};
use crate::deck_import::{
    DeckImportOptions, DeckImportStale, DeckImportStored, deck_imports_stale,
};
use crate::efficiency::{
    EfficiencyError, EfficiencyKey, EfficiencyNotReady, EfficiencyRecipe, EfficiencyReference,
    EfficiencyReferenceNone, EfficiencyStatus, EfficiencyTable, efficiency_of, efficiency_recipe,
    efficiency_reference, efficiency_table_build,
};
use crate::event::{
    EVENT_CANDIDATES_TIER_MAX, EVENT_INTAKE_DECKS_MAX, EVENT_NEW_NEXT_MAX, EventAssignmentArm,
    EventAssignmentExperiment, EventCardContent, EventEfficiencyReference, EventFocusLapse,
    EventImport, EventIndicatorLevel, EventIndicatorMinimum, EventIndicatorReference,
    EventLearningConfirm, EventModelFit, EventModelFitKept, EventModelSource, EventPayload,
    EventResponseMode, EventRevealButton, EventReview, EventReviewAbandoned, EventReviewCorrection,
    EventSchedulerAnomaly, EventSchedulerAnomalyKind, EventSchedulerAssignment,
    EventSchedulerCandidate, EventSchedulerDueOrder, EventSchedulerEfficiency,
    EventSchedulerExcluded, EventSchedulerGuessable, EventSchedulerIndicator,
    EventSchedulerIntakeCost, EventSchedulerIntakeCostRule, EventSchedulerIntakeDeck,
    EventSchedulerIntakeStudy, EventSchedulerNewCard, EventSchedulerOfferedCounts,
    EventSchedulerPick, EventSchedulerReason, EventSchedulerRecord, card_id_anki,
    card_id_anki_parse,
};
use crate::event_ledger::{
    EventLater, EventLedger, EventNotInForce, EventOrder, LedgerEntry, LedgerUnreadable,
};
use crate::guessable::{GuessableRule, GuessableShare, guessable_first_sight, guessable_kind};
use crate::history::{
    Grade, HistoryInForce, HistoryInstance, HistoryLearning, HistoryResponse, HistoryRowRole,
    history_row_role, shuhari_in_force,
};
use crate::indicator::{
    INDICATOR_DECK_RATE_DAYS, INDICATOR_REFERENCE_COLLECTION_MIN, Indicator, IndicatorCrossing,
    IndicatorDeckIntake, IndicatorEfficiencyInput, IndicatorInput, IndicatorLevel, IndicatorMemory,
    IndicatorMinimum, IndicatorReference, IndicatorReferenceKind, IndicatorReferenceUnknown,
    IndicatorSettings, indicator_crossing, indicator_read, indicator_reference,
};
use crate::media::MediaResolver;
use crate::model::{
    MODEL_DAY_MS, MODEL_FIT_SEEDS_MAX, Model, ModelCrossing, ModelError, ModelFit, ModelFitBest,
    ModelItems, ModelState, model_fit,
};
use crate::model_fingerprint::{ModelChange, ModelFingerprint, model_change, model_fingerprint};
use crate::model_source::{
    ModelFitDecided, ModelFitEvent, ModelFitIncumbent, ModelFitRequest, ModelInUse, ModelRefitDue,
    ModelRefitInput, ModelRefitSince, import_rows_changed, model_default_event, model_fit_decide,
    model_fit_incumbent, model_fit_items, model_frozen_event, model_refit_due, reviews_after,
    reviews_unseen,
};
use crate::scheduler::{
    SCHEDULER_AHEAD_RECALL_MAX, SCHEDULER_CONFIRM_ARM_PROBABILITY, SCHEDULER_LAPSE_RETURN_MS,
    SCHEDULER_LAPSE_RETURN_SHOWINGS, SCHEDULER_LEARNING_HOLD_MS,
    SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES, SCHEDULER_NEW_CARD_FIRST_DAY_MS, SCHEDULER_PACED_NAME,
    SchedulerAnomaly, SchedulerAnomalyKind, SchedulerAsk, SchedulerCard, SchedulerChoice,
    SchedulerConfirmArm, SchedulerDecision, SchedulerEfficiency, SchedulerIntake,
    SchedulerIntakeCost, SchedulerMemory, SchedulerNothing, SchedulerOffer, SchedulerPaced,
    SchedulerPhase, SchedulerPick, SchedulerReason, SchedulerRecall, SchedulerSurvey,
    SchedulerTier, scheduler_confirm_draw,
};
use crate::settings::{EventUnusable, Settings, SettingsChange};
use crate::store::{
    AnkiImportPrepared, AnkiImportReplace, AnkiImported, DeckImportDone, DeckImported,
    EventsMerged, Store,
};
use crate::store_event::{EventRecord, EventWire};
use crate::study::{STUDY_SHOWING_MAX_MS, StudyCounted, StudyLog, StudyShowing};
use crate::template::{CardSide, MediaBase, html_text_line};
use crate::{Error, ErrorUser};

/// A card's memory with its threshold crossing for one threshold (the live one) worked out once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MemoryCached {
    pub state: ModelState,
    pub threshold: f32,
    pub crossing: ModelCrossing,
}

impl MemoryCached {
    fn new(model: &Model, state: ModelState, threshold: f32) -> MemoryCached {
        MemoryCached {
            state,
            threshold,
            crossing: model.crossing_time(&state, threshold),
        }
    }
}

/// The model as the scheduler reads it, answering a crossing from the cache when it is for the threshold the cache holds, and working it out for any other threshold.
struct RecallCached<'a> {
    model: &'a Model,
}

impl SchedulerRecall for RecallCached<'_> {
    type State = MemoryCached;

    fn recall(&self, state: &MemoryCached, elapsed_ms: u64) -> f32 {
        self.model.recall(&state.state, elapsed_ms)
    }

    fn crossing(&self, state: &MemoryCached, threshold: f32) -> ModelCrossing {
        if threshold == state.threshold {
            state.crossing
        } else {
            self.model.crossing_time(&state.state, threshold)
        }
    }
}

/// The efficiency table and reference minute as the scheduler reads them (`efficiency::efficiency_of`).
struct EfficiencyCached<'a> {
    table: &'a EfficiencyTable,
    reference: EfficiencyReference,
}

impl SchedulerEfficiency for EfficiencyCached<'_> {
    type State = MemoryCached;

    fn efficiency(&self, state: &MemoryCached, predicted_recall: f32) -> Option<f64> {
        efficiency_of(self.table, &self.reference, &state.state, predicted_recall)
    }
}

/// What the live state knows of a card with an open learning run.
#[derive(Clone, Debug, PartialEq)]
struct LiveMemory {
    cached: MemoryCached,
    last_review_ms: i64,
    /// The place in the fold of the card's last review, when that is a failure since a lapse whose return is pending (`history::HistoryCard::failure_since_lapse`).
    failure_place: Option<i64>,
    /// Where the card stands in its first day, if it is in one.
    learning: Option<HistoryLearning>,
    /// When its open learning run began: when it was introduced, or introduced again after a reset.
    first_review_ms: i64,
    /// Its open run was passed on first sight and never failed on a later day (`guessable::guessable_first_sight`): the half of the guessable kind its history decides. Decisions add the half its answer does (`Live::scheduler_cards`).
    first_sight: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct LiveCard {
    inputs: CardInputs,
    /// The memory the scheduler uses (None for a card without an open learning run), or why the card's history cannot be used.
    memory: Result<Option<LiveMemory>, String>,
    new_order: i64,
    /// Its home deck.
    deck_id: i64,
    /// How its answer stands in its home deck in the latest import; None when it has no answer (`anki_index::AnkiIndex::card_answer_shares`).
    answer_share: Option<GuessableShare>,
    /// Its learning runs counted toward its home deck's first-day figure (`deck_cost`), worked out with its memory.
    first_day: DeckCostCard,
    /// What a review would be worth when it next comes due (`indicator::indicator_crossing`), for a card past its first day that comes due within the model's horizon: the reference rate is taken over these. Worked out with its memory, so that a decision never works it out. When it cannot be worked out, why: the card is still scheduled, only left out of the reference (`SessionStatus::cards_unreferenced`).
    crossing: Result<Option<IndicatorCrossing>, String>,
}

struct Live {
    model: ModelInUse,
    settings: Settings,
    scheduler: SchedulerPaced,
    device_id: String,
    /// Eligible cards by Anki id.
    cards: BTreeMap<i64, LiveCard>,
    /// The card of every review event of an Anki card in the log, by review event id.
    review_cards: HashMap<String, i64>,
    /// The showings in the log after the earliest pending return's failure (`Live::showings_after`), in fold order; none while no return is pending. Only these can count towards a return.
    showings: Vec<CardShowing>,
    /// The study of the log, which counts against the day's target as `study_counted` says.
    study: StudyLog,
    /// Which study counts against the day's target: the session's (`Session::study_counted_set`).
    study_counted: StudyCounted,
    /// Which cards are of the guessable kind: the session's (`Session::guessable_rule_set`).
    guessable_rule: GuessableRule,
    /// What the intake charges for a new card's first day: the session's (`Session::intake_cost_set`).
    intake_cost: SchedulerIntakeCost,
    /// Each card's first assignment to the confirmation-delay experiment in the log, its arm and draw (`card_assignments`).
    assignments: BTreeMap<i64, (SchedulerConfirmArm, f64)>,
    /// Where the next event appended to the log will sort, so that one this session writes can be taken in place.
    order: EventOrder,
    /// The owner's answer times, the expected answer seconds they give, and the indicator's reference rate under them over the cards' `crossing`s: worked out again after each change to a card or to the answer times, never at a decision (`Live::reference_refresh`).
    answer_times: AnswerTimes,
    answer: AnswerSeconds,
    reference: IndicatorReference,
    /// The names of the eligible cards' home decks, by id.
    deck_names: BTreeMap<i64, String>,
    /// Each home deck's first-day figure over its eligible cards (`deck_cost`), by deck id: worked out again with the reference rate after each change to a card (`Live::reference_refresh`), never at a decision.
    deck_costs: BTreeMap<i64, DeckCost>,
    /// The efficiency table for the model and settings in use, read from the index when the live state is built, with the reference minute (`LiveEfficiency`).
    efficiency: LiveEfficiency,
}

/// The efficiency table as the live state holds it.
#[derive(Clone, Debug, PartialEq)]
enum LiveEfficiency {
    /// Not ready for the model and settings in use, and why.
    NotReady(EfficiencyNotReady),
    /// Ready, with what a review of each of its grid states would be worth when it comes due (`indicator::indicator_crossing`), for a reference rate the collection is too small to give.
    Ready {
        table: Box<EfficiencyTable>,
        grid_crossings: Vec<IndicatorCrossing>,
        /// The reference minute over the cards as they now stand: worked out again with the reference rate (`Live::reference_refresh`).
        minute: LiveMinute,
    },
}

/// The reference minute of efficiency, or why there is none, and what it was taken over.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LiveMinute {
    kind: IndicatorReferenceKind,
    minute: Result<EfficiencyReference, EfficiencyReferenceNone>,
}

/// The reference minute over the collection's card `states` at `threshold`, or, with fewer than `INDICATOR_REFERENCE_COLLECTION_MIN` of them, over `table`'s grid states when they give one.
fn live_minute(table: &EfficiencyTable, states: &[&ModelState], threshold: f32) -> LiveMinute {
    let collection = LiveMinute {
        kind: IndicatorReferenceKind::Collection,
        minute: efficiency_reference(table, states.iter().copied(), threshold),
    };
    if states.len() >= INDICATOR_REFERENCE_COLLECTION_MIN {
        return collection;
    }
    let grid = table.entries().iter().map(|entry| &entry.state);
    match efficiency_reference(table, grid, threshold) {
        Ok(reference) => LiveMinute {
            kind: IndicatorReferenceKind::ModelGrid {
                collection_cards: states.len(),
            },
            minute: Ok(reference),
        },
        // The grid gives none: the collection's own stands, and says why if it has none either.
        Err(_) => collection,
    }
}

/// The key of the efficiency table for `model` and `settings`, built with `recipe`.
fn efficiency_key(
    model: &ModelInUse,
    settings: &Settings,
    recipe: &EfficiencyRecipe,
) -> EfficiencyKey {
    EfficiencyKey::new(
        &model.entry.event_id,
        settings.recall_threshold,
        settings.reshow_gap_ms,
        recipe.clone(),
    )
}

/// The efficiency table for `key` from `store`'s index, or why there is none.
fn efficiency_read(
    store: &mut Store,
    key: &EfficiencyKey,
) -> Result<Result<EfficiencyTable, EfficiencyNotReady>, Error> {
    let stored = store.index()?.efficiency_table_read()?;
    Ok(EfficiencyTable::read(stored.as_ref(), key))
}

/// The table for `key` from `store`'s index, as the live state holds it.
fn live_efficiency(
    store: &mut Store,
    model: &Model,
    key: &EfficiencyKey,
) -> Result<LiveEfficiency, Error> {
    let table = match efficiency_read(store, key)? {
        Ok(table) => table,
        Err(not_ready) => return Ok(LiveEfficiency::NotReady(not_ready)),
    };
    let mut grid_crossings = Vec::new();
    for entry in table.entries() {
        let crossing = model.crossing_time(&entry.state, key.recall_threshold);
        match indicator_crossing(model, &entry.state, 0, crossing, key.reshow_gap_ms) {
            Ok(Some(crossing)) => grid_crossings.push(crossing),
            // A state that never comes due within the model's horizon has no value then, as a card's has none.
            Ok(None) => {}
            Err(error) => {
                return Ok(LiveEfficiency::NotReady(EfficiencyNotReady::Unreadable {
                    detail: format!(
                        "a grid state's value when it comes due cannot be worked out: {error}"
                    ),
                }));
            }
        }
    }
    Ok(LiveEfficiency::Ready {
        table: Box::new(table),
        grid_crossings,
        // Worked out by `Live::reference_refresh` as the live state is built.
        minute: LiveMinute {
            kind: IndicatorReferenceKind::Collection,
            minute: Err(EfficiencyReferenceNone::Empty),
        },
    })
}

/// The confirmation-delay arm of a record's assignment: its arm and draw, when it is to that experiment, names an arm this version knows and states a draw that puts the card in it (as our writer requires); None otherwise, so an assignment some other writer made inconsistently is passed over.
fn assignment_arm(record: &EventSchedulerRecord) -> Option<(SchedulerConfirmArm, f64)> {
    let assignment = record.assignment.as_ref()?;
    if assignment.experiment != Some(EventAssignmentExperiment::LearningConfirmDelay) {
        return None;
    }
    let draw = assignment.draw?;
    let arm = SchedulerConfirmArm::ALL
        .into_iter()
        .find(|arm| assignment.arm == Some(EventAssignmentArm::from(*arm)))?;
    (SchedulerConfirmArm::of_draw(draw) == arm).then_some((arm, draw))
}

/// Every card's first assignment to the confirmation-delay experiment, by place in the fold, from reviews and abandonments alike.
fn card_assignments(ledger: &EventLedger) -> BTreeMap<i64, (SchedulerConfirmArm, f64)> {
    let mut records: Vec<(i64, &str, &EventSchedulerRecord)> = ledger
        .reviews
        .iter()
        .map(|entry| {
            (
                entry.place,
                entry.payload.card_id.as_str(),
                &entry.payload.scheduler,
            )
        })
        .chain(ledger.abandoned.iter().map(|entry| {
            (
                entry.place,
                entry.payload.card_id.as_str(),
                &entry.payload.scheduler,
            )
        }))
        .collect();
    records.sort_by_key(|(place, _, _)| *place);
    let mut assignments = BTreeMap::new();
    for (_, card_id, record) in records {
        if let (Ok(card_id), Some(arm)) = (card_id_anki_parse(card_id), assignment_arm(record)) {
            assignments.entry(card_id).or_insert(arm);
        }
    }
    assignments
}

/// The open learning run of every eligible card whose history can be used: the cards a projected workload is over.
fn eligible_current(
    eligibility: &BTreeMap<i64, CardEligibility>,
    inputs: &BTreeMap<i64, CardInputs>,
) -> Vec<HistoryInstance> {
    eligibility
        .iter()
        .filter(|(_, eligibility)| **eligibility == CardEligibility::Eligible)
        .filter_map(|(card_id, _)| {
            // A card whose history cannot be used is reported among the excluded cards (in status, decisions and fits).
            let history = inputs.get(card_id)?.history(*card_id).ok()?;
            history.current().cloned()
        })
        .collect()
}

/// New cards are offered in Anki's new-card order (`due` of a card Anki has as new); a card without a learning run that Anki does not have as new comes after them, by id.
fn new_order(card: &AnkiCard) -> i64 {
    if card.kind == ANKI_CARD_KIND_NEW {
        card.due
    } else {
        i64::MAX
    }
}

fn memory_of(
    model: &Model,
    threshold: f32,
    card_id: i64,
    inputs: &CardInputs,
) -> Result<Option<LiveMemory>, String> {
    let history = inputs.history(card_id).map_err(|problem| problem.reason)?;
    let Some(instance) = history.current() else {
        return Ok(None);
    };
    let state = model
        .state(instance.run())
        .map_err(|error| error.to_string())?;
    Ok(Some(LiveMemory {
        cached: MemoryCached::new(model, state, threshold),
        last_review_ms: instance.last_review_ms(),
        failure_place: history.failure_since_lapse().map(|failure| failure.place),
        learning: history.learning(),
        first_review_ms: instance.reviews()[0].time_ms,
        first_sight: guessable_first_sight(instance),
    }))
}

/// A card's memory and its `LiveCard::crossing`, each with why it cannot be worked out: a card without a memory is left out of scheduling, one with a memory but no crossing only out of the reference rate.
fn card_memory(
    model: &Model,
    settings: &Settings,
    card_id: i64,
    inputs: &CardInputs,
) -> (
    Result<Option<LiveMemory>, String>,
    Result<Option<IndicatorCrossing>, String>,
) {
    let memory = memory_of(model, settings.recall_threshold, card_id, inputs);
    let crossing = crossing_of(model, settings.reshow_gap_ms, &memory);
    (memory, crossing)
}

/// A card's `LiveCard::crossing`: for one past its first day, what a review would be worth when it next comes due under the live settings.
fn crossing_of(
    model: &Model,
    reshow_gap_ms: i64,
    memory: &Result<Option<LiveMemory>, String>,
) -> Result<Option<IndicatorCrossing>, String> {
    let Ok(Some(memory)) = memory else {
        return Ok(None);
    };
    if memory.learning.is_some() {
        return Ok(None);
    }
    indicator_crossing(
        model,
        &memory.cached.state,
        memory.last_review_ms,
        memory.cached.crossing,
        reshow_gap_ms,
    )
    .map_err(|error| format!("its value when it comes due cannot be worked out: {error}"))
}

/// Showings of cards other than `card_id` after the place `place` in the fold, counted up to the number that brings a lapse back.
fn showings_since(showings: &[CardShowing], place: i64, card_id: i64) -> u64 {
    let start = showings.partition_point(|showing| showing.place <= place);
    showings[start..]
        .iter()
        .filter(|showing| showing.card_id != Some(card_id))
        .take(SCHEDULER_LAPSE_RETURN_SHOWINGS as usize)
        .count() as u64
}

impl Live {
    fn build(
        store: &mut Store,
        recipe: &EfficiencyRecipe,
        study_counted: StudyCounted,
        guessable_rule: GuessableRule,
        intake_cost: SchedulerIntakeCost,
    ) -> Result<Live, Error> {
        if store.index()?.import_latest()?.is_none() {
            return Err(ErrorUser::ImportNone.into());
        }
        let mut collected = collection_inputs(store)?;
        let model = ModelInUse::required(&collected.ledger)?;
        let settings = Settings::current(&collected.ledger);
        let scheduler = settings.scheduler();
        let eligibility = cards_eligibility(store.index()?, &collected.ledger)?;
        let answer_shares = store.index()?.card_answer_shares()?;
        let decks: BTreeMap<i64, String> = store
            .index()?
            .decks()?
            .into_iter()
            .map(|deck| (deck.id, deck.name_human()))
            .collect();
        // Before the eligible cards' inputs are moved out below.
        let answer_times = AnswerTimes::from_log(
            &collected.revlog,
            &collected.ledger,
            &collected.inputs.cards,
        );
        let mut deck_names = BTreeMap::new();
        let mut cards = BTreeMap::new();
        for card in &collected.cards {
            if eligibility.get(&card.id) != Some(&CardEligibility::Eligible) {
                continue;
            }
            let deck_id = card.deck_home();
            let name = decks.get(&deck_id).ok_or_else(|| {
                Error::Internal(format!(
                    "eligible card {} is in deck {deck_id}, which the index does not have",
                    card.id
                ))
            })?;
            deck_names.insert(deck_id, name.clone());
            let inputs = collected.inputs.cards.remove(&card.id).unwrap_or_default();
            let answer_share = answer_shares.get(&card.id).copied();
            let (memory, crossing) = card_memory(&model.model, &settings, card.id, &inputs);
            cards.insert(
                card.id,
                LiveCard {
                    first_day: deck_cost_card(card.id, &inputs),
                    inputs,
                    memory,
                    new_order: new_order(card),
                    deck_id,
                    answer_share,
                    crossing,
                },
            );
        }
        let answer = answer_times.seconds();
        let efficiency = live_efficiency(
            store,
            &model.model,
            &efficiency_key(&model, &settings, recipe),
        )?;
        let mut live = Live {
            device_id: store.device_id().to_string(),
            review_cards: reviews_card(&collected.ledger),
            showings: Vec::new(),
            study: StudyLog::from_ledger(&collected.ledger),
            study_counted,
            guessable_rule,
            intake_cost,
            assignments: card_assignments(&collected.ledger),
            order: collected.ledger.order.clone(),
            model,
            settings,
            scheduler,
            cards,
            answer_times,
            answer,
            reference: IndicatorReference::Unknown {
                cards: 0,
                kind: IndicatorReferenceKind::Collection,
                why: IndicatorReferenceUnknown::TooFew,
            },
            deck_names,
            deck_costs: BTreeMap::new(),
            efficiency,
        };
        live.showings_keep(card_showings(&collected.ledger));
        live.reference_refresh();
        Ok(live)
    }

    /// The expected answer seconds, the decks' first-day figures, the reference rate and the reference minute of efficiency, from the answer times and the cards as they now stand.
    fn reference_refresh(&mut self) {
        self.answer = self.answer_times.seconds();
        self.deck_costs = deck_costs(
            self.cards
                .values()
                .map(|card| (card.deck_id, &card.first_day)),
        );
        let collection: Vec<&IndicatorCrossing> = self
            .cards
            .values()
            .filter_map(|card| card.crossing.as_ref().ok()?.as_ref())
            .collect();
        let collection_reference = indicator_reference(
            collection.iter().copied(),
            &self.answer,
            IndicatorReferenceKind::Collection,
        );
        self.reference = match &self.efficiency {
            LiveEfficiency::Ready { grid_crossings, .. }
                if collection.len() < INDICATOR_REFERENCE_COLLECTION_MIN =>
            {
                match indicator_reference(
                    grid_crossings,
                    &self.answer,
                    IndicatorReferenceKind::ModelGrid {
                        collection_cards: collection.len(),
                    },
                ) {
                    known @ IndicatorReference::Known { .. } => known,
                    // The grid gives none: the collection's own stands, and says why if it has none either.
                    IndicatorReference::Unknown { .. } => collection_reference,
                }
            }
            _ => collection_reference,
        };
        let threshold = self.settings.recall_threshold;
        if let LiveEfficiency::Ready { table, minute, .. } = &mut self.efficiency {
            let states: Vec<&ModelState> = self
                .cards
                .values()
                .filter_map(|card| Some(&card.memory.as_ref().ok()?.as_ref()?.cached.state))
                .collect();
            *minute = live_minute(table, &states, threshold);
        }
    }

    /// The efficiency table and reference minute decisions estimate efficiency by, when both are there.
    fn efficiency_cached(&self) -> Option<EfficiencyCached<'_>> {
        match &self.efficiency {
            LiveEfficiency::Ready {
                table,
                minute:
                    LiveMinute {
                        minute: Ok(reference),
                        ..
                    },
                ..
            } => Some(EfficiencyCached {
                table,
                reference: *reference,
            }),
            LiveEfficiency::Ready { .. } | LiveEfficiency::NotReady(_) => None,
        }
    }

    /// What a record keeps of the efficiency table a decision read and the estimate it made with it; None when no table was ready. The table's key is named whenever it was ready, as its grid may have given the reference rate even with no reference minute.
    fn efficiency_record(
        &self,
        pick: &SchedulerPick,
    ) -> Result<Option<EventSchedulerEfficiency>, Error> {
        let LiveEfficiency::Ready { table, minute, .. } = &self.efficiency else {
            return Ok(None);
        };
        let reference = minute.minute.ok();
        Ok(Some(EventSchedulerEfficiency {
            table_key_sha256: Some(table.key().digest().map_err(|error| {
                Error::Internal(format!("the efficiency table's key: {error}"))
            })?),
            table_version: Some(table.key().version),
            reference: reference.map(|reference| reference.card_days_per_minute),
            reference_kind: reference.map(|_| match minute.kind {
                IndicatorReferenceKind::Collection => EventEfficiencyReference::Collection,
                IndicatorReferenceKind::ModelGrid { .. } => EventEfficiencyReference::ModelGrid,
            }),
            reference_states: reference.map(|reference| reference.states as u64),
            card: pick.offer.efficiency(),
            extra: Default::default(),
        }))
    }

    /// What the indicator says for `survey`, the scheduler's own choice at its moment, read against `minimum`.
    fn indicator(
        &self,
        survey: &SchedulerSurvey,
        minimum: IndicatorMinimum,
    ) -> Result<Indicator, Error> {
        let mut memories = Vec::new();
        for offered in &survey.offered {
            if offered.offer.reason().tier() != SchedulerTier::Due {
                continue;
            }
            let card_id = card_id_anki_parse(&offered.card_id).map_err(Error::Internal)?;
            let memory = self
                .cards
                .get(&card_id)
                .and_then(|card| card.memory.as_ref().ok()?.as_ref())
                .ok_or_else(|| {
                    Error::Internal(format!("card {card_id} is on offer as due with no memory"))
                })?;
            let due_since_ms = memory
                .cached
                .crossing
                .moment_ms(memory.last_review_ms)
                .ok_or_else(|| {
                    Error::Internal(format!(
                        "card {card_id} is on offer as due but never falls below the threshold"
                    ))
                })?;
            memories.push(IndicatorMemory {
                card_id: offered.card_id.clone(),
                state: memory.cached.state,
                last_review_ms: memory.last_review_ms,
                due_since_ms,
            });
        }
        let recent_after_ms = survey
            .now_ms
            .saturating_sub(INDICATOR_DECK_RATE_DAYS * MODEL_DAY_MS);
        let deck_costs = &self.deck_costs;
        let mut decks: BTreeMap<i64, IndicatorDeckIntake> = BTreeMap::new();
        for card in self.cards.values() {
            // A card whose history cannot be used is left out, and reported among the excluded cards.
            let Ok(memory) = &card.memory else {
                continue;
            };
            let name = self.deck_names.get(&card.deck_id).ok_or_else(|| {
                Error::Internal(format!(
                    "deck {} has no name in the live state",
                    card.deck_id
                ))
            })?;
            let deck = decks.entry(card.deck_id).or_insert_with(|| {
                let first_day = deck_costs
                    .get(&card.deck_id)
                    .copied()
                    .unwrap_or(DeckCost::PRIOR);
                IndicatorDeckIntake {
                    deck_id: card.deck_id,
                    name: name.clone(),
                    unseen: 0,
                    introduced_recent: 0,
                    first_day,
                    new_free: 0,
                    charged_ms: match self.intake_cost {
                        SchedulerIntakeCost::Fixed => SCHEDULER_NEW_CARD_FIRST_DAY_MS,
                        SchedulerIntakeCost::DeckFirstDay => first_day.cost_ms,
                    },
                }
            });
            match memory {
                None => {
                    deck.unseen += 1;
                    if self
                        .scheduler
                        .reshow_at_of(card.inputs.last_shown_ms, None)
                        .is_none_or(|at_ms| at_ms <= survey.now_ms)
                    {
                        deck.new_free += 1;
                    }
                }
                Some(memory)
                    if memory.first_review_ms > recent_after_ms
                        && memory.first_review_ms <= survey.now_ms =>
                {
                    deck.introduced_recent += 1
                }
                Some(_) => {}
            }
        }
        let decks: Vec<IndicatorDeckIntake> = decks.into_values().collect();
        let efficiency = match &self.efficiency {
            LiveEfficiency::NotReady(not_ready) => IndicatorEfficiencyInput::NotReady(not_ready),
            LiveEfficiency::Ready {
                table,
                minute:
                    LiveMinute {
                        kind,
                        minute: Err(reason),
                    },
                ..
            } => IndicatorEfficiencyInput::Unreferenced {
                grid_states: table.entries().len(),
                kind: *kind,
                reason: *reason,
            },
            LiveEfficiency::Ready {
                table,
                minute:
                    LiveMinute {
                        kind,
                        minute: Ok(reference),
                    },
                ..
            } => IndicatorEfficiencyInput::Ready {
                grid_states: table.entries().len(),
                reference: *reference,
                reference_kind: *kind,
            },
        };
        indicator_read(&IndicatorInput {
            survey,
            model: &self.model.model,
            memories: &memories,
            settings: IndicatorSettings {
                amount_min_minutes: self.settings.amount_min_minutes,
                amount_max_minutes: self.settings.amount_max_minutes,
                urgent_reference_multiple: self.settings.urgent_reference_multiple,
                reshow_gap_ms: self.settings.reshow_gap_ms,
                efficiency_good: self.settings.efficiency_good,
                efficiency_fair: self.settings.efficiency_fair,
                efficiency_low: self.settings.efficiency_low,
            },
            answer: self.answer,
            reference: self.reference,
            decks: &decks,
            efficiency,
            minimum,
        })
        .map_err(|error| Error::Internal(format!("the indicator: {error}")))
    }

    /// The place in the fold after which showings count towards a pending return: the earliest pending return's failure; None while none is pending.
    fn showings_after(&self) -> Option<i64> {
        self.cards
            .values()
            .filter_map(|card| card.memory.as_ref().ok()?.as_ref()?.failure_place)
            .min()
    }

    /// Keeps of `showings` (in fold order) those that can count towards a pending return.
    fn showings_keep(&mut self, mut showings: Vec<CardShowing>) {
        match self.showings_after() {
            Some(after) => showings.retain(|showing| showing.place > after),
            None => showings.clear(),
        }
        self.showings = showings;
    }

    /// A card's confirmation arm under the settings in force, with its draw when the arm is randomised: the arm and draw of the card's first assignment in the log if it has one (so that a log merged from another device keeps the arm that was applied there), otherwise its own draw on this device (`scheduler::scheduler_confirm_draw`).
    fn confirm_of(&self, card_id: i64) -> Result<(SchedulerConfirmArm, Option<f64>), Error> {
        match &self.settings.learning_confirm {
            EventLearningConfirm::Fixed1m => Ok((SchedulerConfirmArm::Minute1, None)),
            EventLearningConfirm::Fixed10m => Ok((SchedulerConfirmArm::Minutes10, None)),
            EventLearningConfirm::Randomised => match self.assignments.get(&card_id) {
                Some(&(arm, draw)) => Ok((arm, Some(draw))),
                None => {
                    let draw = scheduler_confirm_draw(&self.device_id, &card_id_anki(card_id));
                    Ok((SchedulerConfirmArm::of_draw(draw), Some(draw)))
                }
            },
            // Settings in force hold only words this version knows (`Settings::scheduler_check`).
            EventLearningConfirm::Other(word) => Err(Error::Internal(format!(
                "the confirmation setting in force is {word:?}, which this version does not know"
            ))),
        }
    }

    fn scheduler_cards(&self) -> Result<Vec<SchedulerCard<MemoryCached>>, Error> {
        let deck_costs = &self.deck_costs;
        let mut cards = Vec::new();
        for (card_id, card) in &self.cards {
            // A card whose history cannot be used is left out, and reported among the excluded cards.
            let Ok(memory) = card.memory.as_ref() else {
                continue;
            };
            let memory = match memory {
                None => None,
                Some(memory) => Some(SchedulerMemory {
                    state: memory.cached,
                    last_review_ms: memory.last_review_ms,
                    guessable: guessable_kind(
                        memory.first_sight,
                        card.answer_share.as_ref(),
                        self.guessable_rule,
                    ),
                    phase: match (memory.failure_place, memory.learning) {
                        (Some(place), _) => SchedulerPhase::LapseReturn {
                            showings_since: showings_since(&self.showings, place, *card_id),
                        },
                        (None, Some(HistoryLearning::Unrecalled)) => SchedulerPhase::Learning,
                        (None, Some(HistoryLearning::Confirming { recalled_ms })) => {
                            SchedulerPhase::LearningConfirm {
                                recalled_ms,
                                confirm_ms: self.confirm_of(*card_id)?.0.delay_ms(),
                            }
                        }
                        (None, Some(HistoryLearning::Held { confirmed_ms })) => {
                            SchedulerPhase::LearningHold { confirmed_ms }
                        }
                        (None, None) => SchedulerPhase::Review,
                    },
                }),
            };
            cards.push(SchedulerCard {
                card_id: card_id_anki(*card_id),
                memory,
                last_shown_ms: card.inputs.last_shown_ms,
                new_order: card.new_order,
                first_day_ms: deck_costs
                    .get(&card.deck_id)
                    .map_or(SCHEDULER_NEW_CARD_FIRST_DAY_MS, |cost| cost.cost_ms),
            });
        }
        Ok(cards)
    }

    fn excluded(&self) -> Vec<CardProblem> {
        self.cards
            .iter()
            .filter_map(|(card_id, card)| {
                card.memory.as_ref().err().map(|reason| CardProblem {
                    card_id: *card_id,
                    reason: reason.clone(),
                })
            })
            .collect()
    }

    /// The decision for `ask` at `now_ms`, the cards not due ordered by their efficiency when it is estimated.
    fn decide(&self, now_ms: i64, ask: SchedulerAsk) -> Result<SchedulerDecision, Error> {
        let recall = RecallCached {
            model: &self.model.model,
        };
        let efficiency = self.efficiency_cached();
        self.scheduler
            .decide(
                &recall,
                now_ms,
                &self.scheduler_cards()?,
                ask,
                SchedulerIntake {
                    target_minutes: self.settings.daily_target_minutes,
                    study: &self.study,
                    counted: self.study_counted,
                    cost: self.intake_cost,
                },
                efficiency
                    .as_ref()
                    .map(|efficiency| efficiency as &dyn SchedulerEfficiency<State = MemoryCached>),
            )
            .map_err(|error| Error::Internal(format!("scheduling: {error}")))
    }

    /// What the review of a card picked from `survey` records of the decision: how many cards were on offer for each reason, and of each tier the first in offer order up to the cap (`event::EVENT_CANDIDATES_TIER_MAX`), the pick appended after them should it lie beyond; the constants, the picked card's confirmation delay, and its assignment if the pick fixes or uses that delay and it is randomised. The rest can be worked out again from the log (see `event::EventSchedulerRecord`).
    fn scheduler_record(
        &self,
        now_ms: i64,
        survey: &SchedulerSurvey,
        pick: &SchedulerPick,
        excluded: &[CardProblem],
        indicator: &Indicator,
    ) -> Result<EventSchedulerRecord, Error> {
        // In offer order, each tier's first up to the cap, and the pick wherever it lies: as the tiers are contiguous, a pick beyond its tier's cap comes right after that tier's first ones.
        let mut candidates = Vec::new();
        let mut rank = None;
        let mut listed: BTreeMap<SchedulerTier, usize> = BTreeMap::new();
        for (place, offered) in survey.offered.iter().enumerate() {
            let reason = EventSchedulerReason::from(offered.offer.reason());
            let so_far = listed.entry(offered.offer.reason().tier()).or_default();
            if *so_far < EVENT_CANDIDATES_TIER_MAX || place == pick.place {
                *so_far += 1;
                if place == pick.place {
                    rank = Some(candidates.len() as u64);
                }
                candidates.push(EventSchedulerCandidate {
                    card_id: offered.card_id.clone(),
                    predicted_recall: offered.offer.predicted_recall(),
                    reason: Some(reason),
                    efficiency: offered.offer.efficiency(),
                    extra: Default::default(),
                });
            }
        }
        let count = |reason| Some(survey.offered_count(reason) as u64);
        let offered_counts = EventSchedulerOfferedCounts {
            lapse_return: count(SchedulerReason::LapseReturn),
            learning: count(SchedulerReason::Learning),
            learning_confirm: count(SchedulerReason::LearningConfirm),
            learning_followup: count(SchedulerReason::LearningFollowup),
            due: count(SchedulerReason::Due),
            new: count(SchedulerReason::New),
            early: count(SchedulerReason::Early),
            early_guessable: count(SchedulerReason::EarlyGuessable),
            early_unestimated: count(SchedulerReason::EarlyUnestimated),
            ahead: None,
            extra: Default::default(),
        };
        let reason = pick.offer.reason();
        let first_day = matches!(
            reason,
            SchedulerReason::New
                | SchedulerReason::Learning
                | SchedulerReason::LearningConfirm
                | SchedulerReason::LearningFollowup
        );
        let card_id = card_id_anki_parse(&pick.card_id).map_err(Error::Internal)?;
        let (arm, draw) = self.confirm_of(card_id)?;
        let assignment = match (first_day, draw) {
            (true, Some(draw)) => Some(EventSchedulerAssignment {
                experiment: Some(EventAssignmentExperiment::LearningConfirmDelay),
                arm: Some(arm.into()),
                probability: Some(SCHEDULER_CONFIRM_ARM_PROBABILITY),
                draw: Some(draw),
                extra: Default::default(),
            }),
            _ => None,
        };
        let (pick_kind, new_available, new_next) = match reason {
            SchedulerReason::New => {
                let new: Vec<EventSchedulerNewCard> = survey
                    .offered
                    .iter()
                    .filter_map(|offered| match offered.offer {
                        SchedulerOffer::New { order } => Some(EventSchedulerNewCard {
                            card_id: offered.card_id.clone(),
                            order,
                            extra: Default::default(),
                        }),
                        _ => None,
                    })
                    .collect();
                let available = new.len() as u64;
                (
                    EventSchedulerPick::New,
                    Some(available),
                    new.into_iter().take(EVENT_NEW_NEXT_MAX).collect(),
                )
            }
            SchedulerReason::LapseReturn
            | SchedulerReason::Learning
            | SchedulerReason::LearningConfirm
            | SchedulerReason::LearningFollowup
            | SchedulerReason::Due
            | SchedulerReason::Early
            | SchedulerReason::EarlyGuessable
            | SchedulerReason::EarlyUnestimated => (EventSchedulerPick::Review, None, Vec::new()),
        };
        Ok(EventSchedulerRecord {
            name: SCHEDULER_PACED_NAME.to_string(),
            recall_threshold: self.scheduler.recall_threshold(),
            reshow_gap_ms: self.scheduler.reshow_gap_ms(),
            model_fit_event_id: self.model.entry.event_id.clone(),
            decided_ms: now_ms,
            pick: pick_kind,
            pick_reason: Some(reason.into()),
            predicted_recall: pick.offer.predicted_recall(),
            // Only due cards are ranked by recall; the rank is the pick's place in the record's own list.
            rank: rank.filter(|_| reason == SchedulerReason::Due),
            candidates,
            offered_counts: Some(offered_counts),
            place: Some(pick.place as u64),
            randomised: false,
            randomisation_probability: None,
            assignment,
            user_override: pick.user_override,
            lapse_return_ms: Some(SCHEDULER_LAPSE_RETURN_MS),
            lapse_return_showings: Some(SCHEDULER_LAPSE_RETURN_SHOWINGS),
            learning_reshow_ms: Some(self.scheduler.reshow_gap_ms()),
            learning_confirm_ms: first_day.then_some(arm.delay_ms()),
            learning_hold_ms: Some(SCHEDULER_LEARNING_HOLD_MS),
            ahead_recall_max: Some(SCHEDULER_AHEAD_RECALL_MAX),
            due_order: Some(EventSchedulerDueOrder::LowestFirst),
            intake_study: Some(match self.study_counted {
                StudyCounted::All => EventSchedulerIntakeStudy::All,
                StudyCounted::ExceptEarly => EventSchedulerIntakeStudy::ExceptEarly,
            }),
            guessable: Some(match self.guessable_rule {
                GuessableRule::FirstSight => EventSchedulerGuessable::FirstSight,
                GuessableRule::FirstSightCommonAnswer => {
                    EventSchedulerGuessable::FirstSightCommonAnswer
                }
            }),
            intake_cost: Some(self.intake_cost_record(now_ms, survey, Some(pick))?),
            new_available,
            new_next,
            anomalies: survey.anomalies.iter().map(anomaly_record).collect(),
            cards_excluded: excluded
                .iter()
                .map(|problem| EventSchedulerExcluded {
                    card_id: card_id_anki(problem.card_id),
                    reason: problem.reason.clone(),
                    extra: Default::default(),
                })
                .collect(),
            indicator: Some(indicator_record(indicator, pick)?),
            efficiency: self.efficiency_record(pick)?,
            extra: Default::default(),
        })
    }

    /// What a record of a decision at `now_ms` from `survey` keeps of the intake's charges (`event::EventSchedulerIntakeCost`), for `pick` if a card was picked.
    fn intake_cost_record(
        &self,
        now_ms: i64,
        survey: &SchedulerSurvey,
        pick: Option<&SchedulerPick>,
    ) -> Result<EventSchedulerIntakeCost, Error> {
        let new_pick = pick.filter(|pick| pick.offer.reason() == SchedulerReason::New);
        if self.intake_cost == SchedulerIntakeCost::Fixed {
            return Ok(EventSchedulerIntakeCost {
                rule: EventSchedulerIntakeCostRule::Fixed,
                prior_minutes: Some(SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES),
                shrink_cards: None,
                showing_max_seconds: None,
                room_minutes: Some(survey.intake.room_ms as f64 / 60_000.0),
                first_day_rest_minutes: Some(survey.intake.learning_minutes),
                pick_minutes: new_pick.map(|_| SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES),
                decks: Vec::new(),
                decks_count: Some(0),
                extra: Default::default(),
            });
        }
        let costs = &self.deck_costs;
        let deck_of = |card_id: &str| -> Result<i64, Error> {
            let card_id = card_id_anki_parse(card_id).map_err(Error::Internal)?;
            self.cards
                .get(&card_id)
                .map(|card| card.deck_id)
                .ok_or_else(|| Error::Internal(format!("card {card_id} is not in the live state")))
        };
        // The decks whose figures decided the intake, as the scheduler takes the cards (a card whose history cannot be used is left out of decisions): those of the new cards out of their re-show gap, and of the cards in their first day, whose rests are scaled by them (`scheduler::SchedulerPhase`: a pending lapse return is not in its first day).
        let decks: std::collections::BTreeSet<i64> = self
            .cards
            .values()
            .filter(|card| match &card.memory {
                Ok(None) => self
                    .scheduler
                    .reshow_at_of(card.inputs.last_shown_ms, None)
                    .is_none_or(|at_ms| at_ms <= now_ms),
                Ok(Some(memory)) => memory.failure_place.is_none() && memory.learning.is_some(),
                Err(_) => false,
            })
            .map(|card| card.deck_id)
            .collect();
        let cost_of = |deck_id: i64| costs.get(&deck_id).copied().unwrap_or(DeckCost::PRIOR);
        let pick_minutes = match new_pick {
            Some(pick) => Some(cost_of(deck_of(&pick.card_id)?).minutes()),
            None => None,
        };
        Ok(EventSchedulerIntakeCost {
            rule: EventSchedulerIntakeCostRule::DeckFirstDay,
            prior_minutes: Some(SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES),
            shrink_cards: Some(DECK_COST_SHRINK_CARDS as u64),
            showing_max_seconds: Some((STUDY_SHOWING_MAX_MS / 1_000) as u64),
            room_minutes: Some(survey.intake.room_ms as f64 / 60_000.0),
            first_day_rest_minutes: Some(survey.intake.learning_minutes),
            pick_minutes,
            decks: decks
                .iter()
                .take(EVENT_INTAKE_DECKS_MAX)
                .map(|&deck_id| {
                    let cost = cost_of(deck_id);
                    EventSchedulerIntakeDeck {
                        deck_id,
                        minutes: cost.minutes(),
                        runs: cost.runs,
                        runs_ended: cost.runs_ended,
                        extra: Default::default(),
                    }
                })
                .collect(),
            decks_count: Some(decks.len() as u64),
            extra: Default::default(),
        })
    }

    /// The decision for `ask` at `now_ms` and the indicator for the scheduler's own choice at that same moment, read against `minimum`: from the decision's own survey when it is that choice; otherwise from the survey of that choice made too, at the same `now_ms`, so that both read one state of the cards.
    fn decide_with_indicator(
        &self,
        now_ms: i64,
        ask: SchedulerAsk,
        minimum: IndicatorMinimum,
    ) -> Result<(SchedulerDecision, Indicator), Error> {
        let decision = self.decide(now_ms, ask)?;
        let indicator = match ask {
            SchedulerAsk::Next => self.indicator(&decision.survey, minimum)?,
            SchedulerAsk::New => {
                self.indicator(&self.decide(now_ms, SchedulerAsk::Next)?.survey, minimum)?
            }
        };
        Ok((decision, indicator))
    }
}

/// What a record keeps of the indicator at a pick: the level and the minimum it was read against, the cards left unfinished, the amounts, the reference rate, the early work at each cut-off, and, for a due pick, the card's own rate, for a card not due with an efficiency, its efficiency.
pub fn indicator_record(
    indicator: &Indicator,
    pick: &SchedulerPick,
) -> Result<EventSchedulerIndicator, Error> {
    let level = match indicator.level {
        IndicatorLevel::WorkNow => EventIndicatorLevel::WorkNow,
        IndicatorLevel::GoodTime => EventIndicatorLevel::GoodTime,
        IndicatorLevel::TakeItOrLeaveIt => EventIndicatorLevel::TakeItOrLeaveIt,
        IndicatorLevel::TimeToBurn => EventIndicatorLevel::TimeToBurn,
        IndicatorLevel::Stop => EventIndicatorLevel::Stop,
        IndicatorLevel::BelowGood => EventIndicatorLevel::BelowGood,
    };
    let early = indicator.amounts.early;
    let u = match pick.offer.reason() {
        SchedulerReason::Due => Some(
            indicator
                .due_of(&pick.card_id)
                .ok_or_else(|| {
                    Error::Internal(format!(
                        "due pick {} is not among the indicator's due cards",
                        pick.card_id
                    ))
                })?
                .u,
        ),
        _ => None,
    };
    Ok(EventSchedulerIndicator {
        level: Some(level),
        amount_min: Some(match indicator.minimum {
            IndicatorMinimum::Setting => EventIndicatorMinimum::Setting,
            IndicatorMinimum::Zero => EventIndicatorMinimum::Zero,
        }),
        unfinished_cards: Some(
            indicator
                .unfinished
                .map_or(0, |unfinished| unfinished.cards() as u64),
        ),
        unfinished_minutes: Some(
            indicator
                .unfinished
                .map_or(0.0, |unfinished| unfinished.minutes()),
        ),
        memory_saving_minutes: Some(indicator.amounts.memory_saving_minutes),
        urgent_minutes: Some(indicator.amounts.urgent_minutes),
        new_fit_minutes: Some(indicator.amounts.new_fit_minutes),
        u_ref: indicator.reference.u_ref(),
        u_ref_kind: match indicator.reference {
            IndicatorReference::Known {
                kind: IndicatorReferenceKind::Collection,
                ..
            } => Some(EventIndicatorReference::CollectionMedian),
            IndicatorReference::Known {
                kind: IndicatorReferenceKind::ModelGrid { .. },
                ..
            } => Some(EventIndicatorReference::ModelGridMedian),
            IndicatorReference::Unknown { .. } => None,
        },
        u,
        cost_day_card_days: Some(indicator.cost_day_card_days),
        early_good_minutes: early.map(|early| early.good.minutes),
        early_fair_minutes: early.map(|early| early.fair.minutes),
        early_low_minutes: early.map(|early| early.low.minutes),
        early_guessable_minutes: early.map(|early| early.guessable.minutes),
        efficiency: indicator
            .efficient()
            .and_then(|efficient| efficient.card(&pick.card_id))
            .and_then(|card| card.efficiency),
        extra: Default::default(),
    })
}

/// What `record`'s indicator would say if written again from `indicator`, the reading at its decision worked out again (read against the minimum `session_record_indicator_minimum` gives), by the rules of the version that wrote it, as the record shows them:
///
/// - **Cards left unfinished.** A record that states them (`EventSchedulerIndicator::unfinished_cards`) is `indicator_record`'s. One that does not was written while they took the place of a level below a good time: it is written without them, and with `finishing` in place of such a level while any card was left unfinished, as `indicator::IndicatorUnfinished` counts them, lapse returns on offer included. That is the rule of the versions from the one that wrote fixture `store-v1-session9` on; the versions before it (fixtures 7 and 8) did not count a lapse return, so a record of theirs below a good time with a lapse return on offer, and no card in its first day on offer or due back within the re-show gap, would be worked out here as `finishing` where it says its level. No fixture holds such a record.
/// - **The minimum.** A record that does not state the minimum its level was read against (`EventSchedulerIndicator::amount_min`), written before it existed, is written without it.
pub fn indicator_record_again(
    record: &EventSchedulerRecord,
    indicator: &Indicator,
    pick: &SchedulerPick,
) -> Result<EventSchedulerIndicator, Error> {
    let mut again = indicator_record(indicator, pick)?;
    let recorded = record.indicator.as_ref();
    if recorded.is_none_or(|recorded| recorded.unfinished_cards.is_none()) {
        again.unfinished_cards = None;
        again.unfinished_minutes = None;
        if indicator.unfinished.is_some() && !indicator.level.good_or_better() {
            again.level = Some(EventIndicatorLevel::Finishing);
        }
    }
    if recorded.is_none_or(|recorded| recorded.amount_min.is_none()) {
        again.amount_min = None;
    }
    Ok(again)
}

/// Whether a record's efficiencies can be checked against the table at hand (`efficiency`, where the table for the record's model and settings stands where the check is made).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionRecordEfficiency {
    /// The decision read no efficiency table: it is checked with none.
    NotEstimated,
    /// The decision read the table of this key: built again, it gives the same efficiencies, which must be found again.
    Same,
    /// The decision read the table of another key (another version of the table's code, or of the model library): its efficiencies cannot be checked here.
    Other { recorded: String, here: String },
}

/// What `SessionRecordEfficiency` a record's efficiency estimate is against the key at hand.
pub fn session_record_efficiency(
    record: &EventSchedulerRecord,
    efficiency: &SessionEfficiency,
) -> Result<SessionRecordEfficiency, Error> {
    let Some(recorded) = record
        .efficiency
        .as_ref()
        .and_then(|efficiency| efficiency.table_key_sha256.clone())
    else {
        return Ok(SessionRecordEfficiency::NotEstimated);
    };
    let here = efficiency
        .key
        .digest()
        .map_err(|error| Error::Internal(format!("the efficiency table's key: {error}")))?;
    Ok(if here == recorded {
        SessionRecordEfficiency::Same
    } else {
        SessionRecordEfficiency::Other { recorded, here }
    })
}

/// Which study a record's decision counted against the day's target (`EventSchedulerRecord::intake_study`), so that it can be worked out again under the same rule: every showing for `all` and for a record that states none, as before the field existed; why not, for a rule this version does not know.
pub fn session_record_study_counted(record: &EventSchedulerRecord) -> Result<StudyCounted, String> {
    match &record.intake_study {
        None | Some(EventSchedulerIntakeStudy::All) => Ok(StudyCounted::All),
        Some(EventSchedulerIntakeStudy::ExceptEarly) => Ok(StudyCounted::ExceptEarly),
        Some(EventSchedulerIntakeStudy::Other(word)) => Err(format!(
            "the record's intake counted study by the rule {word:?}, which this version does not know"
        )),
    }
}

/// What a record's intake charged for new cards' first days (`EventSchedulerRecord::intake_cost`), so that its decision can be worked out again under the same rule: the fixed charge for `fixed` and for a record that states none, as before the field existed; why not, for a rule this version does not know.
pub fn session_record_intake_cost(
    record: &EventSchedulerRecord,
) -> Result<SchedulerIntakeCost, String> {
    match record.intake_cost.as_ref().map(|cost| &cost.rule) {
        None | Some(EventSchedulerIntakeCostRule::Fixed) => Ok(SchedulerIntakeCost::Fixed),
        Some(EventSchedulerIntakeCostRule::DeckFirstDay) => Ok(SchedulerIntakeCost::DeckFirstDay),
        Some(EventSchedulerIntakeCostRule::Other(word)) => Err(format!(
            "the record's intake charged first days by the rule {word:?}, which this version does not know"
        )),
    }
}

/// By which rule a record's decision took cards to be of the guessable kind (`EventSchedulerRecord::guessable`), so that it can be worked out again under the same rule: passed on first sight alone for `first-sight` and for a record that states none, as before the field existed; why not, for a rule this version does not know.
pub fn session_record_guessable_rule(
    record: &EventSchedulerRecord,
) -> Result<GuessableRule, String> {
    match &record.guessable {
        None | Some(EventSchedulerGuessable::FirstSight) => Ok(GuessableRule::FirstSight),
        Some(EventSchedulerGuessable::FirstSightCommonAnswer) => {
            Ok(GuessableRule::FirstSightCommonAnswer)
        }
        Some(EventSchedulerGuessable::Other(word)) => Err(format!(
            "the record took cards to be of the guessable kind by the rule {word:?}, which this version does not know"
        )),
    }
}

/// The minimum a record's indicator was read against (`EventSchedulerIndicator::amount_min`), so that it can be read again the same way: the setting's for `setting`, for a record that states none, as before the field existed, and for a record with no indicator; why not, for a minimum this version does not know.
pub fn session_record_indicator_minimum(
    record: &EventSchedulerRecord,
) -> Result<IndicatorMinimum, String> {
    match record
        .indicator
        .as_ref()
        .and_then(|indicator| indicator.amount_min.as_ref())
    {
        None | Some(EventIndicatorMinimum::Setting) => Ok(IndicatorMinimum::Setting),
        Some(EventIndicatorMinimum::Zero) => Ok(IndicatorMinimum::Zero),
        Some(EventIndicatorMinimum::Other(word)) => Err(format!(
            "the record's indicator was read against the minimum {word:?}, which this version does not know"
        )),
    }
}

/// A reason as the log records it, and as front ends name it.
impl From<SchedulerReason> for EventSchedulerReason {
    fn from(reason: SchedulerReason) -> EventSchedulerReason {
        match reason {
            SchedulerReason::LapseReturn => EventSchedulerReason::LapseReturn,
            SchedulerReason::Learning => EventSchedulerReason::Learning,
            SchedulerReason::LearningConfirm => EventSchedulerReason::LearningConfirm,
            SchedulerReason::LearningFollowup => EventSchedulerReason::LearningFollowup,
            SchedulerReason::Due => EventSchedulerReason::Due,
            SchedulerReason::New => EventSchedulerReason::New,
            SchedulerReason::Early => EventSchedulerReason::Early,
            SchedulerReason::EarlyGuessable => EventSchedulerReason::EarlyGuessable,
            SchedulerReason::EarlyUnestimated => EventSchedulerReason::EarlyUnestimated,
        }
    }
}

fn anomaly_record(anomaly: &SchedulerAnomaly) -> EventSchedulerAnomaly {
    EventSchedulerAnomaly {
        card_id: anomaly.card_id.clone(),
        kind: match anomaly.kind {
            SchedulerAnomalyKind::ReviewAfterNow => EventSchedulerAnomalyKind::ReviewAfterNow,
            SchedulerAnomalyKind::ShownAfterNow => EventSchedulerAnomalyKind::ShownAfterNow,
        },
        time_ms: anomaly.time_ms,
        now_ms: anomaly.now_ms,
        extra: Default::default(),
    }
}

/// Where a session is in a review.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionPhase {
    /// No card is up.
    Idle,
    /// A card is up; its question has not been reported shown.
    Presented,
    /// The question is shown.
    Shown,
    /// "Show answer" was pressed; a grade is due.
    Revealed,
    /// "I'm stuck" was pressed; `review_continue` is due.
    Stuck,
}

impl SessionPhase {
    fn describe(self) -> &'static str {
        match self {
            SessionPhase::Idle => "no card is up",
            SessionPhase::Presented => "the card's question has not been reported shown",
            SessionPhase::Shown => "the card's answer has not been revealed",
            SessionPhase::Revealed => "the revealed card awaits a grade",
            SessionPhase::Stuck => "the stuck card awaits continue",
        }
    }
}

/// A card up for review.
#[derive(Clone)]
struct Showing {
    card_id: i64,
    content: EventCardContent,
    scheduler: EventSchedulerRecord,
    phase: SessionPhase,
    question_document: String,
    question_sounds: Vec<String>,
    answer_document: String,
    answer_sounds: Vec<String>,
    /// Front-end stamp and core receipt.
    shown: Option<(i64, i64)>,
    reveal: Option<(i64, i64)>,
    focus_lapses: Vec<EventFocusLapse>,
}

/// An event a step wrote. Once it is written, a step does not fail: a problem bringing the session's in-memory state up to date is reported here, and the session rebuilds that state from the log on next use.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionWritten {
    pub event: EventRecord,
    pub refresh_problem: Option<String>,
    /// For a settings event, a model, an adopted fit or a handover: each part of what is in force it did not become, as that part's resolver decides after the write (`Settings::current` per group, `ModelInUse::latest`, the deck's latest handover); empty when it is in force. A kept fit changes nothing in force, and is not reported.
    pub not_in_force: Vec<EventNotInForce>,
}

/// The groups of settings the settings event `event_id` is not in force for.
fn settings_not_in_force(ledger: &EventLedger, event_id: &str) -> Vec<EventNotInForce> {
    let current = Settings::current(ledger);
    [
        ("the scheduler's settings", &current.scheduler_event_id),
        ("the indicator's settings", &current.indicator_event_id),
    ]
    .into_iter()
    .filter_map(|(part, in_force)| {
        let in_force = in_force.as_deref()?;
        if in_force == event_id {
            return None;
        }
        let entry = ledger
            .settings
            .iter()
            .find(|entry| entry.event_id == in_force)?;
        Some(EventNotInForce {
            part: part.to_string(),
            in_force: EventLater::of(entry),
        })
    })
    .collect()
}

/// Whether the model-fit event `event_id` is the model in use.
fn model_not_in_force(ledger: &EventLedger, event_id: &str) -> Vec<EventNotInForce> {
    ModelInUse::latest(ledger)
        .filter(|in_use| in_use.entry.event_id != event_id)
        .map(|in_use| EventNotInForce {
            part: "the model in use".to_string(),
            in_force: EventLater::of(&in_use.entry),
        })
        .into_iter()
        .collect()
}

/// Whether the handover `event_id` of deck `deck_id` is the deck's latest, which decides which of its cards were suspended.
fn handover_not_in_force(
    ledger: &EventLedger,
    deck_id: i64,
    event_id: &str,
) -> Vec<EventNotInForce> {
    ledger
        .handovers
        .get(&deck_id)
        .and_then(|handovers| handovers.last())
        .filter(|last| last.event_id != event_id)
        .map(|last| EventNotInForce {
            part: format!("deck {deck_id}'s latest handover"),
            in_force: EventLater::of(last),
        })
        .into_iter()
        .collect()
}

/// A fit made: what was written, every seed's fit, the model in use it was weighed against, and the cards whose history could not be used and were left out of it.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionFitted {
    /// The new model's `model-fit` when it was adopted; otherwise the `model-fit-kept` recording that the model in use stays.
    pub written: SessionWritten,
    pub adopted: bool,
    pub best: ModelFitBest,
    /// The model in use before the fit, scored against it; None if there was none.
    pub incumbent: Option<ModelFitIncumbent>,
    /// The fingerprint, over the eligible cards, of the fit adopted or, when the model in use was kept, of the best fit by loss.
    pub fingerprint_fit: ModelFingerprint,
    /// The fingerprint of the model in use before the fit, if there was one (why it has none, if it gives a fixed history no memory state).
    pub fingerprint_in_use: Option<Result<ModelFingerprint, String>>,
    /// What changes from the model in use to `fingerprint_fit`'s, when both have a fingerprint.
    pub change: Option<ModelChange>,
    pub cards_excluded: Vec<CardProblem>,
}

/// Another model's fingerprint over the same cards, and what changes between it and the model in use.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionModelComparison {
    pub fingerprint: ModelFingerprint,
    pub change: ModelChange,
}

/// The latest refit that kept the model in use, and how its best fit compares with the model in use (from the model in use to it).
#[derive(Clone, Debug, PartialEq)]
pub struct SessionModelKept {
    pub entry: LedgerEntry<EventModelFitKept>,
    pub comparison: Result<SessionModelComparison, String>,
}

/// The model that the model in use replaced, and how the model in use compares with it (from it to the model in use).
#[derive(Clone, Debug, PartialEq)]
pub struct SessionModelReplaced {
    pub entry: LedgerEntry<EventModelFit>,
    pub comparison: Result<SessionModelComparison, String>,
}

/// A card put up by `review_next` or `review_new`: its question side.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionPresented {
    pub card_id: String,
    /// A complete document for a sandboxed frame (see `CardRendered::frame_document`).
    pub question_document: String,
    /// Media names of the question's sounds, in order.
    pub question_sounds: Vec<String>,
    /// The decision, as the review will record it.
    pub scheduler: EventSchedulerRecord,
    /// What the usefulness indicator said for the scheduler's own choice at the decision, read as while reviewing, as the record keeps it in brief.
    pub indicator: Indicator,
}

/// The answer side, given by `review_reveal`.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionAnswer {
    pub answer_document: String,
    /// Media names of the answer's sounds, in order, leaving out the question's.
    pub answer_sounds: Vec<String>,
}

/// The last card this session reviewed, to show again for an undo.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionPrevious {
    pub card_id: String,
    pub question_document: String,
    pub question_sounds: Vec<String>,
    pub answer_document: String,
    pub answer_sounds: Vec<String>,
    /// The review event to correct.
    pub review_event_id: String,
    /// Which reveal button it recorded.
    pub reveal_button: EventRevealButton,
    /// The grade in force for it: its own, or that of the latest correction of it this session; None for a stuck press not corrected.
    pub grade: Option<Grade>,
    /// The guess mark in force for it, likewise.
    pub guessed: bool,
}

/// Nothing to show now.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionNothing {
    /// When there will be something to show, and the lapse returns waiting.
    pub nothing: SchedulerNothing,
    pub anomalies: Vec<SchedulerAnomaly>,
    /// Eligible cards left out because their history cannot be used.
    pub cards_excluded: Vec<CardProblem>,
    /// What the usefulness indicator says for the scheduler's own choice now, read as while reviewing.
    pub indicator: Indicator,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SessionNext {
    Presented(Box<SessionPresented>),
    Nothing(Box<SessionNothing>),
}

/// A decision as the review step for its ask would make it now, without putting a card up.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionOutlook {
    pub now_ms: i64,
    pub settings: Settings,
    pub model_fit_event_id: String,
    /// Eligible cards, those left out included.
    pub eligible: usize,
    pub decision: SchedulerDecision,
    pub cards_excluded: Vec<CardProblem>,
    /// What the usefulness indicator says, from the decision's own survey, read against the minimum asked for; only for the scheduler's own choice (`SchedulerAsk::Next`).
    pub indicator: Option<Indicator>,
    /// What a record of the decision would keep of the intake's charges (`event::EventSchedulerIntakeCost`).
    pub intake_cost: EventSchedulerIntakeCost,
}

/// What the model says about one card now.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionPrediction {
    pub card_id: String,
    pub eligibility: CardEligibility,
    pub now_ms: i64,
    pub recall_threshold: f32,
    /// Learning runs in the card's history; 0 when it cannot be used.
    pub instances: usize,
    pub last_shown_ms: Option<i64>,
    /// Its lapses (`history::HistoryCard::lapses`: never a first exposure or another failure of a first day before its confirmation is passed), and the runs that opened with a first exposure (`history::HistoryInstance::first_exposure`); 0 when the history cannot be used.
    pub lapses: usize,
    pub first_exposures: usize,
    /// Its reviews whose grade in force is marked as a guess, which the model counts as not recalled.
    pub reviews_guessed: usize,
    /// None for a card with no open learning run, or whose history cannot be used.
    pub memory: Option<SessionPredictionMemory>,
    /// Why the card's history cannot be used, if it cannot.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionPredictionMemory {
    /// Reviews in the open run.
    pub reviews: usize,
    pub last_review_ms: i64,
    pub stability: f32,
    pub difficulty: f32,
    pub stability_fast: f32,
    pub recall_now: f32,
    pub crossing: ModelCrossing,
    /// The moment recall falls below the threshold: the last review if it already is; None if not within the horizon.
    pub crossing_at_ms: Option<i64>,
}

/// The model in use, how much it has not seen, and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionModelStatus {
    pub entry: LedgerEntry<EventModelFit>,
    /// Reviews answered after its data cutoff, stuck presses and guesses included (all of them for the defaults).
    pub reviews_after_cutoff: u64,
    /// Its fingerprint with the settings' threshold over the eligible cards, now; why there is none if the model gives a fixed history no memory state.
    pub fingerprint: Result<ModelFingerprint, String>,
    /// The latest refit that kept this model, if one has since it was adopted.
    pub kept: Option<SessionModelKept>,
    /// The usable model in use before this one was adopted, if there was one.
    pub replaced: Option<SessionModelReplaced>,
}

/// Everything the home screen and `status` show beyond the log's own counts.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionStatus {
    /// The import in force, of either kind.
    pub import_latest: Option<LedgerEntry<EventImport>>,
    /// The latest import of an Anki collection (not a deck package) made on this store's device.
    pub anki_import_here: Option<LedgerEntry<EventImport>>,
    /// Deck imports merged into another collection than the one in force just before them (`deck_import::deck_imports_stale`).
    pub deck_imports_stale: Vec<DeckImportStale>,
    /// None when the latest import recorded no media (made before media was imported) or there is none.
    pub media: Option<IndexMedia>,
    /// Cards of the latest import Shuhari cannot render, by id, with why.
    pub unsupported: Vec<(i64, String)>,
    pub conflicts: Vec<Conflict>,
    pub decks: Vec<DeckSummary>,
    /// Cards that left a handed-over deck, by card id.
    pub cards_left: Vec<CardLeft>,
    /// Handed-over decks no longer in the collection.
    pub decks_missing: Vec<i64>,
    pub model: Option<SessionModelStatus>,
    /// Model-fit events this build cannot run.
    pub models_unusable: Vec<EventUnusable>,
    pub settings: Settings,
    /// Settings events whose values for one group or both this version does not use, each with the group and why (one entry per group).
    pub settings_unusable: Vec<EventUnusable>,
    /// Review events, and of them those a script drove.
    pub reviews: u64,
    pub reviews_scripted: u64,
    /// Eligible cards whose history cannot be used, left out of scheduling and fitting.
    pub cards_excluded: Vec<CardProblem>,
    /// Eligible cards whose value when they next come due cannot be worked out: scheduled, but left out of the indicator's reference rate.
    pub cards_unreferenced: Vec<CardProblem>,
    /// Review events left out of the histories.
    pub notices: Vec<CardNotice>,
    /// Reviews whose grade in force is marked as a guess, which the model counts as not recalled.
    pub reviews_guessed: u64,
    /// Events of kinds this version does not know.
    pub events_unknown: u64,
    /// Events of known kinds this version cannot read.
    pub events_unreadable: Vec<LedgerUnreadable>,
    /// Where the efficiency table for the model and settings in use stands; None with no model in use.
    pub efficiency: Option<SessionEfficiency>,
    /// Where the model stands against the rule for fitting it automatically.
    pub refit: SessionModelRefit,
}

/// The efficiency table for the model and settings in use: what it is keyed by, and where it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionEfficiency {
    pub key: EfficiencyKey,
    pub status: EfficiencyStatus,
}

/// What building the efficiency table for the model and settings in use takes, to run on any thread (`SessionEfficiencyJob::run`); `Session::efficiency_store` then keeps the table.
#[derive(Clone, Debug)]
pub struct SessionEfficiencyJob {
    pub model: Model,
    pub key: EfficiencyKey,
}

impl SessionEfficiencyJob {
    /// Builds the table on `threads` threads, each calling `worker_start` first (`efficiency::efficiency_table_build`): seconds of work for the program's recipe.
    pub fn run(
        &self,
        threads: NonZeroUsize,
        worker_start: &(dyn Fn() + Sync),
    ) -> Result<EfficiencyTable, Error> {
        efficiency_table_build(&self.model, self.key.clone(), threads, worker_start).map_err(
            |error| match error {
                EfficiencyError::Unsupported(reason) => {
                    ErrorUser::EfficiencyUnsupported { reason }.into()
                }
                error => Error::Internal(format!("building the efficiency table: {error}")),
            },
        )
    }
}

/// What became of a table given to `Session::efficiency_store`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEfficiencyStored {
    /// Kept in the index: it is the table for the model and settings in use.
    Kept,
    /// Not kept: it was built for a model or settings no longer in use.
    OutOfDate,
}

/// What a fit takes (`Session::model_fit_job`): the histories, the model in use to weigh it against, and what its fingerprints are worked out over, all owned, so that `run` needs neither the session nor its lock.
pub struct SessionFitJob {
    pub request: ModelFitRequest,
    seeds: Vec<u64>,
    runs: Vec<HistoryInstance>,
    items: ModelItems,
    in_use: Option<ModelInUse>,
    /// Where the last import to arrive in the log before the job was taken arrived (`seq`): an import arriving after it is new to the job, wherever it sorts.
    import_seq: Option<i64>,
    /// The fingerprints' threshold, cards (the eligible cards' open runs) and moment: as when the job was taken.
    threshold: f32,
    current: Vec<HistoryInstance>,
    now_ms: i64,
    cards_excluded: Vec<CardProblem>,
    seeds_done: Arc<AtomicUsize>,
}

impl SessionFitJob {
    pub fn seeds(&self) -> &[u64] {
        &self.seeds
    }

    /// How many seeds' fits have ended so far, counted as `run` goes: for showing progress from another thread.
    pub fn seeds_done(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.seeds_done)
    }

    /// Fits every seed on up to `threads` threads, each calling `worker_start` first (`model::model_fit_best`), and decides: 40 seeds on the owner's history took 1.4 seconds on 8 threads in a release build (2026-11-14).
    pub fn run(
        &self,
        threads: NonZeroUsize,
        worker_start: &(dyn Fn() + Sync),
    ) -> Result<SessionFitRun, Error> {
        self.run_fitting(threads, worker_start, model_fit)
    }

    /// `run` with `fit` in place of the library's training, as a test seam: a real fit takes seconds even on a small history.
    #[doc(hidden)]
    pub fn run_with(
        &self,
        threads: NonZeroUsize,
        fit: impl Fn(&ModelItems, u64) -> Result<ModelFit, ModelError> + Sync,
    ) -> Result<SessionFitRun, Error> {
        self.run_fitting(threads, &|| {}, fit)
    }

    fn run_fitting(
        &self,
        threads: NonZeroUsize,
        worker_start: &(dyn Fn() + Sync),
        fit: impl Fn(&ModelItems, u64) -> Result<ModelFit, ModelError> + Sync,
    ) -> Result<SessionFitRun, Error> {
        let incumbent = self
            .in_use
            .as_ref()
            .map(|in_use| model_fit_incumbent(&self.items, in_use));
        let counted = |items: &ModelItems, seed: u64| {
            let fitted = fit(items, seed);
            self.seeds_done.fetch_add(1, Ordering::Relaxed);
            fitted
        };
        let decided = model_fit_decide(
            &self.runs,
            &self.items,
            &self.seeds,
            threads,
            worker_start,
            incumbent,
            self.request,
            counted,
        )?;
        let fingerprint_fit =
            model_fingerprint(&decided.model, self.threshold, &self.current, self.now_ms).map_err(
                |error| Error::Internal(format!("the chosen fit has no fingerprint: {error}")),
            )?;
        let fingerprint_in_use = self.in_use.as_ref().map(|in_use| {
            model_fingerprint(&in_use.model, self.threshold, &self.current, self.now_ms)
                .map_err(|error| error.to_string())
        });
        let change = fingerprint_in_use
            .as_ref()
            .and_then(|before| before.as_ref().ok())
            .map(|before| model_change(before, &fingerprint_fit));
        Ok(SessionFitRun {
            in_use_event_id: self
                .in_use
                .as_ref()
                .map(|in_use| in_use.entry.event_id.clone()),
            import_seq: self.import_seq,
            decided,
            fingerprint_fit,
            fingerprint_in_use,
            change,
            cards_excluded: self.cards_excluded.clone(),
        })
    }
}

/// A fit made from a `SessionFitJob`, for `Session::model_fit_store`.
#[derive(Clone, Debug)]
pub struct SessionFitRun {
    in_use_event_id: Option<String>,
    import_seq: Option<i64>,
    decided: ModelFitDecided,
    fingerprint_fit: ModelFingerprint,
    fingerprint_in_use: Option<Result<ModelFingerprint, String>>,
    change: Option<ModelChange>,
    cards_excluded: Vec<CardProblem>,
}

/// Why a fit was not stored: what changed since its job was taken. Reviews, corrections and handovers since do not make a job out of date: the fit and the model in use were weighed on the same histories, which is what the choice needs, and the event's data cutoff marks what the fit saw, so the reviews after it count toward the next refit (`model_source::model_refit_due`). A change of model makes the weighing moot, and an import can change thousands of Anki's rows at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionFitOutOfDate {
    /// Another model became the model in use (or the model in use was replaced by one loaded or fitted elsewhere).
    ModelChanged,
    /// An import changed rows of Anki's review log.
    HistoryImported,
}

/// What became of a fit given to `Session::model_fit_store`.
#[derive(Clone, Debug, PartialEq)]
pub enum SessionFitStored {
    /// Recorded: the model in use replaced (`adopted`) or kept.
    Written(Box<SessionFitted>),
    /// Not recorded: the job was out of date.
    OutOfDate(SessionFitOutOfDate),
}

/// Where the model stands against the rule for fitting it automatically.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionModelRefit {
    /// The last fit attempt, or the model's load if there was none since; None when the log has neither.
    pub since: Option<ModelRefitSince>,
    pub reviews_since: u64,
    pub rows_changed_since: u64,
    pub refit_after_reviews: u64,
    pub due: ModelRefitDue,
}

/// The refit rule over `ledger` and the cards' history inputs.
fn model_refit_of(
    ledger: &EventLedger,
    inputs: &BTreeMap<i64, CardInputs>,
    device_id: &str,
) -> SessionModelRefit {
    let since = ModelRefitSince::latest(ledger, device_id);
    let (instances, _) = fit_instances(inputs);
    let (_, items) = model_fit_items(&instances);
    // What the attempt did not see: reviews answered after its cutoff, and those that reached this store after it whatever their time (another store's, made offline); the imports that reached this store after it, as the attempt itself is chosen by when it arrived.
    let arrived_since: HashSet<String> = match &since {
        Some(since) => ledger
            .reviews
            .iter()
            .filter(|review| review.seq > since.seq)
            .map(|review| review.event_id.clone())
            .collect(),
        None => HashSet::new(),
    };
    let reviews_since = reviews_unseen(
        inputs,
        since.as_ref().and_then(|since| since.data_cutoff_ms),
        &arrived_since,
    );
    let rows_changed_since = ledger
        .imports
        .iter()
        .filter(|import| since.as_ref().is_none_or(|since| import.seq > since.seq))
        .map(|import| import_rows_changed(&import.payload))
        .sum();
    let refit_after_reviews = Settings::current(ledger).refit_after_reviews;
    let due = model_refit_due(
        &ModelRefitInput {
            model: ModelInUse::latest(ledger)
                .is_some_and(|in_use| in_use.entry.payload.source != EventModelSource::Default)
                || since.as_ref().is_some_and(|since| since.fit),
            enough: items.fit_enough(),
            reviews_since,
            rows_changed_since,
        },
        refit_after_reviews,
    );
    SessionModelRefit {
        since,
        reviews_since,
        rows_changed_since,
        refit_after_reviews,
        due,
    }
}

pub struct Session {
    store: Store,
    media_base: MediaBase,
    /// The recipe of the efficiency table the session looks for and builds: `efficiency::efficiency_recipe` but in a test.
    efficiency_recipe: EfficiencyRecipe,
    /// Which study counts against the day's target: `StudyCounted::ExceptEarly` but where a decision is worked out again under the rule its record states.
    study_counted: StudyCounted,
    /// Which cards are of the guessable kind: `GuessableRule::FirstSightCommonAnswer` but where a decision is worked out again under the rule its record states.
    guessable_rule: GuessableRule,
    /// What the intake charges for a new card's first day: `SchedulerIntakeCost::DeckFirstDay` but where a decision is worked out again under the rule its record states.
    intake_cost: SchedulerIntakeCost,
    /// The minimum the reading a review step presents and records is read against: `IndicatorMinimum::Zero`, as while reviewing, but where records of the rule before are written (`Session::review_minimum_set`).
    review_minimum: IndicatorMinimum,
    live: Option<Live>,
    media_resolver: Option<MediaResolver>,
    showing: Option<Showing>,
    previous: Option<SessionPrevious>,
    scripted: bool,
    fault_refresh: bool,
    /// The text index of the import in force for browsing, built on first use and again when another import comes into force.
    browse: Option<CardBrowseIndex>,
    /// Every card's browsing state, for the import and the log it was worked out from.
    browse_statuses: Option<BrowseStatuses>,
    /// How many times `browse` has been built.
    browse_index_builds: u64,
    /// The import whose text index a job is building off the lock (`browse_job`), if one is.
    browse_claim: Option<String>,
}

/// What `Session::browse_job` asks of its caller.
#[derive(Debug, PartialEq)]
pub enum SessionBrowseJob {
    /// Nothing to build: the index for the import in force is kept, or there is no import.
    Ready,
    /// Another caller is building it: wait, and ask again.
    Claimed,
    /// Build it with this job, and give it to `browse_store`, or back with `browse_job_release` if the build fails.
    Build(Box<CardBrowseJob>),
}

/// Every card's state for browsing (`card_browse::CardBrowseStatus`), by card id, as worked out for one import and one reading of the log (the ledger the store hands out until the log changes).
struct BrowseStatuses {
    import_event_id: String,
    ledger: Arc<EventLedger>,
    statuses: HashMap<i64, CardBrowseStatus>,
    /// Why cards the index cannot account for are shown as ones Shuhari cannot show (`browse_status`), by card id.
    problems: HashMap<i64, String>,
}

/// A card's browsing state (see `card_browse::CardBrowseState` for the rules): from its entry, its eligibility, its history inputs and, with a model in use, the live state. A card these do not account for (no eligibility, or eligible and not in the live state) is one Shuhari cannot show, with why, so that it never stops the listing of the others.
fn browse_status(
    entry: &CardBrowseEntry,
    eligibility: Option<&CardEligibility>,
    inputs: Option<&CardInputs>,
    live: Option<&Live>,
) -> (CardBrowseStatus, Option<String>) {
    let reviews = inputs.map_or(0, |inputs| {
        inputs
            .anki_rows
            .iter()
            .filter(|row| history_row_role(row) == HistoryRowRole::Review)
            .count()
            + inputs.reviews.len()
    }) as u64;
    let unsupported = |reason: &str| {
        (
            CardBrowseStatus {
                state: CardBrowseState::Unsupported,
                reviews,
            },
            Some(reason.to_string()),
        )
    };
    let Some(eligibility) = eligibility else {
        return unsupported("the index does not say whether Shuhari may show it");
    };
    let state = if entry.unsupported.is_some() {
        CardBrowseState::Unsupported
    } else {
        match eligibility {
            CardEligibility::Unsupported(_) => CardBrowseState::Unsupported,
            CardEligibility::SuspendedAtHandover | CardEligibility::SuspendedWhenFirstSeen => {
                CardBrowseState::Suspended
            }
            CardEligibility::NotHandedOver if entry.anki_suspended => CardBrowseState::Suspended,
            CardEligibility::NotHandedOver => CardBrowseState::Anki,
            CardEligibility::Eligible => match live {
                None if reviews == 0 => CardBrowseState::New,
                None => CardBrowseState::Unscheduled,
                Some(live) => {
                    let Some(card) = live.cards.get(&entry.card_id) else {
                        return unsupported("it may be shown, but the scheduler does not have it");
                    };
                    match &card.memory {
                        Err(_) => CardBrowseState::Unscheduled,
                        Ok(None) if reviews == 0 => CardBrowseState::New,
                        Ok(None) => CardBrowseState::Reset,
                        Ok(Some(memory)) if memory.learning.is_some() => CardBrowseState::Learning,
                        Ok(Some(memory)) if memory.failure_place.is_some() => {
                            CardBrowseState::Relearning
                        }
                        Ok(Some(memory)) => CardBrowseState::Scheduled {
                            due_at_ms: memory.cached.crossing.moment_ms(memory.last_review_ms),
                        },
                    }
                }
            },
        }
    };
    (CardBrowseStatus { state, reviews }, None)
}

fn browse_status_of(statuses: &BrowseStatuses, card_id: i64) -> Result<CardBrowseStatus, Error> {
    statuses
        .statuses
        .get(&card_id)
        .copied()
        .ok_or_else(|| Error::Internal(format!("card {card_id} has no browsing state")))
}

impl Session {
    /// A session over `store`, rendering media references under `media_base`, with the content of the latest import's media.
    pub fn new(store: Store, media_base: MediaBase) -> Session {
        Session {
            store,
            media_base,
            efficiency_recipe: efficiency_recipe(),
            study_counted: StudyCounted::ExceptEarly,
            guessable_rule: GuessableRule::FirstSightCommonAnswer,
            intake_cost: SchedulerIntakeCost::DeckFirstDay,
            review_minimum: IndicatorMinimum::Zero,
            live: None,
            media_resolver: None,
            showing: None,
            previous: None,
            scripted: false,
            fault_refresh: false,
            browse: None,
            browse_statuses: None,
            browse_index_builds: 0,
            browse_claim: None,
        }
    }

    pub fn store(&mut self) -> &mut Store {
        &mut self.store
    }

    pub fn into_store(self) -> Store {
        self.store
    }

    pub fn phase(&self) -> SessionPhase {
        self.showing
            .as_ref()
            .map_or(SessionPhase::Idle, |showing| showing.phase)
    }

    /// Marks the reviews and abandonments this session writes from now on as driven by a script, not a person.
    pub fn scripted_set(&mut self, scripted: bool) {
        self.scripted = scripted;
    }

    /// The latest review this session wrote.
    pub fn review_last(&self) -> Option<&str> {
        self.previous
            .as_ref()
            .map(|previous| previous.review_event_id.as_str())
    }

    /// What is needed to show the latest card this session reviewed again, for an undo. None before the first review of the session (in particular after a restart).
    pub fn review_previous(&self) -> Option<&SessionPrevious> {
        self.previous.as_ref()
    }

    /// Makes the session look for and build efficiency tables of `recipe` instead of the program's, as a test seam: the program's takes seconds even in a release build.
    #[doc(hidden)]
    pub fn efficiency_recipe_set(&mut self, recipe: EfficiencyRecipe) {
        self.efficiency_recipe = recipe;
        self.live = None;
    }

    /// Makes the session's decisions count study against the day's target by `counted` instead of the rule in force, so that a verifier works out a record's decision again under the rule the record states (`session_record_study_counted`). Reviews written meanwhile record the rule they were decided by.
    #[doc(hidden)]
    pub fn study_counted_set(&mut self, counted: StudyCounted) {
        self.study_counted = counted;
        self.live = None;
    }

    /// Makes the session's decisions take cards to be of the guessable kind by `rule` instead of the rule in force, so that a verifier works out a record's decision again under the rule the record states (`session_record_guessable_rule`). Reviews written meanwhile record the rule they were decided by.
    #[doc(hidden)]
    pub fn guessable_rule_set(&mut self, rule: GuessableRule) {
        self.guessable_rule = rule;
        self.live = None;
    }

    /// Makes the session's decisions charge new cards' first days by `cost` instead of the rule in force, so that a verifier works out a record's decision again under the rule the record states (`session_record_intake_cost`). Reviews written meanwhile record the rule they were decided by.
    #[doc(hidden)]
    pub fn intake_cost_set(&mut self, cost: SchedulerIntakeCost) {
        self.intake_cost = cost;
        self.live = None;
    }

    /// Makes the readings review steps present and record from now on read against `minimum` in place of none, as under the rule before readings while reviewing had no minimum (`IndicatorMinimum::Setting`), so that records of that rule can be written and checked to be worked out again under it. Reviews written meanwhile record the minimum they were read against.
    #[doc(hidden)]
    pub fn review_minimum_set(&mut self, minimum: IndicatorMinimum) {
        self.review_minimum = minimum;
    }

    /// Makes the next update of the live state after a write fail, as a test seam for that path.
    #[doc(hidden)]
    pub fn fault_refresh_next(&mut self) {
        self.fault_refresh = true;
    }

    fn live(&mut self) -> Result<&mut Live, Error> {
        if self.live.is_none() {
            self.live = Some(Live::build(
                &mut self.store,
                &self.efficiency_recipe,
                self.study_counted,
                self.guessable_rule,
                self.intake_cost,
            )?);
        }
        self.live
            .as_mut()
            .ok_or_else(|| Error::Internal("the live state was not built".to_string()))
    }

    /// Compares the live state with one built afresh from the log; returns a description of each difference. Empty when the cache is faithful (or not built).
    #[doc(hidden)]
    pub fn live_verify(&mut self) -> Result<Vec<String>, Error> {
        let Some(live) = &self.live else {
            return Ok(Vec::new());
        };
        let fresh = Live::build(
            &mut self.store,
            &self.efficiency_recipe,
            self.study_counted,
            self.guessable_rule,
            self.intake_cost,
        )?;
        Ok(live_differences(live, &fresh, LiveCompared::OneStore))
    }

    /// Compares the live state (built if need be) with another session's, as folded from another store's log: empty when the two folded the same events alike. The device ids differ, and with them a card's own confirmation-delay draw, which is the device's until a record settles it; the rest must not.
    #[doc(hidden)]
    pub fn live_compare(&mut self, other: &mut Session) -> Result<Vec<String>, Error> {
        let other = other.live()?;
        Ok(live_differences(
            self.live()?,
            other,
            LiveCompared::TwoStores,
        ))
    }

    /// Appends an event that changes what the live state is built from, and drops the live state; `in_force_among` picks, from the ledger, the events of its kind that the latest of is in force. The log is read again to tell (the next live state reads the same ledger); if it cannot be, the event stands and the reading's failure is the refresh problem.
    fn append_rebuilding<P: EventPayload>(
        &mut self,
        payload: &P,
        in_force_among: impl Fn(&EventLedger, &str) -> Vec<EventNotInForce>,
    ) -> Result<SessionWritten, Error> {
        let (event, _) = self.store.event_append(payload)?;
        self.live = None;
        let (not_in_force, refresh_problem) = match self.store.ledger() {
            Ok(ledger) => (in_force_among(&ledger, &event.event_id), None),
            Err(error) => (
                Vec::new(),
                Some(format!("the log could not be read again: {error}")),
            ),
        };
        Ok(SessionWritten {
            event,
            refresh_problem,
            not_in_force,
        })
    }

    // Collection operations.

    /// Imports the collection at `source` in one call: `store::anki_import_prepare` then `anki_import_commit`.
    pub fn anki_import(
        &mut self,
        source: &Path,
        replace: AnkiImportReplace,
    ) -> Result<AnkiImported, Error> {
        let imported = self.store.anki_import(source, replace)?;
        self.live = None;
        self.media_resolver = None;
        Ok(imported)
    }

    /// Records an import prepared (possibly on another thread) by `store::anki_import_prepare`.
    pub fn anki_import_commit(
        &mut self,
        prepared: AnkiImportPrepared,
        replace: AnkiImportReplace,
    ) -> Result<AnkiImported, Error> {
        let imported = self.store.anki_import_commit(prepared, replace)?;
        self.live = None;
        self.media_resolver = None;
        Ok(imported)
    }

    /// Imports a deck package in one call (`store::Store::deck_import`).
    pub fn deck_import(
        &mut self,
        package: &Path,
        options: &DeckImportOptions,
    ) -> Result<DeckImportDone, Error> {
        let done = self.store.deck_import(package, options)?;
        self.live = None;
        self.media_resolver = None;
        Ok(done)
    }

    /// Records a deck import prepared and stored (possibly on another thread) by `deck_import::deck_import_prepare` and `deck_import_store`.
    pub fn deck_import_commit(&mut self, stored: DeckImportStored) -> Result<DeckImported, Error> {
        let imported = self.store.deck_import_commit(stored)?;
        self.live = None;
        self.media_resolver = None;
        Ok(imported)
    }

    /// The media of the latest import, for use on any thread.
    pub fn media_resolver(&mut self) -> Result<MediaResolver, Error> {
        if self.media_resolver.is_none() {
            let entries = self.store.index()?.media_entries()?;
            self.media_resolver = Some(MediaResolver::new(self.store.paths(), entries));
        }
        self.media_resolver
            .clone()
            .ok_or_else(|| Error::Internal("the media resolver was not built".to_string()))
    }

    /// Merges a batch of events from the mailbox `mailbox_id`, each with the mailbox's number for it, beside the numbers of the records `skipped` that this device could not use, given up to its number `mailbox_through` (`store::Store::events_merge`, in one transaction: the numbers checked, the events not held stored verbatim, a marker of the merge, the mailbox's cursor). Refused while a card is up, whose decision was made on the log without them. The files an import names (its snapshot and media manifest) must be in the store already, or the batch is refused; the media its cards reference may follow. Whatever arrived, the live state and the media are worked out again from the log on next use.
    pub fn events_merge(
        &mut self,
        batch: &[(i64, EventWire)],
        skipped: &[i64],
        mailbox_id: &str,
        mailbox_through: i64,
    ) -> Result<EventsMerged, Error> {
        if self.showing.is_some() {
            return Err(self.transition_error("events_merge"));
        }
        let merged = self
            .store
            .events_merge(batch, skipped, mailbox_id, mailbox_through)?;
        if !merged.arrived.is_empty() {
            self.live = None;
            self.media_resolver = None;
        }
        Ok(merged)
    }

    /// Hands a deck of the latest import over to Shuhari, or, for a deck already handed over, refreshes which of its cards Anki has suspended.
    pub fn deck_handover(&mut self, deck_id: i64) -> Result<SessionWritten, Error> {
        let event = deck_handover_event(self.store.index()?, deck_id)?;
        self.append_rebuilding(&event, |ledger, event_id| {
            handover_not_in_force(ledger, deck_id, event_id)
        })
    }

    pub fn settings(&mut self) -> Result<Settings, Error> {
        Ok(Settings::current(&*self.store.ledger()?))
    }

    /// Records new settings, all of them stated: a value not given keeps the one in force.
    pub fn settings_set(&mut self, change: &SettingsChange) -> Result<SessionWritten, Error> {
        if change.is_empty() {
            return Err(ErrorUser::SettingsInvalid {
                detail: "give at least one setting".to_string(),
            }
            .into());
        }
        let settings = self.settings()?.changed(change);
        settings
            .write_check()
            .map_err(|detail| ErrorUser::SettingsInvalid { detail })?;
        self.append_rebuilding(&settings.event(), |ledger, event_id| {
            settings_not_in_force(ledger, event_id)
        })
    }

    /// Makes condition C4 of a research frozen file the model in use.
    pub fn model_load_frozen(&mut self, path: &Path) -> Result<SessionWritten, Error> {
        let event = model_frozen_event(path)?;
        self.append_rebuilding(&event, |ledger, event_id| {
            model_not_in_force(ledger, event_id)
        })
    }

    /// Fits the model to every usable card history (Anki's and Shuhari's) with each of `seeds`, on up to `threads` threads, and makes the best fit the model in use unless the model in use does as well on the same reviews (see `model_source::model_fit_decide`); that outcome is recorded too. Refused, writing nothing, when every seed falls back to the library's defaults (`ErrorUser::FitFallback`). A fit asked for: `model_fit_job`, `SessionFitJob::run` and `model_fit_store` in one call.
    pub fn model_fit(
        &mut self,
        seeds: &[u64],
        threads: NonZeroUsize,
    ) -> Result<SessionFitted, Error> {
        let job = self.model_fit_job(seeds, ModelFitRequest::Asked)?;
        let run = job.run(threads, &|| {})?;
        match self.model_fit_store(run)? {
            SessionFitStored::Written(fitted) => Ok(*fitted),
            SessionFitStored::OutOfDate(why) => Err(Error::Internal(format!(
                "a fit made under the session's lock was out of date: {why:?}"
            ))),
        }
    }

    /// What a fit of every usable card history with each of `seeds` takes, for `SessionFitJob::run` on any thread without the session; `model_fit_store` then records the outcome. Refused, before anything is fitted, for seeds `model::model_fit_best` refuses.
    pub fn model_fit_job(
        &mut self,
        seeds: &[u64],
        request: ModelFitRequest,
    ) -> Result<SessionFitJob, Error> {
        if seeds.is_empty() || seeds.len() as u64 > MODEL_FIT_SEEDS_MAX {
            return Err(ErrorUser::FitSeeds {
                detail: format!(
                    "{} seeds; a fit tries 1 to {MODEL_FIT_SEEDS_MAX}",
                    seeds.len()
                ),
            }
            .into());
        }
        let now_ms = self.store.now().time_ms;
        let collected = collection_inputs(&mut self.store)?;
        let (instances, cards_excluded) = fit_instances(&collected.inputs.cards);
        let (runs, items) = model_fit_items(&instances);
        let eligibility = cards_eligibility(self.store.index()?, &collected.ledger)?;
        Ok(SessionFitJob {
            request,
            seeds: seeds.to_vec(),
            runs,
            items,
            in_use: ModelInUse::latest(&collected.ledger),
            import_seq: collected
                .ledger
                .imports
                .iter()
                .map(|import| import.seq)
                .max(),
            threshold: Settings::current(&collected.ledger).recall_threshold,
            current: eligible_current(&eligibility, &collected.inputs.cards),
            now_ms,
            cards_excluded,
            seeds_done: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// Records the outcome of a fit made on another thread, unless the job it was made from is out of date (`SessionFitOutOfDate`), which writes nothing: the event `model_fit` would have written for the same job, the new model's `model-fit` or the `model-fit-kept` keeping the model in use.
    pub fn model_fit_store(&mut self, run: SessionFitRun) -> Result<SessionFitStored, Error> {
        let ledger = self.store.ledger()?;
        let in_use = ModelInUse::latest(&ledger).map(|in_use| in_use.entry.event_id);
        if in_use != run.in_use_event_id {
            // An expected race: the model in use changed while the fit ran, so the fit was weighed against a model no longer in use.
            return Ok(SessionFitStored::OutOfDate(
                SessionFitOutOfDate::ModelChanged,
            ));
        }
        if ledger.imports.iter().any(|import| {
            Some(import.seq) > run.import_seq && import_rows_changed(&import.payload) > 0
        }) {
            // An expected race: an import changed Anki's history while the fit ran, so it was fitted, and the model in use scored, on a history that is no longer the store's.
            return Ok(SessionFitStored::OutOfDate(
                SessionFitOutOfDate::HistoryImported,
            ));
        }
        let (written, adopted) = match &run.decided.event {
            ModelFitEvent::Adopted(event) => (
                self.append_rebuilding(event, |ledger, event_id| {
                    model_not_in_force(ledger, event_id)
                })?,
                true,
            ),
            ModelFitEvent::Kept(event) => {
                (self.append_rebuilding(event, |_, _| Vec::new())?, false)
            }
        };
        Ok(SessionFitStored::Written(Box::new(SessionFitted {
            written,
            adopted,
            best: run.decided.best,
            incumbent: run.decided.incumbent,
            fingerprint_fit: run.fingerprint_fit,
            fingerprint_in_use: run.fingerprint_in_use,
            change: run.change,
            cards_excluded: run.cards_excluded,
        })))
    }

    /// Where the model stands against the rule for fitting it automatically (`model_source::model_refit_due`), with what the rule read.
    pub fn model_refit(&mut self) -> Result<SessionModelRefit, Error> {
        let collected = collection_inputs(&mut self.store)?;
        Ok(model_refit_of(
            &collected.ledger,
            &collected.inputs.cards,
            self.store.device_id(),
        ))
    }

    /// Makes the library's default FSRS-7 parameters the model in use, for a collection with too little data to fit.
    pub fn model_default(&mut self) -> Result<SessionWritten, Error> {
        self.append_rebuilding(&model_default_event(), |ledger, event_id| {
            model_not_in_force(ledger, event_id)
        })
    }

    // The efficiency table.

    /// The model in use and the key of its efficiency table under the settings in use.
    fn efficiency_in_use(&mut self) -> Result<(Model, EfficiencyKey), Error> {
        let ledger = self.store.ledger()?;
        let model = ModelInUse::required(&ledger)?;
        let key = efficiency_key(&model, &Settings::current(&ledger), &self.efficiency_recipe);
        Ok((model.model, key))
    }

    /// Where the efficiency table for the model and settings in use stands in the index.
    pub fn efficiency_status(&mut self) -> Result<SessionEfficiency, Error> {
        let (_, key) = self.efficiency_in_use()?;
        let read = efficiency_read(&mut self.store, &key)?;
        Ok(SessionEfficiency {
            key,
            status: EfficiencyStatus::of(&read),
        })
    }

    /// What building the efficiency table for the model and settings in use takes, for `SessionEfficiencyJob::run` on another thread. Refused (`ErrorUser::EfficiencyUnsupported`) when no table can be built for them.
    pub fn efficiency_job(&mut self) -> Result<SessionEfficiencyJob, Error> {
        let (model, key) = self.efficiency_in_use()?;
        if let Some(reason) = key.unsupported() {
            return Err(ErrorUser::EfficiencyUnsupported { reason }.into());
        }
        Ok(SessionEfficiencyJob { model, key })
    }

    /// Keeps `table` in the index in place of any there was, if it is the table for the model and settings in use, and drops the live state so that the next decision reads it; otherwise keeps nothing.
    pub fn efficiency_store(
        &mut self,
        table: &EfficiencyTable,
    ) -> Result<SessionEfficiencyStored, Error> {
        let (_, key) = self.efficiency_in_use()?;
        if table.key() != &key {
            // An expected race: the model or the settings changed while a job built the table on another thread. The table for them comes from a job taken now.
            return Ok(SessionEfficiencyStored::OutOfDate);
        }
        let stored = table
            .stored()
            .map_err(|error| Error::Internal(format!("storing the efficiency table: {error}")))?;
        self.store.index()?.efficiency_table_write(&stored)?;
        self.live = None;
        Ok(SessionEfficiencyStored::Kept)
    }

    /// Builds the efficiency table for the model and settings in use on `threads` threads and keeps it: `efficiency_job`, `SessionEfficiencyJob::run` and `efficiency_store` in one call. Returns where the table now stands.
    pub fn efficiency_build(&mut self, threads: NonZeroUsize) -> Result<SessionEfficiency, Error> {
        let job = self.efficiency_job()?;
        let table = job.run(threads, &|| {})?;
        match self.efficiency_store(&table)? {
            SessionEfficiencyStored::Kept => self.efficiency_status(),
            SessionEfficiencyStored::OutOfDate => Err(Error::Internal(
                "the efficiency table just built was for another model or settings than those in use"
                    .to_string(),
            )),
        }
    }

    // Queries.

    /// The decision the review step for `ask` (`review_next` or `review_new`) would make now, and for `SchedulerAsk::Next` the indicator read against `minimum`: the setting's, to decide whether to start, or none, as while reviewing; changes nothing. For `SchedulerAsk::New` there is no indicator, and `minimum` is not read.
    pub fn peek(
        &mut self,
        ask: SchedulerAsk,
        minimum: IndicatorMinimum,
    ) -> Result<SessionOutlook, Error> {
        let now_ms = self.store.now().time_ms;
        let live = self.live()?;
        let decision = live.decide(now_ms, ask)?;
        let indicator = match ask {
            SchedulerAsk::Next => Some(live.indicator(&decision.survey, minimum)?),
            SchedulerAsk::New => None,
        };
        let pick = match &decision.choice {
            SchedulerChoice::Card(pick) => Some(pick),
            SchedulerChoice::Nothing(_) => None,
        };
        let intake_cost = live.intake_cost_record(now_ms, &decision.survey, pick)?;
        Ok(SessionOutlook {
            now_ms,
            settings: live.settings.clone(),
            model_fit_event_id: live.model.entry.event_id.clone(),
            eligible: live.cards.len(),
            decision,
            cards_excluded: live.excluded(),
            indicator,
            intake_cost,
        })
    }

    /// The model's view of one card of the latest import, eligible or not.
    pub fn predict(&mut self, card_id: i64) -> Result<SessionPrediction, Error> {
        let now_ms = self.store.now().time_ms;
        let mut collected = collection_inputs(&mut self.store)?;
        let eligibility = cards_eligibility(self.store.index()?, &collected.ledger)?
            .remove(&card_id)
            .ok_or_else(|| ErrorUser::CardUnknown {
                card_id: card_id_anki(card_id),
            })?;
        let model = ModelInUse::required(&collected.ledger)?;
        let threshold = Settings::current(&collected.ledger).recall_threshold;
        let card = collected.inputs.cards.remove(&card_id).unwrap_or_default();
        let mut prediction = SessionPrediction {
            card_id: card_id_anki(card_id),
            eligibility,
            now_ms,
            recall_threshold: threshold,
            instances: 0,
            last_shown_ms: card.last_shown_ms,
            lapses: 0,
            first_exposures: 0,
            reviews_guessed: 0,
            memory: None,
            problem: None,
        };
        let history = match card.history(card_id) {
            Ok(history) => history,
            Err(problem) => {
                prediction.problem = Some(problem.reason);
                return Ok(prediction);
            }
        };
        prediction.instances = history.instances().len();
        prediction.lapses = history.lapses();
        prediction.first_exposures = history.first_exposures();
        prediction.reviews_guessed = card
            .reviews_guessed()
            .map_err(|error| Error::Internal(format!("card {card_id}'s reviews: {error}")))?;
        match memory_of(&model.model, threshold, card_id, &card) {
            Err(reason) => prediction.problem = Some(reason),
            Ok(None) => {}
            Ok(Some(memory)) => {
                let state = memory.cached.state;
                // A review after now (a clock stepped back) counts as just made, as the scheduler counts it.
                let elapsed_ms =
                    u64::try_from(now_ms.saturating_sub(memory.last_review_ms)).unwrap_or(0);
                let crossing = memory.cached.crossing;
                prediction.memory = Some(SessionPredictionMemory {
                    reviews: history.current().map_or(0, |run| run.reviews().len()),
                    last_review_ms: memory.last_review_ms,
                    stability: state.stability(),
                    difficulty: state.difficulty(),
                    stability_fast: state.stability_fast(),
                    recall_now: model.model.recall(&state, elapsed_ms),
                    crossing,
                    crossing_at_ms: crossing.moment_ms(memory.last_review_ms),
                });
            }
        }
        Ok(prediction)
    }

    /// The cards of the import in force matching `query` (`card_browse`'s rules), at most `limit` of them in the listing's order, with how many match; none with no import. Writes nothing, in any phase.
    pub fn browse_search(&mut self, query: &str, limit: usize) -> Result<CardBrowseFound, Error> {
        if !self.browse_ensure()? {
            return Ok(CardBrowseFound {
                rows: Vec::new(),
                total: 0,
            });
        }
        let (browse, statuses) = self.browse_parts()?;
        let (entries, total) = browse.search(query, limit);
        let rows = entries
            .into_iter()
            .map(|entry| {
                Ok(CardBrowseRow {
                    card_id: entry.card_id,
                    deck: entry.deck.clone(),
                    question: browse_text_short(&entry.question),
                    answer: browse_text_short(&entry.answer),
                    status: browse_status_of(statuses, entry.card_id)?,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        Ok(CardBrowseFound { rows, total })
    }

    /// One card of the import in force in full: its sides rendered as the review screen renders them, its note, the history the model is given and what the model says of it now. Writes nothing, in any phase.
    pub fn browse_card(&mut self, card_id: i64) -> Result<CardBrowseDetail, Error> {
        let unknown = || -> Error {
            ErrorUser::CardUnknown {
                card_id: card_id_anki(card_id),
            }
            .into()
        };
        if !self.browse_ensure()? {
            return Err(unknown());
        }
        let (browse, statuses) = self.browse_parts()?;
        let entry = browse
            .entries
            .iter()
            .find(|entry| entry.card_id == card_id)
            .ok_or_else(unknown)?;
        let deck = entry.deck.clone();
        let status = browse_status_of(statuses, card_id)?;
        // Why the listing has it as one Shuhari cannot show where rendering alone would not say: a card the index cannot account for.
        let unsupported = entry
            .unsupported
            .clone()
            .or_else(|| statuses.problems.get(&card_id).cloned());
        let versions = self.media_resolver()?.versions();
        let media_base = self.media_base.with_versions(versions);
        let index = self.store.index()?;
        let card = index.card(card_id)?.ok_or_else(unknown)?;
        let note = index.note(card.nid)?;
        let notetype = match &note {
            Some(note) => index.notetype(note.mid)?,
            None => None,
        };
        let rendered = anki_card_render(&card, note.as_ref(), notetype.as_ref(), &media_base)
            .map(|rendered| CardBrowseRendered {
                question_document: rendered.frame_document(CardSide::Question),
                answer_document: rendered.frame_document(CardSide::Answer),
                question_sounds: rendered.question().sounds().to_vec(),
                answer_sounds: rendered.answer().sounds().to_vec(),
            })
            .map_err(|reason| reason.to_string())
            .and_then(|rendered| match unsupported {
                Some(reason) => Err(reason),
                None => Ok(rendered),
            });
        let fields = note.as_ref().map_or_else(Vec::new, |note| {
            note.fields
                .iter()
                .enumerate()
                .map(|(ord, value)| CardBrowseField {
                    name: notetype
                        .as_ref()
                        .and_then(|notetype| notetype.fields.get(ord))
                        .map(|field| field.name.clone()),
                    text: html_text_line(value),
                })
                .collect()
        });
        let tags = note.as_ref().map_or_else(Vec::new, |note| {
            note.tags.split_whitespace().map(str::to_string).collect()
        });
        let collected = collection_inputs(&mut self.store)?;
        let anki_rows_dropped = collected
            .conflicts
            .iter()
            .filter(|conflict| {
                conflict.kind == ConflictKind::Dropped && conflict.row.cid == card_id
            })
            .count();
        let inputs = collected
            .inputs
            .cards
            .get(&card_id)
            .cloned()
            .unwrap_or_default();
        let mut problem = inputs.history(card_id).err().map(|problem| problem.reason);
        let mut history: Vec<CardBrowseReview> = inputs
            .anki_rows
            .iter()
            .map(|row| {
                let role = history_row_role(row);
                CardBrowseReview {
                    time_ms: row.time_ms,
                    grade: match role {
                        HistoryRowRole::Review => Grade::from_rating(row.ease),
                        HistoryRowRole::Cram | HistoryRowRole::Reset | HistoryRowRole::Ungraded => {
                            None
                        }
                    },
                    source: CardBrowseSource::Anki {
                        kind: row.kind,
                        role,
                    },
                }
            })
            .collect();
        let in_force = match shuhari_in_force(&inputs.reviews, &inputs.corrections) {
            Ok(in_force) => Some(in_force),
            Err(error) => {
                // The same failure makes the history unusable, so `problem` already says why; the reviews are listed as pressed.
                problem.get_or_insert_with(|| error.to_string());
                None
            }
        };
        for (at, review) in inputs.reviews.iter().enumerate() {
            let pressed = match review.response {
                HistoryResponse::Graded(grade) => Some(grade),
                HistoryResponse::Stuck => None,
            };
            let (grade, guessed) = match &in_force {
                Some(in_force) => (in_force[at].grade, in_force[at].guessed),
                None => (pressed, review.guessed),
            };
            history.push(CardBrowseReview {
                time_ms: review.time_ms,
                grade,
                source: CardBrowseSource::Shuhari {
                    stuck: review.response == HistoryResponse::Stuck,
                    guessed,
                    corrected: in_force.is_some()
                        && inputs
                            .corrections
                            .iter()
                            .any(|correction| correction.review_id == review.review_id),
                },
            });
        }
        history.sort_by_key(|review| review.time_ms);
        let now_ms = self.store.now().time_ms;
        let prediction = if self.browse_live()? {
            let live = self
                .live
                .as_ref()
                .ok_or_else(|| Error::Internal("the live state was not built".to_string()))?;
            match live.cards.get(&card_id).map(|card| &card.memory) {
                Some(Ok(Some(memory))) => {
                    // A review after now (a clock stepped back) counts as just made, as the scheduler counts it.
                    let elapsed_ms =
                        u64::try_from(now_ms.saturating_sub(memory.last_review_ms)).unwrap_or(0);
                    Some(CardBrowsePrediction {
                        recall_now: live.model.model.recall(&memory.cached.state, elapsed_ms),
                        due_at_ms: memory.cached.crossing.moment_ms(memory.last_review_ms),
                    })
                }
                _ => None,
            }
        } else {
            None
        };
        Ok(CardBrowseDetail {
            card_id,
            deck,
            notetype: notetype.map(|notetype| notetype.name),
            tags,
            fields,
            rendered,
            status,
            history,
            anki_rows_dropped,
            problem,
            prediction,
        })
    }

    /// How many times the browsing text index has been built in this session.
    #[doc(hidden)]
    pub fn browse_index_builds(&self) -> u64 {
        self.browse_index_builds
    }

    /// What building the browsing text index for the import in force takes, to run on any thread (`card_browse::CardBrowseJob::run`, most of the work of the first search after an import); `browse_store` then keeps it. At most one build is in flight per import: the job claims it until it is stored or given back (`browse_job_release`), and meanwhile every other caller is answered `Claimed`, to wait for it.
    pub fn browse_job(&mut self) -> Result<SessionBrowseJob, Error> {
        let Some(import) = self.store.index()?.import_latest()? else {
            return Ok(SessionBrowseJob::Ready);
        };
        if self
            .browse
            .as_ref()
            .is_some_and(|browse| browse.import_event_id == import.event_id)
        {
            return Ok(SessionBrowseJob::Ready);
        }
        if self.browse_claim.as_deref() == Some(import.event_id.as_str()) {
            return Ok(SessionBrowseJob::Claimed);
        }
        let job = CardBrowseJob::read(self.store.index()?, import.event_id.clone())?;
        self.browse_claim = Some(import.event_id);
        Ok(SessionBrowseJob::Build(Box::new(job)))
    }

    /// Gives back the claim a job for `import_event_id` took, when its build failed, so that the next caller builds.
    pub fn browse_job_release(&mut self, import_event_id: &str) {
        if self.browse_claim.as_deref() == Some(import_event_id) {
            self.browse_claim = None;
        }
    }

    /// Keeps a browsing text index built from `browse_job`, if its import is still the one in force and no index for it is kept already; whether it was kept. Either way the job's claim is given back.
    pub fn browse_store(&mut self, built: CardBrowseIndex) -> Result<bool, Error> {
        self.browse_job_release(&built.import_event_id);
        let Some(import) = self.store.index()?.import_latest()? else {
            return Ok(false);
        };
        if built.import_event_id != import.event_id {
            // An expected race: another import came into force while the index was built on another thread. The next search builds the one for it.
            return Ok(false);
        }
        if self
            .browse
            .as_ref()
            .is_some_and(|browse| browse.import_event_id == built.import_event_id)
        {
            // Built already, by a search that did not wait for the claim (`browse_ensure`): the index kept stays, with the states worked out against it.
            return Ok(false);
        }
        self.browse_statuses = None;
        self.browse = Some(built);
        self.browse_index_builds += 1;
        Ok(true)
    }

    /// Brings the browsing text index and the cards' states up to the import in force and the log; false with no import.
    fn browse_ensure(&mut self) -> Result<bool, Error> {
        let Some(import) = self.store.index()?.import_latest()? else {
            return Ok(false);
        };
        // Built in place even while another caller holds the claim: only the app waits for claims (before it searches), and the command-line tool and the tests do not take them.
        if self
            .browse
            .as_ref()
            .is_none_or(|browse| browse.import_event_id != import.event_id)
        {
            let job = CardBrowseJob::read(self.store.index()?, import.event_id.clone())?;
            let built = job.run()?;
            self.browse_store(built)?;
        }
        let ledger = self.store.ledger()?;
        if self.browse_statuses.as_ref().is_some_and(|statuses| {
            statuses.import_event_id == import.event_id && Arc::ptr_eq(&statuses.ledger, &ledger)
        }) {
            return Ok(true);
        }
        let collected = collection_inputs(&mut self.store)?;
        let eligibility = cards_eligibility(self.store.index()?, &collected.ledger)?;
        let live = if self.browse_live()? {
            self.live.as_ref()
        } else {
            None
        };
        let browse = self
            .browse
            .as_ref()
            .ok_or_else(|| Error::Internal("the browsing index was not built".to_string()))?;
        let mut statuses = HashMap::new();
        let mut problems = HashMap::new();
        for entry in &browse.entries {
            let (status, problem) = browse_status(
                entry,
                eligibility.get(&entry.card_id),
                collected.inputs.cards.get(&entry.card_id),
                live,
            );
            statuses.insert(entry.card_id, status);
            if let Some(problem) = problem {
                problems.insert(entry.card_id, problem);
            }
        }
        self.browse_statuses = Some(BrowseStatuses {
            import_event_id: import.event_id,
            ledger: collected.ledger,
            statuses,
            problems,
        });
        Ok(true)
    }

    /// Builds the live state if it is not built and there is a model in use; whether it is there.
    fn browse_live(&mut self) -> Result<bool, Error> {
        match self.live() {
            Ok(_) => Ok(true),
            Err(Error::User(ErrorUser::ModelNone)) => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn browse_parts(&self) -> Result<(&CardBrowseIndex, &BrowseStatuses), Error> {
        self.browse
            .as_ref()
            .zip(self.browse_statuses.as_ref())
            .ok_or_else(|| Error::Internal("browsing was not brought up to date".to_string()))
    }

    /// The latest import's media, renderability and conflicts, the decks, the model and the settings, and everything in the log this version left out.
    pub fn status(&mut self) -> Result<SessionStatus, Error> {
        let now_ms = self.store.now().time_ms;
        let device_id = self.store.device_id().to_string();
        let collected = collection_inputs(&mut self.store)?;
        let ledger = &collected.ledger;
        let index = self.store.index()?;
        let model = ModelInUse::latest(ledger);
        let settings = Settings::current(ledger);
        let eligibility = cards_eligibility(index, ledger)?;
        let current = eligible_current(&eligibility, &collected.inputs.cards);
        let fingerprint_of = |model: &Model| {
            model_fingerprint(model, settings.recall_threshold, &current, now_ms)
                .map_err(|error| error.to_string())
        };
        let fingerprint_in_use = model.as_ref().map(|model| fingerprint_of(&model.model));
        // Another model against the model in use: from it to the model in use if `to_in_use`, the other way otherwise.
        let compare = |other: &Model, to_in_use: bool| -> Result<SessionModelComparison, String> {
            let in_use = fingerprint_in_use
                .clone()
                .ok_or_else(|| "there is no model in use".to_string())??;
            let fingerprint = fingerprint_of(other)?;
            let change = if to_in_use {
                model_change(&fingerprint, &in_use)
            } else {
                model_change(&in_use, &fingerprint)
            };
            Ok(SessionModelComparison {
                fingerprint,
                change,
            })
        };
        let kept = model.as_ref().and_then(|model| {
            ledger
                .model_fits_kept
                .iter()
                .rev()
                .find(|kept| {
                    kept.place > model.entry.place
                        && kept.payload.model_fit_event_id == model.entry.event_id
                })
                .cloned()
        });
        let replaced = model
            .as_ref()
            .and_then(|model| ModelInUse::latest_before(ledger, model.entry.place));
        let efficiency = match &model {
            Some(model) => {
                let key = efficiency_key(model, &settings, &self.efficiency_recipe);
                let stored = index.efficiency_table_read()?;
                let status = EfficiencyStatus::of(&EfficiencyTable::read(stored.as_ref(), &key));
                Some(SessionEfficiency { key, status })
            }
            None => None,
        };
        let mut cards_excluded = Vec::new();
        let mut cards_unreferenced = Vec::new();
        for (card_id, state) in &eligibility {
            if *state != CardEligibility::Eligible {
                continue;
            }
            let inputs = collected
                .inputs
                .cards
                .get(card_id)
                .cloned()
                .unwrap_or_default();
            let reason = match &model {
                Some(model) => {
                    let (memory, crossing) =
                        card_memory(&model.model, &settings, *card_id, &inputs);
                    if let Err(reason) = crossing {
                        cards_unreferenced.push(CardProblem {
                            card_id: *card_id,
                            reason,
                        });
                    }
                    memory.err()
                }
                None => inputs.history(*card_id).err().map(|problem| problem.reason),
            };
            if let Some(reason) = reason {
                cards_excluded.push(CardProblem {
                    card_id: *card_id,
                    reason,
                });
            }
        }
        Ok(SessionStatus {
            import_latest: ledger.import_latest().cloned(),
            anki_import_here: ledger
                .imports
                .iter()
                .rev()
                .find(|import| {
                    import.payload.deck_import.is_none() && import.device_id == device_id
                })
                .cloned(),
            deck_imports_stale: deck_imports_stale(ledger),
            media: index.media()?,
            unsupported: index.cards_unsupported()?,
            decks: decks_summary(index, ledger)?,
            cards_left: cards_left_find(&collected.cards, ledger, &collected.seen),
            decks_missing: decks_missing_find(&index.decks()?, ledger),
            model: model.map(|model| SessionModelStatus {
                reviews_after_cutoff: reviews_after(
                    &collected.inputs.cards,
                    model.entry.payload.data_cutoff_ms,
                ),
                // Present: it was worked out for this model.
                fingerprint: fingerprint_in_use.clone().unwrap_or_else(|| {
                    Err("internal error: no fingerprint was worked out".to_string())
                }),
                kept: kept.map(|entry| SessionModelKept {
                    comparison: Model::new(&entry.payload.best_parameters)
                        .map_err(|error| error.to_string())
                        .and_then(|other| compare(&other, false)),
                    entry,
                }),
                replaced: replaced.map(|replaced| SessionModelReplaced {
                    comparison: compare(&replaced.model, true),
                    entry: replaced.entry,
                }),
                entry: model.entry,
            }),
            models_unusable: ModelInUse::unusable(ledger),
            settings,
            settings_unusable: Settings::unusable(ledger),
            reviews: ledger.reviews.len() as u64,
            reviews_scripted: ledger
                .reviews
                .iter()
                .filter(|review| review.payload.scripted == Some(true))
                .count() as u64,
            cards_excluded,
            cards_unreferenced,
            notices: collected.inputs.notices.clone(),
            reviews_guessed: collected
                .inputs
                .cards
                .values()
                // Reviews that cannot be put together make a card's history unusable; an eligible one is reported among the excluded cards.
                .filter_map(|inputs| inputs.reviews_guessed().ok())
                .map(|count| count as u64)
                .sum(),
            events_unknown: ledger.unknown,
            events_unreadable: ledger.unreadable.clone(),
            refit: model_refit_of(ledger, &collected.inputs.cards, self.store.device_id()),
            conflicts: collected.conflicts,
            efficiency,
        })
    }

    // Review steps.

    fn transition_error(&self, action: &'static str) -> Error {
        Error::SessionTransition {
            action,
            state: self.phase().describe(),
        }
    }

    /// The card the scheduler picks now, put up; or when there will be one. Every card that may be shown is on offer, the cards not yet due after everything else; the indicator only reads how useful the work is, read as while reviewing, against no minimum.
    pub fn review_next(&mut self) -> Result<SessionNext, Error> {
        self.present("review_next", SchedulerAsk::Next)
    }

    /// A new card on the user's request, whatever else is on offer; recorded as a user override.
    pub fn review_new(&mut self) -> Result<SessionNext, Error> {
        self.present("review_new", SchedulerAsk::New)
    }

    fn present(&mut self, action: &'static str, ask: SchedulerAsk) -> Result<SessionNext, Error> {
        if self.showing.is_some() {
            return Err(self.transition_error(action));
        }
        let now_ms = self.store.now().time_ms;
        let minimum = self.review_minimum;
        // Media URLs name the latest import's content, so a file a later import changes gets another URL.
        let versions = self.media_resolver()?.versions();
        let media_base = self.media_base.with_versions(versions);
        let live = self.live()?;
        let (decision, indicator) = live.decide_with_indicator(now_ms, ask, minimum)?;
        let excluded = live.excluded();
        let pick = match decision.choice {
            SchedulerChoice::Nothing(nothing) => {
                return Ok(SessionNext::Nothing(Box::new(SessionNothing {
                    nothing,
                    anomalies: decision.survey.anomalies,
                    cards_excluded: excluded,
                    indicator,
                })));
            }
            SchedulerChoice::Card(pick) => pick,
        };
        let scheduler =
            live.scheduler_record(now_ms, &decision.survey, &pick, &excluded, &indicator)?;
        let card_id = card_id_anki_parse(&pick.card_id).map_err(Error::Internal)?;
        let index = self.store.index()?;
        let import = index
            .import_latest()?
            .ok_or_else(|| Error::Internal("a card was picked with no import".to_string()))?;
        let card = index
            .card(card_id)?
            .ok_or_else(|| Error::Internal(format!("picked card {card_id} is not in the index")))?;
        let note = index.note(card.nid)?;
        let notetype = match &note {
            Some(note) => index.notetype(note.mid)?,
            None => None,
        };
        let rendered = anki_card_render(&card, note.as_ref(), notetype.as_ref(), &media_base)
            .map_err(|reason| {
                Error::Internal(format!("eligible card {card_id} does not render: {reason}"))
            })?;
        let (note, notetype) = note.zip(notetype).ok_or_else(|| {
            Error::Internal(format!("rendered card {card_id} has no note or note type"))
        })?;
        let showing = Showing {
            card_id,
            content: EventCardContent {
                import_event_id: import.event_id,
                note_id: note.id,
                note_mod_secs: note.mod_secs,
                notetype_id: notetype.id,
                notetype_mtime_secs: notetype.mtime_secs,
                card_ord: card.ord,
                extra: Default::default(),
            },
            scheduler: scheduler.clone(),
            phase: SessionPhase::Presented,
            question_document: rendered.frame_document(CardSide::Question),
            question_sounds: rendered.question().sounds().to_vec(),
            answer_document: rendered.frame_document(CardSide::Answer),
            answer_sounds: rendered.answer().sounds().to_vec(),
            shown: None,
            reveal: None,
            focus_lapses: Vec::new(),
        };
        let presented = SessionPresented {
            card_id: pick.card_id.clone(),
            question_document: showing.question_document.clone(),
            question_sounds: showing.question_sounds.clone(),
            scheduler,
            indicator,
        };
        self.showing = Some(showing);
        Ok(SessionNext::Presented(Box::new(presented)))
    }

    /// The question frame has loaded, at `shown_ms` on the front end's clock.
    pub fn review_shown(&mut self, shown_ms: i64) -> Result<(), Error> {
        if self.phase() != SessionPhase::Presented {
            return Err(self.transition_error("review_shown"));
        }
        let received_ms = self.store.now().time_ms;
        let showing = self.showing_mut()?;
        showing.shown = Some((shown_ms, received_ms));
        showing.phase = SessionPhase::Shown;
        Ok(())
    }

    fn showing_mut(&mut self) -> Result<&mut Showing, Error> {
        self.showing
            .as_mut()
            .ok_or_else(|| Error::Internal("no card is up".to_string()))
    }

    /// A reveal button was pressed at `reveal_ms`; gives the answer. Writes nothing: a graded review is written at the grade, a stuck one when the user moves on.
    pub fn review_reveal(
        &mut self,
        button: EventRevealButton,
        reveal_ms: i64,
        focus_lapses: Vec<EventFocusLapse>,
    ) -> Result<SessionAnswer, Error> {
        if self.phase() != SessionPhase::Shown {
            return Err(self.transition_error("review_reveal"));
        }
        let phase = match button {
            EventRevealButton::Show => SessionPhase::Revealed,
            EventRevealButton::Stuck => SessionPhase::Stuck,
            EventRevealButton::Other(_) => {
                return Err(Error::Internal(format!(
                    "reveal button {:?} is not one this version offers",
                    button.as_str()
                )));
            }
        };
        let received_ms = self.store.now().time_ms;
        let showing = self.showing_mut()?;
        showing.reveal = Some((reveal_ms, received_ms));
        showing.focus_lapses.extend(focus_lapses);
        showing.phase = phase;
        Ok(SessionAnswer {
            answer_document: showing.answer_document.clone(),
            answer_sounds: showing.answer_sounds.clone(),
        })
    }

    /// The revealed card was graded at `answered_ms`, marked as a guess or not; its answer frame had loaded at `answer_shown_ms`.
    pub fn review_grade(
        &mut self,
        grade: Grade,
        guessed: bool,
        answer_shown_ms: i64,
        answered_ms: i64,
        focus_lapses: Vec<EventFocusLapse>,
    ) -> Result<SessionWritten, Error> {
        if self.phase() != SessionPhase::Revealed {
            return Err(self.transition_error("review_grade"));
        }
        let received_ms = self.store.now().time_ms;
        self.review_write(
            EventRevealButton::Show,
            focus_lapses,
            ReviewEnd {
                answer_shown_ms: Some(answer_shown_ms),
                answered: Some(ReviewAnswered {
                    grade,
                    guessed,
                    answered_ms,
                    received_ms,
                }),
                continued: None,
            },
        )
    }

    /// Moves on from a stuck card at `continued_ms`; its answer frame had loaded at `answer_shown_ms`. Writes the review.
    pub fn review_continue(
        &mut self,
        answer_shown_ms: i64,
        continued_ms: i64,
        focus_lapses: Vec<EventFocusLapse>,
    ) -> Result<SessionWritten, Error> {
        if self.phase() != SessionPhase::Stuck {
            return Err(self.transition_error("review_continue"));
        }
        let received_ms = self.store.now().time_ms;
        self.review_write(
            EventRevealButton::Stuck,
            focus_lapses,
            ReviewEnd {
                answer_shown_ms: Some(answer_shown_ms),
                answered: None,
                continued: Some((continued_ms, received_ms)),
            },
        )
    }

    /// Writes the review of the card up, then (only once written) takes the card down and updates the live state.
    fn review_write(
        &mut self,
        button: EventRevealButton,
        focus_lapses: Vec<EventFocusLapse>,
        end: ReviewEnd,
    ) -> Result<SessionWritten, Error> {
        let showing = self
            .showing
            .clone()
            .ok_or_else(|| Error::Internal("no card is up".to_string()))?;
        let (Some((shown_ms, shown_received_ms)), Some((reveal_ms, reveal_received_ms))) =
            (showing.shown, showing.reveal)
        else {
            return Err(Error::Internal(
                "a review is written only after shown and reveal".to_string(),
            ));
        };
        let mut lapses = showing.focus_lapses.clone();
        lapses.extend(focus_lapses);
        let review = EventReview {
            card_id: card_id_anki(showing.card_id),
            content: showing.content.clone(),
            response_mode: EventResponseMode::SelfGraded,
            shown_ms,
            shown_received_ms,
            reveal_button: button.clone(),
            reveal_ms,
            reveal_received_ms,
            answer_shown_ms: end.answer_shown_ms,
            answered_ms: end.answered.map(|answered| answered.answered_ms),
            answered_received_ms: end.answered.map(|answered| answered.received_ms),
            grade: end.answered.map(|answered| answered.grade.rating() as u8),
            guessed: end.answered.map(|answered| answered.guessed),
            continued_ms: end.continued.map(|(continued_ms, _)| continued_ms),
            continued_received_ms: end.continued.map(|(_, received_ms)| received_ms),
            focus_lapses: lapses,
            scheduler: showing.scheduler.clone(),
            scripted: self.scripted.then_some(true),
            client: None,
            extra: Default::default(),
        };
        let (event, review) = self.store.event_append(&review)?;
        // Written: from here on nothing fails.
        self.showing = None;
        self.previous = Some(SessionPrevious {
            card_id: card_id_anki(showing.card_id),
            question_document: showing.question_document,
            question_sounds: showing.question_sounds,
            answer_document: showing.answer_document,
            answer_sounds: showing.answer_sounds,
            review_event_id: event.event_id.clone(),
            reveal_button: button,
            grade: end.answered.map(|answered| answered.grade),
            guessed: end.answered.is_some_and(|answered| answered.guessed),
        });
        let refresh_problem = match self.live_place(&event) {
            Err(problem) => Some(problem),
            Ok(None) => None,
            Ok(Some(place)) => {
                let entry = LedgerEntry::from_record(&event, place, review);
                self.live_update(
                    showing.card_id,
                    place,
                    Some(&event.event_id),
                    Written {
                        showing: Some(CardShowing::of_review(&entry)),
                        study: StudyShowing::of_review(&entry),
                        assignment: assignment_arm(&entry.payload.scheduler),
                        answer: WrittenAnswer::Review(Box::new(entry.clone())),
                    },
                    |inputs| inputs.review_add(&entry),
                )
            }
        };
        Ok(SessionWritten {
            event,
            refresh_problem,
            not_in_force: Vec::new(),
        })
    }

    /// The place in the fold of an event this session has just written, for the live state to take it in place; None, the live state dropped (to be rebuilt from the log on next use), when there is none or the event does not sort after everything it holds. Never fails: an error is a problem with the update, the live state dropped, returned.
    fn live_place(&mut self, event: &EventRecord) -> Result<Option<i64>, String> {
        if std::mem::take(&mut self.fault_refresh) {
            self.live = None;
            return Err("the live state was not updated (injected for a test)".to_string());
        }
        let Some(live) = self.live.as_mut() else {
            return Ok(None);
        };
        let place = live.order.append(event);
        if place.is_none() {
            self.live = None;
        }
        Ok(place)
    }

    /// Brings one card of the live state, the showings and the study, up to date after the event at the place `event_place` (`live_place`) about it was written. Never fails: a problem drops the live state (rebuilt from the log on next use) and is returned.
    fn live_update(
        &mut self,
        card_id: i64,
        event_place: i64,
        review_event_id: Option<&str>,
        written: Written,
        update: impl FnOnce(&mut CardInputs) -> Result<(), String>,
    ) -> Option<String> {
        let Written {
            showing,
            study,
            assignment,
            answer,
        } = written;
        let live = self.live.as_mut()?;
        // Whether an answer counts among the answer times needs the card's history, which the live state keeps only for eligible cards; one that left while it was up (an import or a handover meanwhile) is expected, and the live state is built again from the log on next use.
        if !matches!(answer, WrittenAnswer::None) && !live.cards.contains_key(&card_id) {
            self.live = None;
            return None;
        }
        if let Some(review_event_id) = review_event_id {
            live.review_cards
                .insert(review_event_id.to_string(), card_id);
        }
        if let Some(study) = study {
            live.study.push(study);
        }
        if let Some(arm) = assignment {
            live.assignments.entry(card_id).or_insert(arm);
        }
        match answer {
            WrittenAnswer::None => {}
            WrittenAnswer::Review(entry) => live.answer_times.review_add(&entry),
            WrittenAnswer::Correction(correction) => live.answer_times.correction_add(&correction),
        }
        let after_before = live.showings_after();
        // A card no longer eligible is not in the live state, but its showing still counts for the others.
        if let Some(card) = live.cards.get_mut(&card_id) {
            if let Err(reason) = update(&mut card.inputs) {
                self.live = None;
                return Some(format!(
                    "card {card_id}'s event was written but not understood: {reason}"
                ));
            }
            (card.memory, card.crossing) =
                card_memory(&live.model.model, &live.settings, card_id, &card.inputs);
            card.first_day = deck_cost_card(card_id, &card.inputs);
            live.answer_times.card_update(card_id, &card.inputs);
        }
        live.reference_refresh();
        let showings = match (after_before, live.showings_after()) {
            // A failure earlier than every one pending before is pending now: a correction made it one, and the showings since it are the log's. (A review just written that is one has none after it.)
            (before, Some(after))
                if before.is_none_or(|before| after < before) && after != event_place =>
            {
                match self.store.ledger() {
                    Ok(ledger) => card_showings(&ledger),
                    Err(error) => {
                        self.live = None;
                        return Some(format!(
                            "the showings since a lapse could not be read again: {error}"
                        ));
                    }
                }
            }
            _ => {
                let mut showings = std::mem::take(&mut live.showings);
                showings.extend(showing);
                showings
            }
        };
        live.showings_keep(showings);
        None
    }

    /// The grade and guess mark in force for one of a card's reviews, from the live state when it holds the card and from the log otherwise; None if the review is not among those its card's history uses.
    fn review_in_force(
        &mut self,
        card_id: i64,
        review_event_id: &str,
    ) -> Result<Option<HistoryInForce>, Error> {
        let inputs = match self.live.as_ref().and_then(|live| live.cards.get(&card_id)) {
            Some(card) => card.inputs.clone(),
            None => collection_inputs(&mut self.store)?
                .inputs
                .cards
                .remove(&card_id)
                .unwrap_or_default(),
        };
        // Inputs built from the log hold only corrections of their own reviews, with distinct places in the log, which is all this fails on.
        inputs
            .review_in_force(review_event_id)
            .map_err(|error| Error::Internal(format!("card {card_id}'s reviews: {error}")))
    }

    /// Takes down the card that is up. After a stuck press, writes its review (with no continue); otherwise writes a `review-abandoned`. `answer_shown_ms` is when the answer frame had loaded, if the answer is up and the front end knows. With no card up and nothing given, writes nothing (a front end may abandon on closing without knowing); given something with no card up, or an answer time with no answer up, it refuses, rather than drop what it was given.
    pub fn review_abandon(
        &mut self,
        answer_shown_ms: Option<i64>,
        focus_lapses: Vec<EventFocusLapse>,
    ) -> Result<Option<SessionWritten>, Error> {
        let phase = self.phase();
        match phase {
            SessionPhase::Idle if answer_shown_ms.is_none() && focus_lapses.is_empty() => {
                return Ok(None);
            }
            SessionPhase::Idle => return Err(self.transition_error("review_abandon")),
            SessionPhase::Presented | SessionPhase::Shown if answer_shown_ms.is_some() => {
                return Err(self.transition_error("review_abandon"));
            }
            SessionPhase::Stuck => {
                return self
                    .review_write(
                        EventRevealButton::Stuck,
                        focus_lapses,
                        ReviewEnd {
                            answer_shown_ms,
                            answered: None,
                            continued: None,
                        },
                    )
                    .map(Some);
            }
            _ => {}
        }
        let showing = self
            .showing
            .clone()
            .ok_or_else(|| Error::Internal("no card is up".to_string()))?;
        let abandoned_received_ms = self.store.now().time_ms;
        let mut lapses = showing.focus_lapses.clone();
        lapses.extend(focus_lapses);
        let abandoned = EventReviewAbandoned {
            card_id: card_id_anki(showing.card_id),
            content: showing.content.clone(),
            shown_ms: showing.shown.map(|(front, _)| front),
            shown_received_ms: showing.shown.map(|(_, received)| received),
            answer_shown: phase == SessionPhase::Revealed,
            reveal_ms: showing.reveal.map(|(front, _)| front),
            reveal_received_ms: showing.reveal.map(|(_, received)| received),
            answer_shown_ms,
            abandoned_received_ms,
            focus_lapses: lapses,
            scheduler: showing.scheduler.clone(),
            scripted: self.scripted.then_some(true),
            client: None,
            extra: Default::default(),
        };
        let (event, abandoned) = self.store.event_append(&abandoned)?;
        self.showing = None;
        let refresh_problem = match self.live_place(&event) {
            Err(problem) => Some(problem),
            Ok(None) => None,
            Ok(Some(place)) => {
                let entry = LedgerEntry::from_record(&event, place, abandoned);
                self.live_update(
                    showing.card_id,
                    place,
                    None,
                    Written {
                        showing: CardShowing::of_abandoned(&entry),
                        study: StudyShowing::of_abandoned(&entry),
                        assignment: assignment_arm(&entry.payload.scheduler),
                        answer: WrittenAnswer::None,
                    },
                    |inputs| {
                        inputs.abandoned_add(&entry);
                        Ok(())
                    },
                )
            }
        };
        Ok(Some(SessionWritten {
            event,
            refresh_problem,
            not_in_force: Vec::new(),
        }))
    }

    /// Replaces the grade of a review, its guess mark, or both, by its event id; what is not given stays as it was.
    pub fn review_correct(
        &mut self,
        review_event_id: &str,
        grade: Option<Grade>,
        guessed: Option<bool>,
    ) -> Result<SessionWritten, Error> {
        let card_id = match self.live.as_ref() {
            Some(live) => live.review_cards.get(review_event_id).copied(),
            None => reviews_card(&*self.store.ledger()?)
                .get(review_event_id)
                .copied(),
        }
        .ok_or_else(|| ErrorUser::ReviewUnknown {
            event_id: review_event_id.to_string(),
        })?;
        if grade.is_none() && guessed.is_none() {
            return Err(ErrorUser::CorrectionEmpty.into());
        }
        // A stuck press cannot be a guess: setting or clearing a mark needs a grade in force, this correction's or one already given.
        if guessed.is_some() && grade.is_none() {
            let in_force = self.review_in_force(card_id, review_event_id)?;
            if in_force.is_none_or(|in_force| in_force.grade.is_none()) {
                return Err(ErrorUser::GuessStuck {
                    event_id: review_event_id.to_string(),
                }
                .into());
            }
        }
        let correction = EventReviewCorrection {
            review_event_id: review_event_id.to_string(),
            grade: grade.map(|grade| grade.rating() as u8),
            guessed,
            client: None,
            extra: Default::default(),
        };
        let (event, correction) = self.store.event_append(&correction)?;
        if let Some(previous) = self
            .previous
            .as_mut()
            .filter(|previous| previous.review_event_id == review_event_id)
        {
            if grade.is_some() {
                previous.grade = grade;
            }
            if let Some(guessed) = guessed {
                previous.guessed = guessed;
            }
        }
        let refresh_problem = match self.live_place(&event) {
            Err(problem) => Some(problem),
            Ok(None) => None,
            Ok(Some(place)) => {
                let written = Written {
                    answer: WrittenAnswer::Correction(correction.clone()),
                    ..Written::default()
                };
                self.live_update(card_id, place, None, written, |inputs| {
                    inputs.correction_add(
                        place,
                        &correction.review_event_id,
                        correction.grade,
                        correction.guessed,
                    )
                })
            }
        };
        Ok(SessionWritten {
            event,
            refresh_problem,
            not_in_force: Vec::new(),
        })
    }
}

/// Whose live states `live_differences` compares.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LiveCompared {
    /// One store's, kept and built afresh: they must be equal throughout.
    OneStore,
    /// Two stores' folded from the same events: equal but for the device id.
    TwoStores,
}

/// A description of each difference between two live states.
fn live_differences(live: &Live, fresh: &Live, compared: LiveCompared) -> Vec<String> {
    let mut differences = Vec::new();
    if live.model.entry.event_id != fresh.model.entry.event_id {
        differences.push("model in use".to_string());
    }
    if live.settings != fresh.settings {
        differences.push("settings".to_string());
    }
    if live.review_cards != fresh.review_cards {
        differences.push("review cards".to_string());
    }
    if live.study != fresh.study {
        differences.push(format!(
            "study: live {:?}, from the log {:?}",
            live.study, fresh.study
        ));
    }
    if live.assignments != fresh.assignments {
        differences.push(format!(
            "assignments: live {:?}, from the log {:?}",
            live.assignments, fresh.assignments
        ));
    }
    if compared == LiveCompared::OneStore && live.device_id != fresh.device_id {
        differences.push("device id".to_string());
    }
    if live.order != fresh.order {
        differences.push(format!(
            "order: live {:?}, from the log {:?}",
            live.order, fresh.order
        ));
    }
    if live.answer_times != fresh.answer_times || live.answer != fresh.answer {
        differences.push(format!(
            "answer seconds: live {:?}, from the log {:?}",
            live.answer, fresh.answer
        ));
    }
    if live.reference != fresh.reference {
        differences.push(format!(
            "reference rate: live {:?}, from the log {:?}",
            live.reference, fresh.reference
        ));
    }
    if live.deck_names != fresh.deck_names {
        differences.push("deck names".to_string());
    }
    if live.deck_costs != fresh.deck_costs {
        differences.push(format!(
            "deck costs: live {:?}, from the log {:?}",
            live.deck_costs, fresh.deck_costs
        ));
    }
    match (&live.efficiency, &fresh.efficiency) {
        (
            LiveEfficiency::Ready {
                table,
                grid_crossings,
                minute,
            },
            LiveEfficiency::Ready {
                table: fresh_table,
                grid_crossings: fresh_grid_crossings,
                minute: fresh_minute,
            },
        ) => {
            if (table, grid_crossings) != (fresh_table, fresh_grid_crossings) {
                differences.push("efficiency table".to_string());
            }
            if minute != fresh_minute {
                differences.push(format!(
                    "efficiency reference minute: live {minute:?}, from the log {fresh_minute:?}"
                ));
            }
        }
        (live_efficiency, fresh_efficiency) if live_efficiency != fresh_efficiency => {
            differences.push("efficiency table".to_string());
        }
        _ => {}
    }
    if live.showings != fresh.showings {
        differences.push(format!(
            "showings: live {:?}, from the log {:?}",
            live.showings, fresh.showings
        ));
    }
    let ids = |cards: &BTreeMap<i64, LiveCard>| cards.keys().copied().collect::<Vec<i64>>();
    if ids(&live.cards) != ids(&fresh.cards) {
        differences.push("eligible cards".to_string());
    }
    for (card_id, card) in &live.cards {
        if let Some(other) = fresh.cards.get(card_id)
            && card != other
        {
            differences.push(format!(
                "card {card_id}: live {card:?}, from the log {other:?}"
            ));
        }
    }
    differences
}

/// What a written event adds to the live state beyond its card: a showing (for the lapse returns' counts), the study it took, the card's assignment to the confirmation-delay experiment, and what it changes of the answer times.
#[derive(Default)]
struct Written {
    showing: Option<CardShowing>,
    study: Option<StudyShowing>,
    assignment: Option<(SchedulerConfirmArm, f64)>,
    answer: WrittenAnswer,
}

#[derive(Default)]
enum WrittenAnswer {
    #[default]
    None,
    Review(Box<LedgerEntry<EventReview>>),
    Correction(EventReviewCorrection),
}

/// How a review ended: the answer's display time, the grade, or the continue after a stuck press with its front-end and core times.
#[derive(Clone, Copy)]
struct ReviewEnd {
    answer_shown_ms: Option<i64>,
    answered: Option<ReviewAnswered>,
    continued: Option<(i64, i64)>,
}

#[derive(Clone, Copy)]
struct ReviewAnswered {
    grade: Grade,
    guessed: bool,
    answered_ms: i64,
    received_ms: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::HistoryReview;
    use crate::model::MODEL_DEFAULT_PARAMETERS;

    #[test]
    fn the_record_counts_the_reasons_in_the_scheduler_s_order_and_tiers() {
        use crate::event::{EVENT_PACED_REASONS, event_paced_tier};
        let reasons = SchedulerReason::ALL;
        assert!(reasons.is_sorted(), "in the scheduler's priority order");
        let tiers: Vec<_> = reasons.iter().map(|reason| reason.tier()).collect();
        assert!(tiers.is_sorted(), "tiers in priority order");
        let recorded: Vec<EventSchedulerReason> =
            reasons.iter().map(|reason| (*reason).into()).collect();
        // The log counts every reason this scheduler offers for, in its order, and after them only `ahead`, which earlier versions offered.
        assert_eq!(recorded[..], EVENT_PACED_REASONS[..recorded.len()]);
        assert_eq!(
            EVENT_PACED_REASONS[recorded.len()..],
            [EventSchedulerReason::Ahead]
        );
        // The log's tiers are the scheduler's: two reasons share one exactly when they share one there.
        for a in reasons {
            for b in reasons {
                assert_eq!(
                    a.tier() == b.tier(),
                    event_paced_tier(&a.into()) == event_paced_tier(&b.into()),
                    "{a:?} {b:?}"
                );
                assert_eq!(
                    a.tier() < b.tier(),
                    event_paced_tier(&a.into()).unwrap() < event_paced_tier(&b.into()).unwrap()
                );
            }
        }
    }

    #[test]
    fn a_card_s_confirmation_arm_follows_the_setting_and_its_own_draw() {
        let draw = scheduler_confirm_draw("device", "anki:1");
        assert_eq!(
            (SchedulerConfirmArm::of_draw(draw), Some(draw)),
            confirm_with(EventLearningConfirm::Randomised, "anki:1")
        );
        assert_eq!(
            confirm_with(EventLearningConfirm::Fixed1m, "anki:1"),
            (SchedulerConfirmArm::Minute1, None)
        );
        assert_eq!(
            confirm_with(EventLearningConfirm::Fixed10m, "anki:1"),
            (SchedulerConfirmArm::Minutes10, None)
        );
    }

    /// `Live::confirm_of` under `setting`, on the device "device".
    fn confirm_with(
        setting: EventLearningConfirm,
        card_id: &str,
    ) -> (SchedulerConfirmArm, Option<f64>) {
        let settings = Settings {
            learning_confirm: setting,
            ..Settings::defaults()
        };
        let model = ModelInUse {
            model: Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap(),
            entry: LedgerEntry {
                seq: 1,
                place: 0,
                event_id: "m".to_string(),
                device_id: "device".to_string(),
                time_ms: 0,
                payload: crate::model_source::model_default_event(),
            },
        };
        let live = Live {
            model,
            scheduler: settings.scheduler(),
            settings,
            device_id: "device".to_string(),
            cards: BTreeMap::new(),
            review_cards: HashMap::new(),
            showings: Vec::new(),
            study: StudyLog::default(),
            study_counted: StudyCounted::ExceptEarly,
            guessable_rule: GuessableRule::FirstSightCommonAnswer,
            intake_cost: SchedulerIntakeCost::DeckFirstDay,
            assignments: BTreeMap::new(),
            order: EventOrder::default(),
            answer_times: AnswerTimes::default(),
            answer: AnswerTimes::default().seconds(),
            reference: IndicatorReference::Unknown {
                cards: 0,
                kind: IndicatorReferenceKind::Collection,
                why: IndicatorReferenceUnknown::TooFew,
            },
            deck_names: BTreeMap::new(),
            deck_costs: BTreeMap::new(),
            efficiency: LiveEfficiency::NotReady(EfficiencyNotReady::Absent),
        };
        live.confirm_of(card_id_anki_parse(card_id).unwrap())
            .unwrap()
    }

    #[test]
    fn recall_cached_answers_each_threshold_with_its_own_crossing() {
        let model = Model::new(&MODEL_DEFAULT_PARAMETERS).unwrap();
        let first = HistoryReview {
            time_ms: 0,
            grade: Grade::Good,
        };
        let state = model.state(HistoryInstance::new(first).run()).unwrap();
        let cached = MemoryCached::new(&model, state, 0.85);
        let recall = RecallCached { model: &model };
        for threshold in [0.85, 0.97] {
            assert_eq!(
                recall.crossing(&cached, threshold),
                model.crossing_time(&state, threshold),
                "{threshold}"
            );
        }
        assert_ne!(
            recall.crossing(&cached, 0.85),
            recall.crossing(&cached, 0.97)
        );
    }
}
