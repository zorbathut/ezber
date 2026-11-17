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

/// **[guess]** How far below the latest time its device gave before an event's own time may lie and still be placed at that latest time (`events_fold_order`). Beyond it the device's clock is believed again: one that ran far ahead and was put right holds its device's later events back for no more than this.
pub const ORDER_CLOCK_BACK_MAX_MS: i64 = 7 * 86_400_000;

/// Where an event sorts in the fold.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct EventKey {
    /// The time its device's events give it (`time_after`).
    time_ms: i64,
    device_id: String,
    /// Its number in its writer's log (`EventRecord::origin_seq`, or `seq` for one written here).
    number: i64,
    event_id: String,
}

/// The last event, in its device's order, of one device's events.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EventDeviceTail {
    number: i64,
    event_id: String,
    time_ms: i64,
}

/// The time an event of its device's own time `time_ms` is placed at, after one placed at `before_ms`: the later of the two, so that a clock standing still or stepping back keeps its device's order, unless it lies more than `ORDER_CLOCK_BACK_MAX_MS` below, when it is believed.
fn time_after(before_ms: i64, time_ms: i64) -> i64 {
    if before_ms.saturating_sub(time_ms) > ORDER_CLOCK_BACK_MAX_MS {
        time_ms
    } else {
        before_ms.max(time_ms)
    }
}

/// The number an event has in its writer's log.
fn event_number(event: &EventRecord) -> i64 {
    event.origin_seq.unwrap_or(event.seq)
}

/// The log's events, each with its key, sorted by it, and the order an event appended next is placed by.
fn events_keyed(events: &[EventRecord]) -> (Vec<(EventKey, &EventRecord)>, EventOrder) {
    let mut by_device: BTreeMap<&str, Vec<&EventRecord>> = BTreeMap::new();
    for event in events {
        by_device.entry(&event.device_id).or_default().push(event);
    }
    let mut keyed = Vec::with_capacity(events.len());
    let mut tails = BTreeMap::new();
    for (device_id, mut device_events) in by_device {
        device_events
            .sort_by(|a, b| (event_number(a), &a.event_id).cmp(&(event_number(b), &b.event_id)));
        let mut before_ms = None;
        for event in device_events {
            let time_ms = before_ms.map_or(event.time_ms, |before_ms| {
                time_after(before_ms, event.time_ms)
            });
            before_ms = Some(time_ms);
            keyed.push((
                EventKey {
                    time_ms,
                    device_id: device_id.to_string(),
                    number: event_number(event),
                    event_id: event.event_id.clone(),
                },
                event,
            ));
            tails.insert(
                device_id.to_string(),
                EventDeviceTail {
                    number: event_number(event),
                    event_id: event.event_id.clone(),
                    time_ms,
                },
            );
        }
    }
    keyed.sort_by(|(a, _), (b, _)| a.cmp(b));
    let order = EventOrder {
        count: keyed.len() as i64,
        last: keyed.last().map(|(key, _)| key.clone()),
        tails,
    };
    (keyed, order)
}

/// The log's events in the order the fold takes them, the same on every store that holds them, however they arrived.
///
/// Each device's events are taken in its own order: by their number in its writer's log (`EventRecord::origin_seq`, or `seq` for one written here), then event id. Each is placed at the latest time its device's clock had given up to it (`time_after`), so that a clock standing still or stepping back a little never reorders a device's events, and one that was far ahead and was put right is believed again. Events are ordered by that time, then device id, number and event id. A log of one store's own events whose clock never stepped back further than `ORDER_CLOCK_BACK_MAX_MS` folds in `seq` order.
///
/// The order never compares numbers of different devices, which every store gives from 1, nor the times in a payload.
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
    /// Each device's last event in its own order.
    tails: BTreeMap<String, EventDeviceTail>,
}

impl EventOrder {
    /// The place of `event`, just appended to the log this order was read from (and to every event given here since); None when it does not sort after all of them, so a state folded from the log must be folded again: when another device stamped an event held later than this one's clock, or this one's clock was put back beyond `ORDER_CLOCK_BACK_MAX_MS`, or its device's own order puts it before an event held (a copy of a store writing on). Nothing changes then.
    pub fn append(&mut self, event: &EventRecord) -> Option<i64> {
        let number = event_number(event);
        let time_ms = match self.tails.get(&event.device_id) {
            Some(tail) if (number, &event.event_id) <= (tail.number, &tail.event_id) => {
                return None;
            }
            Some(tail) => time_after(tail.time_ms, event.time_ms),
            None => event.time_ms,
        };
        let key = EventKey {
            time_ms,
            device_id: event.device_id.clone(),
            number,
            event_id: event.event_id.clone(),
        };
        if self.last.as_ref().is_some_and(|last| key <= *last) {
            return None;
        }
        self.tails.insert(
            event.device_id.clone(),
            EventDeviceTail {
                number,
                event_id: event.event_id.clone(),
                time_ms,
            },
        );
        self.last = Some(key);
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

    /// The time of the first handover of a deck: from then on it is Ezber's.
    pub fn handover_first_ms(&self, deck_id: i64) -> Option<i64> {
        self.handovers
            .get(&deck_id)
            .and_then(|handovers| handovers.first())
            .map(|handover| handover.time_ms)
    }
}
