"""A forward check: fit the chosen model and its rival once on everything up to a cutoff, freeze the parameters with the rules they will be judged by, and later score them on reviews made after the cutoff."""

import copy
import hashlib
import json
import logging
import math
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from datetime import UTC, datetime
from itertools import pairwise

import numpy as np
import pandas as pd

from shuhari_research.analysis_compare import INTERVAL_QUANTILES, PRACTICAL_BAR, cluster_bootstrap_mean, condition_metrics, paired_difference
from shuhari_research.backtest import BASELINE_MOVING_INTER, BASELINES, CONDITIONS, TRAIN_INTER, FsrsRunner, Instance, baselines_run, instance_gaps, instances_from_logs, items_build, stream_times, targets_table
from shuhari_research.baseline import MOVING_AVERAGE_START, MOVING_AVERAGE_STEP
from shuhari_research.elapsed import DAY_S
from shuhari_research.history import Review, fsrs_era_start_ms
from shuhari_research.metrics import CLIP, log_loss
from shuhari_research.model_fsrs import FallbackError
from shuhari_research.report import SET_ALL, SET_INTER, target_sets

log = logging.getLogger(__name__)

# The format `frozen_fit` writes. Format 1 had one top-level `seed` for every condition and no post-hoc marker; it is still read (the pre-registered owner-2026-11-10.json is format 1 and is never rewritten).
FORMAT_VERSION = 2
FORMAT_VERSIONS_READ = (1, 2)
# The proposed model, then the fitted model it must beat.
FROZEN_CONDITIONS = ("C4", "C1")
# The condition fitted with several seeds, keeping the lowest training loss; the rival is fitted once. On the owner's history the proposed model's fit is seed-dependent, and the lowest training loss of 40 seeds did best out of sample (DESIGN.md section 15).
FROZEN_SELECTED = FROZEN_CONDITIONS[0]
PARAMETER_COUNTS = {6: 21, 7: 34}
KNOWN_SETS = tuple(target_sets(pd.DataFrame({"exact_days": pd.Series(dtype=float), "inter": pd.Series(dtype=bool)})))
CLUSTER_COLUMNS = ("card_id", "note_id", "deck_id")

VERDICT_PASS = "pass"
VERDICT_FAIL = "fail"
VERDICT_INCONCLUSIVE = "inconclusive"
VERDICT_INSUFFICIENT = "insufficient data"
VERDICT_INTERIM = "interim"
OUTCOME_BETTER = "better"
OUTCOME_WORSE = "worse"
OUTCOME_INDISTINGUISHABLE = "indistinguishable"

# A gap of exactly the tolerance is within it.
TOLERANCE_CLOSED = True
# The last band of predicted recall includes its top edge, so that a prediction of exactly 1 is counted.
LAST_BAND_CLOSED = True
# Fewer clusters than this give no bootstrap interval: resampling a single cluster only ever reproduces it.
MIN_CLUSTERS = 2

# Rules that live in code rather than in SCORING but change what a score means. They are written into the frozen file, and scoring refuses to run if the code's values have since changed.
RULE_CONSTANTS = {
    "interval_quantiles": list(INTERVAL_QUANTILES),
    "clip": CLIP,
    "moving_average_start": MOVING_AVERAGE_START,
    "moving_average_step": MOVING_AVERAGE_STEP,
    "tolerance_closed": TOLERANCE_CLOSED,
    "last_band_closed": LAST_BAND_CLOSED,
    "min_clusters_for_interval": MIN_CLUSTERS,
}

# How a frozen file will be judged. It is written into the file, and scoring reads it from there rather than from here, so that the file alone states the check it was frozen for.
SCORING = {
    "comparisons": [["C4", "C1", SET_INTER], ["C4", BASELINE_MOVING_INTER, SET_INTER]],
    "calibrated": "C4",
    "calibration_set": SET_ALL,
    "calibration_info_set": SET_INTER,
    "band_edges": [0.0, 0.5, 0.6, 0.7, 0.8, 0.85, 0.9, 0.95, 1.0],
    "band_min_n": 200,
    "tolerance": 0.03,
    "cluster_column": "card_id",
    "n_resamples": 2000,
    "bootstrap_seed": 20261110,
    "practical_bar": PRACTICAL_BAR,
    "verdict_min_inter": 3600,
    "rules": "Scored reviews are those answered after cutoff_ms, up to and including the verdict_min_inter-th of them on a later Anki day than the card's previous review (inter), in time order; later reviews are ignored, so every later snapshot gives the same result. Until a snapshot holds that many, the report is interim and every item's verdict is interim. Each scored review is predicted from its true history with the frozen parameters, on Anki days fixed by the frozen rollover; the moving average runs online over the whole history. Intervals are 95% bootstraps over cluster_column; fewer than 2 clusters give no interval. Item 1: each comparison's per-review log-loss difference (A minus B) on its set is better if its interval's upper end is below zero, worse if its lower end is above zero, and indistinguishable otherwise; the item passes if every comparison is better, fails if any is worse, and is inconclusive otherwise. practical_bar is reported alongside and is not part of the verdict. Item 2 judges the calibrated condition on calibration_set in bands of predicted recall [low, high), the last band closed at 1. A band with at least band_min_n reviews is well populated; it passes if |observed - predicted| <= tolerance and fails otherwise, has no verdict without an interval, and is marked inconclusive when its interval of observed - predicted reaches both inside and outside the tolerance. The item fails if any well-populated band fails, passes if all pass, is inconclusive if some have no verdict, and is insufficient data if no band is well populated. The same table on calibration_info_set is for information only. Sync every device before taking a snapshot: reviews a device has not yet synced appear later with their original times and change the history.",
}

SOURCE_KEYS = ("kind", "path", "sha256", "rollover_hour", "local_offset_minutes_west")
METADATA_KEYS = ("code_version", "driver_sha256", "fsrs_revision", "training", "uv_lock_sha256")
CONDITION_KEYS_V1 = ("model", "gap_kind", "binary_grades", "train_on", "training_targets", "parameters")
# How a condition was fitted, recorded per condition from format 2 on.
FIT_KEYS = ("seed", "seeds_tried", "training_loss")
CONDITION_KEYS = (*CONDITION_KEYS_V1, *FIT_KEYS)
HISTORY_KEYS = ("graded_reviews", "rows", "sha256")
FROZEN_KEYS_COMMON = ("format_version", "cutoff_ms", "cutoff_utc", "next_day_at_s", "history", "reviews_after_cutoff_in_source", "conditions", "scoring", "rule_constants", "source", "created_utc", *METADATA_KEYS)
FROZEN_KEYS_V1 = (*FROZEN_KEYS_COMMON, "seed")
FROZEN_KEYS = (*FROZEN_KEYS_COMMON, "added_after_analysis", "added_after_analysis_reason")


class ForwardError(Exception):
    """A frozen file and a collection that cannot be scored against each other: a mistake in what the tool was pointed at, not a bug."""


def utc_text(time: datetime) -> str:
    return time.astimezone(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")


def utc_text_ms(time_ms: int) -> str:
    return utc_text(datetime.fromtimestamp(time_ms / 1000, UTC))


def history_fingerprint(logs: Mapping[int, Sequence[Review]], cutoff_ms: int) -> dict:
    """Counts and SHA-256 of every revlog row answered at or before the cutoff, graded or not, each serialised as `id,cid,ease,type,factor==0` in id order.

    Only what never changes once a row is logged is covered. usn, ivl, lastIvl, time and the factor's value are deliberately left out: Anki rewrites usn on every sync, and Check Database can rewrite ivl, lastIvl and time, so including them would report a changed history where the reviews are the same. Whether the factor is zero is kept, because that is what marks a row as cram or a reset when histories are built.
    """
    rows = sorted((review.time_ms, card_id, review.rating, review.kind, int(review.factor == 0)) for card_id, reviews in logs.items() for review in reviews if review.time_ms <= cutoff_ms)
    digest = hashlib.sha256("".join(",".join(str(value) for value in row) + "\n" for row in rows).encode())
    return {"graded_reviews": sum(1 for row in rows if row[2] > 0), "rows": len(rows), "sha256": digest.hexdigest()}


def forward_targets(logs: Mapping[int, Sequence[Review]], note_of_card: Mapping[int, int], deck_of_card: Mapping[int, int], next_day_at_s: int, session_gap_ms: int) -> tuple[list[Instance], list[dict], pd.DataFrame]:
    """Instances, gaps and the targets table over the whole log, built as the backtest builds them."""
    instances = instances_from_logs(logs)
    gaps = [instance_gaps(instance, next_day_at_s) for instance in instances]
    targets = targets_table(instances, gaps, next_day_at_s, stream_times(logs), session_gap_ms, note_of_card, deck_of_card, fsrs_era_start_ms(logs))
    return instances, gaps, targets


def training_loss(runner: FsrsRunner, parameters: list[float], items: dict, y: np.ndarray) -> float:
    """The mean log loss of fitted parameters over the targets they were trained on, each predicted from its true history: the in-sample loss a fit is chosen by. The core's `model_loss` is the same mean, and a slow test holds the two together on the owner's snapshot."""
    return log_loss(y, predictions_checked("training", runner.predict(parameters, items), len(y)))


def frozen_fit(
    logs: Mapping[int, Sequence[Review]],
    note_of_card: Mapping[int, int],
    deck_of_card: Mapping[int, int],
    next_day_at_s: int,
    session_gap_ms: int,
    cutoff_ms: int,
    seed: int,
    fit_seeds: int,
    runner: FsrsRunner,
    source: Mapping,
    metadata: Mapping,
    created_utc: str,
    added_after_analysis: str | None,
) -> dict:
    """Fit each frozen condition on its own training set among the targets answered at or before the cutoff, and return the frozen file, validated as it will be read back.

    The proposed model (`FROZEN_SELECTED`) is fitted with seeds `seed` to `seed + fit_seeds - 1` and the fit with the lowest training loss kept, a tie going to the lowest seed and fits that fell back left out; the rival is fitted once, with `seed`. `added_after_analysis` is the reason, for a file made after its snapshot had been analysed, that it is not a pre-registered check; None for one that is."""
    if fit_seeds < 1:
        raise ForwardError(f"fit_seeds is {fit_seeds}; at least one seed is fitted")
    if added_after_analysis is not None and not added_after_analysis.strip():
        raise ForwardError("a file added after analysis states the reason")
    instances, gaps, targets = forward_targets(logs, note_of_card, deck_of_card, next_day_at_s, session_gap_ms)
    before = targets["time_ms"] <= cutoff_ms
    conditions = {}
    for name in FROZEN_CONDITIONS:
        condition = CONDITIONS[name]
        train = targets[before & targets["inter"]] if condition.train_on == TRAIN_INTER else targets[before]
        if train.empty:
            raise ForwardError(f"{name} has no training target answered at or before the cutoff {cutoff_ms}")
        items = items_build(instances, gaps, train, condition.gap_kind, condition.binary_grades)
        y = train["y"].to_numpy()
        seeds = list(range(seed, seed + fit_seeds)) if name == FROZEN_SELECTED else [seed]
        trained = []
        fallbacks = []
        for tried in seeds:
            fit = runner.fit(condition.model, tried, items)
            if fit.fallback != "none":
                log.info("%s seed %d: fell back to %s parameters on %d targets; left out", name, tried, fit.fallback, len(train))
                fallbacks.append(f"seed {tried}: {fit.fallback}")
                continue
            loss = training_loss(runner, fit.parameters, items, y)
            log.info("%s seed %d: fitted on %d targets up to %d, training loss %.6f", name, tried, len(train), cutoff_ms, loss)
            trained.append((loss, tried, fit.parameters))
        if not trained:
            raise FallbackError(f"{name} fell back to untrained parameters for every seed ({', '.join(fallbacks)}) when fitted on {len(train)} targets; nothing was frozen")
        loss, chosen, parameters = min(trained, key=lambda fitted: (fitted[0], fitted[1]))
        conditions[name] = {
            "model": condition.model,
            "gap_kind": condition.gap_kind,
            "binary_grades": condition.binary_grades,
            "train_on": condition.train_on,
            "training_targets": len(train),
            "parameters": parameters,
            "seed": chosen,
            "seeds_tried": seeds,
            "training_loss": loss,
        }
    frozen = {
        "format_version": FORMAT_VERSION,
        "cutoff_ms": cutoff_ms,
        "cutoff_utc": utc_text_ms(cutoff_ms),
        "next_day_at_s": next_day_at_s,
        "history": history_fingerprint(logs, cutoff_ms),
        "reviews_after_cutoff_in_source": sum(1 for reviews in logs.values() for review in reviews if review.time_ms > cutoff_ms),
        "conditions": conditions,
        "added_after_analysis": added_after_analysis is not None,
        "added_after_analysis_reason": added_after_analysis,
        "scoring": copy.deepcopy(SCORING),
        "rule_constants": copy.deepcopy(RULE_CONSTANTS),
        "source": dict(source),
        "created_utc": created_utc,
        **{key: metadata[key] for key in METADATA_KEYS},
    }
    frozen_validate(json.loads(json.dumps(frozen)))
    return frozen


def frozen_fits(frozen: Mapping) -> dict[str, dict]:
    """How each condition was fitted: its seed, the seeds tried and its training loss. Format 1 recorded only one seed for every condition, so the other two are None there."""
    if frozen["format_version"] == 1:
        return {name: {"seed": frozen["seed"], "seeds_tried": None, "training_loss": None} for name in frozen["conditions"]}
    return {name: {key: condition[key] for key in FIT_KEYS} for name, condition in frozen["conditions"].items()}


def frozen_seeds(frozen: Mapping) -> dict[str, int]:
    """The seed each condition's parameters were fitted with."""
    return {name: fit["seed"] for name, fit in frozen_fits(frozen).items()}


def frozen_added_after_analysis(frozen: Mapping) -> str | None:
    """Why the file is not a pre-registered check, if it was made after its snapshot had been analysed; format 1 had no such files."""
    if frozen["format_version"] == 1:
        return None
    return frozen["added_after_analysis_reason"]


def _check(ok: bool, message: str) -> None:
    if not ok:
        raise ForwardError(f"invalid frozen file: {message}")


def _is_int(value) -> bool:
    return type(value) is int


def _is_number(value) -> bool:
    return type(value) in (int, float) and math.isfinite(value)


def _check_keys(mapping, expected: Sequence[str], where: str) -> None:
    _check(isinstance(mapping, Mapping), f"{where} is not an object")
    _check(set(mapping) == set(expected), f"{where} has unknown keys {sorted(set(mapping) - set(expected))} and lacks {sorted(set(expected) - set(mapping))}")


def frozen_validate(frozen) -> None:
    """Refuse a frozen file unless it is exactly what `frozen_fit` writes and the code's rule constants are still the ones it was frozen with. The format version is checked before anything else is read."""
    version = frozen.get("format_version") if isinstance(frozen, Mapping) else None
    if version not in FORMAT_VERSIONS_READ or type(version) is not int:
        raise ForwardError(f"frozen file has format version {version!r}; this code reads only versions {list(FORMAT_VERSIONS_READ)}")
    _check_keys(frozen, FROZEN_KEYS_V1 if version == 1 else FROZEN_KEYS, "the file")
    for key in ("cutoff_ms", "next_day_at_s", "reviews_after_cutoff_in_source", *(("seed",) if version == 1 else ())):
        _check(_is_int(frozen[key]) and frozen[key] >= 0, f"{key} is not a non-negative integer")
    if version > 1:
        _check(type(frozen["added_after_analysis"]) is bool, "added_after_analysis is not true or false")
        reason = frozen["added_after_analysis_reason"]
        if frozen["added_after_analysis"]:
            _check(isinstance(reason, str) and reason.strip() != "", "a file added after analysis has no reason")
        else:
            _check(reason is None, "a file not added after analysis has a reason")
    for key in ("cutoff_utc", "created_utc", *METADATA_KEYS):
        _check(isinstance(frozen[key], str), f"{key} is not text")

    history = frozen["history"]
    _check_keys(history, HISTORY_KEYS, "history")
    _check(_is_int(history["graded_reviews"]) and _is_int(history["rows"]) and 0 <= history["graded_reviews"] <= history["rows"], "history counts are not counts")
    _check(isinstance(history["sha256"], str) and len(history["sha256"]) == 64 and set(history["sha256"]) <= set("0123456789abcdef"), "history sha256 is not a SHA-256")

    source = frozen["source"]
    _check_keys(source, SOURCE_KEYS, "source")
    _check(_is_int(source["rollover_hour"]) and _is_int(source["local_offset_minutes_west"]), "source rollover settings are not integers")
    _check((frozen["next_day_at_s"] - source["rollover_hour"] * 3600 - source["local_offset_minutes_west"] * 60) % DAY_S == 0, "next_day_at_s is not at the source's day rollover")

    conditions = frozen["conditions"]
    _check_keys(conditions, FROZEN_CONDITIONS, "conditions")
    for name, condition in conditions.items():
        _check_keys(condition, CONDITION_KEYS_V1 if version == 1 else CONDITION_KEYS, f"condition {name}")
        if version > 1:
            _check(_is_int(condition["seed"]) and condition["seed"] >= 0, f"condition {name} seed is not a non-negative integer")
            seeds = condition["seeds_tried"]
            _check(isinstance(seeds, list) and all(_is_int(tried) and tried >= 0 for tried in seeds) and len(set(seeds)) == len(seeds) and condition["seed"] in seeds, f"condition {name} seeds_tried are not distinct seeds including its seed")
            _check(_is_number(condition["training_loss"]) and condition["training_loss"] >= 0, f"condition {name} training_loss is not a non-negative number")
        definition = CONDITIONS[name]
        stated = (condition["model"], condition["gap_kind"], condition["binary_grades"], condition["train_on"])
        _check(stated == (definition.model, definition.gap_kind, definition.binary_grades, definition.train_on), f"condition {name} is stated as {stated}, which is not what {name} means")
        _check(_is_int(condition["training_targets"]) and condition["training_targets"] > 0, f"condition {name} training_targets is not a positive count")
        parameters = condition["parameters"]
        _check(isinstance(parameters, list) and len(parameters) == PARAMETER_COUNTS[definition.model] and all(_is_number(value) for value in parameters), f"condition {name} parameters are not {PARAMETER_COUNTS[definition.model]} finite numbers")

    scoring = frozen["scoring"]
    _check_keys(scoring, SCORING, "scoring")
    comparisons = scoring["comparisons"]
    _check(isinstance(comparisons, list) and len(comparisons) > 0, "scoring has no comparison")
    for entry in comparisons:
        _check(isinstance(entry, list) and len(entry) == 3, f"comparison {entry!r} is not [A, B, set]")
        a, b, set_name = entry
        _check(a in conditions and (b in conditions or b in BASELINES) and a != b and set_name in KNOWN_SETS, f"comparison {entry!r} names a condition that is not frozen, a baseline that does not exist, or an unknown set")
    _check(scoring["calibrated"] in conditions, f"calibrated condition {scoring['calibrated']!r} is not frozen")
    for key in ("calibration_set", "calibration_info_set"):
        _check(scoring[key] in KNOWN_SETS, f"{key} {scoring[key]!r} is not one of {list(KNOWN_SETS)}")
    edges = scoring["band_edges"]
    _check(isinstance(edges, list) and len(edges) >= 2 and all(_is_number(edge) for edge in edges) and edges[0] == 0 and edges[-1] == 1 and all(low < high for low, high in pairwise(edges)), "band_edges do not rise strictly from 0 to 1")
    for key in ("band_min_n", "n_resamples", "verdict_min_inter"):
        _check(_is_int(scoring[key]) and scoring[key] >= 1, f"{key} is not a positive integer")
    _check(_is_int(scoring["bootstrap_seed"]) and scoring["bootstrap_seed"] >= 0, "bootstrap_seed is not a non-negative integer")
    _check(_is_number(scoring["tolerance"]) and 0 < scoring["tolerance"] < 1, "tolerance is not a number between 0 and 1")
    _check(_is_number(scoring["practical_bar"]) and scoring["practical_bar"] >= 0, "practical_bar is not a non-negative number")
    _check(scoring["cluster_column"] in CLUSTER_COLUMNS, f"cluster_column {scoring['cluster_column']!r} is not one of {list(CLUSTER_COLUMNS)}")
    _check(isinstance(scoring["rules"], str), "rules is not text")

    if frozen["rule_constants"] != RULE_CONSTANTS:
        raise ForwardError(f"the code's rule constants {RULE_CONSTANTS} differ from the frozen file's {frozen['rule_constants']}; score it with the code it was frozen with")


def frozen_next_day_at_s(frozen: Mapping, logs: Mapping[int, Sequence[Review]]) -> int:
    """A day rollover after every review in `logs`, at the frozen time of day, so that Anki day counts are the ones the parameters were fitted on whatever the collection's settings are now."""
    last_s = max(review.time_ms for reviews in logs.values() for review in reviews) // 1000
    next_day_at_s = frozen["next_day_at_s"]
    if next_day_at_s <= last_s:
        next_day_at_s += ((last_s - next_day_at_s) // DAY_S + 1) * DAY_S
    return next_day_at_s


def predictions_checked(name: str, p: np.ndarray, n: int) -> np.ndarray:
    p = np.asarray(p, dtype=np.float64)
    if len(p) != n:
        raise ValueError(f"{name}: {len(p)} predictions for {n} targets")
    bad = ~np.isfinite(p) | (p < 0) | (p > 1)
    if bad.any():
        raise ValueError(f"{name}: {int(bad.sum())} predictions are not probabilities, e.g. {p[bad][:3].tolist()}")
    return p


def probabilities_for(p: pd.Series, target_ids) -> np.ndarray:
    """The predictions for the given targets in their order; a missing one is an error, never a dropped row."""
    out = p.reindex(target_ids)
    if out.isna().any():
        raise ValueError(f"predictions missing for {int(out.isna().sum())} targets")
    return out.to_numpy()


@dataclass(frozen=True)
class Scored:
    # Every target of the collection; `fold` is 0 for the scored window and -1 elsewhere, as the backtest's scoring code expects.
    targets: pd.DataFrame
    predictions: pd.DataFrame
    next_day_at_s: int
    interim: bool
    # Answer time of the target that met the stopping rule; None while interim.
    window_end_ms: int | None
    ignored_after_window: int


def frozen_predictions(frozen: Mapping, logs: Mapping[int, Sequence[Review]], note_of_card: Mapping[int, int], deck_of_card: Mapping[int, int], session_gap_ms: int, runner: FsrsRunner) -> Scored:
    """Predictions for the scored window of a later collection, from every frozen condition and the memory-free baselines. Refuses a collection whose history up to the cutoff is not the frozen one."""
    frozen_validate(frozen)
    cutoff_ms = frozen["cutoff_ms"]
    history = history_fingerprint(logs, cutoff_ms)
    if history["sha256"] != frozen["history"]["sha256"]:
        expected = frozen["history"]
        raise ForwardError(
            f"the collection's revlog up to the cutoff {cutoff_ms} ({frozen['cutoff_utc']}) is not the one frozen: the frozen file has {expected['graded_reviews']} graded of {expected['rows']} rows, this collection has {history['graded_reviews']} graded of {history['rows']} rows, and their fingerprints differ. Diff the revlog rows up to the cutoff against the original snapshot {frozen['source']['path']} (sha256 {frozen['source']['sha256']}) to find them; reviews from a device that had not synced before a snapshot are the usual cause."
        )
    next_day_at_s = frozen_next_day_at_s(frozen, logs)
    instances, gaps, targets = forward_targets(logs, note_of_card, deck_of_card, next_day_at_s, session_gap_ms)
    after = (targets["time_ms"] > cutoff_ms).to_numpy()
    if not after.any():
        raise ForwardError(f"the collection has no review to score after the cutoff {cutoff_ms} ({frozen['cutoff_utc']})")
    # Targets are in time order, ties by instance, so the stopping rule's target is found by position.
    inter_after = np.flatnonzero(after & targets["inter"].to_numpy())
    needed = frozen["scoring"]["verdict_min_inter"]
    if len(inter_after) >= needed:
        closing = inter_after[needed - 1]
        window = after & (np.arange(len(targets)) <= closing)
        window_end_ms = int(targets["time_ms"].iloc[closing])
    else:
        window = after
        window_end_ms = None
    targets["fold"] = np.where(window, 0, -1)
    scored = targets[window]
    frames = [baselines_run(targets, [cutoff_ms + 1])]
    for name in sorted(frozen["conditions"]):
        condition = frozen["conditions"][name]
        p = runner.predict(condition["parameters"], items_build(instances, gaps, scored, condition["gap_kind"], condition["binary_grades"]))
        p = predictions_checked(name, p, len(scored))
        log.info("%s: predicted %d targets after %d with frozen parameters", name, len(scored), cutoff_ms)
        frames.append(pd.DataFrame({"condition": name, "seed": frozen_seeds(frozen)[name], "target_id": scored["target_id"].to_numpy(), "fold": 0, "p": p, "fallback": "none"}))
    predictions = pd.concat(frames, ignore_index=True)
    predictions_checked("all conditions", predictions["p"].to_numpy(), len(predictions))
    return Scored(targets=targets, predictions=predictions, next_day_at_s=next_day_at_s, interim=window_end_ms is None, window_end_ms=window_end_ms, ignored_after_window=int((after & ~window).sum()))


def verdict_band(gap: float, low: float, high: float, tolerance: float) -> tuple[str, bool]:
    """A band's verdict on observed minus predicted recall, and whether its interval reaches both inside and outside the tolerance."""
    within = abs(gap) <= tolerance if TOLERANCE_CLOSED else abs(gap) < tolerance
    reaches_inside = low <= tolerance and high >= -tolerance
    reaches_outside = low < -tolerance or high > tolerance
    return (VERDICT_PASS if within else VERDICT_FAIL), bool(reaches_inside and reaches_outside)


def calibration_bands(y: np.ndarray, p: np.ndarray, clusters: np.ndarray, scoring: Mapping) -> list[dict]:
    """Observed against predicted recall in bands of predicted recall, each with a cluster-bootstrap interval on observed minus predicted and its verdict. An empty band has no values; a band of fewer than `MIN_CLUSTERS` clusters has no interval and so no verdict."""
    y = np.asarray(y, dtype=np.float64)
    p = np.asarray(p, dtype=np.float64)
    clusters = np.asarray(clusters)
    edges = scoring["band_edges"]
    rows = []
    for index, (low, high) in enumerate(pairwise(edges)):
        top_closed = LAST_BAND_CLOSED and index == len(edges) - 2
        mask = (p >= low) & ((p <= high) if top_closed else (p < high))
        n = int(mask.sum())
        row = {"band": f"{low:g} to {high:g}", "n": n, "clusters": len(np.unique(clusters[mask])), "well_populated": n >= scoring["band_min_n"]}
        if n == 0:
            rows.append({**row, "observed": None, "predicted": None, "gap": None, "gap_low": None, "gap_high": None, "verdict": None, "inconclusive": None})
            continue
        observed, predicted = float(y[mask].mean()), float(p[mask].mean())
        if row["clusters"] < MIN_CLUSTERS:
            rows.append({**row, "observed": observed, "predicted": predicted, "gap": observed - predicted, "gap_low": None, "gap_high": None, "verdict": None, "inconclusive": True})
            continue
        gap, gap_low, gap_high = cluster_bootstrap_mean(y[mask] - p[mask], clusters[mask], scoring["n_resamples"], scoring["bootstrap_seed"])
        verdict, inconclusive = verdict_band(gap, gap_low, gap_high, scoring["tolerance"])
        rows.append({**row, "observed": observed, "predicted": predicted, "gap": gap, "gap_low": gap_low, "gap_high": gap_high, "verdict": verdict, "inconclusive": inconclusive})
    return rows


def outcome_comparison(low: float | None, high: float | None) -> str:
    """What a log-loss difference's interval says: A better (all below zero), worse (all above), or neither. No interval says neither."""
    if low is None or high is None:
        return OUTCOME_INDISTINGUISHABLE
    if high < 0:
        return OUTCOME_BETTER
    if low > 0:
        return OUTCOME_WORSE
    return OUTCOME_INDISTINGUISHABLE


def verdict_item_1(comparisons: Sequence[Mapping]) -> dict:
    """Pass if the model is better than every rival, fail if it is worse than any, inconclusive otherwise."""
    outcomes = [row["outcome"] for row in comparisons]
    worse = [f"{row['a']} - {row['b']}" for row in comparisons if row["outcome"] == OUTCOME_WORSE]
    if worse:
        verdict = VERDICT_FAIL
    elif all(outcome == OUTCOME_BETTER for outcome in outcomes):
        verdict = VERDICT_PASS
    else:
        verdict = VERDICT_INCONCLUSIVE
    return {"verdict": verdict, "comparisons_worse": worse, "comparisons_indistinguishable": [f"{row['a']} - {row['b']}" for row in comparisons if row["outcome"] == OUTCOME_INDISTINGUISHABLE]}


def verdict_item_2(bands: Sequence[Mapping]) -> dict:
    """Fail if any well-populated band fails, pass if all pass, inconclusive if some have no verdict, insufficient data if none is well populated."""
    judged = [row for row in bands if row["well_populated"]]
    out = {
        "bands_judged": [row["band"] for row in judged],
        "bands_failed": [row["band"] for row in judged if row["verdict"] == VERDICT_FAIL],
        "bands_without_verdict": [row["band"] for row in judged if row["verdict"] is None],
        "bands_inconclusive": [row["band"] for row in judged if row["inconclusive"]],
    }
    if not judged:
        verdict = VERDICT_INSUFFICIENT
    elif out["bands_failed"]:
        verdict = VERDICT_FAIL
    elif out["bands_without_verdict"]:
        verdict = VERDICT_INCONCLUSIVE
    else:
        verdict = VERDICT_PASS
    return {"verdict": verdict, **out}


def _comparison(targets: pd.DataFrame, predictions: pd.DataFrame, a: str, b: str, set_name: str, mask: pd.Series, scoring: Mapping) -> dict:
    selected = targets[mask & (targets["fold"] == 0)]
    base = {"a": a, "b": b, "set": set_name, "n": len(selected), "clusters": int(selected[scoring["cluster_column"]].nunique())}
    if selected.empty:
        return {**base, "difference": None, "low": None, "high": None, "outcome": OUTCOME_INDISTINGUISHABLE, "meets_practical_bar": False}
    row = paired_difference(targets, predictions, a, b, mask, scoring["cluster_column"], scoring["n_resamples"], scoring["bootstrap_seed"])
    # `real` applies the backtest's practical bar from code; the frozen file's own bar is applied below instead.
    del row["real"]
    if base["clusters"] < MIN_CLUSTERS:
        row["low"] = row["high"] = None
    outcome = outcome_comparison(row["low"], row["high"])
    return {**row, **base, "outcome": outcome, "meets_practical_bar": bool(outcome != OUTCOME_INDISTINGUISHABLE and abs(row["difference"]) >= scoring["practical_bar"])}


def json_ready(value):
    """The report with every NaN or infinity replaced by None: JSON has no NaN, and null here means a value that is undefined (AUC with one outcome present, the mean of an empty set)."""
    if isinstance(value, Mapping):
        return {key: json_ready(item) for key, item in value.items()}
    if isinstance(value, list | tuple):
        return [json_ready(item) for item in value]
    if isinstance(value, float) and not math.isfinite(value):
        return None
    if isinstance(value, np.integer):
        return int(value)
    if isinstance(value, np.bool_):
        return bool(value)
    return value


def frozen_score(frozen: Mapping, logs: Mapping[int, Sequence[Review]], note_of_card: Mapping[int, int], deck_of_card: Mapping[int, int], session_gap_ms: int, runner: FsrsRunner) -> dict:
    """Score a frozen file on a later collection by the rules it carries, as JSON-ready data."""
    result = frozen_predictions(frozen, logs, note_of_card, deck_of_card, session_gap_ms, runner)
    scoring = frozen["scoring"]
    targets, predictions = result.targets, result.predictions
    window = targets["fold"] == 0
    sets = target_sets(targets)
    calibrated = scoring["calibrated"]
    compared = sorted({calibrated} | {name for a, b, _ in scoring["comparisons"] for name in (a, b)})
    added_after_analysis = frozen_added_after_analysis(frozen)
    report: dict = {
        "interim": result.interim,
        "retrospective": frozen["reviews_after_cutoff_in_source"] > 0,
        "added_after_analysis": added_after_analysis is not None,
        "added_after_analysis_reason": added_after_analysis,
        "fits": frozen_fits(frozen),
        "cutoff_ms": frozen["cutoff_ms"],
        "cutoff_utc": frozen["cutoff_utc"],
        "window": {"verdict_min_inter": scoring["verdict_min_inter"], "end_ms": result.window_end_ms, "end_utc": None if result.window_end_ms is None else utc_text_ms(result.window_end_ms), "ignored_after_window": result.ignored_after_window},
        "next_day_at_s": result.next_day_at_s,
        "history": frozen["history"],
        "scoring": scoring,
        "rule_constants": frozen["rule_constants"],
        "targets": {name: int((sets[name] & window).sum()) for name in (SET_ALL, SET_INTER)},
        "recall": {name: float(targets.loc[sets[name] & window, "y"].mean()) if (sets[name] & window).any() else None for name in (SET_ALL, SET_INTER)},
        "metrics": {
            SET_INTER: [condition_metrics(targets, predictions, name, sets[SET_INTER]) for name in compared] if (sets[SET_INTER] & window).any() else [],
            SET_ALL: [condition_metrics(targets, predictions, calibrated, sets[SET_ALL])],
        },
        "comparisons": [_comparison(targets, predictions, a, b, set_name, sets[set_name], scoring) for a, b, set_name in scoring["comparisons"]],
    }
    p = predictions[predictions["condition"] == calibrated].set_index("target_id")["p"]
    report["calibration"] = {}
    for key, set_name in (("judged", scoring["calibration_set"]), ("information", scoring["calibration_info_set"])):
        rows = targets[sets[set_name] & window]
        report["calibration"][key] = {"set": set_name, "bands": calibration_bands(rows["y"].to_numpy(), probabilities_for(p, rows["target_id"]), rows[scoring["cluster_column"]].to_numpy(), scoring)}
    report["verdicts"] = {"item_1": verdict_item_1(report["comparisons"]), "item_2": verdict_item_2(report["calibration"]["judged"]["bands"])}
    if result.interim:
        for item in report["verdicts"].values():
            item["verdict"] = VERDICT_INTERIM
    return json_ready(report)
