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

/// Where an event sorts in the fold.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct EventKey {
    time_ms: i64,
    device_id: String,
    /// Its number in its writer's log (`EventRecord::origin_seq`, or `seq` for one written here).
    number: i64,
    event_id: String,
}

impl EventKey {
    fn of(event: &EventRecord) -> EventKey {
        EventKey {
            time_ms: event.time_ms,
            device_id: event.device_id.clone(),
            number: event.origin_seq.unwrap_or(event.seq),
            event_id: event.event_id.clone(),
        }
    }
}

/// The log's events, each with its key, sorted by it, and the order an event appended next is placed by.
fn events_keyed(events: &[EventRecord]) -> (Vec<(EventKey, &EventRecord)>, EventOrder) {
    let mut keyed: Vec<(EventKey, &EventRecord)> = events
        .iter()
        .map(|event| (EventKey::of(event), event))
        .collect();
    keyed.sort_by(|(a, _), (b, _)| a.cmp(b));
    let order = EventOrder {
        count: keyed.len() as i64,
        last: keyed.last().map(|(key, _)| key.clone()),
    };
    (keyed, order)
}

/// Whether an event this store would append now, stamped `time_ms`, sorts after `other` in the fold (`events_fold_order`): `number` is the `seq` it would take in the log of `device_id`, this store's.
pub(crate) fn event_appended_sorts_after(
    time_ms: i64,
    device_id: &str,
    number: i64,
    other: &EventRecord,
) -> bool {
    let other = EventKey::of(other);
    (time_ms, device_id, number) > (other.time_ms, other.device_id.as_str(), other.number)
}

/// The log's events in the order the fold takes them, the same on every store that holds them, however they arrived: by the envelope's `time_ms`, then device id, then the event's number in its writer's log (`EventRecord::origin_seq`, or `seq` for one written here), then event id.
///
/// A clock that is wrong puts its device's events where it said they happened, for as long as it is wrong; a clock that stood still keeps its device's events in the order they were written, as the number breaks the tie. A store's own log whose clock never stepped back folds in `seq` order. The number of one device is never compared with another's, which every store gives from 1, and no time in a payload orders anything.
pub fn events_fold_order(events: &[EventRecord]) -> Vec<&EventRecord> {
    events_keyed(events)
        .0
        .into_iter()
        .map(|(_, event)| event)
        .collect()
}

/// Where the next event appended to a log will sort, kept beside a state folded from that log so that the state can take the event in place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventOrder {
    /// How many events the log holds: the place the next one takes.
    count: i64,
    /// The key of the last in fold order.
    last: Option<EventKey>,
}

impl EventOrder {
    /// The place of `event`, just appended to the log this order was read from (and to every event given here since); None when it does not sort after all of them (an event held is stamped later than this one's clock), so a state folded from the log must be folded again. Nothing changes then.
    pub fn append(&mut self, event: &EventRecord) -> Option<i64> {
        let key = EventKey::of(event);
        if self.last.as_ref().is_some_and(|last| key <= *last) {
            return None;
        }
        self.last = Some(key);
        let place = self.count;
        self.count += 1;
        Some(place)
    }
}

/// An event, by id, its writer and its stamp: one in force in place of another just written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventLater {
    pub event_id: String,
    pub device_id: String,
    pub time_ms: i64,
}

impl EventLater {
    pub(crate) fn of<P>(entry: &LedgerEntry<P>) -> EventLater {
        EventLater {
            event_id: entry.event_id.clone(),
            device_id: entry.device_id.clone(),
            time_ms: entry.time_ms,
        }
    }
}

/// A part of what is in force that an event just written did not become, because another event is (one held, stamped later by its writer's clock than this store's clock said), as the resolver of that part decides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventNotInForce {
    /// What it is not in force for, in words: "the scheduler's settings", "the model in use", ….
    pub part: String,
    pub in_force: EventLater,
}

impl std::fmt::Display for EventNotInForce {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "written, not in force for {}: event {} of device {}, stamped {} (ms since the epoch), sorts later and is in force instead",
            self.part, self.in_force.event_id, self.in_force.device_id, self.in_force.time_ms
        )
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
    /// Every handover of each deck, in fold order. The first makes the deck Shuhari's; each later one refreshes which of its cards Anki has suspended.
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
        let (keyed, order) = events_keyed(events);
        for (place, (_, event)) in (0_i64..).zip(keyed) {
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
                // A merge marker says what this store held when; nothing is folded from it, though it has its place like every event.
                Ok(EventBody::SyncMerged(_)) => {}
                Ok(EventBody::Unknown { .. }) => ledger.unknown += 1,
            }
        }
        ledger.order = order;
        ledger
    }

    pub fn import_latest(&self) -> Option<&LedgerEntry<EventImport>> {
        self.imports.last()
    }

    /// The time of the first handover of a deck: from then on it is Shuhari's.
    pub fn handover_first_ms(&self, deck_id: i64) -> Option<i64> {
        self.handovers
            .get(&deck_id)
            .and_then(|handovers| handovers.first())
            .map(|handover| handover.time_ms)
    }
}
