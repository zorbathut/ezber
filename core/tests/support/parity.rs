//! The parity export: the owner's revlog and what the research package made of it, written by a throwaway exporter outside the repository into the directory named by `SHUHARI_PARITY_DIR`. The data is private and never enters the repository.
//!
//! `parity.json` holds `last_review_ms`, `c4_parameters` (the frozen C4 fit), `cards` (every card with revlog rows or still in the collection: `card_id`, `live`, `rows` as `[id, type, ease, factor]`), `instances` (the research `instances_from_logs` order: `card_id`, `times_ms`, `ratings`) and `targets` (the research targets table in target-id order, as `[instance, position, time_ms, exact_days, p]`, `p` being the research driver's prediction with the frozen C4 parameters).

#![allow(dead_code)]

use std::path::PathBuf;

use serde::Deserialize;
use shuhari_core::history::{HistoryAnkiRow, HistoryCard, HistoryInstance};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParityExport {
    pub last_review_ms: i64,
    pub c4_parameters: Vec<f32>,
    pub cards: Vec<ParityCard>,
    pub instances: Vec<ParityInstance>,
    pub targets: Vec<(usize, usize, i64, f64, f64)>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParityCard {
    pub card_id: i64,
    pub live: bool,
    pub rows: Vec<[i64; 4]>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParityInstance {
    pub card_id: i64,
    pub times_ms: Vec<i64>,
    pub ratings: Vec<u32>,
}

pub struct ParityTarget {
    pub instance: usize,
    pub position: usize,
    pub time_ms: i64,
    pub exact_days: f64,
    pub p: f64,
}

impl ParityExport {
    pub fn targets(&self) -> Vec<ParityTarget> {
        self.targets
            .iter()
            .map(
                |&(instance, position, time_ms, exact_days, p)| ParityTarget {
                    instance,
                    position,
                    time_ms,
                    exact_days,
                    p,
                },
            )
            .collect()
    }
}

pub fn load() -> ParityExport {
    let dir = std::env::var_os("SHUHARI_PARITY_DIR")
        .expect("set SHUHARI_PARITY_DIR to the parity export directory");
    let path = PathBuf::from(dir).join("parity.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// A card's history as the core builds it from the exported revlog rows.
pub struct ParityCardHistory {
    pub card_id: i64,
    pub live: bool,
    pub history: HistoryCard,
}

/// Every card's history, in numeric card-id order (the order the research package numbers instances in).
pub fn card_histories(export: &ParityExport) -> Vec<ParityCardHistory> {
    let mut cards: Vec<&ParityCard> = export.cards.iter().collect();
    cards.sort_by_key(|card| card.card_id);
    cards
        .into_iter()
        .map(|card| {
            let rows: Vec<HistoryAnkiRow> = card
                .rows
                .iter()
                .map(|&[time_ms, kind, ease, factor]| HistoryAnkiRow {
                    time_ms,
                    kind,
                    ease,
                    factor,
                    // The export has no interval: a Learning row is taken as a learning step, never as a graduation.
                    ivl: 0,
                    taken_ms: 0,
                })
                .collect();
            ParityCardHistory {
                card_id: card.card_id,
                live: card.live,
                history: HistoryCard::from_reviews(&rows, &[], &[]).unwrap(),
            }
        })
        .collect()
}

/// Every instance of every card with the card it belongs to, numbered as the research package numbers them.
pub fn instances(cards: &[ParityCardHistory]) -> Vec<(i64, HistoryInstance)> {
    cards
        .iter()
        .flat_map(|card| {
            card.history
                .instances()
                .iter()
                .map(|instance| (card.card_id, instance.clone()))
        })
        .collect()
}
