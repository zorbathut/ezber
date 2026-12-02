//! Model histories: a card's learning runs ("instances"), built from its Anki revlog rows and its Shuhari reviews.
//!
//! The rule is the research package's (`research/src/shuhari_research/history.py`, `instances_from_log`), which the memory model was validated under; it is ported exactly for Anki rows and extended to Shuhari reviews, which carry no review kind. Gaps stay integer milliseconds here; the model converts them to days.
//!
//! The rule is applied to whatever Anki rows it is given. Rows Anki logs for a card after it was handed over to Shuhari (Anki's own rescheduling, a reset, a review on the phone) are the caller's to filter and report as conflicts before calling; this module stays a faithful port.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::model::MODEL_DAY_MS;

/// How long after the previous review of its run a Shuhari failure must come to be a lapse rather than relearning in the same sitting (`HistoryCard::lapses`), and an Anki Learning row's pass to end the card's first day (`HistoryCard::learning`). Above the same-sitting spacings Shuhari plans (ten minutes at most) and below its twelve-hour hold; on the owner's Anki rows, counting failures at least this far apart matches Anki's lapse count on 737 of 775 cards (4,231 against 4,241 in all).
pub const HISTORY_LAPSE_GAP_MIN_MS: i64 = 4 * 3_600_000;

/// Values of Anki's revlog `type` column (RevlogReviewKind) that the rule distinguishes.
pub const ANKI_KIND_LEARNING: i64 = 0;
pub const ANKI_KIND_REVIEW: i64 = 1;
pub const ANKI_KIND_RELEARNING: i64 = 2;
pub const ANKI_KIND_FILTERED: i64 = 3;
pub const ANKI_KIND_MANUAL: i64 = 4;
pub const ANKI_KIND_RESCHEDULED: i64 = 5;

/// The four answer buttons, as FSRS numbers them (1 to 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Grade {
    Again,
    Hard,
    Good,
    Easy,
}

impl Grade {
    pub fn rating(self) -> u32 {
        match self {
            Grade::Again => 1,
            Grade::Hard => 2,
            Grade::Good => 3,
            Grade::Easy => 4,
        }
    }

    /// The grade of an Anki revlog `ease` of 1 to 4; None for anything else.
    pub fn from_rating(rating: i64) -> Option<Grade> {
        match rating {
            1 => Some(Grade::Again),
            2 => Some(Grade::Hard),
            3 => Some(Grade::Good),
            4 => Some(Grade::Easy),
            _ => None,
        }
    }
}

/// One Anki revlog row, as the rule reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryAnkiRow {
    /// The row's id, which is the moment the answer button was pressed.
    pub time_ms: i64,
    /// The revlog `type` column.
    pub kind: i64,
    /// The revlog `ease` column: 1 to 4, or 0 for a row the user did not grade (rescheduling, a reset).
    pub ease: i64,
    /// The revlog `factor` column. Only whether it is zero matters: with kind Filtered it marks a cram review, with kind Manual a reset.
    pub factor: i64,
    /// The revlog `ivl` column: the interval Anki set, in days if positive and in seconds if negative (a learning step). On a Learning row a positive one means Anki graduated the card.
    pub ivl: i64,
    /// The revlog `time` column: how long the answer took, in milliseconds, as Anki logged it. The rule does not read it; a deck's first-day cost does (`deck_cost`).
    pub taken_ms: i64,
}

/// How the user answered a Shuhari review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryResponse {
    Graded(Grade),
    /// "I'm stuck": the answer was revealed as a failure, with no grade.
    Stuck,
}

/// One Shuhari review of the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryShuhariReview {
    /// Identifies the review for corrections (the review event's id).
    pub review_id: String,
    /// The review event's place in the fold (`event_ledger::LedgerEntry::place`): Shuhari's own events are ordered by it.
    pub place: i64,
    /// When the answer was given. Among one card's Shuhari reviews, times must not decrease in `place` order; the caller sees to that (`card_history` does).
    pub time_ms: i64,
    pub response: HistoryResponse,
    /// Whether the user marked the grade as a guess.
    pub guessed: bool,
}

/// A later change to a Shuhari review's grade, its guess mark or both (an undo followed by a different answer); a field left `None` leaves what was in force.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCorrection {
    pub review_id: String,
    /// The correction event's place in the fold; of several corrections of one review, the latest in the fold wins.
    pub place: i64,
    pub grade: Option<Grade>,
    pub guessed: Option<bool>,
}

/// A review as the model sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryReview {
    pub time_ms: i64,
    pub grade: Grade,
}

/// Where an entry of a card's history falls in the rule's merge order: by answer time; at one millisecond Anki rows first, then Shuhari reviews by place in the fold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HistoryKey {
    pub time_ms: i64,
    pub source: HistorySource,
    /// A Shuhari review's place in the fold; 0 for an Anki row.
    pub place: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HistorySource {
    Anki,
    Shuhari,
}

impl HistoryKey {
    pub fn anki(time_ms: i64) -> HistoryKey {
        HistoryKey {
            time_ms,
            source: HistorySource::Anki,
            place: 0,
        }
    }

    pub fn shuhari(time_ms: i64, place: i64) -> HistoryKey {
        HistoryKey {
            time_ms,
            source: HistorySource::Shuhari,
            place,
        }
    }
}

/// A run's first day (`HistoryCard::learning`) as a window of the merge order: from its first review through the review after which it was over, that review included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryFirstDay {
    pub first: HistoryKey,
    pub end: HistoryFirstDayEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryFirstDayEnd {
    /// Still going on: the card's open run, in its first day.
    Going,
    /// Over at the review at `last`.
    Ended { last: HistoryKey },
    /// The run was closed (a reset, logged or not) while its first day was going on.
    Cut,
}

impl HistoryFirstDay {
    /// Whether an entry at `key` falls in the window.
    pub fn holds(&self, key: HistoryKey) -> bool {
        // on purpose: both ends are part of the first day, the review that ends it included.
        key >= self.first
            && match self.end {
                HistoryFirstDayEnd::Going => true,
                HistoryFirstDayEnd::Ended { last } => key <= last,
                HistoryFirstDayEnd::Cut => false,
            }
    }
}

/// One learning run of a card: its reviews in time order, never empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryInstance {
    reviews: Vec<HistoryReview>,
    /// Its first day, for a run the rule built from a card's log; None for a made-up one.
    first_day: Option<HistoryFirstDay>,
    /// Where the rule closed it, for a run of a card's log that is closed: the reset, logged (a "Forget" row) or not (the Learning row that began the next run).
    closed_at: Option<HistoryKey>,
}

impl HistoryInstance {
    /// An instance of one review, to be `extended`: a made-up history, such as those the model's fingerprint reads.
    pub fn new(first: HistoryReview) -> HistoryInstance {
        HistoryInstance {
            reviews: vec![first],
            first_day: None,
            closed_at: None,
        }
    }

    pub fn reviews(&self) -> &[HistoryReview] {
        &self.reviews
    }

    /// Its first day as a window of the card's merge order; None for a made-up run (`new`, `extended`).
    pub fn first_day(&self) -> Option<HistoryFirstDay> {
        self.first_day
    }

    /// Where the rule closed the run in the card's merge order (`closed_at`); None while it is open, and for a made-up run.
    pub fn closed_at(&self) -> Option<HistoryKey> {
        self.closed_at
    }

    /// Whether the run opened with a first exposure: its first review is not a pass (Again, which a stuck press and a guess are too). The card was being shown, not failing to recall, so a first exposure is never a lapse.
    pub fn first_exposure(&self) -> bool {
        self.reviews[0].grade == Grade::Again
    }

    /// Whether the run holds a failure on a later day: a review not recalled (Again, which a stuck press and a guess are too) at least `MODEL_DAY_MS` after the review before it. A first exposure, and failures within the sitting after one, are not.
    pub fn failure_later_day(&self) -> bool {
        self.reviews.windows(2).any(|pair| {
            pair[1].grade == Grade::Again
                && pair[1].time_ms.saturating_sub(pair[0].time_ms) >= MODEL_DAY_MS
        })
    }

    pub fn last_review_ms(&self) -> i64 {
        self.run().last_review_ms()
    }

    /// The whole instance as a run.
    pub fn run(&self) -> HistoryRun<'_> {
        HistoryRun {
            reviews: &self.reviews,
        }
    }

    /// The first `len` reviews; None unless `len` is 1 to the instance's length.
    pub fn prefix(&self, len: usize) -> Option<HistoryRun<'_>> {
        (len >= 1 && len <= self.reviews.len()).then(|| HistoryRun {
            reviews: &self.reviews[..len],
        })
    }

    /// The instance with one more review, such as a hypothetical next answer. The review may not come before the last one.
    pub fn extended(&self, review: HistoryReview) -> Result<HistoryInstance, HistoryError> {
        let last_review_ms = self.last_review_ms();
        if review.time_ms < last_review_ms {
            return Err(HistoryError::ReviewBeforeLast {
                time_ms: review.time_ms,
                last_review_ms,
            });
        }
        let mut reviews = self.reviews.clone();
        reviews.push(review);
        Ok(HistoryInstance {
            reviews,
            first_day: None,
            closed_at: None,
        })
    }
}

/// A non-empty, time-ordered run of reviews: an instance or a prefix of one. Only an instance makes one, so the order holds by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryRun<'a> {
    reviews: &'a [HistoryReview],
}

impl<'a> HistoryRun<'a> {
    pub fn reviews(&self) -> &'a [HistoryReview] {
        self.reviews
    }

    pub fn last_review_ms(&self) -> i64 {
        self.reviews.last().expect("a run is never empty").time_ms
    }

    /// The gap before each review in milliseconds; the first review's gap is 0. Exact over the whole `i64` range, as the order makes every gap non-negative.
    pub fn gaps_ms(&self) -> Vec<u64> {
        let mut previous_ms = self.reviews[0].time_ms;
        self.reviews
            .iter()
            .map(|review| {
                let gap_ms = review.time_ms.abs_diff(previous_ms);
                previous_ms = review.time_ms;
                gap_ms
            })
            .collect()
    }
}

/// A Shuhari review the model counts as not recalled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryFailure {
    /// As the history has it (`HistoryShuhariReview::time_ms`).
    pub time_ms: i64,
    /// The review's place in the fold.
    pub place: i64,
}

/// Where a card's open run stands in its first day (`HistoryCard::learning`). Times are as the history has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryLearning {
    /// Shown, and not recalled since its first showing or since its latest failure.
    Unrecalled,
    /// Recalled at `recalled_ms` (the first successful recall since its first showing or latest failure): its one confirmation is to come.
    Confirming { recalled_ms: i64 },
    /// Its confirmation was passed at `confirmed_ms`: held, then on offer for its follow-up (`scheduler::SchedulerPhase::LearningHold`); the next review, whatever it is, ends the first day.
    Held { confirmed_ms: i64 },
}

impl HistoryLearning {
    /// The step after a review the model counts as `recalled` or not; None once the first day is over.
    fn after(self, recalled: bool, time_ms: i64) -> Option<HistoryLearning> {
        match self {
            HistoryLearning::Held { .. } => None,
            HistoryLearning::Unrecalled | HistoryLearning::Confirming { .. } if !recalled => {
                Some(HistoryLearning::Unrecalled)
            }
            HistoryLearning::Unrecalled => Some(HistoryLearning::Confirming {
                recalled_ms: time_ms,
            }),
            HistoryLearning::Confirming { .. } => Some(HistoryLearning::Held {
                confirmed_ms: time_ms,
            }),
        }
    }

    /// Whether a failure now is part of learning the card, never a lapse: before its confirmation is passed.
    fn learning_failure(state: Option<HistoryLearning>) -> bool {
        matches!(
            state,
            Some(HistoryLearning::Unrecalled | HistoryLearning::Confirming { .. })
        )
    }
}

/// Every learning run of one card, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCard {
    instances: Vec<HistoryInstance>,
    /// Whether the last instance is still open: false when a reset came after it.
    open: bool,
    lapses: usize,
    failure_since_lapse: Option<HistoryFailure>,
    learning: Option<HistoryLearning>,
    /// The places in the fold of the Shuhari reviews made with a run open and its first day over, in fold order.
    shuhari_past_first_day: Vec<i64>,
}

impl HistoryCard {
    /// The places in the fold of the Shuhari reviews made of the card past its first day: with a run open whose first day was over before the review. Never a first exposure, nor a review of a first day, the one that ends it included.
    pub fn shuhari_past_first_day(&self) -> &[i64] {
        &self.shuhari_past_first_day
    }

    pub fn instances(&self) -> &[HistoryInstance] {
        &self.instances
    }

    /// Runs that opened with a first exposure (`HistoryInstance::first_exposure`).
    pub fn first_exposures(&self) -> usize {
        self.instances
            .iter()
            .filter(|instance| instance.first_exposure())
            .count()
    }

    /// The card's lapses, the one definition of them: each Anki row Again on a Review row (as Anki counts its own lapses), and each Shuhari review the model counts as not recalled (Again, a stuck press or a guess) made at least `HISTORY_LAPSE_GAP_MIN_MS` after the previous review of its run, in a run past the learning part of its first day (`learning`: its confirmation passed). Failures before that, its first exposure and a failed confirmation among them, are learning, however long after the review before; failures within the gap are relearning in the same sitting.
    pub fn lapses(&self) -> usize {
        self.lapses
    }

    /// The card's latest review, while the card has lapsed in Shuhari (`lapses`) and not been recalled since: that lapse or a failure after it, in the open run. The scheduler brings such a card back after a spacing (`scheduler::SchedulerPhase::LapseReturn`). It ends at the first successful recall, at any Anki review (Anki's rows after a handover are conflicts the user is told of) and at a reset.
    pub fn failure_since_lapse(&self) -> Option<HistoryFailure> {
        self.failure_since_lapse
    }

    /// Where the open run stands in its first day; None when there is no open run or its first day is over. Every run starts its first day at its first review and takes one step per review (`HistoryLearning`): a failure (a review the model counts as not recalled: Again, a stuck press or a guess) makes it unrecalled; a recall moves an unrecalled run to its confirmation, and a confirming one to held; any review of a held run (its follow-up) ends its first day.
    ///
    /// One rule for a late recall, whichever source: a recall at least `HISTORY_LAPSE_GAP_MIN_MS` after the run's review before it ends the first day at once, with no hold and no follow-up, since the gap has already tested what they test (a confirmation passed three days late ends it; passed ten minutes late, it is held). A failure at that gap is still learning: back to unrecalled. A learner left for days stays a learner until it is recalled.
    ///
    /// A run Anki started may be past its first day already: at its first graded row of a kind other than Learning (Review, Relearning, a filtered-deck review with rescheduling and the like), or a Learning row with a positive interval (Anki graduated the card, as Easy or the last learning step does). Otherwise Anki's Learning rows take the same steps, so a card handed over mid-learning carries on where Anki left it.
    pub fn learning(&self) -> Option<HistoryLearning> {
        self.learning
    }

    /// Build a card's history from its Anki rows, its Shuhari reviews and the corrections of those reviews. The result does not depend on the order of any of the three lists.
    ///
    /// The Anki rule (`instances_from_log`): a new instance starts at each graded Learning row that does not directly follow another graded Learning row, which covers both a card's first introduction and a later reset that was never logged. A logged reset (Manual with a zero factor) ends the current instance. Rows before the first learning run, ungraded rows and cram rows (Filtered with a zero factor) are dropped; cram rows do not interrupt a learning run, while an ungraded row does.
    ///
    /// Shuhari reviews carry no kind. One starts an instance when the card has none open (it was never learned, a reset closed its last run, or it has only rows from before its first learning run) and otherwise continues the open one. An Anki Learning row directly after a Shuhari review continues the run too: Anki logs Learning rows for a card it still thinks is new, which is not a reset. A stuck press counts as Again, and a correction replaces its review's grade, its guess mark, or both.
    ///
    /// A review marked as a guess counts as not recalled: Again, whatever grade was pressed and wherever it falls in its run, so a guess on a run's first showing is a first exposure (see `HistoryInForce::model_grade`).
    ///
    /// Rows and reviews are merged by answer time. At one millisecond, Anki rows come first (Anki's history precedes a card's handover), and Shuhari reviews follow in fold order (`place`).
    pub fn from_reviews(
        anki_rows: &[HistoryAnkiRow],
        shuhari_reviews: &[HistoryShuhariReview],
        corrections: &[HistoryCorrection],
    ) -> Result<HistoryCard, HistoryError> {
        let mut entries: Vec<Entry> = Vec::with_capacity(anki_rows.len() + shuhari_reviews.len());
        for row in anki_rows {
            if row.ease != 0 && Grade::from_rating(row.ease).is_none() {
                return Err(HistoryError::AnkiEase {
                    time_ms: row.time_ms,
                    ease: row.ease,
                });
            }
            entries.push(Entry::Anki(*row));
        }
        let in_force = shuhari_in_force(shuhari_reviews, corrections)?;
        for (review, in_force) in shuhari_reviews.iter().zip(in_force) {
            entries.push(Entry::Shuhari {
                time_ms: review.time_ms,
                place: review.place,
                grade: in_force.model_grade(),
            });
        }
        entries.sort_by(entry_order);
        for pair in entries.windows(2) {
            if let [Entry::Anki(first), Entry::Anki(second)] = pair
                && first.time_ms == second.time_ms
            {
                return Err(HistoryError::AnkiDuplicate {
                    time_ms: first.time_ms,
                });
            }
        }

        let mut instances: Vec<HistoryInstance> = Vec::new();
        let mut lapses = anki_rows
            .iter()
            .filter(|row| row.kind == ANKI_KIND_REVIEW && row.ease == 1)
            .count();
        let mut open = false;
        // Whether the open run has lapsed in Shuhari since its last successful recall, and its latest review if that is a failure since then.
        let mut lapsed = false;
        let mut failure_since_lapse = None;
        // Where the open run stands in its first day; None once it is over, or with no run open.
        let mut learning: Option<HistoryLearning> = None;
        // Whether an Anki Learning row here would continue the run rather than start one.
        let mut learning_continues = false;
        let mut shuhari_past_first_day = Vec::new();
        for entry in entries {
            match entry {
                Entry::Anki(row) => {
                    match history_row_role(&row) {
                        HistoryRowRole::Cram => continue,
                        HistoryRowRole::Reset => {
                            if open {
                                run_close(&mut instances, HistoryKey::anki(row.time_ms));
                            }
                            open = false;
                            learning_continues = false;
                            lapsed = false;
                            failure_since_lapse = None;
                            learning = None;
                            continue;
                        }
                        HistoryRowRole::Review | HistoryRowRole::Ungraded => {}
                    }
                    let grade = Grade::from_rating(row.ease);
                    let is_learning = grade.is_some() && row.kind == ANKI_KIND_LEARNING;
                    let key = HistoryKey::anki(row.time_ms);
                    if is_learning && !learning_continues {
                        if open {
                            run_close(&mut instances, key);
                        }
                        instances.push(HistoryInstance::opened(key));
                        open = true;
                        learning = Some(HistoryLearning::Unrecalled);
                    }
                    if let Some(grade) = grade
                        && open
                    {
                        let graduated = row.kind != ANKI_KIND_LEARNING || row.ivl > 0;
                        let before = learning;
                        learning = if graduated {
                            None
                        } else {
                            learning_step(learning, &instances, grade, row.time_ms)
                        };
                        first_day_step(&mut instances, before, learning, key);
                        instance_last(&mut instances).reviews.push(HistoryReview {
                            time_ms: row.time_ms,
                            grade,
                        });
                        lapsed = false;
                        failure_since_lapse = None;
                    }
                    learning_continues = is_learning;
                }
                Entry::Shuhari {
                    time_ms,
                    place,
                    grade,
                } => {
                    if open && learning.is_none() {
                        shuhari_past_first_day.push(place);
                    }
                    if open {
                        let run = &instance_last(&mut instances).reviews;
                        let recalled = run.iter().any(|review| review.grade != Grade::Again);
                        let last_ms = run.last().expect("an open instance has a review").time_ms;
                        if grade == Grade::Again
                            && recalled
                            && !HistoryLearning::learning_failure(learning)
                            && time_ms.saturating_sub(last_ms) >= HISTORY_LAPSE_GAP_MIN_MS
                        {
                            lapses += 1;
                            lapsed = true;
                        }
                    } else {
                        lapsed = false;
                        instances
                            .push(HistoryInstance::opened(HistoryKey::shuhari(time_ms, place)));
                        open = true;
                        learning = Some(HistoryLearning::Unrecalled);
                    }
                    let before = learning;
                    learning = learning_step(learning, &instances, grade, time_ms);
                    first_day_step(
                        &mut instances,
                        before,
                        learning,
                        HistoryKey::shuhari(time_ms, place),
                    );
                    instance_last(&mut instances)
                        .reviews
                        .push(HistoryReview { time_ms, grade });
                    if grade != Grade::Again {
                        lapsed = false;
                    }
                    failure_since_lapse = (lapsed && grade == Grade::Again)
                        .then_some(HistoryFailure { time_ms, place });
                    learning_continues = true;
                }
            }
        }
        Ok(HistoryCard {
            instances,
            open,
            lapses,
            failure_since_lapse,
            learning: if open { learning } else { None },
            shuhari_past_first_day,
        })
    }

    /// The history the card's next review is predicted from: its latest instance, unless a reset has closed it.
    ///
    /// This is the instance the research pipeline would put the card's next review in (as a target, it would be predicted from that instance's reviews before it): the rule uses nothing from a row's future, so the next review either continues the open instance or, as a Learning row starting a new run, is no target at all.
    pub fn current(&self) -> Option<&HistoryInstance> {
        if self.open {
            self.instances.last()
        } else {
            None
        }
    }
}

/// What the rule makes of one Anki row; the one classification of rows, which `deck_handover` uses too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryRowRole {
    /// A graded review: it enters the history.
    Review,
    /// A filtered-deck review with rescheduling off (kind Filtered, zero factor): left out, without interrupting a learning run.
    Cram,
    /// A "Forget" (kind Manual, zero factor): ends the current instance.
    Reset,
    /// Any other row without a grade (Anki's rescheduling): left out, and it interrupts a run of Learning rows.
    Ungraded,
}

pub fn history_row_role(row: &HistoryAnkiRow) -> HistoryRowRole {
    if row.kind == ANKI_KIND_FILTERED && row.factor == 0 {
        HistoryRowRole::Cram
    } else if row.kind == ANKI_KIND_MANUAL && row.factor == 0 {
        HistoryRowRole::Reset
    } else if Grade::from_rating(row.ease).is_some() {
        HistoryRowRole::Review
    } else {
        HistoryRowRole::Ungraded
    }
}

/// The first day's step for a review of the open run (the last instance, the review not yet in it): a recall at least `HISTORY_LAPSE_GAP_MIN_MS` after the run's review before it ends the first day, as the gap has done what the confirmation and the follow-up are for; otherwise one step of `HistoryLearning::after`.
fn learning_step(
    learning: Option<HistoryLearning>,
    instances: &[HistoryInstance],
    grade: Grade,
    time_ms: i64,
) -> Option<HistoryLearning> {
    let recalled = grade != Grade::Again;
    let hours_after = instances
        .last()
        .and_then(|instance| instance.reviews.last())
        .is_some_and(|last| time_ms.saturating_sub(last.time_ms) >= HISTORY_LAPSE_GAP_MIN_MS);
    if recalled && hours_after {
        return None;
    }
    learning.and_then(|state| state.after(recalled, time_ms))
}

impl HistoryInstance {
    /// A run the rule opens at the entry at `first`, its reviews to come, in its first day.
    fn opened(first: HistoryKey) -> HistoryInstance {
        HistoryInstance {
            reviews: Vec::new(),
            first_day: Some(HistoryFirstDay {
                first,
                end: HistoryFirstDayEnd::Going,
            }),
            closed_at: None,
        }
    }
}

/// Ends the open run's first day at the review at `key` when that review took it out of its first day (`before` to `after`).
fn first_day_step(
    instances: &mut [HistoryInstance],
    before: Option<HistoryLearning>,
    after: Option<HistoryLearning>,
    key: HistoryKey,
) {
    if before.is_some()
        && after.is_none()
        && let Some(first_day) = &mut instance_last(instances).first_day
    {
        first_day.end = HistoryFirstDayEnd::Ended { last: key };
    }
}

/// Closes the open run at the entry at `key`, its first day cut if it was going on.
fn run_close(instances: &mut [HistoryInstance], key: HistoryKey) {
    let run = instance_last(instances);
    run.closed_at = Some(key);
    if let Some(first_day) = &mut run.first_day
        && first_day.end == HistoryFirstDayEnd::Going
    {
        first_day.end = HistoryFirstDayEnd::Cut;
    }
}

fn instance_last(instances: &mut [HistoryInstance]) -> &mut HistoryInstance {
    instances.last_mut().expect("an instance is open")
}

enum Entry {
    Anki(HistoryAnkiRow),
    Shuhari {
        time_ms: i64,
        place: i64,
        /// As the model counts it (`HistoryInForce::model_grade`).
        grade: Grade,
    },
}

fn entry_key(entry: &Entry) -> HistoryKey {
    match *entry {
        Entry::Anki(row) => HistoryKey::anki(row.time_ms),
        Entry::Shuhari { time_ms, place, .. } => HistoryKey::shuhari(time_ms, place),
    }
}

fn entry_order(a: &Entry, b: &Entry) -> Ordering {
    entry_key(a).cmp(&entry_key(b))
}

/// What is in force for a Shuhari review after its corrections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryInForce {
    /// None for a stuck press no correction has graded.
    pub grade: Option<Grade>,
    pub guessed: bool,
}

impl HistoryInForce {
    /// The grade the model learns from: the one in force, unless the answer was not recalled, a stuck press or a guess, which is Again whatever was pressed. The log keeps the pressed grade and the mark; this is the one place they are mapped.
    ///
    /// A guess is a failure everywhere in a run, not only on its first showing. Mapping a guessed pass to Hard counts it as a real pass and raises difficulty for good; leaving it out instead puts the card back on offer at once, and the honest pass that follows seconds later, the answer just seen, is then credited as a recall after the full gap.
    pub fn model_grade(&self) -> Grade {
        match self.grade {
            Some(grade) if !self.guessed => grade,
            _ => Grade::Again,
        }
    }
}

/// Each Shuhari review's grade and guess mark after corrections, in the reviews' order: for each of the two, the latest correction in the fold that carries it wins.
pub fn shuhari_in_force(
    reviews: &[HistoryShuhariReview],
    corrections: &[HistoryCorrection],
) -> Result<Vec<HistoryInForce>, HistoryError> {
    let mut index_of: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, review) in reviews.iter().enumerate() {
        if index_of.insert(&review.review_id, index).is_some() {
            return Err(HistoryError::ShuhariDuplicate {
                review_id: review.review_id.clone(),
            });
        }
    }
    let mut in_force: Vec<HistoryInForce> = reviews
        .iter()
        .map(|review| HistoryInForce {
            grade: match review.response {
                HistoryResponse::Graded(grade) => Some(grade),
                HistoryResponse::Stuck => None,
            },
            guessed: review.guessed,
        })
        .collect();
    let mut places: Vec<i64> = reviews
        .iter()
        .map(|review| review.place)
        .chain(corrections.iter().map(|correction| correction.place))
        .collect();
    places.sort_unstable();
    if let Some(pair) = places.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(HistoryError::ShuhariPlaceDuplicate { place: pair[0] });
    }
    let mut ordered: Vec<&HistoryCorrection> = corrections.iter().collect();
    ordered.sort_by_key(|correction| correction.place);
    for correction in ordered {
        let Some(&index) = index_of.get(correction.review_id.as_str()) else {
            return Err(HistoryError::CorrectionUnknown {
                review_id: correction.review_id.clone(),
            });
        };
        if let Some(grade) = correction.grade {
            in_force[index].grade = Some(grade);
        }
        if let Some(guessed) = correction.guessed {
            in_force[index].guessed = guessed;
        }
    }
    Ok(in_force)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HistoryError {
    #[error("revlog row {time_ms} has ease {ease}; Anki writes 0 to 4")]
    AnkiEase { time_ms: i64, ease: i64 },
    #[error("two Anki revlog rows of one card have the id {time_ms}")]
    AnkiDuplicate { time_ms: i64 },
    #[error("two Shuhari reviews of one card have the id {review_id:?}")]
    ShuhariDuplicate { review_id: String },
    #[error("a correction refers to review {review_id:?}, which is not a review of this card")]
    CorrectionUnknown { review_id: String },
    #[error("two Shuhari events of one card have the place {place} in the fold")]
    ShuhariPlaceDuplicate { place: i64 },
    #[error("a review at {time_ms} cannot follow one at {last_review_ms}")]
    ReviewBeforeLast { time_ms: i64, last_review_ms: i64 },
}
