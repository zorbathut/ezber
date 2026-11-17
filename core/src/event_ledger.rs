//! The event log read as typed events, grouped by what later steps need: imports, deck handovers, settings, model fits (and refits that kept a model), and the review events, each list in fold order (`events_fold_order`). Reading never fails: an event this version cannot read is collected in `unreadable` (it stays in the log and in exports, untouched) and every consumer carries on without it, reporting it.

use std::collections::BTreeMap;

use crate::event::{
    EventBody, EventDeckHandover, EventImport, EventModelFit, EventModelFitKept, EventReview,
    EventReviewAbandoned, EventReviewCorrection, EventSettings,
};
use crate::store_event::EventRecord;

/// A typed event with the envelope fields later steps use.
#[derive(Clone, Debug, PartialEq)]
pub struct LedgerEntry<P> {
    /// Where the event arrived in this store's log: says what arrived here since, never what came first.
    pub seq: i64,
    /// Its place in the fold: its rank, from 0, among every event of the log (of any kind, readable or not) in fold order (`events_fold_order`). What came first is decided by this alone.
    pub place: i64,
    pub event_id: String,
    pub device_id: String,
    /// The core clock when the event was appended.
    pub time_ms: i64,
    pub payload: P,
}

impl<P> LedgerEntry<P> {
    pub(crate) fn from_record(event: &EventRecord, place: i64, payload: P) -> LedgerEntry<P> {
        LedgerEntry {
            seq: event.seq,
            place,
            event_id: event.event_id.clone(),
            device_id: event.device_id.clone(),
            time_ms: event.time_ms,
            payload,
        }
    }
}

/// The log's events in the order the fold takes them: as read, in `seq` order.
pub fn events_fold_order(events: &[EventRecord]) -> Vec<&EventRecord> {
    events.iter().collect()
}

/// Where the next event appended to a log will sort, kept beside a state folded from that log so that the state can take the event in place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventOrder {
    /// How many events the log holds: the place the next one takes.
    count: i64,
}

impl EventOrder {
    /// Where an event appended to the log `events` will sort.
    pub fn of(events: &[EventRecord]) -> EventOrder {
        EventOrder {
            count: events.len() as i64,
        }
    }

    /// The place of `event`, just appended to the log this order was read from (and to every event given here since); None when it does not sort after all of them, so a state folded from the log must be folded again.
    pub fn append(&mut self, _event: &EventRecord) -> Option<i64> {
        let place = self.count;
        self.count += 1;
        Some(place)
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
    /// Every handover of each deck, in fold order. The first makes the deck Ezber's; each later one refreshes which of its cards Anki has suspended.
    pub handovers: BTreeMap<i64, Vec<LedgerEntry<EventDeckHandover>>>,
    /// Every settings event, in fold order; the latest usable one is in force (`settings::Settings::current`).
    pub settings: Vec<LedgerEntry<EventSettings>>,
    /// Every model-fit event, in fold order; the latest usable one is the model in use (`model_source::ModelInUse::latest`).
    pub model_fits: Vec<LedgerEntry<EventModelFit>>,
    /// Every refit that kept the model in use, in fold order.
    pub model_fits_kept: Vec<LedgerEntry<EventModelFitKept>>,
    pub reviews: Vec<LedgerEntry<EventReview>>,
    pub corrections: Vec<LedgerEntry<EventReviewCorrection>>,
    pub abandoned: Vec<LedgerEntry<EventReviewAbandoned>>,
    /// Events of kinds this version does not know: kept in the log, not interpreted.
    pub unknown: u64,
    pub unreadable: Vec<LedgerUnreadable>,
    /// Where an event appended next will sort.
    pub order: EventOrder,
}

impl EventLedger {
    pub fn read(events: &[EventRecord]) -> EventLedger {
        let mut ledger = EventLedger::default();
        for (place, event) in (0_i64..).zip(events_fold_order(events)) {
            match EventBody::parse(&event.kind, &event.payload) {
                Err(reason) => ledger.unreadable.push(LedgerUnreadable {
                    seq: event.seq,
                    event_id: event.event_id.clone(),
                    kind: event.kind.clone(),
                    reason,
                }),
                Ok(EventBody::Import(payload)) => ledger
                    .imports
                    .push(LedgerEntry::from_record(event, place, payload)),
                Ok(EventBody::DeckHandover(payload)) => ledger
                    .handovers
                    .entry(payload.deck_id)
                    .or_default()
                    .push(LedgerEntry::from_record(event, place, payload)),
                Ok(EventBody::Settings(payload)) => ledger
                    .settings
                    .push(LedgerEntry::from_record(event, place, payload)),
                Ok(EventBody::ModelFit(payload)) => ledger
                    .model_fits
                    .push(LedgerEntry::from_record(event, place, payload)),
                Ok(EventBody::ModelFitKept(payload)) => ledger
                    .model_fits_kept
                    .push(LedgerEntry::from_record(event, place, payload)),
                Ok(EventBody::Review(payload)) => ledger
                    .reviews
                    .push(LedgerEntry::from_record(event, place, payload)),
                Ok(EventBody::ReviewCorrection(payload)) => ledger
                    .corrections
                    .push(LedgerEntry::from_record(event, place, payload)),
                Ok(EventBody::ReviewAbandoned(payload)) => ledger
                    .abandoned
                    .push(LedgerEntry::from_record(event, place, payload)),
                Ok(EventBody::Unknown { .. }) => ledger.unknown += 1,
            }
        }
        ledger.order = EventOrder::of(events);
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
