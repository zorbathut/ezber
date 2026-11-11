//! Model histories: a card's learning runs ("instances"), built from its Anki revlog rows and its Ezber reviews.
//!
//! The rule is the research package's (`research/src/ezber_research/history.py`, `instances_from_log`), which the memory model was validated under; it is ported exactly for Anki rows and extended to Ezber reviews, which carry no review kind. Gaps stay integer milliseconds here; the model converts them to days.
//!
//! The rule is applied to whatever Anki rows it is given. Rows Anki logs for a card after it was handed over to Ezber (Anki's own rescheduling, a reset, a review on the phone) are the caller's to filter and report as conflicts before calling; this module stays a faithful port.

use std::cmp::Ordering;
use std::collections::BTreeMap;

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
}

/// How the user answered an Ezber review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryResponse {
    Graded(Grade),
    /// "I'm stuck": the answer was revealed as a failure, with no grade.
    Stuck,
}

/// One Ezber review of the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEzberReview {
    /// Identifies the review for corrections (the review event's id).
    pub review_id: String,
    /// The review event's place in the log (`seq`): Ezber's own events are ordered by it, never by their times.
    pub seq: i64,
    /// When the answer was given. Among one card's Ezber reviews, times must not decrease in `seq` order; the caller sees to that (`card_history` does).
    pub time_ms: i64,
    pub response: HistoryResponse,
}

/// A later replacement of an Ezber review's grade (an undo followed by a different answer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCorrection {
    pub review_id: String,
    /// The correction event's place in the log; of several corrections of one review, the latest in the log wins, whatever the clock said when each was made.
    pub seq: i64,
    pub grade: Grade,
}

/// A review as the model sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryReview {
    pub time_ms: i64,
    pub grade: Grade,
}

/// One learning run of a card: its reviews in time order, never empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryInstance {
    reviews: Vec<HistoryReview>,
}

impl HistoryInstance {
    /// An instance of one review, to be `extended`: a made-up history, such as those the model's fingerprint reads.
    pub fn new(first: HistoryReview) -> HistoryInstance {
        HistoryInstance {
            reviews: vec![first],
        }
    }

    pub fn reviews(&self) -> &[HistoryReview] {
        &self.reviews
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
        Ok(HistoryInstance { reviews })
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

/// Every learning run of one card, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCard {
    instances: Vec<HistoryInstance>,
    /// Whether the last instance is still open: false when a reset came after it.
    open: bool,
}

impl HistoryCard {
    pub fn instances(&self) -> &[HistoryInstance] {
        &self.instances
    }

    /// Build a card's history from its Anki rows, its Ezber reviews and the corrections of those reviews. The result does not depend on the order of any of the three lists.
    ///
    /// The Anki rule (`instances_from_log`): a new instance starts at each graded Learning row that does not directly follow another graded Learning row, which covers both a card's first introduction and a later reset that was never logged. A logged reset (Manual with a zero factor) ends the current instance. Rows before the first learning run, ungraded rows and cram rows (Filtered with a zero factor) are dropped; cram rows do not interrupt a learning run, while an ungraded row does.
    ///
    /// Ezber reviews carry no kind. One starts an instance when the card has none open (it was never learned, a reset closed its last run, or it has only rows from before its first learning run) and otherwise continues the open one. An Anki Learning row directly after an Ezber review continues the run too: Anki logs Learning rows for a card it still thinks is new, which is not a reset. A stuck press counts as Again, and a correction replaces its review's grade.
    ///
    /// Rows and reviews are merged by answer time. At one millisecond, Anki rows come first (Anki's history precedes a card's handover), and Ezber reviews follow in log order (`seq`).
    pub fn from_reviews(
        anki_rows: &[HistoryAnkiRow],
        ezber_reviews: &[HistoryEzberReview],
        corrections: &[HistoryCorrection],
    ) -> Result<HistoryCard, HistoryError> {
        let mut entries: Vec<Entry> = Vec::with_capacity(anki_rows.len() + ezber_reviews.len());
        for row in anki_rows {
            if row.ease != 0 && Grade::from_rating(row.ease).is_none() {
                return Err(HistoryError::AnkiEase {
                    time_ms: row.time_ms,
                    ease: row.ease,
                });
            }
            entries.push(Entry::Anki(*row));
        }
        let grades = ezber_grades(ezber_reviews, corrections)?;
        for (review, grade) in ezber_reviews.iter().zip(grades) {
            entries.push(Entry::Ezber {
                time_ms: review.time_ms,
                seq: review.seq,
                grade,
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
        let mut open = false;
        // Whether an Anki Learning row here would continue the run rather than start one.
        let mut learning_continues = false;
        for entry in entries {
            match entry {
                Entry::Anki(row) => {
                    match history_row_role(&row) {
                        HistoryRowRole::Cram => continue,
                        HistoryRowRole::Reset => {
                            open = false;
                            learning_continues = false;
                            continue;
                        }
                        HistoryRowRole::Review | HistoryRowRole::Ungraded => {}
                    }
                    let grade = Grade::from_rating(row.ease);
                    let is_learning = grade.is_some() && row.kind == ANKI_KIND_LEARNING;
                    if is_learning && !learning_continues {
                        instances.push(HistoryInstance {
                            reviews: Vec::new(),
                        });
                        open = true;
                    }
                    if let Some(grade) = grade
                        && open
                    {
                        instance_last(&mut instances).reviews.push(HistoryReview {
                            time_ms: row.time_ms,
                            grade,
                        });
                    }
                    learning_continues = is_learning;
                }
                Entry::Ezber { time_ms, grade, .. } => {
                    if !open {
                        instances.push(HistoryInstance {
                            reviews: Vec::new(),
                        });
                        open = true;
                    }
                    instance_last(&mut instances)
                        .reviews
                        .push(HistoryReview { time_ms, grade });
                    learning_continues = true;
                }
            }
        }
        Ok(HistoryCard { instances, open })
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

fn instance_last(instances: &mut [HistoryInstance]) -> &mut HistoryInstance {
    instances.last_mut().expect("an instance is open")
}

enum Entry {
    Anki(HistoryAnkiRow),
    Ezber {
        time_ms: i64,
        seq: i64,
        grade: Grade,
    },
}

fn entry_key(entry: &Entry) -> (i64, u8, i64) {
    match *entry {
        Entry::Anki(row) => (row.time_ms, 0, 0),
        Entry::Ezber { time_ms, seq, .. } => (time_ms, 1, seq),
    }
}

fn entry_order(a: &Entry, b: &Entry) -> Ordering {
    entry_key(a).cmp(&entry_key(b))
}

/// Each Ezber review's grade after corrections, in the reviews' order. A stuck press is Again; a review's latest correction in the log wins.
fn ezber_grades(
    reviews: &[HistoryEzberReview],
    corrections: &[HistoryCorrection],
) -> Result<Vec<Grade>, HistoryError> {
    let mut index_of: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, review) in reviews.iter().enumerate() {
        if index_of.insert(&review.review_id, index).is_some() {
            return Err(HistoryError::EzberDuplicate {
                review_id: review.review_id.clone(),
            });
        }
    }
    let mut grades: Vec<Grade> = reviews
        .iter()
        .map(|review| match review.response {
            HistoryResponse::Graded(grade) => grade,
            HistoryResponse::Stuck => Grade::Again,
        })
        .collect();
    let mut seqs: Vec<i64> = reviews
        .iter()
        .map(|review| review.seq)
        .chain(corrections.iter().map(|correction| correction.seq))
        .collect();
    seqs.sort_unstable();
    if let Some(pair) = seqs.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(HistoryError::EzberSeqDuplicate { seq: pair[0] });
    }
    let mut ordered: Vec<&HistoryCorrection> = corrections.iter().collect();
    ordered.sort_by_key(|correction| correction.seq);
    for correction in ordered {
        let Some(&index) = index_of.get(correction.review_id.as_str()) else {
            return Err(HistoryError::CorrectionUnknown {
                review_id: correction.review_id.clone(),
            });
        };
        grades[index] = correction.grade;
    }
    Ok(grades)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HistoryError {
    #[error("revlog row {time_ms} has ease {ease}; Anki writes 0 to 4")]
    AnkiEase { time_ms: i64, ease: i64 },
    #[error("two Anki revlog rows of one card have the id {time_ms}")]
    AnkiDuplicate { time_ms: i64 },
    #[error("two Ezber reviews of one card have the id {review_id:?}")]
    EzberDuplicate { review_id: String },
    #[error("a correction refers to review {review_id:?}, which is not a review of this card")]
    CorrectionUnknown { review_id: String },
    #[error("two Ezber events of one card have the log position {seq}")]
    EzberSeqDuplicate { seq: i64 },
    #[error("a review at {time_ms} cannot follow one at {last_review_ms}")]
    ReviewBeforeLast { time_ms: i64, last_review_ms: i64 },
}
