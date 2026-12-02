//! The history rule. The Anki-only cases are ported one for one from `research/tests/test_history.py` (the `instances_from_log` tests; its builders are `research/tests/support/logs.py`), so a divergence from the rule the model was validated under fails here.

use shuhari_core::history::{
    ANKI_KIND_FILTERED, ANKI_KIND_LEARNING, ANKI_KIND_MANUAL, ANKI_KIND_RELEARNING,
    ANKI_KIND_RESCHEDULED, ANKI_KIND_REVIEW, Grade, HISTORY_LAPSE_GAP_MIN_MS, HistoryAnkiRow,
    HistoryCard, HistoryCorrection, HistoryError, HistoryLearning, HistoryResponse, HistoryReview,
    HistoryShuhariReview,
};

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;

/// A row as Anki logs it, its interval a learning step (a negative number of seconds) for a Learning row and a day otherwise.
fn row(time_ms: i64, kind: i64, ease: i64, factor: i64) -> HistoryAnkiRow {
    HistoryAnkiRow {
        time_ms,
        kind,
        ease,
        factor,
        ivl: if kind == ANKI_KIND_LEARNING { -600 } else { 1 },
        taken_ms: 0,
    }
}

fn learn(time_ms: i64) -> HistoryAnkiRow {
    row(time_ms, ANKI_KIND_LEARNING, 3, 0)
}

fn rev(time_ms: i64) -> HistoryAnkiRow {
    rev_rated(time_ms, 3)
}

fn rev_rated(time_ms: i64, ease: i64) -> HistoryAnkiRow {
    row(time_ms, ANKI_KIND_REVIEW, ease, 2500)
}

fn relearn(time_ms: i64) -> HistoryAnkiRow {
    row(time_ms, ANKI_KIND_RELEARNING, 3, 2500)
}

fn cram(time_ms: i64) -> HistoryAnkiRow {
    row(time_ms, ANKI_KIND_FILTERED, 3, 0)
}

fn early(time_ms: i64) -> HistoryAnkiRow {
    row(time_ms, ANKI_KIND_FILTERED, 3, 2500)
}

fn reset(time_ms: i64) -> HistoryAnkiRow {
    row(time_ms, ANKI_KIND_MANUAL, 0, 0)
}

fn set_due(time_ms: i64) -> HistoryAnkiRow {
    row(time_ms, ANKI_KIND_MANUAL, 0, 2500)
}

/// A Shuhari review whose place in the log follows its time.
fn shuhari(review_id: &str, time_ms: i64, grade: Grade) -> HistoryShuhariReview {
    shuhari_at(review_id, time_ms, time_ms, grade)
}

fn shuhari_at(review_id: &str, seq: i64, time_ms: i64, grade: Grade) -> HistoryShuhariReview {
    HistoryShuhariReview {
        review_id: review_id.to_string(),
        place: seq,
        time_ms,
        response: HistoryResponse::Graded(grade),
        guessed: false,
    }
}

fn anki_only(rows: &[HistoryAnkiRow]) -> HistoryCard {
    HistoryCard::from_reviews(rows, &[], &[]).unwrap()
}

fn times(card: &HistoryCard) -> Vec<Vec<i64>> {
    card.instances()
        .iter()
        .map(|instance| {
            instance
                .reviews()
                .iter()
                .map(|review| review.time_ms)
                .collect()
        })
        .collect()
}

fn row_times(rows: &[HistoryAnkiRow]) -> Vec<i64> {
    rows.iter().map(|row| row.time_ms).collect()
}

fn current_times(card: &HistoryCard) -> Option<Vec<i64>> {
    card.current().map(|instance| {
        instance
            .reviews()
            .iter()
            .map(|review| review.time_ms)
            .collect()
    })
}

// Ported from research/tests/test_history.py.

#[test]
fn single_learning_run_is_one_instance() {
    let log = [
        learn(0),
        learn(10 * MINUTE_MS),
        rev(DAY_MS),
        rev_rated(4 * DAY_MS, 1),
        relearn(4 * DAY_MS + MINUTE_MS),
    ];
    assert_eq!(times(&anki_only(&log)), vec![row_times(&log)]);
}

#[test]
fn rows_before_the_first_learning_run_are_dropped() {
    let log = [rev(0), rev(DAY_MS), learn(2 * DAY_MS), rev(3 * DAY_MS)];
    assert_eq!(times(&anki_only(&log)), vec![vec![2 * DAY_MS, 3 * DAY_MS]]);
}

#[test]
fn card_with_no_learning_row_yields_nothing() {
    let card = anki_only(&[rev(0), rev(DAY_MS)]);
    assert!(card.instances().is_empty());
    assert_eq!(card.current(), None);
}

#[test]
fn relearned_card_yields_two_instances_and_the_first_is_unaffected() {
    let first = [learn(0), rev(DAY_MS), rev(3 * DAY_MS)];
    let second = [learn(10 * DAY_MS), rev(11 * DAY_MS)];
    let both: Vec<HistoryAnkiRow> = first.iter().chain(&second).copied().collect();
    assert_eq!(
        times(&anki_only(&both)),
        vec![row_times(&first), row_times(&second)]
    );
    assert_eq!(times(&anki_only(&first)), vec![row_times(&first)]);
}

#[test]
fn reset_ends_the_instance_and_later_rows_wait_for_a_learning_run() {
    let log = [
        learn(0),
        rev(DAY_MS),
        reset(2 * DAY_MS),
        rev(3 * DAY_MS),
        learn(4 * DAY_MS),
        rev(5 * DAY_MS),
    ];
    assert_eq!(
        times(&anki_only(&log)),
        vec![vec![0, DAY_MS], vec![4 * DAY_MS, 5 * DAY_MS]]
    );
}

#[test]
fn cram_rows_are_dropped_and_do_not_break_a_learning_run() {
    let log = [
        learn(0),
        cram(MINUTE_MS),
        learn(2 * MINUTE_MS),
        rev(DAY_MS),
        cram(DAY_MS + MINUTE_MS),
        rev(2 * DAY_MS),
    ];
    assert_eq!(
        times(&anki_only(&log)),
        vec![vec![0, 2 * MINUTE_MS, DAY_MS, 2 * DAY_MS]]
    );
}

#[test]
fn early_filtered_deck_review_is_kept() {
    let log = [learn(0), rev(DAY_MS), early(2 * DAY_MS), rev(5 * DAY_MS)];
    assert_eq!(times(&anki_only(&log)), vec![row_times(&log)]);
}

#[test]
fn ungraded_rows_are_dropped_without_ending_the_instance() {
    let log = [learn(0), rev(DAY_MS), set_due(2 * DAY_MS), rev(3 * DAY_MS)];
    assert_eq!(times(&anki_only(&log)), vec![vec![0, DAY_MS, 3 * DAY_MS]]);
}

#[test]
fn ungraded_row_between_learning_rows_starts_a_new_run() {
    let log = [
        learn(0),
        set_due(MINUTE_MS),
        learn(2 * MINUTE_MS),
        rev(DAY_MS),
    ];
    assert_eq!(
        times(&anki_only(&log)),
        vec![vec![0], vec![2 * MINUTE_MS, DAY_MS]]
    );
}

// Further Anki cases the Python rule implies.

#[test]
fn a_rescheduled_row_is_ungraded_and_kept_out() {
    let log = [
        learn(0),
        rev(DAY_MS),
        row(2 * DAY_MS, ANKI_KIND_RESCHEDULED, 0, 2500),
        rev(3 * DAY_MS),
    ];
    assert_eq!(times(&anki_only(&log)), vec![vec![0, DAY_MS, 3 * DAY_MS]]);
}

#[test]
fn an_ungraded_cram_row_and_a_graded_reset_row_are_still_cram_and_reset() {
    // Cram and reset are decided by kind and a zero factor alone, whatever the ease.
    let log = [
        learn(0),
        row(MINUTE_MS, ANKI_KIND_FILTERED, 0, 0),
        learn(2 * MINUTE_MS),
        row(DAY_MS, ANKI_KIND_MANUAL, 3, 0),
        rev(2 * DAY_MS),
    ];
    let card = anki_only(&log);
    assert_eq!(times(&card), vec![vec![0, 2 * MINUTE_MS]]);
    assert_eq!(card.current(), None);
}

#[test]
fn ratings_carry_through() {
    let log = [
        learn(0),
        rev_rated(DAY_MS, 1),
        rev_rated(2 * DAY_MS, 2),
        rev_rated(3 * DAY_MS, 4),
    ];
    let grades: Vec<Grade> = anki_only(&log).instances()[0]
        .reviews()
        .iter()
        .map(|review| review.grade)
        .collect();
    assert_eq!(
        grades,
        vec![Grade::Good, Grade::Again, Grade::Hard, Grade::Easy]
    );
}

#[test]
fn anki_rows_are_ordered_by_time_whatever_the_input_order() {
    let log = [rev(DAY_MS), learn(0), rev(3 * DAY_MS)];
    assert_eq!(times(&anki_only(&log)), vec![vec![0, DAY_MS, 3 * DAY_MS]]);
}

#[test]
fn an_ease_anki_never_writes_is_refused() {
    assert_eq!(
        HistoryCard::from_reviews(&[learn(0), rev_rated(DAY_MS, 5)], &[], &[]),
        Err(HistoryError::AnkiEase {
            time_ms: DAY_MS,
            ease: 5
        })
    );
    assert!(matches!(
        HistoryCard::from_reviews(&[learn(0), rev_rated(DAY_MS, -1)], &[], &[]),
        Err(HistoryError::AnkiEase { .. })
    ));
}

#[test]
fn duplicate_anki_rows_are_refused() {
    assert_eq!(
        HistoryCard::from_reviews(&[learn(0), rev(DAY_MS), rev(DAY_MS)], &[], &[]),
        Err(HistoryError::AnkiDuplicate { time_ms: DAY_MS })
    );
}

// The current history.

#[test]
fn current_history_is_the_latest_open_instance() {
    let log = [learn(0), rev(DAY_MS), learn(10 * DAY_MS), rev(11 * DAY_MS)];
    assert_eq!(
        current_times(&anki_only(&log)),
        Some(vec![10 * DAY_MS, 11 * DAY_MS])
    );
}

#[test]
fn a_reset_after_the_last_instance_leaves_no_current_history() {
    let card = anki_only(&[learn(0), rev(DAY_MS), reset(2 * DAY_MS)]);
    assert_eq!(times(&card), vec![vec![0, DAY_MS]]);
    assert_eq!(card.current(), None);
}

#[test]
fn rows_after_a_reset_without_a_learning_row_leave_no_current_history() {
    let card = anki_only(&[learn(0), rev(DAY_MS), reset(2 * DAY_MS), rev(3 * DAY_MS)]);
    assert_eq!(card.current(), None);
}

// Shuhari reviews.

#[test]
fn the_first_shuhari_review_of_a_card_with_no_history_starts_an_instance() {
    let card = HistoryCard::from_reviews(
        &[],
        &[
            shuhari("a", 0, Grade::Again),
            shuhari("b", MINUTE_MS, Grade::Good),
            shuhari("c", DAY_MS, Grade::Good),
        ],
        &[],
    )
    .unwrap();
    assert_eq!(times(&card), vec![vec![0, MINUTE_MS, DAY_MS]]);
    assert_eq!(current_times(&card), Some(vec![0, MINUTE_MS, DAY_MS]));
}

#[test]
fn shuhari_reviews_continue_the_anki_instance() {
    let card = HistoryCard::from_reviews(
        &[learn(0), rev(DAY_MS)],
        &[shuhari("a", 3 * DAY_MS, Grade::Good)],
        &[],
    )
    .unwrap();
    assert_eq!(times(&card), vec![vec![0, DAY_MS, 3 * DAY_MS]]);
}

#[test]
fn anki_and_shuhari_reviews_merge_by_time() {
    let card = HistoryCard::from_reviews(
        &[rev(4 * DAY_MS), learn(0), rev(2 * DAY_MS)],
        &[
            shuhari("b", 3 * DAY_MS, Grade::Hard),
            shuhari("a", DAY_MS, Grade::Easy),
        ],
        &[],
    )
    .unwrap();
    assert_eq!(
        card.instances()[0].reviews(),
        &[
            HistoryReview {
                time_ms: 0,
                grade: Grade::Good
            },
            HistoryReview {
                time_ms: DAY_MS,
                grade: Grade::Easy
            },
            HistoryReview {
                time_ms: 2 * DAY_MS,
                grade: Grade::Good
            },
            HistoryReview {
                time_ms: 3 * DAY_MS,
                grade: Grade::Hard
            },
            HistoryReview {
                time_ms: 4 * DAY_MS,
                grade: Grade::Good
            },
        ]
    );
}

#[test]
fn an_anki_row_and_an_shuhari_review_at_the_same_moment_take_anki_first() {
    let card = HistoryCard::from_reviews(
        &[learn(0), rev_rated(DAY_MS, 4)],
        &[shuhari("a", DAY_MS, Grade::Hard)],
        &[],
    )
    .unwrap();
    let grades: Vec<Grade> = card.instances()[0]
        .reviews()
        .iter()
        .map(|review| review.grade)
        .collect();
    assert_eq!(grades, vec![Grade::Good, Grade::Easy, Grade::Hard]);
}

#[test]
fn a_shuhari_review_with_only_pre_learning_anki_rows_starts_an_instance() {
    let card = HistoryCard::from_reviews(
        &[rev(0), rev(DAY_MS)],
        &[shuhari("a", 3 * DAY_MS, Grade::Good)],
        &[],
    )
    .unwrap();
    assert_eq!(times(&card), vec![vec![3 * DAY_MS]]);
}

#[test]
fn a_shuhari_review_after_a_reset_starts_a_new_instance() {
    let card = HistoryCard::from_reviews(
        &[learn(0), rev(DAY_MS), reset(2 * DAY_MS)],
        &[
            shuhari("a", 3 * DAY_MS, Grade::Again),
            shuhari("b", 3 * DAY_MS + MINUTE_MS, Grade::Good),
        ],
        &[],
    )
    .unwrap();
    assert_eq!(
        times(&card),
        vec![vec![0, DAY_MS], vec![3 * DAY_MS, 3 * DAY_MS + MINUTE_MS]]
    );
    assert_eq!(
        current_times(&card),
        Some(vec![3 * DAY_MS, 3 * DAY_MS + MINUTE_MS])
    );
}

#[test]
fn an_anki_learning_row_after_an_shuhari_review_continues_the_run() {
    // Anki logs Learning rows for a card it still thinks is new; the card was learned in Shuhari, so this is not a reset.
    let card = HistoryCard::from_reviews(
        &[learn(DAY_MS), learn(DAY_MS + MINUTE_MS), rev(3 * DAY_MS)],
        &[shuhari("a", 0, Grade::Good)],
        &[],
    )
    .unwrap();
    assert_eq!(
        times(&card),
        vec![vec![0, DAY_MS, DAY_MS + MINUTE_MS, 3 * DAY_MS]]
    );
}

#[test]
fn an_anki_reset_after_shuhari_reviews_ends_their_instance() {
    let card = HistoryCard::from_reviews(
        &[reset(2 * DAY_MS), learn(3 * DAY_MS)],
        &[
            shuhari("a", 0, Grade::Good),
            shuhari("b", DAY_MS, Grade::Good),
        ],
        &[],
    )
    .unwrap();
    assert_eq!(times(&card), vec![vec![0, DAY_MS], vec![3 * DAY_MS]]);
}

#[test]
fn a_stuck_press_counts_as_again() {
    let card = HistoryCard::from_reviews(
        &[learn(0)],
        &[HistoryShuhariReview {
            review_id: "a".to_string(),
            place: 0,
            time_ms: DAY_MS,
            response: HistoryResponse::Stuck,
            guessed: false,
        }],
        &[],
    )
    .unwrap();
    assert_eq!(card.instances()[0].reviews()[1].grade, Grade::Again);
}

fn correction(review_id: &str, seq: i64, grade: Grade) -> HistoryCorrection {
    HistoryCorrection {
        review_id: review_id.to_string(),
        place: seq,
        grade: Some(grade),
        guessed: None,
    }
}

fn grades(card: &HistoryCard) -> Vec<Vec<Grade>> {
    card.instances()
        .iter()
        .map(|instance| {
            instance
                .reviews()
                .iter()
                .map(|review| review.grade)
                .collect()
        })
        .collect()
}

#[test]
fn a_correction_replaces_the_grade_and_the_latest_correction_wins() {
    let reviews = [
        shuhari("a", 0, Grade::Good),
        shuhari("b", DAY_MS, Grade::Again),
    ];
    let corrected = |corrections: &[HistoryCorrection]| {
        grades(&HistoryCard::from_reviews(&[], &reviews, corrections).unwrap())
    };
    assert_eq!(
        corrected(&[correction("b", DAY_MS + 5, Grade::Hard)]),
        vec![vec![Grade::Good, Grade::Hard]]
    );
    // The latest in the log, in whichever order the corrections are given.
    let both = [
        correction("b", DAY_MS + 9, Grade::Easy),
        correction("b", DAY_MS + 5, Grade::Hard),
    ];
    assert_eq!(corrected(&both), vec![vec![Grade::Good, Grade::Easy]]);
    let reversed: Vec<HistoryCorrection> = both.iter().rev().cloned().collect();
    assert_eq!(corrected(&reversed), vec![vec![Grade::Good, Grade::Easy]]);
}

#[test]
fn the_latest_correction_in_the_log_wins_whatever_the_clock_said() {
    // Corrections carry no time: a clock that stood still or stepped back between them cannot tie or reorder them.
    let reviews = [shuhari("a", 0, Grade::Good)];
    let corrections = [
        correction("a", 9, Grade::Easy),
        correction("a", 7, Grade::Hard),
    ];
    assert_eq!(
        grades(&HistoryCard::from_reviews(&[], &reviews, &corrections).unwrap()),
        vec![vec![Grade::Easy]]
    );
}

#[test]
fn shuhari_entries_sharing_a_place_in_the_log_are_refused() {
    // Our writer cannot produce this (`seq` is the log's primary key); a caller passing it has a bug.
    assert!(matches!(
        HistoryCard::from_reviews(
            &[],
            &[shuhari_at("a", 4, 0, Grade::Good)],
            &[correction("a", 4, Grade::Hard)]
        ),
        Err(HistoryError::ShuhariPlaceDuplicate { place: 4 })
    ));
}

#[test]
fn a_correction_can_grade_a_stuck_press() {
    let card = HistoryCard::from_reviews(
        &[],
        &[HistoryShuhariReview {
            review_id: "a".to_string(),
            place: 0,
            time_ms: 0,
            response: HistoryResponse::Stuck,
            guessed: false,
        }],
        &[correction("a", 5, Grade::Good)],
    )
    .unwrap();
    assert_eq!(card.instances()[0].reviews()[0].grade, Grade::Good);
}

#[test]
fn a_correction_of_an_unknown_review_is_refused() {
    assert_eq!(
        HistoryCard::from_reviews(
            &[],
            &[shuhari("a", 0, Grade::Good)],
            &[correction("z", 5, Grade::Good)]
        ),
        Err(HistoryError::CorrectionUnknown {
            review_id: "z".to_string()
        })
    );
}

#[test]
fn duplicate_shuhari_reviews_are_refused() {
    assert_eq!(
        HistoryCard::from_reviews(
            &[],
            &[
                shuhari("a", 0, Grade::Good),
                shuhari("a", DAY_MS, Grade::Good)
            ],
            &[]
        ),
        Err(HistoryError::ShuhariDuplicate {
            review_id: "a".to_string()
        })
    );
}

#[test]
fn shuhari_reviews_at_one_moment_are_ordered_by_their_place_in_the_log() {
    // "b" was written first, though its id sorts after "a"'s.
    let forward = [
        shuhari_at("b", 1, 0, Grade::Hard),
        shuhari_at("a", 2, 0, Grade::Easy),
    ];
    let backward = [
        shuhari_at("a", 2, 0, Grade::Easy),
        shuhari_at("b", 1, 0, Grade::Hard),
    ];
    for reviews in [forward, backward] {
        assert_eq!(
            grades(&HistoryCard::from_reviews(&[], &reviews, &[]).unwrap()),
            vec![vec![Grade::Hard, Grade::Easy]]
        );
    }
}

#[test]
fn reset_then_shuhari_review_then_anki_learning_row_is_one_new_run() {
    let card = HistoryCard::from_reviews(
        &[
            learn(0),
            rev(DAY_MS),
            reset(2 * DAY_MS),
            learn(4 * DAY_MS),
            rev(5 * DAY_MS),
        ],
        &[shuhari("a", 3 * DAY_MS, Grade::Again)],
        &[],
    )
    .unwrap();
    assert_eq!(
        times(&card),
        vec![vec![0, DAY_MS], vec![3 * DAY_MS, 4 * DAY_MS, 5 * DAY_MS]]
    );
}

#[test]
fn an_anki_forget_after_shuhari_reviews_leaves_the_card_new() {
    let card = HistoryCard::from_reviews(
        &[learn(0), reset(3 * DAY_MS)],
        &[
            shuhari("a", DAY_MS, Grade::Good),
            shuhari("b", 2 * DAY_MS, Grade::Good),
        ],
        &[],
    )
    .unwrap();
    assert_eq!(times(&card), vec![vec![0, DAY_MS, 2 * DAY_MS]]);
    assert_eq!(card.current(), None);
}

// Runs and gaps.

#[test]
fn gaps_are_differences_of_whole_milliseconds() {
    // Late-2026 timestamps: as days in f64 they carry only about 3.6e-12 days (0.3 µs) of resolution, so subtracting them as floats would not give a 1 ms gap exactly.
    let start = 1_794_317_514_386;
    let card = HistoryCard::from_reviews(
        &[
            learn(start),
            rev(start + 1),
            rev(start + 1 + 3 * DAY_MS + 7),
        ],
        &[],
        &[],
    )
    .unwrap();
    let gaps = card.instances()[0].run().gaps_ms();
    assert_eq!(gaps, vec![0, 1, 3 * DAY_MS as u64 + 7]);
    let float_subtraction = (start + 1) as f64 / DAY_MS as f64 - start as f64 / DAY_MS as f64;
    assert_ne!(float_subtraction, 1.0 / DAY_MS as f64);
}

#[test]
fn gaps_span_the_whole_time_range_without_overflow() {
    let card = anki_only(&[learn(i64::MIN), rev(0), rev(i64::MAX)]);
    assert_eq!(
        card.instances()[0].run().gaps_ms(),
        vec![0, 1 << 63, (1 << 63) - 1]
    );
    let card = anki_only(&[learn(i64::MIN), rev(i64::MAX)]);
    assert_eq!(card.instances()[0].run().gaps_ms(), vec![0, u64::MAX]);
}

#[test]
fn prefixes_are_runs_of_one_review_or_more() {
    let card = anki_only(&[learn(0), rev(DAY_MS), rev(3 * DAY_MS)]);
    let instance = &card.instances()[0];
    assert!(instance.prefix(0).is_none());
    assert!(instance.prefix(4).is_none());
    assert_eq!(
        instance.prefix(1).unwrap().reviews(),
        &instance.reviews()[..1]
    );
    assert_eq!(instance.prefix(3).unwrap().reviews(), instance.reviews());
    assert_eq!(instance.prefix(2).unwrap().last_review_ms(), DAY_MS);
    assert_eq!(instance.run().last_review_ms(), 3 * DAY_MS);
}

#[test]
fn an_instance_extends_only_forward_in_time() {
    let card = anki_only(&[learn(0), rev(DAY_MS)]);
    let instance = &card.instances()[0];
    let next = HistoryReview {
        time_ms: DAY_MS,
        grade: Grade::Again,
    };
    let extended = instance.extended(next).unwrap();
    assert_eq!(extended.reviews().len(), 3);
    assert_eq!(extended.reviews()[2], next);
    assert_eq!(instance.reviews().len(), 2);
    assert_eq!(
        instance.extended(HistoryReview {
            time_ms: DAY_MS - 1,
            grade: Grade::Good
        }),
        Err(HistoryError::ReviewBeforeLast {
            time_ms: DAY_MS - 1,
            last_review_ms: DAY_MS
        })
    );
}

#[test]
fn last_review_time_is_the_instance_end() {
    let card = anki_only(&[learn(0), rev(DAY_MS), rev(3 * DAY_MS)]);
    assert_eq!(card.instances()[0].last_review_ms(), 3 * DAY_MS);
}

#[test]
fn grades_map_to_fsrs_ratings_and_back() {
    for (grade, rating) in [
        (Grade::Again, 1),
        (Grade::Hard, 2),
        (Grade::Good, 3),
        (Grade::Easy, 4),
    ] {
        assert_eq!(grade.rating(), rating);
        assert_eq!(Grade::from_rating(i64::from(rating)), Some(grade));
    }
    assert_eq!(Grade::from_rating(0), None);
    assert_eq!(Grade::from_rating(5), None);
}

#[test]
fn every_row_has_one_role_and_the_rule_follows_it() {
    use shuhari_core::history::{HistoryRowRole, history_row_role};
    assert_eq!(history_row_role(&learn(0)), HistoryRowRole::Review);
    assert_eq!(history_row_role(&rev(0)), HistoryRowRole::Review);
    assert_eq!(history_row_role(&relearn(0)), HistoryRowRole::Review);
    assert_eq!(history_row_role(&early(0)), HistoryRowRole::Review);
    assert_eq!(history_row_role(&cram(0)), HistoryRowRole::Cram);
    assert_eq!(history_row_role(&reset(0)), HistoryRowRole::Reset);
    assert_eq!(history_row_role(&set_due(0)), HistoryRowRole::Ungraded);
}

fn guessed(review_id: &str, time_ms: i64, grade: Grade) -> HistoryShuhariReview {
    HistoryShuhariReview {
        guessed: true,
        ..shuhari(review_id, time_ms, grade)
    }
}

fn stuck(review_id: &str, time_ms: i64) -> HistoryShuhariReview {
    HistoryShuhariReview {
        response: HistoryResponse::Stuck,
        ..shuhari(review_id, time_ms, Grade::Again)
    }
}

fn mark(review_id: &str, seq: i64, guessed: bool) -> HistoryCorrection {
    HistoryCorrection {
        review_id: review_id.to_string(),
        place: seq,
        grade: None,
        guessed: Some(guessed),
    }
}

#[test]
fn a_guessed_answer_is_not_recalled_whatever_grade_was_pressed_and_wherever_it_falls() {
    let anki = [learn(0), rev(DAY_MS)];
    for grade in [Grade::Again, Grade::Hard, Grade::Good, Grade::Easy] {
        // Later in a run: exactly a fail.
        let with = HistoryCard::from_reviews(
            &anki,
            &[
                shuhari("a", 2 * DAY_MS, Grade::Good),
                guessed("b", 3 * DAY_MS, grade),
            ],
            &[],
        )
        .unwrap();
        let failed = HistoryCard::from_reviews(
            &anki,
            &[
                shuhari("a", 2 * DAY_MS, Grade::Good),
                shuhari("b", 3 * DAY_MS, Grade::Again),
            ],
            &[],
        )
        .unwrap();
        assert_eq!(with.instances(), failed.instances(), "{grade:?}");
        // On a run's first showing: an exposure, exactly like a stuck press.
        let first = HistoryCard::from_reviews(&[], &[guessed("g", DAY_MS, grade)], &[]).unwrap();
        let exposure = HistoryCard::from_reviews(&[], &[stuck("g", DAY_MS)], &[]).unwrap();
        assert_eq!(first.instances(), exposure.instances(), "{grade:?}");
        assert!(first.instances()[0].first_exposure());
    }
    // After a reset, the next run starts afresh: its first showing is a first showing again.
    let card = HistoryCard::from_reviews(
        &[learn(0), rev(DAY_MS), reset(2 * DAY_MS)],
        &[guessed("g", 3 * DAY_MS, Grade::Good)],
        &[],
    )
    .unwrap();
    assert_eq!(
        grades(&card),
        vec![vec![Grade::Good, Grade::Good], vec![Grade::Again]]
    );
}

#[test]
fn a_correction_setting_the_mark_makes_a_review_a_fail_and_clearing_it_restores_the_pressed_grade()
{
    let anki = [learn(0)];
    let reviews = [shuhari_at("b", 1, DAY_MS, Grade::Good)];
    let last = |corrections: &[HistoryCorrection]| {
        *grades(&HistoryCard::from_reviews(&anki, &reviews, corrections).unwrap())[0]
            .last()
            .unwrap()
    };
    assert_eq!(last(&[]), Grade::Good);
    assert_eq!(last(&[mark("b", 2, true)]), Grade::Again);
    assert_eq!(
        last(&[mark("b", 2, true), mark("b", 3, false)]),
        Grade::Good
    );
    assert_eq!(
        last(&[mark("b", 3, true), mark("b", 2, false)]),
        Grade::Again,
        "the latest in the log wins, whatever order they are given in"
    );
    // A grade correction leaves the mark; clearing the mark afterwards gives the corrected grade.
    assert_eq!(
        last(&[mark("b", 2, true), correction("b", 3, Grade::Easy)]),
        Grade::Again
    );
    assert_eq!(
        last(&[
            mark("b", 2, true),
            correction("b", 3, Grade::Easy),
            mark("b", 4, false)
        ]),
        Grade::Easy
    );
    // A stuck press is not recalled, marked or not.
    let stuck_marked = HistoryCard::from_reviews(
        &anki,
        &[HistoryShuhariReview {
            guessed: true,
            ..stuck("s", DAY_MS)
        }],
        &[],
    )
    .unwrap();
    assert_eq!(grades(&stuck_marked), vec![vec![Grade::Good, Grade::Again]]);
}

#[test]
fn a_first_exposure_is_a_runs_first_review_when_it_is_not_a_pass() {
    let fail = |time_ms| row(time_ms, ANKI_KIND_LEARNING, 1, 0);
    let card = anki_only(&[
        fail(0),
        learn(MINUTE_MS),
        rev(DAY_MS),
        reset(2 * DAY_MS),
        fail(3 * DAY_MS),
        rev(4 * DAY_MS),
    ]);
    let exposures: Vec<bool> = card
        .instances()
        .iter()
        .map(|instance| instance.first_exposure())
        .collect();
    assert_eq!(exposures, [true, true]);
    assert_eq!(card.first_exposures(), 2);
    let passed = anki_only(&[learn(0), rev(DAY_MS)]);
    assert_eq!(passed.first_exposures(), 0);
    let shuhari_run = HistoryCard::from_reviews(&[], &[stuck("a", 0)], &[]).unwrap();
    assert_eq!(shuhari_run.first_exposures(), 1);
}

#[test]
fn an_anki_lapse_is_an_again_on_a_review_row_as_anki_counts_it() {
    let fail_learning = |time_ms| row(time_ms, ANKI_KIND_LEARNING, 1, 0);
    let fail_relearning = |time_ms| row(time_ms, ANKI_KIND_RELEARNING, 1, 2500);
    let card = anki_only(&[
        fail_learning(0),
        fail_learning(MINUTE_MS),
        learn(2 * MINUTE_MS),
        rev_rated(DAY_MS, 1),
        fail_relearning(DAY_MS + MINUTE_MS),
        relearn(DAY_MS + 2 * MINUTE_MS),
        rev_rated(3 * DAY_MS, 1),
        rev(5 * DAY_MS),
        // A filtered-deck review with rescheduling is not a review row.
        row(6 * DAY_MS, ANKI_KIND_FILTERED, 1, 2500),
    ]);
    assert_eq!(card.lapses(), 2);
}

#[test]
fn a_shuhari_lapse_is_a_failure_hours_after_the_last_review_of_a_run_that_has_been_recalled() {
    let hours = |h: i64| h * HOUR_MS;
    let gap = HISTORY_LAPSE_GAP_MIN_MS;
    assert_eq!(gap, hours(4));
    let lapses = |reviews: &[HistoryShuhariReview]| {
        HistoryCard::from_reviews(&[], reviews, &[])
            .unwrap()
            .lapses()
    };
    // A first recall ten minutes before "a": "a" is its confirmation, so the card is past its first day.
    let first = shuhari("p", -10 * MINUTE_MS, Grade::Good);
    // Failures before the first successful recall are learning, however far apart.
    assert_eq!(
        lapses(&[stuck("a", 0), stuck("b", MINUTE_MS), stuck("c", DAY_MS)]),
        0
    );
    // So is a failed confirmation, however late it comes.
    assert_eq!(
        lapses(&[
            shuhari("a", 0, Grade::Good),
            shuhari("b", 2 * DAY_MS, Grade::Again)
        ]),
        0
    );
    // After a passed confirmation: a failure within the gap is the same sitting's relearning; one at or past it is a lapse.
    assert_eq!(
        lapses(&[
            first.clone(),
            shuhari("a", 0, Grade::Good),
            shuhari("b", gap - 1, Grade::Again)
        ]),
        0
    );
    assert_eq!(
        lapses(&[
            first.clone(),
            shuhari("a", 0, Grade::Good),
            shuhari("b", gap, Grade::Again)
        ]),
        1
    );
    // Stuck and guessed answers count as failures; the gap runs from the previous review of the run, whichever it was.
    assert_eq!(
        lapses(&[
            first.clone(),
            shuhari("a", 0, Grade::Good),
            stuck("b", DAY_MS),
            guessed("c", DAY_MS + MINUTE_MS, Grade::Good),
            guessed("d", 3 * DAY_MS, Grade::Easy),
        ]),
        2
    );
    // An Anki run continued in Shuhari: its Anki passes count as recalls.
    let card = HistoryCard::from_reviews(&[learn(0), rev(DAY_MS)], &[stuck("a", 10 * DAY_MS)], &[])
        .unwrap();
    assert_eq!(card.lapses(), 1);
}

#[test]
fn a_failure_since_a_lapse_is_the_latest_until_the_card_is_recalled() {
    use shuhari_core::history::HistoryFailure;
    let gap = HISTORY_LAPSE_GAP_MIN_MS;
    let failure = |anki: &[HistoryAnkiRow],
                   reviews: &[HistoryShuhariReview],
                   corrections: &[HistoryCorrection]| {
        HistoryCard::from_reviews(anki, reviews, corrections)
            .unwrap()
            .failure_since_lapse()
    };
    // A first recall ten minutes before "a": "a" is its confirmation, so the card is past its first day and can lapse.
    let first = shuhari("p", -10 * MINUTE_MS, Grade::Good);
    let lapse = shuhari_at("b", 7, gap, Grade::Again);
    assert_eq!(
        failure(
            &[],
            &[first.clone(), shuhari("a", 0, Grade::Good), lapse.clone()],
            &[]
        ),
        Some(HistoryFailure {
            time_ms: gap,
            place: 7
        })
    );
    // Failed again soon after (no lapse of its own, being within the gap): still not recalled since the lapse, so the latest failure.
    let again = shuhari_at("c", 8, gap + 10 * MINUTE_MS, Grade::Again);
    assert_eq!(
        failure(
            &[],
            &[
                first.clone(),
                shuhari("a", 0, Grade::Good),
                lapse.clone(),
                again.clone()
            ],
            &[]
        ),
        Some(HistoryFailure {
            time_ms: gap + 10 * MINUTE_MS,
            place: 8
        })
    );
    let stuck_again = stuck("c", gap + 10 * MINUTE_MS);
    assert!(
        failure(
            &[],
            &[
                first.clone(),
                shuhari("a", 0, Grade::Good),
                lapse.clone(),
                stuck_again
            ],
            &[]
        )
        .is_some()
    );
    // Over at the first recall; a failure soon after that is no lapse, so nothing is pending.
    let recalled = shuhari_at("c", 8, gap + 10 * MINUTE_MS, Grade::Good);
    assert_eq!(
        failure(
            &[],
            &[
                first.clone(),
                shuhari("a", 0, Grade::Good),
                lapse.clone(),
                recalled.clone()
            ],
            &[]
        ),
        None
    );
    assert_eq!(
        failure(
            &[],
            &[
                first.clone(),
                shuhari("a", 0, Grade::Good),
                lapse.clone(),
                recalled,
                shuhari_at("d", 9, gap + 20 * MINUTE_MS, Grade::Again)
            ],
            &[]
        ),
        None
    );
    // Without a lapse, failures soon after a review are relearning, and pend nothing.
    assert_eq!(
        failure(
            &[],
            &[
                first.clone(),
                shuhari("a", 0, Grade::Good),
                shuhari_at("b", 7, MINUTE_MS, Grade::Again)
            ],
            &[]
        ),
        None
    );
    // An Anki review after it ends it too; an Anki lapse is not one Shuhari returns.
    assert_eq!(
        failure(&[learn(0), rev(2 * gap)], std::slice::from_ref(&lapse), &[]),
        None
    );
    assert_eq!(failure(&[learn(0), rev_rated(DAY_MS, 1)], &[], &[]), None);
    // A reset closes the run, and the pending failure with it.
    assert_eq!(
        failure(
            &[learn(0), reset(2 * gap)],
            std::slice::from_ref(&lapse),
            &[]
        ),
        None
    );
    // A first exposure, failures before the first recall, and a failed confirmation are no lapse.
    assert_eq!(failure(&[], &[stuck("a", 0)], &[]), None);
    assert_eq!(
        failure(&[], &[shuhari("a", 0, Grade::Good), lapse.clone()], &[]),
        None
    );
    assert_eq!(
        failure(&[], &[stuck("a", 0), stuck("b", DAY_MS)], &[]),
        None
    );
    // A guessed pass hours later is a lapse; a correction can make or unmake one.
    assert_eq!(
        failure(
            &[],
            &[
                first.clone(),
                shuhari("a", 0, Grade::Good),
                guessed("b", gap, Grade::Good)
            ],
            &[]
        ),
        Some(HistoryFailure {
            time_ms: gap,
            place: gap
        })
    );
    let correction = |grade| HistoryCorrection {
        review_id: "b".to_string(),
        place: 20,
        grade: Some(grade),
        guessed: None,
    };
    assert_eq!(
        failure(
            &[],
            &[
                first.clone(),
                shuhari("a", 0, Grade::Good),
                lapse.clone(),
                again.clone()
            ],
            &[correction(Grade::Good)]
        ),
        None,
        "the lapse corrected to a pass: the failure after it is relearning within the gap"
    );
    assert_eq!(
        failure(
            &[],
            &[
                first.clone(),
                shuhari("a", 0, Grade::Good),
                shuhari_at("b", 7, gap, Grade::Good)
            ],
            &[correction(Grade::Again)]
        ),
        Some(HistoryFailure {
            time_ms: gap,
            place: 7
        })
    );
    // A correction of the confirmation to a failure puts the card back in its first day, where a failure is learning: no lapse.
    let unrecalled = HistoryCorrection {
        review_id: "a".to_string(),
        place: 20,
        grade: Some(Grade::Again),
        guessed: None,
    };
    assert_eq!(
        failure(
            &[],
            &[first.clone(), shuhari("a", 0, Grade::Good), lapse],
            &[unrecalled]
        ),
        None
    );
}

fn learning(anki: &[HistoryAnkiRow], reviews: &[HistoryShuhariReview]) -> Option<HistoryLearning> {
    HistoryCard::from_reviews(anki, reviews, &[])
        .unwrap()
        .learning()
}

#[test]
fn a_first_day_in_shuhari_runs_unrecalled_then_confirming_then_held_then_done() {
    use HistoryLearning::{Confirming, Held, Unrecalled};
    assert_eq!(learning(&[], &[]), None, "a new card has no run");
    // Shown and failed, failed again: still unrecalled.
    assert_eq!(learning(&[], &[stuck("a", 0)]), Some(Unrecalled));
    assert_eq!(
        learning(&[], &[stuck("a", 0), shuhari("b", MINUTE_MS, Grade::Again)]),
        Some(Unrecalled)
    );
    // The first successful recall starts the confirmation, timed from that recall.
    let recalled = [stuck("a", 0), shuhari("b", MINUTE_MS, Grade::Hard)];
    assert_eq!(
        learning(&[], &recalled),
        Some(Confirming {
            recalled_ms: MINUTE_MS
        })
    );
    // Passed on its very first showing: straight to the confirmation.
    assert_eq!(
        learning(&[], &[shuhari("a", 0, Grade::Easy)]),
        Some(Confirming { recalled_ms: 0 })
    );
    // A passed confirmation holds the card, timed from the confirmation.
    let confirmed = [
        stuck("a", 0),
        shuhari("b", MINUTE_MS, Grade::Good),
        shuhari("c", 11 * MINUTE_MS, Grade::Good),
    ];
    assert_eq!(
        learning(&[], &confirmed),
        Some(Held {
            confirmed_ms: 11 * MINUTE_MS
        })
    );
    // A failed confirmation goes back to the start, and the next recall starts a new confirmation.
    let failed = [
        stuck("a", 0),
        shuhari("b", MINUTE_MS, Grade::Good),
        shuhari("c", 11 * MINUTE_MS, Grade::Again),
    ];
    assert_eq!(learning(&[], &failed), Some(Unrecalled));
    let mut again = failed.to_vec();
    again.push(shuhari("d", 12 * MINUTE_MS, Grade::Good));
    assert_eq!(
        learning(&[], &again),
        Some(Confirming {
            recalled_ms: 12 * MINUTE_MS
        })
    );
    // Any review after the confirmation ends the first day, a failure too.
    for grade in [Grade::Again, Grade::Good] {
        let mut later = confirmed.to_vec();
        later.push(shuhari("d", 2 * DAY_MS, grade));
        assert_eq!(learning(&[], &later), None, "{grade:?}");
    }
    // A reset closes the run: no first day to be in.
    assert_eq!(learning(&[learn(0), reset(DAY_MS)], &[]), None);
    // After a reset, the next Shuhari review starts a new first day.
    assert_eq!(
        learning(
            &[learn(0), rev(DAY_MS), reset(2 * DAY_MS)],
            &[stuck("a", 3 * DAY_MS)]
        ),
        Some(Unrecalled)
    );
}

#[test]
fn a_guess_or_a_stuck_press_is_no_recall_in_a_first_day() {
    use HistoryLearning::{Confirming, Unrecalled};
    // A guessed pass is not recalled: the card stays unrecalled, and a guessed confirmation fails it.
    assert_eq!(
        learning(&[], &[stuck("a", 0), guessed("b", MINUTE_MS, Grade::Good)]),
        Some(Unrecalled)
    );
    assert_eq!(
        learning(
            &[],
            &[
                shuhari("a", 0, Grade::Good),
                guessed("b", 10 * MINUTE_MS, Grade::Easy)
            ]
        ),
        Some(Unrecalled)
    );
    assert_eq!(
        learning(
            &[],
            &[shuhari("a", 0, Grade::Good), stuck("b", 10 * MINUTE_MS)]
        ),
        Some(Unrecalled)
    );
    // A correction that clears the mark makes it a recall.
    let card = HistoryCard::from_reviews(
        &[],
        &[stuck("a", 0), guessed("b", MINUTE_MS, Grade::Good)],
        &[mark("b", 100, false)],
    )
    .unwrap();
    assert_eq!(
        card.learning(),
        Some(Confirming {
            recalled_ms: MINUTE_MS
        })
    );
}

#[test]
fn an_anki_run_is_past_its_first_day_after_a_review_row_or_a_pass_hours_after_the_review_before() {
    use HistoryLearning::{Confirming, Held, Unrecalled};
    let fail_learning = |time_ms| row(time_ms, ANKI_KIND_LEARNING, 1, 0);
    // Graduated in Anki: any graded row of a kind other than Learning ends the first day.
    assert_eq!(learning(&[learn(0), rev(DAY_MS)], &[]), None);
    assert_eq!(learning(&[fail_learning(0), relearn(MINUTE_MS)], &[]), None);
    assert_eq!(learning(&[learn(0), early(HOUR_MS)], &[]), None);
    // A pass at least four hours after the review before it, Learning row or not (a day-long learning step).
    assert_eq!(
        learning(&[learn(0), learn(HISTORY_LAPSE_GAP_MIN_MS)], &[]),
        None
    );
    assert_eq!(
        learning(&[fail_learning(0), learn(HISTORY_LAPSE_GAP_MIN_MS)], &[]),
        None
    );
    // Otherwise its Learning rows go through the same steps: handed over mid-learning, the card carries on where Anki left it.
    assert_eq!(learning(&[fail_learning(0)], &[]), Some(Unrecalled));
    assert_eq!(
        learning(&[fail_learning(0), learn(MINUTE_MS)], &[]),
        Some(Confirming {
            recalled_ms: MINUTE_MS
        })
    );
    assert_eq!(
        learning(&[learn(0), learn(HISTORY_LAPSE_GAP_MIN_MS - 1)], &[]),
        Some(Held {
            confirmed_ms: HISTORY_LAPSE_GAP_MIN_MS - 1
        })
    );
    // A cram row is no review, so it changes nothing.
    assert_eq!(
        learning(&[fail_learning(0), cram(MINUTE_MS)], &[]),
        Some(Unrecalled)
    );
    // Continued in Shuhari: its reviews take the steps from there; a recall days later ends the first day.
    assert_eq!(
        learning(&[learn(0)], &[shuhari("a", 10 * MINUTE_MS, Grade::Good)]),
        Some(Held {
            confirmed_ms: 10 * MINUTE_MS
        })
    );
    assert_eq!(
        learning(&[fail_learning(0)], &[shuhari("a", MINUTE_MS, Grade::Good)]),
        Some(Confirming {
            recalled_ms: MINUTE_MS
        })
    );
    assert_eq!(
        learning(&[learn(0)], &[shuhari("a", 3 * DAY_MS, Grade::Good)]),
        None
    );
    // A failure while Anki's run is still learning is learning too: no lapse, nothing returning.
    let card =
        HistoryCard::from_reviews(&[learn(0)], &[shuhari("a", 3 * DAY_MS, Grade::Again)], &[])
            .unwrap();
    assert_eq!(
        (card.learning(), card.lapses(), card.failure_since_lapse()),
        (Some(Unrecalled), 0, None)
    );
    // A graduated card's failure is a lapse, as before.
    let card = HistoryCard::from_reviews(
        &[learn(0), rev(DAY_MS)],
        &[shuhari("a", 10 * DAY_MS, Grade::Again)],
        &[],
    )
    .unwrap();
    assert_eq!((card.learning(), card.lapses()), (None, 1));
}

#[test]
fn a_recall_hours_after_the_review_before_it_ends_the_first_day_with_no_hold() {
    use HistoryLearning::{Held, Unrecalled};
    let gap = HISTORY_LAPSE_GAP_MIN_MS;
    // A confirmation passed three days late: the gap did the follow-up's job, so the first day is over.
    assert_eq!(
        learning(
            &[],
            &[
                shuhari("a", 0, Grade::Good),
                shuhari("b", 3 * DAY_MS, Grade::Good)
            ]
        ),
        None
    );
    // Passed ten minutes late: held, then its follow-up.
    assert_eq!(
        learning(
            &[],
            &[
                shuhari("a", 0, Grade::Good),
                shuhari("b", 20 * MINUTE_MS, Grade::Good)
            ]
        ),
        Some(Held {
            confirmed_ms: 20 * MINUTE_MS
        })
    );
    // A first recall hours after a failure ends it too; just under the gap it does not.
    assert_eq!(
        learning(&[], &[stuck("a", 0), shuhari("b", gap, Grade::Good)]),
        None
    );
    assert!(matches!(
        learning(&[], &[stuck("a", 0), shuhari("b", gap - 1, Grade::Good)]),
        Some(HistoryLearning::Confirming { .. })
    ));
    // A failure at that gap is still learning: back to unrecalled, no lapse.
    let card = HistoryCard::from_reviews(
        &[],
        &[
            shuhari("a", 0, Grade::Good),
            shuhari("b", gap, Grade::Again),
        ],
        &[],
    )
    .unwrap();
    assert_eq!((card.learning(), card.lapses()), (Some(Unrecalled), 0));
    // The same rule for Anki's rows.
    assert_eq!(learning(&[learn(0), learn(gap)], &[]), None);
}

#[test]
fn a_correction_re_derives_the_first_day_from_the_start() {
    // A pass, its confirmation, and a follow-up thirteen hours later.
    let reviews = [
        shuhari("a", 0, Grade::Good),
        shuhari("b", 10 * MINUTE_MS, Grade::Good),
        shuhari("c", 13 * HOUR_MS, Grade::Good),
    ];
    let card = HistoryCard::from_reviews(&[], &reviews, &[]).unwrap();
    assert_eq!((card.learning(), card.lapses()), (None, 0));
    // The confirmation corrected to a failure: the follow-up is now a recall hours after a failure, which ends the first day; nothing is a lapse.
    let corrected =
        HistoryCard::from_reviews(&[], &reviews, &[correction("b", 100, Grade::Again)]).unwrap();
    assert_eq!((corrected.learning(), corrected.lapses()), (None, 0));
    // A failed follow-up after a passed confirmation is a lapse.
    let failed = HistoryCard::from_reviews(
        &[],
        &[
            shuhari("a", 0, Grade::Good),
            shuhari("b", 10 * MINUTE_MS, Grade::Good),
            shuhari("c", 13 * HOUR_MS, Grade::Again),
        ],
        &[],
    )
    .unwrap();
    assert_eq!((failed.learning(), failed.lapses()), (None, 1));
    assert!(failed.failure_since_lapse().is_some());
}

#[test]
fn an_anki_learning_row_that_graduated_the_card_ends_its_first_day() {
    let graduated = |time_ms: i64, ease: i64, ivl: i64| HistoryAnkiRow {
        time_ms,
        kind: ANKI_KIND_LEARNING,
        ease,
        factor: 0,
        ivl,
        taken_ms: 0,
    };
    // Easy on the first showing graduates the card in Anki: a positive interval in days.
    assert_eq!(learning(&[graduated(0, 4, 4)], &[]), None);
    // A single learning step: the second pass graduates it.
    assert_eq!(
        learning(&[graduated(0, 1, -60), graduated(MINUTE_MS, 3, 1)], &[]),
        None
    );
    // A learning step (negative seconds) does not.
    assert!(learning(&[graduated(0, 3, -600)], &[]).is_some());
    // An interval of nothing is no graduation either.
    assert!(learning(&[graduated(0, 3, 0)], &[]).is_some());
}

// The first day as a window of the merge order (`HistoryInstance::first_day`).

fn first_day(card: &HistoryCard, instance: usize) -> shuhari_core::history::HistoryFirstDay {
    card.instances()[instance].first_day().unwrap()
}

#[test]
fn a_shuhari_first_day_runs_through_its_follow_up() {
    use shuhari_core::history::{HistoryFirstDayEnd, HistoryKey};
    let reviews = [
        shuhari("a", MINUTE_MS, Grade::Again),
        shuhari("b", 2 * MINUTE_MS, Grade::Good),
        shuhari("c", 12 * MINUTE_MS, Grade::Good),
        shuhari("d", 13 * HOUR_MS, Grade::Good),
        shuhari("e", 3 * DAY_MS, Grade::Good),
    ];
    let card = HistoryCard::from_reviews(&[], &reviews, &[]).unwrap();
    let window = first_day(&card, 0);
    assert_eq!(window.first, HistoryKey::shuhari(MINUTE_MS, MINUTE_MS));
    assert_eq!(
        window.end,
        HistoryFirstDayEnd::Ended {
            last: HistoryKey::shuhari(13 * HOUR_MS, 13 * HOUR_MS)
        }
    );
    assert!(window.holds(HistoryKey::shuhari(13 * HOUR_MS, 13 * HOUR_MS)));
    assert!(!window.holds(HistoryKey::shuhari(3 * DAY_MS, 3 * DAY_MS)));
    // Until the follow-up, it is still going on.
    let card = HistoryCard::from_reviews(&[], &reviews[..3], &[]).unwrap();
    assert_eq!(first_day(&card, 0).end, HistoryFirstDayEnd::Going);
}

#[test]
fn an_anki_first_day_ends_at_graduation_and_a_reset_cuts_one_going_on() {
    use shuhari_core::history::{HistoryFirstDayEnd, HistoryKey};
    let mut graduate = learn(2 * MINUTE_MS);
    graduate.ivl = 1;
    let card = anki_only(&[learn(MINUTE_MS), graduate, rev(DAY_MS)]);
    assert_eq!(
        first_day(&card, 0).end,
        HistoryFirstDayEnd::Ended {
            last: HistoryKey::anki(2 * MINUTE_MS)
        }
    );
    let card = anki_only(&[learn(MINUTE_MS), reset(2 * MINUTE_MS)]);
    assert_eq!(first_day(&card, 0).end, HistoryFirstDayEnd::Cut);
    assert!(!first_day(&card, 0).holds(HistoryKey::anki(MINUTE_MS)));
    // A made-up run has none.
    let made_up = shuhari_core::history::HistoryInstance::new(HistoryReview {
        time_ms: 0,
        grade: Grade::Good,
    });
    assert_eq!(made_up.first_day(), None);
}

/// Over random histories of both sources, the windows say exactly what replaying the rule on every prefix says (the study's method): an entry the history takes in is of its run's first day when it opens the run or the run was in its first day before it; a run closed while it was in its first day is cut.
#[test]
fn first_day_windows_agree_with_replaying_every_prefix() {
    use shuhari_core::history::{HistoryFirstDayEnd, HistoryKey};
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = move |n: u64| {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d) % n
    };
    for case in 0..400 {
        let mut rows = Vec::new();
        let mut reviews = Vec::new();
        let mut time_ms = 0;
        for step in 0..(3 + next(14) as i64) {
            time_ms += match next(4) {
                0 => MINUTE_MS,
                1 => 10 * MINUTE_MS,
                2 => 5 * HOUR_MS,
                _ => 13 * HOUR_MS,
            };
            let grade = [Grade::Again, Grade::Hard, Grade::Good, Grade::Easy][next(4) as usize];
            match next(9) {
                0..=3 => reviews.push(shuhari(&format!("r{case}-{step}"), time_ms, grade)),
                4 | 5 => {
                    let mut row = learn(time_ms);
                    row.ease = i64::from(grade.rating());
                    if next(4) == 0 {
                        row.ivl = 1;
                    }
                    rows.push(row);
                }
                6 => rows.push(rev_rated(time_ms, i64::from(grade.rating()))),
                7 => rows.push(if next(2) == 0 {
                    reset(time_ms)
                } else {
                    cram(time_ms)
                }),
                _ => rows.push(relearn(time_ms)),
            }
        }
        let full = HistoryCard::from_reviews(&rows, &reviews, &[]).unwrap();
        let mut keys: Vec<(
            HistoryKey,
            Option<HistoryAnkiRow>,
            Option<HistoryShuhariReview>,
        )> = rows
            .iter()
            .map(|row| (HistoryKey::anki(row.time_ms), Some(*row), None))
            .chain(reviews.iter().map(|review| {
                (
                    HistoryKey::shuhari(review.time_ms, review.place),
                    None,
                    Some(review.clone()),
                )
            }))
            .collect();
        keys.sort_by_key(|(key, _, _)| *key);
        let mut prefix_rows = Vec::new();
        let mut prefix_reviews = Vec::new();
        let mut before = HistoryCard::from_reviews(&[], &[], &[]).unwrap();
        for (key, row, review) in keys {
            prefix_rows.extend(row);
            prefix_reviews.extend(review);
            let after = HistoryCard::from_reviews(&prefix_rows, &prefix_reviews, &[]).unwrap();
            let total = |card: &HistoryCard| {
                card.instances()
                    .iter()
                    .map(|i| i.reviews().len())
                    .sum::<usize>()
            };
            if total(&after) > total(&before) {
                let index = after.instances().len() - 1;
                let opened = after.instances().len() > before.instances().len();
                let expected = opened || before.learning().is_some();
                let window = full.instances()[index].first_day().unwrap();
                if window.end == HistoryFirstDayEnd::Cut {
                    assert!(expected, "case {case}: an entry past a cut first day");
                } else {
                    assert_eq!(
                        window.holds(key),
                        expected,
                        "case {case} at {key:?}: {window:?}"
                    );
                }
            }
            before = after;
        }
        // Only the open run can still be in its first day, and exactly when the history says it is.
        for (index, instance) in full.instances().iter().enumerate() {
            let going = instance.first_day().unwrap().end == HistoryFirstDayEnd::Going;
            let last_open = index + 1 == full.instances().len() && full.current().is_some();
            assert_eq!(going, last_open && full.learning().is_some(), "case {case}");
            // Every run but the open one was closed, after it began.
            match instance.closed_at() {
                None => assert!(last_open, "case {case}: run {index} not closed"),
                Some(closed) => {
                    assert!(!last_open, "case {case}");
                    assert!(closed >= instance.first_day().unwrap().first, "case {case}");
                }
            }
        }
    }
}
