//! Browsing the cards of the import in force: a listing of every card with its question and answer as text, searched by words, and one card's detail (`session::Session::browse_search`, `Session::browse_card`). Nothing here writes anything.
//!
//! **The text index** (`CardBrowseIndex`) is built once per import in force, from the index's latest snapshot: per card its home deck's name, its question and answer as plain text (`anki_render::AnkiListingRenderer::texts`), and what a search reads, its question, answer, fields as plain text, tags and deck name folded (`browse_fold`) and joined by line breaks, so that a word can never match across two of them. Its entries are in one total order: by deck name, then question, each compared folded first and as written after, then by card id.
//!
//! **Search.** The query is folded and split on whitespace; a card matches when every word occurs in its text. An empty query matches every card. The first `limit` matches are listed, with the count of all of them.
//!
//! **A card's state** (`CardBrowseState`) is worked out from the log and the live state, once per import and log (`Session` keeps it until either changes); see `CardBrowseState` for the rules.

use std::collections::HashMap;

use unicode_normalization::UnicodeNormalization;

use crate::Error;
use crate::anki_index::AnkiIndex;
use crate::anki_read::{ANKI_QUEUE_SUSPENDED, AnkiCard, AnkiDeck, AnkiNote, AnkiNotetype};
use crate::anki_render::AnkiListingRenderer;
use crate::history::{Grade, HistoryRowRole};
use crate::template::html_text_line;

/// How many characters of a card's question or answer a listed row carries (`CardBrowseRow`); the rest is cut, with `…` where it was. A card's detail has its whole note.
pub const CARD_BROWSE_TEXT_CHARS: usize = 200;

/// Text as a search compares it: lowercased as a whole; a combining dot above (U+0307) straight after an `i` dropped, so that the `i̇` Turkish `İ` lowercases to is an `i`; NFC-normalised. Not language-aware otherwise: `I` is `i`, never `ı`, and accents are kept (`ş` is not `s`).
pub fn browse_fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    // The whole string at once (`str::to_lowercase`), so that a capital sigma ending a word becomes a final sigma.
    for c in text.to_lowercase().chars() {
        if c == '\u{307}' && folded.ends_with('i') {
            continue;
        }
        folded.push(c);
    }
    folded.nfc().collect()
}

/// One card of the import in force, as the listing and the search have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardBrowseEntry {
    pub card_id: i64,
    /// Its home deck (`AnkiCard::deck_home`), by its full name; empty when the collection lacks it.
    pub deck_id: i64,
    pub deck: String,
    pub question: String,
    pub answer: String,
    /// Why Shuhari cannot show it, if it cannot.
    pub unsupported: Option<String>,
    /// Anki has it suspended in the import in force.
    pub anki_suspended: bool,
    /// What a search reads (see the module comment).
    pub haystack: String,
}

/// Every card of the import in force, in the listing's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardBrowseIndex {
    pub import_event_id: String,
    pub entries: Vec<CardBrowseEntry>,
}

/// What building the text index takes, read from the index under the store, to build on any thread (`CardBrowseJob::run`): the import's cards, notes, note types, decks and the cards it cannot render.
#[derive(Clone, Debug, PartialEq)]
pub struct CardBrowseJob {
    pub import_event_id: String,
    cards: Vec<AnkiCard>,
    notes: Vec<AnkiNote>,
    notetypes: Vec<AnkiNotetype>,
    decks: Vec<AnkiDeck>,
    unsupported: Vec<(i64, String)>,
}

impl CardBrowseJob {
    /// What the text index of `index`'s latest import, `import_event_id`, is built from.
    pub fn read(index: &AnkiIndex, import_event_id: String) -> Result<CardBrowseJob, Error> {
        Ok(CardBrowseJob {
            import_event_id,
            cards: index.cards()?,
            notes: index.notes()?,
            notetypes: index.notetypes()?,
            decks: index.decks()?,
            unsupported: index.cards_unsupported()?,
        })
    }

    /// Renders every card and builds the text index: most of the work, which needs neither the store nor the session.
    pub fn run(self) -> Result<CardBrowseIndex, Error> {
        let notes: HashMap<i64, AnkiNote> =
            self.notes.into_iter().map(|note| (note.id, note)).collect();
        let notetypes: HashMap<i64, AnkiNotetype> = self
            .notetypes
            .into_iter()
            .map(|notetype| (notetype.id, notetype))
            .collect();
        let decks: HashMap<i64, String> = self
            .decks
            .into_iter()
            .map(|deck| (deck.id, deck.name_human()))
            .collect();
        let mut unsupported: HashMap<i64, String> = self.unsupported.into_iter().collect();
        let mut renderer = AnkiListingRenderer::new();
        let mut keyed = Vec::new();
        for card in self.cards {
            let note = notes.get(&card.nid);
            let notetype = note.and_then(|note| notetypes.get(&note.mid));
            let (question, answer) = renderer.texts(&card, note, notetype);
            let deck_id = card.deck_home();
            // A card whose home deck the collection lacks is listed, under no deck, as one Shuhari cannot show.
            let (deck, deck_missing) = match decks.get(&deck_id) {
                Some(deck) => (deck.clone(), None),
                None => (
                    String::new(),
                    Some(format!("its deck {deck_id} is not in the collection")),
                ),
            };
            let mut parts = vec![question.clone(), answer.clone()];
            if let Some(note) = note {
                parts.extend(note.fields.iter().map(|field| html_text_line(field)));
                parts.push(note.tags.split_whitespace().collect::<Vec<_>>().join(" "));
            }
            parts.push(deck.clone());
            let haystack = browse_fold(&parts.join("\n"));
            let key = (browse_fold(&deck), browse_fold(&question));
            keyed.push((
                key,
                CardBrowseEntry {
                    card_id: card.id,
                    deck_id,
                    deck,
                    question,
                    answer,
                    unsupported: unsupported.remove(&card.id).or(deck_missing),
                    anki_suspended: card.queue == ANKI_QUEUE_SUSPENDED,
                    haystack,
                },
            ));
        }
        keyed.sort_by(|(key_a, a), (key_b, b)| {
            key_a
                .cmp(key_b)
                .then_with(|| a.deck.cmp(&b.deck))
                .then_with(|| a.question.cmp(&b.question))
                .then_with(|| a.card_id.cmp(&b.card_id))
        });
        Ok(CardBrowseIndex {
            import_event_id: self.import_event_id,
            entries: keyed.into_iter().map(|(_, entry)| entry).collect(),
        })
    }
}

impl CardBrowseIndex {
    /// The text index of `index`'s latest import, `import_event_id`, built on this thread.
    pub fn build(index: &AnkiIndex, import_event_id: String) -> Result<CardBrowseIndex, Error> {
        CardBrowseJob::read(index, import_event_id)?.run()
    }

    /// The first `limit` cards matching `query`, in the listing's order, and how many match.
    pub fn search(&self, query: &str, limit: usize) -> (Vec<&CardBrowseEntry>, usize) {
        let query = browse_fold(query);
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut found = Vec::new();
        let mut total = 0;
        for entry in &self.entries {
            if words.iter().all(|word| entry.haystack.contains(word)) {
                total += 1;
                if found.len() < limit {
                    found.push(entry);
                }
            }
        }
        (found, total)
    }
}

/// `text` cut to `CARD_BROWSE_TEXT_CHARS` characters, with `…` where it was cut.
pub fn browse_text_short(text: &str) -> String {
    match text.char_indices().nth(CARD_BROWSE_TEXT_CHARS) {
        None => text.to_string(),
        Some((at, _)) => format!("{}…", &text[..at]),
    }
}

/// Where a card stands, for the listing. The first rule that applies decides:
/// 1. `Unsupported`: Shuhari cannot render it.
/// 2. `Suspended`: in a handed-over deck, as Shuhari has it (suspended in Anki at the latest handover that lists it, or when first seen in the deck: `deck_handover::CardEligibility`), which is what decides whether Shuhari shows it; in a deck not handed over, as Anki has it now.
/// 3. `Anki`: its deck has not been handed over, so Anki schedules it and Shuhari never shows it.
/// 4. Of the cards Shuhari schedules: without an open learning run, `New` when it has never been reviewed and `Reset` when it has (Anki's "Forget" started it over); `Learning` in its first day and `Relearning` with a lapse return pending, both on the scheduler's own timers; otherwise `Scheduled`, due when its predicted recall falls below the threshold (the crossing the live state keeps for every card, so no model is run for a listing). `Unscheduled` when there is no model in use, or its history cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardBrowseState {
    Unsupported,
    Suspended,
    Anki,
    New,
    Reset,
    Learning,
    Relearning,
    /// None when recall stays above the threshold for the model's whole horizon. A moment at or before now means due now.
    Scheduled {
        due_at_ms: Option<i64>,
    },
    Unscheduled,
}

/// A card's state and how many times it has been reviewed: its Anki rows that are reviews (`history::history_row_role`) and its Shuhari reviews used, stuck presses included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardBrowseStatus {
    pub state: CardBrowseState,
    pub reviews: u64,
}

/// One listed card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardBrowseRow {
    pub card_id: i64,
    pub deck: String,
    /// Cut to `CARD_BROWSE_TEXT_CHARS` (`browse_text_short`).
    pub question: String,
    pub answer: String,
    pub status: CardBrowseStatus,
}

/// What a search found: the cards listed, and how many matched, those beyond the limit included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardBrowseFound {
    pub rows: Vec<CardBrowseRow>,
    pub total: usize,
}

/// A note field, its markup removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardBrowseField {
    /// None when the note type is not in the collection.
    pub name: Option<String>,
    pub text: String,
}

/// A card's two sides as the review screen shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardBrowseRendered {
    /// Complete documents for a sandboxed frame (`template::CardRendered::frame_document`).
    pub question_document: String,
    pub answer_document: String,
    /// Media names of the sounds, in order; the answer's leave out the question's.
    pub question_sounds: Vec<String>,
    pub answer_sounds: Vec<String>,
}

/// Where a review in a card's history came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardBrowseSource {
    /// An Anki revlog row: its `type` column, and what the history makes of it.
    Anki { kind: i64, role: HistoryRowRole },
    /// A Shuhari review: a stuck press, marked as a guess, corrected since (its grade and mark are then those in force).
    Shuhari {
        stuck: bool,
        guessed: bool,
        corrected: bool,
    },
}

/// One review of a card's history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardBrowseReview {
    pub time_ms: i64,
    /// None for an Anki row that is not a graded review, and for a stuck press no correction graded.
    pub grade: Option<Grade>,
    pub source: CardBrowseSource,
}

/// What the model says of a card now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardBrowsePrediction {
    pub recall_now: f32,
    /// When recall falls below the threshold; None if not within the horizon.
    pub due_at_ms: Option<i64>,
}

/// One card of the import in force, in full.
#[derive(Clone, Debug, PartialEq)]
pub struct CardBrowseDetail {
    pub card_id: i64,
    pub deck: String,
    /// None when the note type is not in the collection.
    pub notetype: Option<String>,
    pub tags: Vec<String>,
    pub fields: Vec<CardBrowseField>,
    /// The rendered sides, or why Shuhari cannot show the card.
    pub rendered: Result<CardBrowseRendered, String>,
    pub status: CardBrowseStatus,
    /// The history the model is given, by time: the Anki rows of the import in force and the Shuhari reviews used.
    pub history: Vec<CardBrowseReview>,
    /// Anki rows after the card's handover that are not reviews (`deck_handover::ConflictKind::Dropped`), left out of the history.
    pub anki_rows_dropped: usize,
    /// Why the card's history cannot be used, if it cannot.
    pub problem: Option<String>,
    /// None with no model in use, or no open learning run.
    pub prediction: Option<CardBrowsePrediction>,
}
