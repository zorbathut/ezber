//! The guessable kind: cards whose early reviews look efficient because they can be guessed, not because they are known. A card of the guessable kind counts towards no level of the indicator, and the scheduler offers it, when not due, after every other card whose efficiency is estimated.

use crate::history::HistoryInstance;

/// A share as a fraction of whole numbers, so that a count is compared with it exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuessableFraction {
    pub cards: u64,
    pub of: u64,
}

/// **[guess]** An answer is common in its deck when at least this share of the deck's cards with an answer have it: cards with none (cloze cards, pictures) can be no guess, and do not dilute the share of those that can. On the owner's collection the deck that is guessed has four answers, the commonest on 63% of its 324 cards and the next on 19%: any cut between the two flags the same cards there.
pub const GUESSABLE_ANSWER_SHARE_MIN: GuessableFraction = GuessableFraction { cards: 1, of: 3 };

/// **[guess]** A deck with fewer cards with an answer than this has no common answer: in a handful of cards one answer on a third of them is chance, not something to guess from.
pub const GUESSABLE_DECK_CARDS_MIN: u64 = 10;

/// How a card's answer (`template::card_answer_key`) stands in its home deck, not counting the deck's subdecks, as the import in force has them: how many of the deck's cards have the same answer (the card included), and how many of its cards have an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuessableShare {
    pub answer_cards: u64,
    pub deck_answered: u64,
}

impl GuessableShare {
    /// Whether the answer is common in the deck: on at least `GUESSABLE_ANSWER_SHARE_MIN` of its cards with an answer, in a deck with at least `GUESSABLE_DECK_CARDS_MIN` of them.
    pub fn common(&self) -> bool {
        let share = GUESSABLE_ANSWER_SHARE_MIN;
        self.deck_answered >= GUESSABLE_DECK_CARDS_MIN
            && u128::from(self.answer_cards) * u128::from(share.of)
                >= u128::from(self.deck_answered) * u128::from(share.cards)
    }
}

/// Which cards are of the guessable kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuessableRule {
    /// **[measured]** on the owner's data (stage 0): a card passed at its first showing that has never failed on a later day in its open run. All 12 such cards in his pool of 90%-efficient work answered with the deck's usual answer: they look efficient because they are guessed, not known, and an early review of one teaches nothing. The rule until 2026-11-14, under which records that name none were decided.
    FirstSight,
    /// As `FirstSight`, and its answer common in its deck (`GuessableShare::common`). **[measured]** on the owner's store (2026-11-14): of the 157 cards `FirstSight` flagged, 142 answered with the commonest answer of a four-answer deck; the other 15 (6 in a deck where every answer is its own, 9 with a minority answer) are almost certainly known, and this rule releases them.
    FirstSightCommonAnswer,
}

/// Whether a card whose open run is `instance` was passed at its first showing and has never failed on a later day: the half of the guessable kind its history decides.
pub fn guessable_first_sight(instance: &HistoryInstance) -> bool {
    !instance.first_exposure() && !instance.failure_later_day()
}

/// Whether a card is of the guessable kind under `rule`: `first_sight` its history's half (`guessable_first_sight`), `share` how its answer stands in its deck (None when it has no answer, which is never common). The one rule the scheduler's tiers, the indicator's bands and every count of the kind read.
pub fn guessable_kind(
    first_sight: bool,
    share: Option<&GuessableShare>,
    rule: GuessableRule,
) -> bool {
    match rule {
        GuessableRule::FirstSight => first_sight,
        GuessableRule::FirstSightCommonAnswer => {
            first_sight && share.is_some_and(GuessableShare::common)
        }
    }
}
