//! Handing Anki decks over to Shuhari, which cards that makes Shuhari's to schedule, and the Anki reviews of those cards that came after.
//!
//! A deck is handed over by id alone: its subdecks are separate decks. A card belongs to its home deck (`AnkiCard::deck_home`, the original deck of a card sitting in a filtered deck) in the latest import; a card moved out of a handed-over deck in Anki is no longer Shuhari's, and is reported (`cards_left_find`), as is a handed-over deck that is no longer in the collection. There is no handing back.
//!
//! **Handing over again** refreshes the record of which of the deck's cards Anki has suspended: the deck stays Shuhari's from its first handover, and a card suspended then can be brought in by unsuspending it in Anki, importing, and handing the deck over again.
//!
//! **Eligibility.** A card of a handed-over deck is scheduled when it renders and was not suspended in Anki at the latest handover that lists it. Suspending it in Anki later changes nothing, so the owner can suspend the deck in Anki to stop Anki scheduling it. A card no handover lists (it joined the deck later) counts as suspended exactly when Anki had it suspended in the first import that showed it in the deck (`AnkiIndex::cards_deck_first_seen`).
//!
//! **Conflicts.** Anki revlog rows of a card of a handed-over deck dated after the card came under Shuhari: the later of the deck's first handover and the first import that showed the card in the deck. Earlier rows are ordinary history. A row the history rule uses as a review (`history::HistoryRowRole::Review`) was a real exposure: it stays in the card's history and is reported as kept. Every other row (Anki's own scheduling actions, which do not apply to a card Shuhari schedules, and cram reviews, which the rule leaves out anyway) is left out of the history and reported as dropped: a "Forget" in Anki must not end Shuhari's learning run.

use std::collections::{BTreeMap, HashMap};

use crate::anki_index::AnkiIndex;
use crate::anki_read::{ANKI_QUEUE_SUSPENDED, AnkiCard, AnkiDeck, AnkiDeckKind, AnkiRevlog};
use crate::event::{EventDeckHandover, EventHandoverCard, card_id_anki, card_id_anki_parse};
use crate::event_ledger::{EventLedger, LedgerEntry};
use crate::history::{HistoryAnkiRow, HistoryRowRole, history_row_role};
use crate::{Error, ErrorUser};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConflictKind {
    /// A review the history rule uses: kept in the history.
    Kept,
    /// Anything else: left out of the history.
    Dropped,
}

/// An Anki revlog row of a handed-over card dated after the card came under Shuhari.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub row: AnkiRevlog,
    pub deck_id: i64,
    /// When the card came under Shuhari.
    pub since_ms: i64,
    pub kind: ConflictKind,
}

/// What the history rule does with a row decides its kind, so the two always agree.
pub fn conflict_kind(row: &AnkiRevlog) -> ConflictKind {
    let row = HistoryAnkiRow {
        time_ms: row.id,
        kind: row.kind,
        ease: row.ease,
        factor: row.factor,
        ivl: row.ivl,
        taken_ms: row.time,
    };
    match history_row_role(&row) {
        HistoryRowRole::Review => ConflictKind::Kept,
        HistoryRowRole::Cram | HistoryRowRole::Reset | HistoryRowRole::Ungraded => {
            ConflictKind::Dropped
        }
    }
}

/// When a card was first seen with a deck as its home deck: the time of that import, and whether Anki had it suspended then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeckSeen {
    pub time_ms: i64,
    pub suspended: bool,
}

/// Every (card, deck) pairing the index has seen, keyed by card and deck id.
pub fn deck_seen_read(
    index: &AnkiIndex,
    ledger: &EventLedger,
) -> Result<HashMap<(i64, i64), DeckSeen>, Error> {
    let import_ms: HashMap<&str, i64> = ledger
        .imports
        .iter()
        .map(|import| (import.event_id.as_str(), import.time_ms))
        .collect();
    index
        .cards_deck_first_seen()?
        .into_iter()
        .map(|seen| {
            let time_ms = *import_ms
                .get(seen.import_event_id.as_str())
                .ok_or_else(|| {
                    Error::Internal(format!(
                        "the index has import {} that the log does not",
                        seen.import_event_id
                    ))
                })?;
            Ok((
                (seen.card_id, seen.deck_id),
                DeckSeen {
                    time_ms,
                    suspended: seen.suspended,
                },
            ))
        })
        .collect()
}

/// When a card came under Shuhari in a deck: the later of the deck's first handover and the first import showing the card there. None if the deck was never handed over.
fn since_ms(
    card_id: i64,
    deck_id: i64,
    ledger: &EventLedger,
    seen: &HashMap<(i64, i64), DeckSeen>,
) -> Option<i64> {
    let handover_ms = ledger.handover_first_ms(deck_id)?;
    let seen_ms = seen
        .get(&(card_id, deck_id))
        .map_or(handover_ms, |seen| seen.time_ms);
    Some(handover_ms.max(seen_ms))
}

/// The conflicts among `revlog` (in id order), given the cards of the same snapshot.
pub fn conflicts_find(
    revlog: &[AnkiRevlog],
    cards: &[AnkiCard],
    ledger: &EventLedger,
    seen: &HashMap<(i64, i64), DeckSeen>,
) -> Vec<Conflict> {
    let since: HashMap<i64, (i64, i64)> = cards
        .iter()
        .filter_map(|card| {
            let deck_id = card.deck_home();
            since_ms(card.id, deck_id, ledger, seen).map(|since| (card.id, (deck_id, since)))
        })
        .collect();
    revlog
        .iter()
        .filter_map(|row| {
            let &(deck_id, since_ms) = since.get(&row.cid)?;
            (row.id > since_ms).then(|| Conflict {
                row: row.clone(),
                deck_id,
                since_ms,
                kind: conflict_kind(row),
            })
        })
        .collect()
}

/// Where a card that left a handed-over deck went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardLeftTo {
    /// To this deck (by Anki id).
    Deck(i64),
    /// It is no longer in the collection.
    Deleted,
}

/// A card that was Shuhari's in a handed-over deck and is no longer in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardLeft {
    pub card_id: i64,
    pub deck_id: i64,
    pub to: CardLeftTo,
}

/// Cards that were Shuhari's in a handed-over deck (listed by one of its handovers, or first seen in it after its first handover) and are not in it now, by card id. A card that joined after the latest handover and left again between two imports is not seen.
pub fn cards_left_find(
    cards: &[AnkiCard],
    ledger: &EventLedger,
    seen: &HashMap<(i64, i64), DeckSeen>,
) -> Vec<CardLeft> {
    let home: HashMap<i64, i64> = cards
        .iter()
        .map(|card| (card.id, card.deck_home()))
        .collect();
    let mut owned: BTreeMap<(i64, i64), ()> = BTreeMap::new();
    for (deck_id, handovers) in &ledger.handovers {
        for handover in handovers {
            for card in &handover.payload.cards {
                if let Ok(card_id) = card_id_anki_parse(&card.card_id) {
                    owned.insert((card_id, *deck_id), ());
                }
            }
        }
    }
    for (&(card_id, deck_id), deck_seen) in seen {
        if ledger
            .handover_first_ms(deck_id)
            .is_some_and(|first_ms| deck_seen.time_ms >= first_ms)
        {
            owned.insert((card_id, deck_id), ());
        }
    }
    owned
        .into_keys()
        .filter_map(|(card_id, deck_id)| {
            let to = match home.get(&card_id) {
                Some(&now) if now == deck_id => return None,
                Some(&now) => CardLeftTo::Deck(now),
                None => CardLeftTo::Deleted,
            };
            Some(CardLeft {
                card_id,
                deck_id,
                to,
            })
        })
        .collect()
}

/// Handed-over decks that are not among `decks`, by id.
pub fn decks_missing_find(decks: &[AnkiDeck], ledger: &EventLedger) -> Vec<i64> {
    ledger
        .handovers
        .keys()
        .copied()
        .filter(|deck_id| decks.iter().all(|deck| deck.id != *deck_id))
        .collect()
}

/// Whether Shuhari schedules a card of the latest import, and if not why not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardEligibility {
    Eligible,
    /// Its home deck has not been handed over.
    NotHandedOver,
    /// Shuhari cannot render it; the reason as the index records it.
    Unsupported(String),
    /// Anki had it suspended at the latest handover that lists it.
    SuspendedAtHandover,
    /// No handover lists it, and Anki had it suspended when Shuhari first saw it in the deck.
    SuspendedWhenFirstSeen,
}

/// The eligibility of every card of the latest import, by id.
pub fn cards_eligibility(
    index: &AnkiIndex,
    ledger: &EventLedger,
) -> Result<BTreeMap<i64, CardEligibility>, Error> {
    let unsupported: HashMap<i64, String> = index.cards_unsupported()?.into_iter().collect();
    let seen = deck_seen_read(index, ledger)?;
    // The latest handover listing a card decides.
    let mut listed: HashMap<(i64, i64), bool> = HashMap::new();
    for (deck_id, handovers) in &ledger.handovers {
        for handover in handovers {
            for card in &handover.payload.cards {
                if let Ok(card_id) = card_id_anki_parse(&card.card_id) {
                    listed.insert((*deck_id, card_id), card.suspended);
                }
            }
        }
    }
    let mut eligibility = BTreeMap::new();
    for card in index.cards()? {
        let deck_id = card.deck_home();
        let state = if !ledger.handovers.contains_key(&deck_id) {
            CardEligibility::NotHandedOver
        } else if let Some(reason) = unsupported.get(&card.id) {
            CardEligibility::Unsupported(reason.clone())
        } else {
            match listed.get(&(deck_id, card.id)) {
                Some(true) => CardEligibility::SuspendedAtHandover,
                Some(false) => CardEligibility::Eligible,
                None => match seen.get(&(card.id, deck_id)) {
                    Some(seen) if seen.suspended => CardEligibility::SuspendedWhenFirstSeen,
                    Some(_) => CardEligibility::Eligible,
                    None => {
                        return Err(Error::Internal(format!(
                            "the index has card {} but not when it was first seen in deck {deck_id}",
                            card.id
                        )));
                    }
                },
            }
        };
        eligibility.insert(card.id, state);
    }
    Ok(eligibility)
}

/// One deck of the latest import, with its cards counted by home deck.
#[derive(Clone, Debug, PartialEq)]
pub struct DeckSummary {
    pub deck: AnkiDeck,
    pub cards: u64,
    /// Suspended in Anki now.
    pub suspended: u64,
    pub unsupported: u64,
    /// Cards Shuhari schedules; 0 unless handed over.
    pub eligible: u64,
    /// Every handover of the deck, the first making it Shuhari's.
    pub handovers: Vec<LedgerEntry<EventDeckHandover>>,
}

pub fn decks_summary(index: &AnkiIndex, ledger: &EventLedger) -> Result<Vec<DeckSummary>, Error> {
    let eligibility = cards_eligibility(index, ledger)?;
    let mut decks: BTreeMap<i64, DeckSummary> = index
        .decks()?
        .into_iter()
        .map(|deck| {
            (
                deck.id,
                DeckSummary {
                    handovers: ledger.handovers.get(&deck.id).cloned().unwrap_or_default(),
                    deck,
                    cards: 0,
                    suspended: 0,
                    unsupported: 0,
                    eligible: 0,
                },
            )
        })
        .collect();
    let unsupported: HashMap<i64, String> = index.cards_unsupported()?.into_iter().collect();
    for card in index.cards()? {
        let summary = decks
            .get_mut(&card.deck_home())
            .ok_or_else(|| ErrorUser::AnkiFormat {
                path: "the latest import".into(),
                detail: format!(
                    "card {} belongs to deck {}, which is not in the collection",
                    card.id,
                    card.deck_home()
                ),
            })?;
        summary.cards += 1;
        summary.suspended += u64::from(card.queue == ANKI_QUEUE_SUSPENDED);
        summary.unsupported += u64::from(unsupported.contains_key(&card.id));
        summary.eligible +=
            u64::from(eligibility.get(&card.id) == Some(&CardEligibility::Eligible));
    }
    Ok(decks.into_values().collect())
}

/// The handover event for a deck of the latest import: every card whose home deck it is, with whether Anki has it suspended. For a deck already handed over, the event refreshes that record.
pub(crate) fn deck_handover_event(
    index: &AnkiIndex,
    deck_id: i64,
) -> Result<EventDeckHandover, Error> {
    let import = index.import_latest()?.ok_or(ErrorUser::ImportNone)?;
    deck_handover_of(&index.decks()?, &index.cards()?, deck_id, import.event_id)
}

/// The handover event for a deck of the collection whose decks and cards these are, recorded by the import `import_event_id`.
pub(crate) fn deck_handover_of(
    decks: &[AnkiDeck],
    cards: &[AnkiCard],
    deck_id: i64,
    import_event_id: String,
) -> Result<EventDeckHandover, Error> {
    let deck = decks
        .iter()
        .find(|deck| deck.id == deck_id)
        .ok_or(ErrorUser::DeckUnknown { deck_id })?;
    if deck.kind == AnkiDeckKind::Filtered {
        return Err(ErrorUser::DeckFiltered {
            deck_id,
            name: deck.name_human(),
        }
        .into());
    }
    let cards = cards
        .iter()
        .filter(|card| card.deck_home() == deck_id)
        .map(|card| EventHandoverCard {
            card_id: card_id_anki(card.id),
            suspended: card.queue == ANKI_QUEUE_SUSPENDED,
            extra: Default::default(),
        })
        .collect();
    Ok(EventDeckHandover {
        deck_id,
        deck_name: deck.name_human(),
        import_event_id,
        cards,
        client: None,
        extra: Default::default(),
    })
}
