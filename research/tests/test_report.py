import numpy as np
import pandas as pd

from shuhari_research.backtest import BASELINES, CONDITIONS, backtest_run
from shuhari_research.model_fsrs import FitResult
from shuhari_research.report import BREAKDOWN_PAIRS, COMPARISONS, SET_ALL, SET_INTER, SET_INTER_ROUNDED, calibration_by_prediction, disagreement_buckets, report_build, scored_on_all, target_sets
from shuhari_research.report_markdown import report_markdown

from tests.support.histories import NEXT_DAY_AT_S, synthetic_logs
from tests.support.logs import MINUTE_MS


class NoisyRunner:
    """Predictions that depend on the model version and seed, so conditions and seeds differ."""

    def fit(self, model, seed, items):
        return FitResult(parameters=[float(model), float(seed)], fallback="none")

    def predict(self, parameters, items):
        rng = np.random.default_rng(int(sum(parameters) * 1000) + len(items["prefixes"]))
        return rng.uniform(0.4, 0.95, len(items["prefixes"]))


ALL_CONDITIONS = ["C1", "C3", "C3r", "C4i", "C4", "C4s", "C5", "C6", "C7"]


def run(names=ALL_CONDITIONS):
    logs = synthetic_logs(n_cards=120)
    notes = {card_id: card_id // 2 for card_id in logs}
    decks = {card_id: card_id % 2 for card_id in logs}
    return backtest_run(logs, notes, decks, NEXT_DAY_AT_S, [CONDITIONS[name] for name in names], [1, 2], n_folds=5, session_gap_ms=30 * MINUTE_MS, runner=NoisyRunner())


def build(result, predictions=None):
    return report_build(result.targets, result.predictions if predictions is None else predictions, result.stream_times_ms, n_resamples=40, n_placebo=3, bootstrap_seed=1)


def test_every_named_condition_exists():
    known = set(CONDITIONS) | set(BASELINES)
    named = {name for a, b, _, _ in COMPARISONS for name in (a, b)} | {name for pair in BREAKDOWN_PAIRS for name in pair}
    assert named <= known
    assert {set_name for _, _, set_name, _ in COMPARISONS} == {SET_INTER, SET_INTER_ROUNDED, SET_ALL}


def test_report_covers_every_condition_comparison_and_breakdown():
    result = run()
    report = build(result)
    targets = result.targets
    tested = targets["fold"] >= 0
    assert {row["condition"] for row in report["metrics"][SET_INTER]} == set(result.predictions["condition"])
    assert len(report["comparisons"]) == len(COMPARISONS) and report["not_run"] == []
    assert all("seed_min" in row and row["seed_min"] <= row["seed_max"] for row in report["comparisons"])
    assert sorted({row["fold"] for row in report["by_fold"]}) == [0, 1, 2, 3, 4]
    assert {(row["condition"], row["fold"]) for row in report["metrics_by_fold"]} == {(name, fold) for name in set(result.predictions["condition"]) for fold in range(5)}
    assert {row["era"] for row in report["metrics_by_era"]} == {"sm2"}
    assert [row["gap_minutes"] for row in report["session"]] == [30, 5, 60]
    assert sum(row["n"] for row in report["calibration"]) == report["targets"][SET_ALL] == tested.sum()
    assert sum(row["n"] for row in report["calibration_by_prediction"]) == tested.sum()
    assert report["targets"][SET_INTER] == (targets["inter"] & tested).sum()
    under = targets["inter"] & (targets["exact_days"] < 0.5) & tested
    assert report["under_12_hours"] == {"n": int(under.sum()), "failed": int((under & (targets["y"] == 0)).sum())}
    assert report["targets"][SET_INTER_ROUNDED] == report["targets"][SET_INTER] - report["under_12_hours"]["n"]


def test_only_models_trained_on_same_day_targets_are_scored_on_them():
    report = build(run())
    assert [row["condition"] for row in report["metrics"][SET_ALL]] == ["C4", "C4s", "C5", "C7", "B1-all", "B2a"]
    assert scored_on_all({"C1", "C4i", "B2i"}) == []


def test_comparisons_whose_conditions_were_not_run_are_listed_not_dropped():
    result = run()
    partial = result.predictions[result.predictions["condition"].isin(["C1", "B2i", "B2a", "B1-inter", "B1-all"])]
    report = build(result, partial)
    assert [(row["a"], row["b"]) for row in report["comparisons"]] == [("C1", "B2i")]
    assert len(report["not_run"]) == len(COMPARISONS) - 1
    assert "session" not in report and report["by_fold"] == []
    assert "Not computed, because a condition was not run" in report_markdown(report, "T", [])


def test_small_buckets_are_listed_with_their_count_instead_of_an_interval():
    result = run(["C3", "C4i", "C4", "C1"])
    report = build(result)
    few = [row for row in report["by_disagreement"] if row["too_few"]]
    assert few and all("difference" not in row and row["n"] < 50 for row in few)
    assert len(report["by_disagreement"]) == 2 * 6
    assert "too few" in report_markdown(report, "T", [])


def test_markdown_has_a_section_for_each_part_and_carries_the_notes():
    text = report_markdown(build(run()), "Title", ["three cram rows were dropped"])
    for heading in ("# Title", "## Metrics on `inter`", "## Metrics on `all`", "## Paired comparisons", "## By scheduler era", "## By fold", "## Log loss by fold", "## Calibration of C4 by exact elapsed time", "## Calibration of C4 by predicted recall", "## Transient state"):
        assert heading in text
    assert "Note: three cram rows were dropped" in text


def test_disagreement_buckets_split_interday_targets_by_direction_and_by_size():
    targets = pd.DataFrame({"anki_days": [0, 1, 1, 3, 2, 1], "exact_days": [0.2, 1.1, 0.01, 2.2, 2.7, 0.6]})
    targets["inter"] = targets["anki_days"] >= 1
    buckets = disagreement_buckets(targets)
    direction = [mask for name, mask in buckets.items() if name.startswith("direction")]
    size = [mask for name, mask in buckets.items() if name.startswith("size")]
    for group in (direction, size):
        assert (sum(mask.astype(int) for mask in group) == targets["inter"].astype(int)).all()
    assert buckets["direction: Anki counts more days than elapsed"].tolist() == [False, False, True, True, False, False]
    assert buckets["size: half a day or more apart"].tolist() == [False, False, True, True, True, False]


def test_target_sets_drop_only_the_under_twelve_hour_interday_targets():
    targets = pd.DataFrame({"anki_days": [0, 1, 1], "exact_days": [0.3, 0.3, 0.7]})
    targets["inter"] = targets["anki_days"] >= 1
    sets = target_sets(targets)
    assert sets[SET_INTER].tolist() == [False, True, True] and sets[SET_INTER_ROUNDED].tolist() == [False, False, True] and sets[SET_ALL].all()


def test_calibration_by_prediction_bands_cover_zero_to_one_inclusive():
    rows = calibration_by_prediction(np.array([0, 1, 1, 1]), np.array([0.0, 0.55, 0.99, 1.0]))
    assert sum(row["n"] for row in rows) == 4
    assert rows[-1]["band"] == "0.98 to 1" and rows[-1]["n"] == 2 and rows[-1]["observed"] == 1.0
