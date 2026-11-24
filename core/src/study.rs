//! Study time, derived from the log so that the session's live state always equals a rebuild: how many minutes the user spent with cards in front of them over the last rolling 24 hours, which bounds how many new cards are offered automatically (`scheduler::SchedulerIntake`).
//!
//! **What counts toward the day's target.** Under the rule in force (`StudyCounted::ExceptEarly`), a showing of a card picked as not yet due (`early`, `early-guessable`, `early-unestimated`, or `ahead` in earlier versions' records: `study_reason_early`) is left out of the study the intake counts, so that optional work ahead of time does not hold back the next day's new cards; every other showing counts (due cards, returning learners, lapse returns, first days' steps and new cards, and a showing whose record states no reason or one this version does not know). What a showing counts as is decided by the reason it was picked for, as recorded: an early showing does not count, and what follows it (a lapse return, a due review) counts by its own reason. Decisions recorded before the rule (`StudyCounted::All`) counted every showing.
//!
//! **A showing's time.** Every review, and every `review-abandoned` of a card reported shown, is a showing. It runs from the question being reported shown to its end (the grade, the continue after a stuck press, or the abandonment), both by the core's receipt times, less the time the window was unfocused then (the event's focus lapses, on the front end's clock, laid over the showing from the front end's stamp of when the question was shown), and is capped at `STUDY_SHOWING_MAX_MS`: a card left up while the user did something else is not an hour of study. A showing whose end the core received before its start (the clock stepped back while it was up) has no measurable time and counts nothing. A review abandoned after a stuck press records no end of its own and ends when it was written (the event's time, the core clock too). Showings a script drove (`scripted`) are nobody's study and are left out.
//!
//! **Focus lapses.** A lapse is reported at the next step (the reveal, the grade, the continue); one not yet closed when reported at the reveal has no regained time, and so counts as unfocused until the showing ends, at the grade, even if the window came back before it: the grade's step carries no lapse to close it.
//!
//! **Its moment.** Each showing counts at its own end, by the clock that timed it: no running maximum, so a clock that was wrong affects only the showings it timed. The study of the last 24 hours as of `now` is the showings ending in `(now − 24 h, now + 24 h]`: those of the day before, and any timed up to a day ahead by a clock somewhat fast. A showing timed by a clock wildly off counts only within a day of the time it was given, never holding the window open.
//!
//! **Kept in full.** The log holds every showing, sorted by its end (ties in fold order). Pruning by `now` would make the live state depend on when it was built, so that a rebuild after the clock stepped back would hold showings the live state had dropped; with no pruning the live state always equals a rebuild. A showing costs 24 bytes, so years of study fit in a few megabytes, and a query is a binary search and a sum over the window.

use crate::event::{
    EventFocusLapse, EventReview, EventReviewAbandoned, EventSchedulerReason, EventSchedulerRecord,
};
use crate::event_ledger::{EventLedger, LedgerEntry};

/// The most one showing counts.
pub const STUDY_SHOWING_MAX_MS: i64 = 60_000;

/// The rolling window study is summed over.
pub const STUDY_WINDOW_MS: i64 = 24 * 3_600_000;

/// Which showings count toward the day's target (see the module documentation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudyCounted {
    /// Every showing: the rule of decisions recorded before `ExceptEarly`, and the study shown to the user.
    All,
    /// Every showing but those of cards picked as not yet due: the rule in force.
    ExceptEarly,
}

/// Whether a card picked for `reason` was picked as not yet due, so that its showing is left out of the study `StudyCounted::ExceptEarly` counts. A reason this version does not know is not: such a showing counts, as every showing did before the rule.
pub fn study_reason_early(reason: &EventSchedulerReason) -> bool {
    match reason {
        EventSchedulerReason::Early
        | EventSchedulerReason::EarlyGuessable
        | EventSchedulerReason::EarlyUnestimated
        | EventSchedulerReason::Ahead => true,
        EventSchedulerReason::Due
        | EventSchedulerReason::LapseReturn
        | EventSchedulerReason::Learning
        | EventSchedulerReason::LearningConfirm
        | EventSchedulerReason::LearningFollowup
        | EventSchedulerReason::New
        | EventSchedulerReason::Other(_) => false,
    }
}

/// One showing's study time and when it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StudyShowing {
    /// When it ended, by the core's clock.
    pub end_ms: i64,
    pub active_ms: i64,
    /// Its card was picked as not yet due (`study_reason_early`).
    pub early: bool,
}

impl StudyShowing {
    /// None for a review a script drove.
    pub fn of_review(entry: &LedgerEntry<EventReview>) -> Option<StudyShowing> {
        let review = &entry.payload;
        if review.scripted == Some(true) {
            return None;
        }
        let end_ms = StudyShowing::review_end_ms(entry);
        Some(StudyShowing::of_span(
            review.shown_ms,
            review.shown_received_ms,
            end_ms,
            &review.focus_lapses,
            &review.scheduler,
        ))
    }

    /// When a review's showing ended, by the core's clock: the grade, the continue after a stuck press, or, for a stuck press with neither, when it was written.
    pub fn review_end_ms(entry: &LedgerEntry<EventReview>) -> i64 {
        let review = &entry.payload;
        review
            .answered_received_ms
            .or(review.continued_received_ms)
            .unwrap_or(entry.time_ms)
    }

    /// None for a card taken down before it was reported shown, and for a showing a script drove.
    pub fn of_abandoned(entry: &LedgerEntry<EventReviewAbandoned>) -> Option<StudyShowing> {
        let abandoned = &entry.payload;
        if abandoned.scripted == Some(true) {
            return None;
        }
        Some(StudyShowing::of_span(
            abandoned.shown_ms?,
            abandoned.shown_received_ms?,
            abandoned.abandoned_received_ms,
            &abandoned.focus_lapses,
            &abandoned.scheduler,
        ))
    }

    /// A showing from `shown_received_ms` to `end_ms` (core clock) whose question the front end stamped shown at `shown_front_ms`, of a card picked as `scheduler` records.
    fn of_span(
        shown_front_ms: i64,
        shown_received_ms: i64,
        end_ms: i64,
        lapses: &[EventFocusLapse],
        scheduler: &EventSchedulerRecord,
    ) -> StudyShowing {
        let span_ms = end_ms.saturating_sub(shown_received_ms).max(0);
        // The showing on the front end's clock, which the lapses are stamped by.
        let front_end_ms = shown_front_ms.saturating_add(span_ms);
        let unfocused_ms: i64 = lapses
            .iter()
            .map(|lapse| {
                let lost_ms = lapse.lost_ms.max(shown_front_ms);
                let regained_ms = lapse.regained_ms.unwrap_or(front_end_ms).min(front_end_ms);
                regained_ms.saturating_sub(lost_ms).max(0)
            })
            .fold(0, i64::saturating_add);
        StudyShowing {
            end_ms,
            active_ms: span_ms
                .saturating_sub(unfocused_ms)
                .clamp(0, STUDY_SHOWING_MAX_MS),
            early: scheduler
                .pick_reason
                .as_ref()
                .is_some_and(study_reason_early),
        }
    }
}

/// Every non-scripted showing in the log, sorted by its end (ties in fold order).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StudyLog {
    showings: Vec<StudyShowing>,
}

impl StudyLog {
    /// No study at all.
    pub const EMPTY: StudyLog = StudyLog {
        showings: Vec::new(),
    };

    /// Every showing in the log, in fold order.
    pub fn from_ledger(ledger: &EventLedger) -> StudyLog {
        let mut showings: Vec<(i64, StudyShowing)> = ledger
            .reviews
            .iter()
            .filter_map(|entry| Some((entry.place, StudyShowing::of_review(entry)?)))
            .chain(
                ledger
                    .abandoned
                    .iter()
                    .filter_map(|entry| Some((entry.place, StudyShowing::of_abandoned(entry)?))),
            )
            .collect();
        showings.sort_by_key(|(place, _)| *place);
        let mut log = StudyLog::default();
        for (_, showing) in showings {
            log.push(showing);
        }
        log
    }

    /// Adds a showing that comes after every one already added in the fold.
    pub fn push(&mut self, showing: StudyShowing) {
        let at = self
            .showings
            .partition_point(|other| other.end_ms <= showing.end_ms);
        self.showings.insert(at, showing);
    }

    /// Study time of the showings ending in `(after_ms, until_ms]` that `counted` counts.
    fn milliseconds_between(&self, after_ms: i64, until_ms: i64, counted: StudyCounted) -> i64 {
        let start = self
            .showings
            .partition_point(|showing| showing.end_ms <= after_ms);
        let end = self
            .showings
            .partition_point(|showing| showing.end_ms <= until_ms);
        self.showings[start..end.max(start)]
            .iter()
            .filter(|showing| counted == StudyCounted::All || !showing.early)
            .map(|showing| showing.active_ms)
            .fold(0, i64::saturating_add)
    }

    /// Study time in the last 24 hours as of `now_ms` of the showings `counted` counts: those ending in `(now − 24 h, now + 24 h]` (see the module documentation).
    pub fn milliseconds(&self, now_ms: i64, counted: StudyCounted) -> i64 {
        self.milliseconds_between(
            now_ms.saturating_sub(STUDY_WINDOW_MS),
            now_ms.saturating_add(STUDY_WINDOW_MS),
            counted,
        )
    }

    /// `milliseconds` in minutes.
    pub fn minutes(&self, now_ms: i64, counted: StudyCounted) -> f64 {
        self.milliseconds(now_ms, counted) as f64 / 60_000.0
    }

    /// The earliest moment from `now_ms` on at which `enough` holds of the study time `counted` counts (`milliseconds`), if no more study comes; None if it never does. Exact for a test that more study can only fail: the time falls only as a showing leaves the window, 24 hours after its end, and rises only as one a day ahead enters it, so the moments to try are now and each leaving.
    pub fn first_at(
        &self,
        now_ms: i64,
        counted: StudyCounted,
        enough: impl Fn(i64) -> bool,
    ) -> Option<i64> {
        if enough(self.milliseconds(now_ms, counted)) {
            return Some(now_ms);
        }
        let start = self
            .showings
            .partition_point(|showing| showing.end_ms <= now_ms.saturating_sub(STUDY_WINDOW_MS));
        self.showings[start..]
            .iter()
            .map(|showing| showing.end_ms.saturating_add(STUDY_WINDOW_MS))
            .find(|&at_ms| enough(self.milliseconds(at_ms, counted)))
    }
}
