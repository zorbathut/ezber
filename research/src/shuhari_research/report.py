"""Turn one run's targets and predictions into the data that answers the backtest's questions. Rendering is in `report_markdown`."""

import numpy as np
import pandas as pd

from shuhari_research.analysis_compare import PRACTICAL_BAR, condition_metrics, describe_difference, paired_difference
from shuhari_research.analysis_session import SessionSettings, session_analysis
from shuhari_research.backtest import BASELINE_CONSTANT_ALL, BASELINE_MOVING_ALL, BASELINE_MOVING_INTER, BASELINES, CONDITIONS, TRAIN_ALL, sessions_of
from shuhari_research.elapsed import DAY_MS, MINUTE_MS
from shuhari_research.metrics import calibration_table

SET_INTER = "inter"  # targets on a later Anki day than the card's previous review
SET_INTER_ROUNDED = "inter, rounded gap ≥ 1"  # the same, without those under 12 hours after the previous review
SET_ALL = "all"

# The condition whose predictions the calibration tables and the session analysis are built on: the proposed model.
PROPOSED = "C4"
# Session gap thresholds analysed, in minutes. The first is the primary one.
SESSION_GAPS_MINUTES = (30, 5, 60)
SESSION_SHRINK = 5.0
SESSION_ROLLING_DAYS = 7
SESSION_MIN_CARDS = 5
# A breakdown bucket with fewer tested targets than this gets no interval; it is listed with its count only.
MIN_BUCKET = 50

# (condition A, condition B, target set, what the difference isolates). A negative difference means A predicts better.
COMPARISONS = [
    ("C4i", "C3", SET_INTER, "Q1 primary: exact time against Anki day counts (same model, same training set)"),
    ("C3r", "C3", SET_INTER, "Q1 step 1: rounded exact days against Anki day counts (the rollover artefact)"),
    ("C4i", "C3r", SET_INTER, "Q1 step 2: exact against rounded exact days (sub-day resolution)"),
    ("C4", "C4i", SET_INTER, "Q1 step 3: also training on same-day targets"),
    ("C4i", "C3", SET_INTER_ROUNDED, "Q1 primary, without targets under 12 hours"),
    ("C3r", "C3", SET_INTER_ROUNDED, "Q1 step 1, without targets under 12 hours"),
    ("C4i", "C3r", SET_INTER_ROUNDED, "Q1 step 2, without targets under 12 hours"),
    ("C4", "C1", SET_INTER, "Q2: FSRS-7 on exact time against FSRS-6 on Anki day counts"),
    ("C4", BASELINE_MOVING_INTER, SET_INTER, "Q2: FSRS-7 on exact time against a moving average"),
    ("C1", BASELINE_MOVING_INTER, SET_INTER, "Q2: FSRS-6 on Anki day counts against a moving average"),
    ("C4", BASELINE_MOVING_ALL, SET_ALL, "Q2: FSRS-7 on exact time against a moving average, same-day reviews included"),
    ("C4", "C7", SET_INTER, "fitting against default parameters"),
    ("C4", "C7", SET_ALL, "fitting against default parameters, same-day reviews included"),
    ("C5", "C4", SET_INTER, "Q3: right/wrong only against four grades"),
    ("C5", "C4", SET_ALL, "Q3: right/wrong only against four grades, same-day reviews included"),
    ("C6", "C1", SET_INTER, "Q3 cross-check: right/wrong only against four grades, FSRS-6 on day counts"),
    ("C4s", "C4", SET_ALL, "sensitivity: gap measured to when the card was shown, not when it was answered"),
]
BREAKDOWN_PAIRS = [("C4i", "C3"), ("C4", "C1"), ("C5", "C4")]

_KNOWN = set(CONDITIONS) | set(BASELINES)
_named = {name for a, b, _, _ in COMPARISONS for name in (a, b)} | {name for pair in BREAKDOWN_PAIRS for name in pair} | {PROPOSED}
if not _named <= _KNOWN:
    raise AssertionError(f"report names conditions that do not exist: {sorted(_named - _KNOWN)}")


def scored_on_all(present: set[str]) -> list[str]:
    """Conditions whose predictions for same-day targets mean something: models trained on them, and the baselines built on every target."""
    models = [name for name, condition in CONDITIONS.items() if condition.train_on == TRAIN_ALL]
    return [name for name in (*models, BASELINE_CONSTANT_ALL, BASELINE_MOVING_ALL) if name in present]


def target_sets(targets: pd.DataFrame) -> dict[str, pd.Series]:
    rounded = np.floor(targets["exact_days"] + 0.5)
    return {SET_INTER: targets["inter"], SET_INTER_ROUNDED: targets["inter"] & (rounded >= 1), SET_ALL: pd.Series(True, index=targets.index)}


def disagreement_buckets(targets: pd.DataFrame) -> dict[str, pd.Series]:
    """Splits of the interday targets by how Anki's day count relates to the true elapsed time: first by direction, then by size. Each of the two groups partitions the interday targets."""
    inter = targets["inter"]
    rounded = np.floor(targets["exact_days"] + 0.5)
    gap = (targets["exact_days"] - targets["anki_days"]).abs()
    return {
        "direction: Anki count equals rounded exact days": inter & (rounded == targets["anki_days"]),
        "direction: Anki counts more days than elapsed": inter & (rounded < targets["anki_days"]),
        "direction: Anki counts fewer days than elapsed": inter & (rounded > targets["anki_days"]),
        "size: within a quarter day": inter & (gap < 0.25),
        "size: a quarter to half a day apart": inter & (gap >= 0.25) & (gap < 0.5),
        "size: half a day or more apart": inter & (gap >= 0.5),
    }


def minutes_into_session_table(targets: pd.DataFrame, p: pd.Series) -> list[dict]:
    """Mean residual by time since the session's first target. Descriptive only: what is shown late in a sitting differs from what is shown early, and people stop when it goes badly."""
    frame = targets[targets["fold"] >= 0].copy()
    frame["residual"] = frame["y"] - p.reindex(frame["target_id"]).to_numpy()
    start = targets.groupby("session")["time_ms"].min()
    frame["minutes"] = (frame["time_ms"] - frame["session"].map(start)) / MINUTE_MS
    rows = []
    edges = [0, 5, 10, 20, 30, 45, 60, 90, np.inf]
    for low, high in zip(edges, edges[1:]):
        part = frame[(frame["minutes"] >= low) & (frame["minutes"] < high)]
        rows.append({"minutes": f"{low:g} to {high:g}", "n": len(part), "mean_residual": float(part["residual"].mean()) if len(part) else float("nan"), "recall": float(part["y"].mean()) if len(part) else float("nan")})
    return rows


def calibration_by_prediction(y: np.ndarray, p: np.ndarray) -> list[dict]:
    """Observed against predicted recall in bands of predicted recall, to show whether the model can be trusted away from the retention level reviews usually happen at."""
    edges = [0.0, 0.3, 0.5, 0.6, 0.7, 0.8, 0.85, 0.9, 0.95, 0.98, 1.0000001]
    rows = []
    for low, high in zip(edges, edges[1:]):
        mask = (p >= low) & (p < high)
        n = int(mask.sum())
        rows.append({"band": f"{low:g} to {min(high, 1):g}", "n": n, "observed": float(y[mask].mean()) if n else float("nan"), "predicted": float(p[mask].mean()) if n else float("nan")})
    return rows


def report_build(targets: pd.DataFrame, predictions: pd.DataFrame, stream_times_ms: np.ndarray, n_resamples: int, n_placebo: int, bootstrap_seed: int) -> dict:
    """Everything the report shows, as plain data. Comparisons whose conditions were not run are listed under `not_run`."""
    present = set(predictions["condition"])
    sets = target_sets(targets)
    tested = targets["fold"] >= 0
    report: dict = {
        "settings": {
            "practical_bar": PRACTICAL_BAR,
            "n_resamples": n_resamples,
            "n_placebo": n_placebo,
            "bootstrap_seed": bootstrap_seed,
            "session_gaps_minutes": list(SESSION_GAPS_MINUTES),
            "session_shrink": SESSION_SHRINK,
            "session_rolling_days": SESSION_ROLLING_DAYS,
            "session_min_cards": SESSION_MIN_CARDS,
            "session_condition": PROPOSED,
        },
        "targets": {name: int((mask & tested).sum()) for name, mask in sets.items()},
        "recall": {name: float(targets.loc[mask & tested, "y"].mean()) for name, mask in sets.items()},
        "grades": {str(grade): float(share) for grade, share in targets["rating"].value_counts(normalize=True).sort_index().items()},
    }
    under_12h = sets[SET_INTER] & ~sets[SET_INTER_ROUNDED] & tested
    report["under_12_hours"] = {"n": int(under_12h.sum()), "failed": int((under_12h & (targets["y"] == 0)).sum())}

    report["metrics"] = {
        SET_INTER: [condition_metrics(targets, predictions, name, sets[SET_INTER]) for name in sorted(present)],
        SET_ALL: [condition_metrics(targets, predictions, name, sets[SET_ALL]) for name in scored_on_all(present)],
    }
    report["metrics_by_fold"] = [{**condition_metrics(targets, predictions, name, sets[SET_INTER] & (targets["fold"] == fold)), "fold": int(fold)} for name in sorted(present) for fold in sorted(targets.loc[tested, "fold"].unique())]
    report["metrics_by_era"] = [{**condition_metrics(targets, predictions, name, sets[SET_INTER] & (targets["era"] == era)), "era": era} for name in sorted(present) for era in sorted(targets.loc[tested & sets[SET_INTER], "era"].unique())]

    def compare(a: str, b: str, mask: pd.Series) -> dict:
        return paired_difference(targets, predictions, a, b, mask, "card_id", n_resamples, bootstrap_seed)

    report["comparisons"] = []
    report["not_run"] = []
    for a, b, set_name, meaning in COMPARISONS:
        if a in present and b in present:
            row = compare(a, b, sets[set_name])
            report["comparisons"].append({**row, "set": set_name, "meaning": meaning, "text": describe_difference(row)})
        else:
            report["not_run"].append({"a": a, "b": b, "set": set_name})

    def breakdown(a: str, b: str, mask: pd.Series) -> dict:
        n = int((mask & tested).sum())
        if n < MIN_BUCKET:
            return {"a": a, "b": b, "n": n, "too_few": True}
        return {**compare(a, b, mask), "too_few": False}

    pairs = [pair for pair in BREAKDOWN_PAIRS if set(pair) <= present]
    report["by_disagreement"] = [{**breakdown(a, b, mask), "bucket": bucket} for a, b in pairs[:2] for bucket, mask in disagreement_buckets(targets).items()]
    report["by_era"] = [{**breakdown(a, b, sets[SET_INTER] & (targets["era"] == era)), "era": era} for a, b in pairs for era in sorted(targets["era"].unique())]
    report["by_fold"] = [{**breakdown(a, b, sets[SET_INTER] & (targets["fold"] == fold)), "fold": int(fold)} for a, b in pairs for fold in sorted(targets.loc[tested, "fold"].unique())]

    if PROPOSED in present:
        rows = predictions[predictions["condition"] == PROPOSED]
        # One seed's predictions, not an average over seeds: the session analysis is about one model's errors.
        p = rows[rows["seed"] == rows["seed"].min()].set_index("target_id")["p"]
        scored = targets[tested]
        y = scored["y"].to_numpy()
        p_scored = p.reindex(scored["target_id"]).to_numpy()
        report["calibration"] = calibration_table(y, p_scored, scored["exact_days"].to_numpy())
        report["calibration_by_prediction"] = calibration_by_prediction(y, p_scored)
        report["minutes_into_session"] = minutes_into_session_table(targets, p)
        settings = SessionSettings(shrink=SESSION_SHRINK, rolling_ms=SESSION_ROLLING_DAYS * DAY_MS, n_placebo=n_placebo, n_resamples=n_resamples, seed=bootstrap_seed, min_cards=SESSION_MIN_CARDS)
        report["session"] = []
        for gap_minutes in SESSION_GAPS_MINUTES:
            regrouped = targets.assign(session=sessions_of(targets["time_ms"].to_numpy(), stream_times_ms, gap_minutes * MINUTE_MS))
            report["session"].append({"gap_minutes": gap_minutes, **session_analysis(regrouped, p, settings)})
    return report
