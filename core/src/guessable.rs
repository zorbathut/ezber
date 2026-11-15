//! The guessable kind: cards whose early reviews look efficient because they can be guessed, not because they are known. A card of the guessable kind counts towards no level of the indicator, and the scheduler offers it, when not due, after every other card whose efficiency is estimated.

use crate::history::HistoryInstance;

/// A share as a fraction of whole numbers, so that a count is compared with it exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuessableFraction {
    pub cards: u64,
    pub of: u64,
}

/// **[guess]** An answer is common in its deck when at least this share of the deck's cards have it. On the owner's collection the deck that is guessed has four answers, the commonest on 63% of its 324 cards and the next on 19%: any cut between the two flags the same cards there.
pub const GUESSABLE_ANSWER_SHARE_MIN: GuessableFraction = GuessableFraction { cards: 1, of: 3 };

/// **[guess]** A deck with fewer cards with an answer than this has no common answer: in a handful of cards one answer on a third of them is chance, not something to guess from.
pub const GUESSABLE_DECK_CARDS_MIN: u64 = 10;

/// How a card's answer (`template::card_answer_key`) stands in its home deck, not counting the deck's subdecks, as the import in force has them: how many of the deck's cards have the same answer (the card included), how many cards the deck has, and how many of those have an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuessableShare {
    pub answer_cards: u64,
    pub deck_cards: u64,
    pub deck_answered: u64,
}

impl GuessableShare {
    /// Whether the answer is common in the deck: on at least `GUESSABLE_ANSWER_SHARE_MIN` of all its cards, in a deck with at least `GUESSABLE_DECK_CARDS_MIN` cards with an answer.
    pub fn common(&self) -> bool {
        let share = GUESSABLE_ANSWER_SHARE_MIN;
        self.deck_answered >= GUESSABLE_DECK_CARDS_MIN
            && u128::from(self.answer_cards) * u128::from(share.of)
                >= u128::from(self.deck_cards) * u128::from(share.cards)
    }
}

/// **[measured]** on the owner's data (stage 0): a card passed at its first showing that has never failed on a later day in its open run. All 12 such cards in his pool of 90%-efficient work answered with the deck's usual answer: they look efficient because they are guessed, not known, and an early review of one teaches nothing.
pub fn guessable_kind(instance: &HistoryInstance) -> bool {
    !instance.first_exposure() && !instance.failure_later_day()
}
