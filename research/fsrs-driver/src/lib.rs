//! Fit and query the reference FSRS implementation from JSON requests.

use fsrs::{
    CardPrefix, CardPrefixes, CardReviews, ComputeParametersInput, ComputeParametersVersion,
    DEFAULT_PARAMETERS, FSRS, FSRS6_DEFAULT_PARAMETERS, FSRSReview, TrainingConfig,
    compute_parameters_from_card_prefixes,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestCard {
    /// Any identifier unique within the request. The backtest sends one entry per learning run of a card, so this is not necessarily an Anki card id.
    pub card_id: i64,
    /// `[rating, delta_t_days]` for each review, oldest first.
    pub reviews: Vec<(u32, f32)>,
}

/// The items to fit or predict: each prefix `[card_index, len, time_ms]` is the review at position `len - 1` of a card, given the reviews before it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Items {
    pub cards: Vec<RequestCard>,
    pub prefixes: Vec<(u32, u32, i64)>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PredictRequest {
    /// Empty means the library's default FSRS-7 parameters.
    pub parameters: Vec<f32>,
    pub cards: Vec<RequestCard>,
    pub prefixes: Vec<(u32, u32, i64)>,
}

/// Whether the library actually trained. It returns untrained parameters instead of an error when it judges the data too small, so the caller has to be told.
#[derive(Debug, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "kebab-case")]
pub enum Fallback {
    None,
    /// The library's built-in default parameters, unchanged.
    Default,
    /// FSRS-6 only: initial stabilities estimated from first reviews, every other parameter left at its default.
    InitialOnly,
}

#[derive(Debug, Serialize)]
pub struct FitResponse {
    pub parameters: Vec<f32>,
    pub fallback: Fallback,
}

#[derive(Debug, Serialize)]
pub struct PredictResponse {
    pub p: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Fsrs6,
    Fsrs7,
}

/// Check the request against the constraints the library documents but does not enforce, then convert it.
fn card_prefixes_from_items(items: &Items) -> Result<CardPrefixes, String> {
    let mut cards = Vec::with_capacity(items.cards.len());
    for card in &items.cards {
        let Some(&(_, first_gap)) = card.reviews.first() else {
            return Err(format!("card {} has no reviews", card.card_id));
        };
        if first_gap != 0.0 {
            return Err(format!(
                "card {}: the first review must have a gap of 0, got {first_gap}",
                card.card_id
            ));
        }
        for &(rating, delta_t) in &card.reviews {
            if !(1..=4).contains(&rating) {
                return Err(format!(
                    "card {}: rating {rating} is not in 1..=4",
                    card.card_id
                ));
            }
            if !delta_t.is_finite() || delta_t < 0.0 {
                return Err(format!(
                    "card {}: gap {delta_t} is not a non-negative number",
                    card.card_id
                ));
            }
        }
        cards.push(CardReviews {
            card_id: card.card_id,
            reviews: card
                .reviews
                .iter()
                .map(|&(rating, delta_t)| FSRSReview { rating, delta_t })
                .collect(),
        });
    }
    let mut prefixes = Vec::with_capacity(items.prefixes.len());
    let mut previous_time = i64::MIN;
    for &(card_index, len, time_ms) in &items.prefixes {
        let Some(card) = items.cards.get(card_index as usize) else {
            return Err(format!(
                "prefix refers to card index {card_index}, but there are {} cards",
                items.cards.len()
            ));
        };
        // A one-review prefix has no history: the library would predict it from an empty state instead of rejecting it.
        if len < 2 {
            return Err(format!(
                "card {}: a prefix needs at least 2 reviews, got {len}",
                card.card_id
            ));
        }
        if len as usize > card.reviews.len() {
            return Err(format!(
                "card {}: prefix length {len} exceeds its {} reviews",
                card.card_id,
                card.reviews.len()
            ));
        }
        // Position in the list sets each item's recency weight in training, so the order must be chronological.
        if time_ms < previous_time {
            return Err(format!(
                "prefixes are not sorted by time: {time_ms} follows {previous_time}"
            ));
        }
        previous_time = time_ms;
        prefixes.push(CardPrefix { card_index, len });
    }
    Ok(CardPrefixes { cards, prefixes })
}

fn training_input(model: Model, training_config: TrainingConfig) -> ComputeParametersInput {
    ComputeParametersInput {
        model_version: match model {
            Model::Fsrs6 => ComputeParametersVersion::Fsrs6,
            Model::Fsrs7 => ComputeParametersVersion::Fsrs7,
        },
        enable_short_term: true,
        enable_sched_penalties: false,
        // Must be `Some`: with `None` the library gives FSRS-6 the epochs and learning rate of FSRS-7. A zero epoch count or learning rate inside the config means "this model version's own default".
        training_config: Some(training_config),
        ..Default::default()
    }
}

fn fallback_of(model: Model, parameters: &[f32]) -> Fallback {
    match model {
        Model::Fsrs7 if parameters == DEFAULT_PARAMETERS.as_slice() => Fallback::Default,
        Model::Fsrs6 if parameters == FSRS6_DEFAULT_PARAMETERS.as_slice() => Fallback::Default,
        // Gradient training moves every parameter, so an untouched tail means only the initial stabilities were estimated.
        Model::Fsrs6 if parameters[4..] == FSRS6_DEFAULT_PARAMETERS[4..] => Fallback::InitialOnly,
        _ => Fallback::None,
    }
}

pub fn fit_with_config(
    model: Model,
    items: &Items,
    training_config: TrainingConfig,
) -> Result<FitResponse, String> {
    let card_prefixes = card_prefixes_from_items(items)?;
    if card_prefixes.prefixes.is_empty() {
        return Err("no items to fit".to_string());
    }
    let parameters = compute_parameters_from_card_prefixes(
        &card_prefixes,
        training_input(model, training_config),
    )
    .map_err(|error| format!("training failed: {error:?}"))?;
    let fallback = fallback_of(model, &parameters);
    Ok(FitResponse {
        parameters,
        fallback,
    })
}

pub fn fit(model: Model, seed: u64, items: &Items) -> Result<FitResponse, String> {
    fit_with_config(
        model,
        items,
        TrainingConfig {
            seed,
            ..Default::default()
        },
    )
}

pub fn predict(request: PredictRequest) -> Result<PredictResponse, String> {
    let card_prefixes = card_prefixes_from_items(&Items {
        cards: request.cards,
        prefixes: request.prefixes,
    })?;
    let fsrs =
        FSRS::new(&request.parameters).map_err(|error| format!("invalid parameters: {error:?}"))?;
    let p = fsrs
        .predict_retrievability_from_card_prefixes(
            &card_prefixes.cards,
            &card_prefixes.prefixes,
            |_| true,
        )
        .map_err(|error| format!("prediction failed: {error:?}"))?;
    Ok(PredictResponse { p })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic synthetic collection: `cards` cards of `reviews` reviews each, failing on a fixed pattern, with whole-day gaps.
    fn synthetic_items(cards: u32, reviews: u32) -> Items {
        let mut request_cards = Vec::new();
        let mut prefixes = Vec::new();
        for card in 0..cards {
            let mut history = Vec::new();
            let mut time_ms = i64::from(card) * 1000;
            for review in 0..reviews {
                let rating = if (card * 7 + review * 13) % 5 == 0 {
                    1
                } else {
                    3
                };
                let gap = if review == 0 {
                    0.0
                } else {
                    1.0 + ((card + review) % 6) as f32
                };
                time_ms += (gap * 86_400_000.0) as i64;
                history.push((rating, gap));
                if review > 0 {
                    prefixes.push((card, review + 1, time_ms));
                }
            }
            request_cards.push(RequestCard {
                card_id: i64::from(card),
                reviews: history,
            });
        }
        prefixes.sort_by_key(|prefix| prefix.2);
        Items {
            cards: request_cards,
            prefixes,
        }
    }

    /// Cards that all share one first rating and one first gap. The library's outlier filter discards (first rating, first gap) groups until at least 20 items are gone, so a group must hold 20 or more cards to survive it.
    fn uniform_first_gap_items(cards: u32, reviews: u32) -> Items {
        let mut request_cards = Vec::new();
        let mut prefixes = Vec::new();
        for card in 0..cards {
            let mut history = vec![(3, 0.0)];
            for review in 1..reviews {
                let rating = if (card + review) % 4 == 0 { 1 } else { 3 };
                history.push((rating, review as f32));
                prefixes.push((
                    card,
                    review + 1,
                    i64::from(review) * 1_000_000 + i64::from(card),
                ));
            }
            request_cards.push(RequestCard {
                card_id: i64::from(card),
                reviews: history,
            });
        }
        prefixes.sort_by_key(|prefix| prefix.2);
        Items {
            cards: request_cards,
            prefixes,
        }
    }

    fn one_card(reviews: Vec<(u32, f32)>, len: u32) -> Items {
        Items {
            cards: vec![RequestCard {
                card_id: 1,
                reviews,
            }],
            prefixes: vec![(0, len, 0)],
        }
    }

    #[test]
    fn fsrs6_trains_with_its_own_epochs_and_learning_rate() {
        let items = synthetic_items(60, 12);
        let ours = fit(Model::Fsrs6, 2023, &items).unwrap();
        let explicit = fit_with_config(
            Model::Fsrs6,
            &items,
            TrainingConfig {
                num_epochs: 5,
                learning_rate: 4e-2,
                seed: 2023,
                ..Default::default()
            },
        )
        .unwrap();
        let fsrs7_settings = fit_with_config(
            Model::Fsrs6,
            &items,
            TrainingConfig {
                num_epochs: 9,
                learning_rate: 0.0118,
                seed: 2023,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(ours.fallback, Fallback::None);
        assert_eq!(ours.parameters, explicit.parameters);
        assert_ne!(ours.parameters, fsrs7_settings.parameters);
    }

    #[test]
    fn fsrs7_trains_with_its_own_epochs_and_learning_rate() {
        let items = synthetic_items(60, 12);
        let ours = fit(Model::Fsrs7, 2023, &items).unwrap();
        let explicit = fit_with_config(
            Model::Fsrs7,
            &items,
            TrainingConfig {
                num_epochs: 9,
                learning_rate: 0.0118,
                seed: 2023,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(ours.fallback, Fallback::None);
        assert_eq!(ours.parameters.len(), 34);
        assert_eq!(ours.parameters, explicit.parameters);
    }

    #[test]
    fn too_few_items_is_reported_as_a_fallback() {
        assert_eq!(
            fit(Model::Fsrs7, 1, &synthetic_items(3, 5))
                .unwrap()
                .fallback,
            Fallback::Default
        );
        assert_eq!(
            fit(Model::Fsrs6, 1, &synthetic_items(1, 4))
                .unwrap()
                .fallback,
            Fallback::Default
        );
        assert_eq!(
            fit(Model::Fsrs6, 1, &uniform_first_gap_items(22, 3))
                .unwrap()
                .fallback,
            Fallback::InitialOnly
        );
    }

    fn request(parameters: &[f32], items: Items) -> PredictRequest {
        PredictRequest {
            parameters: parameters.to_vec(),
            cards: items.cards,
            prefixes: items.prefixes,
        }
    }

    #[test]
    fn unknown_request_fields_are_refused() {
        let json = r#"{"parameters": [], "cards": [], "prefixes": [], "seed": 3}"#;
        let error = serde_json::from_str::<PredictRequest>(json)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown field `seed`"));
    }

    #[test]
    fn fsrs7_is_nearly_certain_at_a_gap_of_zero() {
        // A whole-day representation turns a review a few hours after the last into a gap of 0, where FSRS-7 predicts recall with near certainty; a failure there costs about 11.5 in log loss.
        let p = predict(request(
            &DEFAULT_PARAMETERS,
            one_card(vec![(3, 0.0), (3, 0.0)], 2),
        ))
        .unwrap()
        .p[0];
        assert!(p > 0.9999 && p < 1.0);
    }

    #[test]
    fn fsrs6_rounds_gaps_to_whole_days_and_is_certain_at_zero() {
        let parameters = FSRS6_DEFAULT_PARAMETERS.to_vec();
        let p_at = |gap: f32| {
            predict(request(&parameters, one_card(vec![(3, 0.0), (3, gap)], 2)))
                .unwrap()
                .p[0]
        };
        assert_eq!(p_at(0.49), 1.0);
        assert!(p_at(0.51) < 1.0);
        assert_eq!(p_at(0.51), p_at(1.0));
        assert_eq!(p_at(1.49), p_at(1.0));
    }

    #[test]
    fn fsrs7_uses_fractional_gaps() {
        let parameters = DEFAULT_PARAMETERS.to_vec();
        let p_at = |gap: f32| {
            predict(request(&parameters, one_card(vec![(3, 0.0), (3, gap)], 2)))
                .unwrap()
                .p[0]
        };
        assert!(p_at(0.1) > p_at(0.49));
        assert!(p_at(0.49) > p_at(0.51));
        assert!(p_at(0.51) > p_at(1.0));
    }

    #[test]
    fn invalid_items_are_refused() {
        let parameters = DEFAULT_PARAMETERS.to_vec();
        let refuse = |items: Items| predict(request(&parameters, items)).unwrap_err();
        assert!(refuse(one_card(vec![(3, 0.0), (3, 1.0)], 1)).contains("at least 2 reviews"));
        assert!(refuse(one_card(vec![(3, 0.5), (3, 1.0)], 2)).contains("gap of 0"));
        assert!(refuse(one_card(vec![(3, 0.0), (5, 1.0)], 2)).contains("rating 5"));
        assert!(refuse(one_card(vec![(3, 0.0), (3, 1.0)], 3)).contains("exceeds"));
        let mut unsorted = synthetic_items(2, 3);
        unsorted.prefixes.reverse();
        assert!(refuse(unsorted).contains("not sorted"));
    }
}
