//! The guessable kind: which cards' early reviews are left out of the indicator's levels and offered after the rest.

use ezber_core::guessable::guessable_kind;
use ezber_core::history::{Grade, HistoryInstance, HistoryReview};
use ezber_core::model::MODEL_DAY_MS;

#[test]
fn a_card_passed_on_first_sight_and_never_failed_on_a_later_day_is_of_the_guessable_kind() {
    let run = |reviews: &[(i64, Grade)]| {
        let mut instance = HistoryInstance::new(HistoryReview {
            time_ms: reviews[0].0,
            grade: reviews[0].1,
        });
        for &(time_ms, grade) in &reviews[1..] {
            instance = instance.extended(HistoryReview { time_ms, grade }).unwrap();
        }
        instance
    };
    let day = MODEL_DAY_MS;
    assert!(guessable_kind(&run(&[(0, Grade::Good)])));
    assert!(guessable_kind(&run(&[
        (0, Grade::Hard),
        (3 * day, Grade::Good),
        (20 * day, Grade::Easy)
    ])));
    // A failure within the day of the review before is not on a later day.
    assert!(guessable_kind(&run(&[
        (0, Grade::Good),
        (3 * day, Grade::Good),
        (3 * day + 600_000, Grade::Again),
        (3 * day + 1_200_000, Grade::Good)
    ])));
    assert!(guessable_kind(&run(&[
        (0, Grade::Good),
        (day - 1, Grade::Again)
    ])));
    assert!(!guessable_kind(&run(&[
        (0, Grade::Good),
        (day, Grade::Again)
    ])));
    assert!(!guessable_kind(&run(&[
        (0, Grade::Good),
        (3 * day, Grade::Good),
        (30 * day, Grade::Again),
        (31 * day, Grade::Good)
    ])));
    // A first exposure is not a pass on first sight.
    assert!(!guessable_kind(&run(&[
        (0, Grade::Again),
        (60_000, Grade::Good)
    ])));
}
