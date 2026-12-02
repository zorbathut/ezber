"""Run every condition over time-series folds and collect one out-of-fold prediction per target."""

import logging
import math
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from itertools import pairwise
from typing import Protocol

import numpy as np
import pandas as pd

from shuhari_research.baseline import constant_prediction, moving_average
from shuhari_research.elapsed import anki_day_difference, anki_day_index, exact_days, shown_days
from shuhari_research.history import Review, fsrs_era_start_ms, instances_from_log, review_is_cram
from shuhari_research.model_fsrs import FitResult
from shuhari_research.session import session_ids
from shuhari_research.split import TooLittleData, fold_boundaries, fold_of

log = logging.getLogger(__name__)

# How the gap before each review is expressed when it is handed to a model.
GAP_ANKI = "anki"  # Anki's count of day rollovers crossed
GAP_ROUNDED = "rounded"  # exact days, rounded to a whole number
GAP_EXACT = "exact"  # exact days between answers
GAP_SHOWN = "shown"  # exact days from the previous answer to when the card was shown
GAP_KINDS = (GAP_ANKI, GAP_ROUNDED, GAP_EXACT, GAP_SHOWN)

TRAIN_INTER = "inter"  # targets on a later Anki day than the previous review
TRAIN_ALL = "all"


@dataclass(frozen=True)
class Instance:
    """One learning run of one card."""

    card_id: int
    reviews: tuple[Review, ...]


@dataclass(frozen=True)
class Condition:
    name: str
    model: int  # 6 or 7
    gap_kind: str
    binary_grades: bool
    train_on: str
    fitted: bool  # False: predict with the library's default parameters


class FsrsRunner(Protocol):
    def fit(self, model: int, seed: int, items: dict) -> FitResult: ...
    def predict(self, parameters: list[float], items: dict) -> np.ndarray: ...


CONDITIONS = {
    condition.name: condition
    for condition in (
        Condition("C1", model=6, gap_kind=GAP_ANKI, binary_grades=False, train_on=TRAIN_INTER, fitted=True),
        Condition("C3", model=7, gap_kind=GAP_ANKI, binary_grades=False, train_on=TRAIN_INTER, fitted=True),
        Condition("C3r", model=7, gap_kind=GAP_ROUNDED, binary_grades=False, train_on=TRAIN_INTER, fitted=True),
        Condition("C4i", model=7, gap_kind=GAP_EXACT, binary_grades=False, train_on=TRAIN_INTER, fitted=True),
        Condition("C4", model=7, gap_kind=GAP_EXACT, binary_grades=False, train_on=TRAIN_ALL, fitted=True),
        Condition("C4s", model=7, gap_kind=GAP_SHOWN, binary_grades=False, train_on=TRAIN_ALL, fitted=True),
        Condition("C5", model=7, gap_kind=GAP_EXACT, binary_grades=True, train_on=TRAIN_ALL, fitted=True),
        Condition("C6", model=6, gap_kind=GAP_ANKI, binary_grades=True, train_on=TRAIN_INTER, fitted=True),
        Condition("C7", model=7, gap_kind=GAP_EXACT, binary_grades=False, train_on=TRAIN_ALL, fitted=False),
    )
}

BASELINE_CONSTANT_INTER = "B1-inter"
BASELINE_CONSTANT_ALL = "B1-all"
BASELINE_MOVING_ALL = "B2a"
BASELINE_MOVING_INTER = "B2i"
BASELINES = (BASELINE_CONSTANT_INTER, BASELINE_CONSTANT_ALL, BASELINE_MOVING_ALL, BASELINE_MOVING_INTER)

ERA_SM2 = "sm2"
ERA_FSRS = "fsrs"
# Stands in for the note or deck of a card that no longer exists in the collection.
UNKNOWN_ID = -1


def instances_from_logs(logs: Mapping[int, Sequence[Review]]) -> list[Instance]:
    """Every learning run of every card, ordered by card id and then by time."""
    return [Instance(card_id=card_id, reviews=tuple(reviews)) for card_id in sorted(logs) for reviews in instances_from_log(logs[card_id])]


def stream_times(logs: Mapping[int, Sequence[Review]]) -> np.ndarray:
    """Sorted answer times of everything the user actually reviewed, the stream sessions are cut from."""
    return np.array(sorted(review.time_ms for reviews in logs.values() for review in reviews if review.rating > 0 and not review_is_cram(review)), dtype=np.int64)


def instance_gaps(instance: Instance, next_day_at_s: int) -> dict[str, list[float]]:
    """The gap before each review of an instance, in every representation. The first review's gap is 0."""
    gaps: dict[str, list[float]] = {kind: [0.0] for kind in GAP_KINDS}
    for previous, current in pairwise(instance.reviews):
        exact = exact_days(previous.time_ms, current.time_ms)
        gaps[GAP_ANKI].append(float(anki_day_difference(previous.time_ms, current.time_ms, next_day_at_s)))
        gaps[GAP_EXACT].append(exact)
        # Half away from zero, as Rust's f32::round does inside FSRS-6.
        gaps[GAP_ROUNDED].append(float(math.floor(exact + 0.5)))
        gaps[GAP_SHOWN].append(shown_days(previous.time_ms, current.time_ms, current.taken_ms))
    return gaps


def sessions_of(times_ms: np.ndarray, stream_times_ms: np.ndarray, gap_ms: int) -> np.ndarray:
    """The session each time falls in, where sessions are cut from the full review stream at `gap_ms`. Every time must occur in the stream."""
    return session_ids(stream_times_ms, gap_ms)[np.searchsorted(stream_times_ms, times_ms)]


def targets_table(
    instances: Sequence[Instance],
    gaps: Sequence[Mapping[str, Sequence[float]]],
    next_day_at_s: int,
    stream_times_ms: np.ndarray,
    session_gap_ms: int,
    note_of_card: Mapping[int, int],
    deck_of_card: Mapping[int, int],
    fsrs_start_ms: int | None,
) -> pd.DataFrame:
    """One row per review that can be predicted: every review after the first in its instance, in time order.

    `inter` marks targets on a later Anki day than the card's previous review. `n_inter` and `lapses` are the review-count and lapse-count inputs of the benchmark's RMSE(bins), both defined on Anki day counts. `era` says which scheduler chose the review's timing.
    """
    rows = []
    for instance_index, instance in enumerate(instances):
        inter_so_far = 0
        lapses_so_far = 0
        for position, review in enumerate(instance.reviews):
            anki = int(gaps[instance_index][GAP_ANKI][position])
            inter_so_far += anki > 0
            if position > 0:
                rows.append(
                    {
                        "instance": instance_index,
                        "position": position,
                        "card_id": instance.card_id,
                        "note_id": note_of_card.get(instance.card_id, UNKNOWN_ID),
                        "deck_id": deck_of_card.get(instance.card_id, UNKNOWN_ID),
                        "time_ms": review.time_ms,
                        "rating": review.rating,
                        "y": int(review.rating > 1),
                        "kind": review.kind,
                        "anki_days": anki,
                        "inter": anki >= 1,
                        "exact_days": gaps[instance_index][GAP_EXACT][position],
                        "n_inter": inter_so_far + 1,
                        "lapses": lapses_so_far,
                        "anki_day": anki_day_index(review.time_ms, next_day_at_s),
                        "era": ERA_SM2 if fsrs_start_ms is None or review.time_ms < fsrs_start_ms else ERA_FSRS,
                    }
                )
            lapses_so_far += review.rating == 1 and anki > 0
    if not rows:
        raise TooLittleData("the history has no card with a learning step followed by another review")
    table = pd.DataFrame(rows).sort_values(["time_ms", "instance"], kind="stable").reset_index(drop=True)
    table.insert(0, "target_id", np.arange(len(table)))
    table["session"] = sessions_of(table["time_ms"].to_numpy(), stream_times_ms, session_gap_ms)
    return table


def items_build(instances: Sequence[Instance], gaps: Sequence[Mapping[str, Sequence[float]]], targets: pd.DataFrame, gap_kind: str, binary_grades: bool) -> dict:
    """The driver request for a set of targets, which must be in time order.

    Each instance is sent only up to its last requested review, so a request built from targets before a fold boundary contains nothing at or after it.
    """
    longest = targets.groupby("instance")["position"].max()
    card_index = {int(instance): index for index, instance in enumerate(longest.index)}
    cards = []
    for instance, last_position in longest.items():
        reviews = instances[instance].reviews[: last_position + 1]
        ratings = [(3 if review.rating in (2, 4) else review.rating) if binary_grades else review.rating for review in reviews]
        cards.append({"card_id": int(instance), "reviews": [[rating, gap] for rating, gap in zip(ratings, gaps[instance][gap_kind])]})
    prefixes = [[card_index[instance], position + 1, time_ms] for instance, position, time_ms in zip(targets["instance"].tolist(), targets["position"].tolist(), targets["time_ms"].tolist())]
    return {"cards": cards, "prefixes": prefixes}


def condition_run(condition: Condition, seed: int, instances: Sequence[Instance], gaps: Sequence[Mapping[str, Sequence[float]]], targets: pd.DataFrame, boundaries: list[int], runner: FsrsRunner) -> pd.DataFrame:
    """Out-of-fold predictions of one condition: for each fold, fit on targets before its boundary and predict the fold's targets from their true histories."""
    trainable = targets["inter"] if condition.train_on == TRAIN_INTER else pd.Series(True, index=targets.index)
    out = []
    for fold, boundary in enumerate(boundaries):
        if condition.fitted:
            train = targets[(targets["time_ms"] < boundary) & trainable]
            fit = runner.fit(condition.model, seed, items_build(instances, gaps, train, condition.gap_kind, condition.binary_grades))
        else:
            fit = FitResult(parameters=[], fallback="none")
        test = targets[targets["fold"] == fold]
        p = runner.predict(fit.parameters, items_build(instances, gaps, test, condition.gap_kind, condition.binary_grades))
        log.info("%s seed %d fold %d: fitted on %s, predicted %d, fallback %s", condition.name, seed, fold, len(train) if condition.fitted else "nothing", len(test), fit.fallback)
        out.append(pd.DataFrame({"condition": condition.name, "seed": seed, "target_id": test["target_id"].to_numpy(), "fold": fold, "p": p, "fallback": fit.fallback}))
    return pd.concat(out, ignore_index=True)


def baselines_run(targets: pd.DataFrame, boundaries: list[int]) -> pd.DataFrame:
    """Out-of-fold predictions of the memory-free baselines, for every tested target."""
    times = targets["time_ms"].to_numpy()
    y = targets["y"].to_numpy()
    inter = targets["inter"].to_numpy()
    folds = targets["fold"].to_numpy()
    tested = folds >= 0
    predictions = {
        BASELINE_CONSTANT_INTER: np.full(len(targets), np.nan),
        BASELINE_CONSTANT_ALL: np.full(len(targets), np.nan),
        BASELINE_MOVING_ALL: moving_average(y, updates=np.ones(len(y), dtype=bool)),
        BASELINE_MOVING_INTER: moving_average(y, updates=inter),
    }
    for fold, boundary in enumerate(boundaries):
        before = times < boundary
        predictions[BASELINE_CONSTANT_INTER][folds == fold] = constant_prediction(y[before & inter])
        predictions[BASELINE_CONSTANT_ALL][folds == fold] = constant_prediction(y[before])
    return pd.concat(
        [pd.DataFrame({"condition": name, "seed": 0, "target_id": targets["target_id"].to_numpy()[tested], "fold": folds[tested], "p": p[tested], "fallback": "none"}) for name, p in predictions.items()],
        ignore_index=True,
    )


@dataclass(frozen=True)
class Backtest:
    targets: pd.DataFrame
    predictions: pd.DataFrame
    boundaries: list[int]
    # Sorted answer times of every graded review, for cutting sessions at other gap thresholds.
    stream_times_ms: np.ndarray


def backtest_run(
    logs: Mapping[int, Sequence[Review]],
    note_of_card: Mapping[int, int],
    deck_of_card: Mapping[int, int],
    next_day_at_s: int,
    conditions: Sequence[Condition],
    seeds: Sequence[int],
    n_folds: int,
    session_gap_ms: int,
    runner: FsrsRunner,
) -> Backtest:
    """Run the conditions and baselines over one user's logs. Fitted conditions run once per seed; the unfitted one runs once."""
    instances = instances_from_logs(logs)
    stream = stream_times(logs)
    gaps = [instance_gaps(instance, next_day_at_s) for instance in instances]
    targets = targets_table(instances, gaps, next_day_at_s, stream, session_gap_ms, note_of_card, deck_of_card, fsrs_era_start_ms(logs))
    boundaries = fold_boundaries(targets["time_ms"].to_numpy(), stream, n_folds, session_gap_ms)
    targets["fold"] = fold_of(targets["time_ms"].to_numpy(), boundaries)
    frames = [baselines_run(targets, boundaries)]
    for condition in conditions:
        for seed in seeds if condition.fitted else [0]:
            frames.append(condition_run(condition, seed, instances, gaps, targets, boundaries, runner))
    return Backtest(targets=targets, predictions=pd.concat(frames, ignore_index=True), boundaries=boundaries, stream_times_ms=stream)
