//! The guessable kind: cards whose early reviews look efficient because they can be guessed, not because they are known. A card of the guessable kind counts towards no level of the indicator, and the scheduler offers it, when not due, after every other card whose efficiency is estimated.

use crate::history::HistoryInstance;

/// **[measured]** on the owner's data (stage 0): a card passed at its first showing that has never failed on a later day in its open run. All 12 such cards in his pool of 90%-efficient work answered with the deck's usual answer: they look efficient because they are guessed, not known, and an early review of one teaches nothing.
pub fn guessable_kind(instance: &HistoryInstance) -> bool {
    !instance.first_exposure() && !instance.failure_later_day()
}
