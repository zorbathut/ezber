//! The event log read as typed events, grouped by what later steps need: imports, deck handovers, settings, model fits (and refits that kept a model), and the review events. Reading never fails: an event this version cannot read is collected in `unreadable` (it stays in the log and in exports, untouched) and every consumer carries on without it, reporting it.

use std::collections::BTreeMap;

use crate::event::{
    EventBody, EventDeckHandover, EventImport, EventModelFit, EventModelFitKept, EventReview,
    EventReviewAbandoned, EventReviewCorrection, EventSettings,
};
use crate::store_event::EventRecord;

/// A typed event with the envelope fields later steps use.
#[derive(Clone, Debug, PartialEq)]
pub struct LedgerEntry<P> {
    pub seq: i64,
    pub event_id: String,
    /// The core clock when the event was appended.
    pub time_ms: i64,
    pub payload: P,
}

impl<P> LedgerEntry<P> {
    pub(crate) fn from_record(event: &EventRecord, payload: P) -> LedgerEntry<P> {
        LedgerEntry {
            seq: event.seq,
            event_id: event.event_id.clone(),
            time_ms: event.time_ms,
            payload,
        }
    }
}

/// An event of a known kind whose payload this version cannot read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerUnreadable {
    pub seq: i64,
    pub event_id: String,
    pub kind: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventLedger {
    pub imports: Vec<LedgerEntry<EventImport>>,
    /// Every handover of each deck, in log order. The first makes the deck Ezber's; each later one refreshes which of its cards Anki has suspended.
    pub handovers: BTreeMap<i64, Vec<LedgerEntry<EventDeckHandover>>>,
    /// Every settings event, in log order; the latest usable one is in force (`settings::Settings::current`).
    pub settings: Vec<LedgerEntry<EventSettings>>,
    /// Every model-fit event, in log order; the latest usable one is the model in use (`model_source::ModelInUse::latest`).
    pub model_fits: Vec<LedgerEntry<EventModelFit>>,
    /// Every refit that kept the model in use, in log order.
    pub model_fits_kept: Vec<LedgerEntry<EventModelFitKept>>,
    pub reviews: Vec<LedgerEntry<EventReview>>,
    pub corrections: Vec<LedgerEntry<EventReviewCorrection>>,
    pub abandoned: Vec<LedgerEntry<EventReviewAbandoned>>,
    /// Events of kinds this version does not know: kept in the log, not interpreted.
    pub unknown: u64,
    pub unreadable: Vec<LedgerUnreadable>,
}

impl EventLedger {
    pub fn read(events: &[EventRecord]) -> EventLedger {
        let mut ledger = EventLedger::default();
        for event in events {
            match EventBody::parse(&event.kind, &event.payload) {
                Err(reason) => ledger.unreadable.push(LedgerUnreadable {
                    seq: event.seq,
                    event_id: event.event_id.clone(),
                    kind: event.kind.clone(),
                    reason,
                }),
                Ok(EventBody::Import(payload)) => ledger
                    .imports
                    .push(LedgerEntry::from_record(event, payload)),
                Ok(EventBody::DeckHandover(payload)) => ledger
                    .handovers
                    .entry(payload.deck_id)
                    .or_default()
                    .push(LedgerEntry::from_record(event, payload)),
                Ok(EventBody::Settings(payload)) => ledger
                    .settings
                    .push(LedgerEntry::from_record(event, payload)),
                Ok(EventBody::ModelFit(payload)) => ledger
                    .model_fits
                    .push(LedgerEntry::from_record(event, payload)),
                Ok(EventBody::ModelFitKept(payload)) => ledger
                    .model_fits_kept
                    .push(LedgerEntry::from_record(event, payload)),
                Ok(EventBody::Review(payload)) => ledger
                    .reviews
                    .push(LedgerEntry::from_record(event, payload)),
                Ok(EventBody::ReviewCorrection(payload)) => ledger
                    .corrections
                    .push(LedgerEntry::from_record(event, payload)),
                Ok(EventBody::ReviewAbandoned(payload)) => ledger
                    .abandoned
                    .push(LedgerEntry::from_record(event, payload)),
                Ok(EventBody::Unknown { .. }) => ledger.unknown += 1,
            }
        }
        ledger
    }

    pub fn import_latest(&self) -> Option<&LedgerEntry<EventImport>> {
        self.imports.last()
    }

    /// The time of the first handover of a deck: from then on it is Ezber's.
    pub fn handover_first_ms(&self, deck_id: i64) -> Option<i64> {
        self.handovers
            .get(&deck_id)
            .and_then(|handovers| handovers.first())
            .map(|handover| handover.time_ms)
    }
}
