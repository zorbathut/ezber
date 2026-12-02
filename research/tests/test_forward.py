import copy
import hashlib
import json
from dataclasses import replace
from pathlib import Path

import numpy as np
import pandas as pd
import pytest

from shuhari_research.backtest import BASELINE_MOVING_INTER, CONDITIONS, TRAIN_INTER, backtest_run
from shuhari_research.cli import DRIVER_BINARY
from shuhari_research.elapsed import next_day_at_after
from shuhari_research.forward import (
    FORMAT_VERSION,
    FROZEN_CONDITIONS,
    FROZEN_SELECTED,
    OUTCOME_BETTER,
    OUTCOME_INDISTINGUISHABLE,
    OUTCOME_WORSE,
    RULE_CONSTANTS,
    SCORING,
    VERDICT_FAIL,
    VERDICT_INCONCLUSIVE,
    VERDICT_INSUFFICIENT,
    VERDICT_INTERIM,
    VERDICT_PASS,
    ForwardError,
    calibration_bands,
    forward_targets,
    frozen_fit,
    frozen_predictions,
    frozen_score,
    frozen_seeds,
    frozen_validate,
    history_fingerprint,
    outcome_comparison,
    probabilities_for,
    verdict_band,
    verdict_item_1,
    verdict_item_2,
)
from shuhari_research.metrics import log_loss
from shuhari_research.model_fsrs import FallbackError, FsrsDriver, run_subprocess
from shuhari_research.report_markdown import forward_markdown

from tests.support.histories import NEXT_DAY_AT_S, SPECIAL_CARD, special_log, synthetic_logs
from tests.support.logs import DAY_MS, MINUTE_MS, learn, rev, set_due
from tests.support.runners import FakeRunner, SeedQualityRunner, SizedRunner

SESSION_GAP_MS = 30 * MINUTE_MS
# NEXT_DAY_AT_S falls at 06:00 UTC: local midnight six hours west of UTC.
SOURCE = {"kind": "collection", "path": "/collections/test-original.anki2", "sha256": "c" * 64, "rollover_hour": 0, "local_offset_minutes_west": 360}
METADATA = {"code_version": "abc123", "driver_sha256": "d" * 64, "fsrs_revision": "a" * 40, "training": "test training", "uv_lock_sha256": "e" * 64}


class VaryingRunner(SizedRunner):
    """Predictions that differ between fits, so that conditions disagree and intervals have width."""

    def predict(self, parameters, items):
        super().predict(parameters, items)
        rng = np.random.default_rng(int(parameters[0] * 100 + parameters[2]))
        return rng.uniform(0.3, 0.97, len(items["prefixes"]))


class OracleRunner(SizedRunner):
    """FSRS-7 predicts nearly every outcome; FSRS-6 says 0.5 to everything."""

    def __init__(self, logs):
        super().__init__()
        self.recalled = {review.time_ms: review.rating > 1 for log in logs.values() for review in log}

    def predict(self, parameters, items):
        super().predict(parameters, items)
        if parameters[0] == 6.0:
            return np.full(len(items["prefixes"]), 0.5)
        return np.array([0.99 if self.recalled[time_ms] else 0.01 for *_, time_ms in items["prefixes"]])


class BrokenRunner(SizedRunner):
    def __init__(self, value):
        super().__init__()
        self.value = value

    def predict(self, parameters, items):
        p = np.full(len(items["prefixes"]), 0.5)
        p[0] = self.value
        return p


def built(logs, next_day_at_s=NEXT_DAY_AT_S):
    return forward_targets(logs, {}, {}, next_day_at_s, SESSION_GAP_MS)


def middle_cutoff(logs):
    times = built(logs)[2]["time_ms"]
    return int(times.iloc[len(times) // 2])


def freeze(logs, cutoff_ms, runner=None, seed=1, fit_seeds=1, added_after_analysis=None):
    return frozen_fit(logs, {}, {}, NEXT_DAY_AT_S, SESSION_GAP_MS, cutoff_ms, seed, fit_seeds, runner or SizedRunner(), SOURCE, METADATA, "2026-11-10T12:00:00Z", added_after_analysis)


def score(frozen, logs, runner=None):
    return frozen_score(frozen, logs, {}, {}, SESSION_GAP_MS, runner or SizedRunner())


def inter_after(frozen, logs):
    targets = built(logs)[2]
    return int((targets["inter"] & (targets["time_ms"] > frozen["cutoff_ms"])).sum())


def final(frozen, logs, **scoring):
    """The frozen file with its stopping rule met exactly by the reviews in `logs`, and any other rules overridden."""
    out = copy.deepcopy(frozen)
    out["scoring"].update(verdict_min_inter=inter_after(frozen, logs), **scoring)
    return out


def test_freeze_fits_each_condition_once_on_its_training_set_up_to_the_cutoff():
    logs = synthetic_logs()
    cutoff = middle_cutoff(logs)
    instances, gaps, targets = built(logs)
    runner = SizedRunner()
    frozen = freeze(logs, cutoff, runner, seed=4)
    assert [(model, seed) for model, seed, _ in runner.fits] == [(CONDITIONS[name].model, 4) for name in FROZEN_CONDITIONS]
    before = targets["time_ms"] <= cutoff
    for (_, _, items), name in zip(runner.fits, FROZEN_CONDITIONS):
        condition = CONDITIONS[name]
        expected = targets[before & targets["inter"]] if condition.train_on == TRAIN_INTER else targets[before]
        assert [time_ms for *_, time_ms in items["prefixes"]] == expected["time_ms"].tolist()
        for card in items["cards"]:
            sent = instances[card["card_id"]].reviews[: len(card["reviews"])]
            assert all(review.time_ms <= cutoff for review in sent)
            assert [gap for _, gap in card["reviews"]] == gaps[card["card_id"]][condition.gap_kind][: len(sent)]
        assert frozen["conditions"][name]["training_targets"] == len(expected)
        assert frozen["conditions"][name]["gap_kind"] == condition.gap_kind
    # The target answered at the cutoff itself is trained on by the condition that trains on every target.
    assert cutoff in [time_ms for *_, time_ms in runner.fits[FROZEN_CONDITIONS.index("C4")][2]["prefixes"]]
    assert frozen["conditions"]["C1"]["training_targets"] < frozen["conditions"]["C4"]["training_targets"]
    assert [frozen["conditions"][name]["parameters"][:3] for name in FROZEN_CONDITIONS] == [[float(CONDITIONS[name].model), 4.0, float(n)] for n, name in enumerate(FROZEN_CONDITIONS, start=1)]
    assert frozen_seeds(frozen) == {name: 4 for name in FROZEN_CONDITIONS} and frozen["cutoff_ms"] == cutoff and frozen["next_day_at_s"] == NEXT_DAY_AT_S
    assert all(frozen["conditions"][name]["seeds_tried"] == [4] for name in FROZEN_CONDITIONS)
    assert frozen["added_after_analysis"] is False and frozen["added_after_analysis_reason"] is None and frozen["format_version"] == FORMAT_VERSION
    assert frozen["history"] == history_fingerprint(logs, cutoff)
    assert frozen["reviews_after_cutoff_in_source"] == sum(review.time_ms > cutoff for log in logs.values() for review in log) > 0
    assert frozen["scoring"] == SCORING and frozen["scoring"] is not SCORING and frozen["rule_constants"] == RULE_CONSTANTS
    assert frozen["source"] == SOURCE and {key: frozen[key] for key in METADATA} == METADATA


def training_y(logs, cutoff, name):
    """The outcomes of a condition's training targets, in their order."""
    targets = built(logs)[2]
    before = targets["time_ms"] <= cutoff
    train = targets[before & targets["inter"]] if CONDITIONS[name].train_on == TRAIN_INTER else targets[before]
    return train["y"].to_numpy()


def test_freeze_with_several_seeds_keeps_the_proposed_models_lowest_training_loss_and_fits_its_rival_once():
    logs = synthetic_logs()
    cutoff = middle_cutoff(logs)
    runner = SeedQualityRunner(logs, {5: 0.4, 6: 0.9, 7: 0.2})
    frozen = freeze(logs, cutoff, runner, seed=4, fit_seeds=4)
    assert FROZEN_SELECTED == FROZEN_CONDITIONS[0] == "C4"
    assert [(model, seed) for model, seed, _ in runner.fits] == [(7, 4), (7, 5), (7, 6), (7, 7), (6, 4)]
    selected = frozen["conditions"]["C4"]
    assert selected["seed"] == 6 and selected["seeds_tried"] == [4, 5, 6, 7]
    assert selected["parameters"][:3] == [7.0, 6.0, 3.0]
    # The loss recorded is the research package's log loss of the chosen fit on the targets it was trained on.
    y = training_y(logs, cutoff, "C4")
    oracle = np.where(y == 1, 0.99, 0.01)
    assert selected["training_loss"] == pytest.approx(log_loss(y, 0.9 * oracle + 0.1 * 0.5), abs=1e-12)
    rival = frozen["conditions"]["C1"]
    assert rival["seed"] == 4 and rival["seeds_tried"] == [4]
    assert rival["training_loss"] == pytest.approx(log_loss(training_y(logs, cutoff, "C1"), np.full(len(training_y(logs, cutoff, "C1")), 0.5)), abs=1e-12)
    frozen_validate(json.loads(json.dumps(frozen)))


def test_a_tie_in_training_loss_goes_to_the_lowest_seed():
    logs = synthetic_logs()
    runner = SeedQualityRunner(logs, {3: 0.5, 2: 0.5, 4: 0.1})
    assert freeze(logs, middle_cutoff(logs), runner, fit_seeds=4)["conditions"]["C4"]["seed"] == 2


def test_a_seed_that_falls_back_is_never_chosen_and_all_falling_back_is_an_error():
    logs = synthetic_logs()
    # Seed 2 would be best, but fell back; the rival's seed 1 trains.
    runner = SeedQualityRunner(logs, {2: 0.9, 3: 0.3}, fallback_seeds={2})
    frozen = freeze(logs, middle_cutoff(logs), runner, fit_seeds=3)
    assert frozen["conditions"]["C4"]["seed"] == 3 and frozen["conditions"]["C4"]["seeds_tried"] == [1, 2, 3]
    with pytest.raises(FallbackError, match="C4"):
        freeze(logs, middle_cutoff(logs), SeedQualityRunner(logs, {}, fallback_seeds={1, 2}), fit_seeds=2)


def test_a_file_added_after_analysis_says_so_with_its_reason_and_the_report_leads_with_it():
    logs = synthetic_logs()
    reason = "test-reason: selected after looking at this very snapshot"
    frozen = freeze(logs, middle_cutoff(logs), added_after_analysis=reason)
    assert frozen["added_after_analysis"] is True and frozen["added_after_analysis_reason"] == reason
    frozen_validate(frozen)
    report = score(frozen, logs)
    assert report["added_after_analysis"] is True and report["added_after_analysis_reason"] == reason
    markdown = forward_markdown({**report, "notes": []}, "test-title")
    assert reason in markdown and markdown.index(reason) < markdown.index("## Verdicts")
    assert markdown.splitlines()[0] != forward_markdown({**score(freeze(logs, middle_cutoff(logs)), logs), "notes": []}, "test-title").splitlines()[0]
    plain = score(freeze(logs, middle_cutoff(logs)), logs)
    assert plain["added_after_analysis"] is False and plain["added_after_analysis_reason"] is None


def as_format_1(frozen):
    """A format-2 file in the shape format 1 had: one top-level seed, no per-condition seeds or losses, no post-hoc marker."""
    old = copy.deepcopy(frozen)
    old["format_version"] = 1
    old["seed"] = frozen["conditions"]["C4"]["seed"]
    for key in ("added_after_analysis", "added_after_analysis_reason"):
        del old[key]
    for condition in old["conditions"].values():
        for key in ("seed", "seeds_tried", "training_loss"):
            del condition[key]
    return old


def test_a_file_of_format_1_still_validates_and_scores_as_it_did():
    logs = synthetic_logs()
    frozen = freeze(logs, middle_cutoff(logs))
    old = as_format_1(frozen)
    frozen_validate(old)
    assert frozen_seeds(old) == {name: 1 for name in FROZEN_CONDITIONS}
    new_report, old_report = score(frozen, logs, VaryingRunner()), score(old, logs, VaryingRunner())
    for key in ("targets", "recall", "metrics", "comparisons", "calibration", "verdicts", "window", "interim"):
        assert old_report[key] == new_report[key], key
    assert old_report["added_after_analysis"] is False
    broken = copy.deepcopy(old)
    broken["added_after_analysis"] = True
    with pytest.raises(ForwardError, match="unknown keys"):
        frozen_validate(broken)


DATA = Path(__file__).resolve().parent / "data"
# The pre-registered file's SHA-256. It is never rewritten, apart from the two edits to its `source.path` that DESIGN.md section 11 records: a change here means the file was modified.
PRE_REGISTERED_SHA256 = "57677f9f22f28201fa29af6c25e278a9ed7f5a409b5ee7fecab2dcb5d77c8f9a"


def test_the_pre_registered_file_is_byte_for_byte_the_one_committed():
    path = Path(__file__).resolve().parents[1] / "frozen" / "owner-2026-11-10.json"
    assert hashlib.sha256(path.read_bytes()).hexdigest() == PRE_REGISTERED_SHA256


def apply_change(frozen, change):
    *parents, last = change["path"]
    target = frozen
    for key in parents:
        target = target[key]
    if change.get("delete"):
        del target[last]
    else:
        target[last] = change["value"]


def test_the_shared_format_2_sample_validates_and_each_listed_change_is_refused():
    # The core's frozen-file reader checks the same sample and changes (core/tests/model_source.rs).
    sample = json.loads((DATA / "frozen-format-2-sample.json").read_text())
    frozen_validate(sample)
    assert frozen_seeds(sample) == {"C1": 1, "C4": 1}
    changes = json.loads((DATA / "frozen-format-2-refused.json").read_text())["refused"]
    assert changes
    for change in changes:
        broken = copy.deepcopy(sample)
        apply_change(broken, change)
        with pytest.raises(ForwardError):
            frozen_validate(broken)


def test_the_committed_pre_registered_file_validates():
    path = Path(__file__).resolve().parents[1] / "frozen" / "owner-2026-11-10.json"
    frozen = json.loads(path.read_text())
    assert frozen["format_version"] == 1
    frozen_validate(frozen)
    assert frozen_seeds(frozen) == {"C1": 1, "C4": 1}


def test_a_fallback_fit_is_an_error():
    logs = synthetic_logs()
    runner = SizedRunner()
    runner.fallback = "initial-only"
    with pytest.raises(FallbackError, match="initial-only"):
        freeze(logs, middle_cutoff(logs), runner)


def test_a_cutoff_before_any_target_is_refused():
    logs = synthetic_logs()
    with pytest.raises(ForwardError, match="no training target"):
        freeze(logs, int(built(logs)[2]["time_ms"].min()) - 1)


def test_freeze_validates_what_it_is_about_to_write():
    logs = synthetic_logs()
    with pytest.raises(ForwardError, match="parameters"):
        freeze(logs, middle_cutoff(logs), FakeRunner())


def test_history_fingerprint_covers_every_row_up_to_the_cutoff_by_id_card_grade_kind_and_zero_factor():
    logs = {1: [learn(1000), rev(2000), rev(3000)], 2: [learn(1500), set_due(1700)]}
    assert history_fingerprint(logs, 2000) == {"graded_reviews": 3, "rows": 4, "sha256": hashlib.sha256(b"1000,1,3,0,1\n1500,2,3,0,1\n1700,2,0,4,0\n2000,1,3,1,0\n").hexdigest()}
    rewritten = {card: [replace(review, taken_ms=review.taken_ms + 1, factor=review.factor and review.factor + 100) for review in log] for card, log in logs.items()}
    assert history_fingerprint(rewritten, 2000) == history_fingerprint(logs, 2000)
    zeroed = {**logs, 1: [logs[1][0], replace(logs[1][1], factor=0), logs[1][2]]}
    assert history_fingerprint(zeroed, 2000)["sha256"] != history_fingerprint(logs, 2000)["sha256"]
    without_ungraded = {**logs, 2: logs[2][:1]}
    assert history_fingerprint(without_ungraded, 2000)["sha256"] != history_fingerprint(logs, 2000)["sha256"]


def test_scoring_refuses_a_collection_whose_history_up_to_the_cutoff_differs():
    logs = synthetic_logs()
    cutoff = middle_cutoff(logs)
    frozen = freeze(logs, cutoff)
    graded, rows = frozen["history"]["graded_reviews"], frozen["history"]["rows"]
    card = min(logs)
    regraded = {**logs, card: [replace(logs[card][0], rating=2), *logs[card][1:]]}
    added = {**logs, 5: [rev(cutoff - 1)]}
    removed = {**logs, card: logs[card][1:]}
    ungraded = {**logs, 5: [set_due(cutoff - 1)]}
    for changed, changed_graded, changed_rows in ((regraded, graded, rows), (added, graded + 1, rows + 1), (removed, graded - 1, rows - 1), (ungraded, graded, rows + 1)):
        with pytest.raises(ForwardError, match=f"{graded} graded of {rows}.*{changed_graded} graded of {changed_rows}.*{SOURCE['path']}"):
            score(frozen, changed)


def test_scoring_accepts_later_reviews_and_changes_to_columns_outside_the_fingerprint():
    logs = synthetic_logs()
    frozen = freeze(logs, middle_cutoff(logs))
    last = max(review.time_ms for log in logs.values() for review in log)
    later = {card: [replace(review, taken_ms=review.taken_ms + 1, factor=review.factor and review.factor + 100) for review in log] for card, log in logs.items()}
    later[5] = [learn(last + DAY_MS), rev(last + 2 * DAY_MS)]
    assert score(frozen, later)["targets"]["all"] == score(frozen, logs)["targets"]["all"] + 1


def test_scoring_predicts_only_targets_after_the_cutoff_from_the_frozen_parameters_and_true_histories():
    logs = synthetic_logs()
    cutoff = middle_cutoff(logs)
    instances, gaps, targets = built(logs)
    frozen = freeze(logs, cutoff)
    runner = SizedRunner()
    report = score(frozen, logs, runner)
    after = targets[targets["time_ms"] > cutoff]
    spanning = set(after["instance"]) & set(targets.loc[targets["time_ms"] <= cutoff, "instance"])
    assert spanning
    assert runner.fits == []
    assert len(runner.predicts) == len(FROZEN_CONDITIONS)
    for (parameters, items), name in zip(runner.predicts, sorted(frozen["conditions"])):
        assert parameters == frozen["conditions"][name]["parameters"]
        assert [time_ms for *_, time_ms in items["prefixes"]] == after["time_ms"].tolist()
        for card in items["cards"]:
            assert [gap for _, gap in card["reviews"]] == gaps[card["card_id"]][frozen["conditions"][name]["gap_kind"]][: len(card["reviews"])]
        sent = {card["card_id"]: len(card["reviews"]) for card in items["cards"]}
        # A run that began before the cutoff is predicted from its reviews on both sides of it.
        assert all(instances[instance].reviews[0].time_ms <= cutoff and sent[instance] >= 2 for instance in spanning)
    assert report["targets"] == {"all": len(after), "inter": int(after["inter"].sum())}
    assert report["interim"] and report["retrospective"]


def test_scoring_with_nothing_after_the_cutoff_is_refused():
    logs = synthetic_logs()
    last = max(review.time_ms for log in logs.values() for review in log)
    with pytest.raises(ForwardError, match="after the cutoff"):
        score(freeze(logs, last), logs)


def test_moving_average_matches_the_backtest_on_the_same_history():
    logs = synthetic_logs()
    backtest = backtest_run(logs, {}, {}, NEXT_DAY_AT_S, [], [1], n_folds=5, session_gap_ms=SESSION_GAP_MS, runner=FakeRunner())
    cutoff = backtest.boundaries[0]
    scored = frozen_predictions(freeze(logs, cutoff), logs, {}, {}, SESSION_GAP_MS, SizedRunner())
    predictions = scored.predictions
    ours = predictions[predictions["condition"] == BASELINE_MOVING_INTER].set_index("target_id")["p"]
    theirs = backtest.predictions[backtest.predictions["condition"] == BASELINE_MOVING_INTER].set_index("target_id")["p"]
    assert len(ours) == (scored.targets["time_ms"] > cutoff).sum() > 0
    assert ours.tolist() == theirs.reindex(ours.index).tolist()
    assert scored.targets.set_index("target_id").loc[ours.index, "time_ms"].tolist() == backtest.targets.set_index("target_id").loc[ours.index, "time_ms"].tolist()


def test_the_window_closes_at_the_target_that_meets_the_stopping_rule_whatever_comes_later():
    logs = synthetic_logs()
    frozen = freeze(logs, middle_cutoff(logs))
    available = inter_after(frozen, logs)
    early = copy.deepcopy(frozen)
    early["scoring"]["verdict_min_inter"] = available - 5
    report = score(early, logs)
    targets = built(logs)[2]
    after = targets[targets["time_ms"] > frozen["cutoff_ms"]]
    closing = after[after["inter"]].iloc[available - 6]
    assert not report["interim"] and report["targets"]["inter"] == available - 5
    assert report["window"]["end_ms"] == int(closing["time_ms"])
    assert report["targets"]["all"] == int((after["time_ms"] <= closing["time_ms"]).sum())
    assert report["window"]["ignored_after_window"] == len(after) - report["targets"]["all"] > 0
    last = max(review.time_ms for log in logs.values() for review in log)
    longer = {**logs, 5: [learn(last + DAY_MS), rev(last + 2 * DAY_MS), rev(last + 5 * DAY_MS)]}
    later_report = score(early, longer)
    assert later_report["window"]["ignored_after_window"] == report["window"]["ignored_after_window"] + 2
    for key in ("targets", "metrics", "comparisons", "calibration", "verdicts"):
        assert later_report[key] == report[key], key


def test_too_few_interday_targets_make_every_verdict_interim():
    logs = synthetic_logs()
    frozen = freeze(logs, middle_cutoff(logs))
    met = score(final(frozen, logs), logs, VaryingRunner())
    assert not met["interim"] and met["window"]["ignored_after_window"] == 0
    assert {item["verdict"] for item in met["verdicts"].values()} <= {VERDICT_PASS, VERDICT_FAIL, VERDICT_INCONCLUSIVE, VERDICT_INSUFFICIENT}
    short = final(frozen, logs)
    short["scoring"]["verdict_min_inter"] += 1
    unmet = score(short, logs, VaryingRunner())
    assert unmet["interim"] and unmet["window"]["end_ms"] is None
    assert {item["verdict"] for item in unmet["verdicts"].values()} == {VERDICT_INTERIM}
    assert unmet["targets"] == met["targets"] and unmet["metrics"] == met["metrics"]


@pytest.mark.parametrize(
    ("gap", "low", "high", "verdict", "inconclusive"),
    [
        (0.03, 0.02, 0.04, VERDICT_PASS, True),
        (-0.03, -0.035, -0.025, VERDICT_PASS, True),
        (0.0301, 0.029, 0.031, VERDICT_FAIL, True),
        (-0.0301, -0.031, -0.029, VERDICT_FAIL, True),
        (0.01, -0.02, 0.02, VERDICT_PASS, False),
        (0.05, 0.04, 0.06, VERDICT_FAIL, False),
        (-0.05, -0.06, -0.04, VERDICT_FAIL, False),
        (0.0, -0.05, 0.05, VERDICT_PASS, True),
    ],
)
def test_band_verdict_against_the_tolerance_and_its_interval(gap, low, high, verdict, inconclusive):
    assert verdict_band(gap, low, high, tolerance=0.03) == (verdict, inconclusive)


def test_calibration_bands_partition_predictions_and_mark_well_populated_bands():
    scoring = {**SCORING, "band_min_n": 3, "n_resamples": 50}
    p = np.array([0.0, 0.2, 0.49, 0.5, 0.97, 1.0, 1.0])
    y = np.array([0, 1, 0, 1, 1, 1, 0])
    rows = calibration_bands(y, p, np.array([1, 2, 3, 4, 5, 5, 5]), scoring)
    assert rows[0]["band"] == "0 to 0.5" and rows[-1]["band"] == "0.95 to 1" and len(rows) == len(SCORING["band_edges"]) - 1
    assert [row["n"] for row in rows] == [3, 1, 0, 0, 0, 0, 0, 3]
    assert [row["clusters"] for row in rows] == [3, 1, 0, 0, 0, 0, 0, 1]
    assert [row["well_populated"] for row in rows] == [True, False, False, False, False, False, False, True]
    first = rows[0]
    assert first["observed"] == pytest.approx(1 / 3) and first["predicted"] == pytest.approx(0.23)
    assert first["gap"] == pytest.approx(first["observed"] - first["predicted"]) and first["gap_low"] <= first["gap"] <= first["gap_high"]
    assert (first["verdict"], first["inconclusive"]) == verdict_band(first["gap"], first["gap_low"], first["gap_high"], SCORING["tolerance"])
    assert rows[2]["verdict"] is None and rows[2]["inconclusive"] is None and rows[2]["observed"] is None
    # One card alone gives no interval, so its band can neither pass nor be conclusive.
    for single in (rows[1], rows[-1]):
        assert single["gap"] is not None and single["gap_low"] is None and single["gap_high"] is None and single["verdict"] is None and single["inconclusive"] is True


def band(well_populated, verdict, inconclusive=False, name="b"):
    return {"band": name, "n": 1, "well_populated": well_populated, "verdict": verdict, "inconclusive": inconclusive}


def test_item_2_judges_only_well_populated_bands():
    assert verdict_item_2([band(True, VERDICT_PASS), band(False, VERDICT_FAIL)])["verdict"] == VERDICT_PASS
    failed = verdict_item_2([band(True, VERDICT_PASS, name="a"), band(True, VERDICT_FAIL, name="b"), band(True, VERDICT_PASS, True, name="c")])
    assert failed["verdict"] == VERDICT_FAIL and failed["bands_failed"] == ["b"] and failed["bands_inconclusive"] == ["c"]
    assert verdict_item_2([band(True, VERDICT_PASS), band(True, None, True)])["verdict"] == VERDICT_INCONCLUSIVE
    assert verdict_item_2([band(True, VERDICT_FAIL), band(True, None, True)])["verdict"] == VERDICT_FAIL
    assert verdict_item_2([band(False, VERDICT_PASS), {**band(False, None), "n": 0}])["verdict"] == VERDICT_INSUFFICIENT


@pytest.mark.parametrize(("low", "high", "outcome"), [(-0.02, -0.001, OUTCOME_BETTER), (0.001, 0.02, OUTCOME_WORSE), (-0.01, 0.01, OUTCOME_INDISTINGUISHABLE), (-0.01, 0.0, OUTCOME_INDISTINGUISHABLE), (None, None, OUTCOME_INDISTINGUISHABLE)])
def test_comparison_outcome_follows_its_interval(low, high, outcome):
    assert outcome_comparison(low, high) == outcome


def test_item_1_passes_only_if_every_comparison_is_better_and_fails_if_any_is_worse():
    def rows(*outcomes):
        return [{"a": "C4", "b": f"R{index}", "outcome": outcome} for index, outcome in enumerate(outcomes)]

    assert verdict_item_1(rows(OUTCOME_BETTER, OUTCOME_BETTER))["verdict"] == VERDICT_PASS
    assert verdict_item_1(rows(OUTCOME_BETTER, OUTCOME_INDISTINGUISHABLE))["verdict"] == VERDICT_INCONCLUSIVE
    assert verdict_item_1(rows(OUTCOME_WORSE, OUTCOME_BETTER))["verdict"] == VERDICT_FAIL
    assert verdict_item_1(rows(OUTCOME_WORSE, OUTCOME_INDISTINGUISHABLE))["verdict"] == VERDICT_FAIL


def test_a_model_that_predicts_better_and_is_calibrated_passes_both_items():
    logs = synthetic_logs()
    frozen = freeze(logs, middle_cutoff(logs))
    report = score(final(frozen, logs, band_min_n=5), logs, OracleRunner(logs))
    assert [row["outcome"] for row in report["comparisons"]] == [OUTCOME_BETTER, OUTCOME_BETTER]
    assert report["verdicts"]["item_1"]["verdict"] == VERDICT_PASS
    assert report["verdicts"]["item_2"]["verdict"] == VERDICT_PASS and report["verdicts"]["item_2"]["bands_judged"]


def test_the_scoring_rules_are_taken_from_the_frozen_file():
    logs = synthetic_logs()
    frozen = final(freeze(logs, middle_cutoff(logs)), logs)
    report = score(frozen, logs, VaryingRunner())
    assert report["scoring"] == frozen["scoring"]
    assert report["verdicts"]["item_2"]["verdict"] == VERDICT_INSUFFICIENT
    lenient = copy.deepcopy(frozen)
    lenient["scoring"].update(band_min_n=1, tolerance=0.99)
    assert score(lenient, logs, VaryingRunner())["verdicts"]["item_2"]["verdict"] != VERDICT_INSUFFICIENT
    reseeded = copy.deepcopy(frozen)
    reseeded["scoring"]["bootstrap_seed"] += 1
    assert score(reseeded, logs, VaryingRunner())["comparisons"][0]["low"] != report["comparisons"][0]["low"]
    assert [(row["a"], row["b"], row["set"]) for row in report["comparisons"]] == [tuple(entry) for entry in SCORING["comparisons"]]


def mutate(path, value):
    def change(frozen):
        *parents, last = path
        target = frozen
        for key in parents:
            target = target[key]
        if value is DELETE:
            del target[last]
        else:
            target[last] = value

    return change


DELETE = object()


@pytest.mark.parametrize(
    ("change", "message"),
    [
        (mutate(["extra"], 1), "unknown keys"),
        (mutate(["conditions", "C4", "seed"], DELETE), "lacks"),
        (mutate(["conditions", "C4", "seed"], True), "seed"),
        (mutate(["history", "sha256"], "xyz"), "sha256"),
        (mutate(["next_day_at_s"], NEXT_DAY_AT_S + 3600), "rollover"),
        (mutate(["conditions", "C3"], {}), "conditions"),
        (mutate(["conditions", "C4", "gap_kind"], "anki"), "C4"),
        (mutate(["conditions", "C1", "parameters"], [0.5] * 34), "parameters"),
        (mutate(["conditions", "C4", "parameters", 0], float("nan")), "parameters"),
        (mutate(["scoring", "band_min_m"], 1), "unknown keys"),
        (mutate(["scoring", "tolerance"], DELETE), "lacks"),
        (mutate(["scoring", "tolerance"], "0.03"), "tolerance"),
        (mutate(["scoring", "band_edges"], [0.0, 0.6, 0.5, 1.0]), "band_edges"),
        (mutate(["scoring", "band_edges"], [0.0, 0.5, 0.9]), "band_edges"),
        (mutate(["scoring", "band_edges"], [0.1, 0.5, 1.0]), "band_edges"),
        (mutate(["scoring", "comparisons"], [["C4", "C3", "inter"]]), "comparison"),
        (mutate(["scoring", "comparisons"], [["C4", "C1", "everything"]]), "comparison"),
        (mutate(["scoring", "comparisons"], []), "comparison"),
        (mutate(["scoring", "calibrated"], "C7"), "calibrated"),
        (mutate(["scoring", "calibration_set"], "some"), "calibration_set"),
        (mutate(["scoring", "cluster_column"], "session"), "cluster_column"),
        (mutate(["scoring", "verdict_min_inter"], 0), "verdict_min_inter"),
        (mutate(["scoring", "n_resamples"], 1.5), "n_resamples"),
        (mutate(["rule_constants", "clip"], 1e-7), "rule constants"),
        (mutate(["seed"], 1), "unknown keys"),
        (mutate(["conditions", "C4", "seeds_tried"], [2, 3]), "seeds_tried"),
        (mutate(["conditions", "C4", "seeds_tried"], [1, 1]), "seeds_tried"),
        (mutate(["conditions", "C1", "training_loss"], -0.5), "training_loss"),
        (mutate(["conditions", "C1", "training_loss"], float("nan")), "training_loss"),
        (mutate(["added_after_analysis"], True), "reason"),
        (mutate(["added_after_analysis_reason"], "why"), "reason"),
        (mutate(["added_after_analysis"], "yes"), "added_after_analysis"),
    ],
)
def test_a_malformed_frozen_file_is_refused(change, message):
    logs = synthetic_logs()
    frozen = freeze(logs, middle_cutoff(logs))
    frozen_validate(frozen)
    broken = copy.deepcopy(frozen)
    change(broken)
    with pytest.raises(ForwardError, match=message):
        frozen_validate(broken)


def test_the_format_version_is_checked_before_anything_else():
    with pytest.raises(ForwardError, match="format version 3"):
        frozen_validate({"format_version": 3})
    with pytest.raises(ForwardError, match="format version None"):
        frozen_validate({"cutoff_ms": "soon"})


@pytest.mark.parametrize("value", [float("nan"), float("inf"), 1.2, -0.1])
def test_a_prediction_that_is_not_a_probability_is_an_error(value):
    logs = synthetic_logs()
    frozen = freeze(logs, middle_cutoff(logs))
    with pytest.raises(ValueError, match="not probabilities"):
        score(frozen, logs, BrokenRunner(value))


def test_a_missing_prediction_is_an_error_not_a_dropped_row():
    p = pd.Series([0.5, 0.6], index=[3, 4])
    assert probabilities_for(p, [4, 3]).tolist() == [0.6, 0.5]
    with pytest.raises(ValueError, match="missing"):
        probabilities_for(p, [3, 5])


def test_the_report_is_strict_json_with_null_for_undefined_values():
    logs = synthetic_logs()
    report = score(freeze(logs, middle_cutoff(logs)), logs, VaryingRunner())
    text = json.dumps(report, allow_nan=False)
    assert "null" in text and json.loads(text) == report


def test_report_metrics_cover_the_compared_conditions_on_inter_and_the_calibrated_one_on_all():
    logs = synthetic_logs()
    report = score(freeze(logs, middle_cutoff(logs)), logs, VaryingRunner())
    assert [row["condition"] for row in report["metrics"]["inter"]] == ["B2i", "C1", "C4"]
    assert [row["condition"] for row in report["metrics"]["all"]] == ["C4"]
    assert all(row["n"] == report["targets"]["inter"] for row in report["metrics"]["inter"])
    assert report["calibration"]["judged"]["set"] == "all" and report["calibration"]["information"]["set"] == "inter"
    assert sum(row["n"] for row in report["calibration"]["judged"]["bands"]) == report["targets"]["all"]
    assert sum(row["n"] for row in report["calibration"]["information"]["bands"]) == report["targets"]["inter"]
    assert all("meets_practical_bar" in row and "real" not in row for row in report["comparisons"])


def test_scoring_uses_the_frozen_day_phase_whatever_the_collection_now_says():
    logs = synthetic_logs()
    special_start = special_log()[0].time_ms
    frozen = freeze(logs, special_start - 1)
    last = max(review.time_ms for log in logs.values() for review in log)
    # A rollover an hour earlier moves the special card's first two answers onto the same Anki day.
    shifted = built(logs, next_day_at_after(last, 0, 300))[2]
    frozen_phase = built(logs)[2]
    assert shifted.loc[shifted["card_id"] == SPECIAL_CARD, "inter"].tolist() != frozen_phase.loc[frozen_phase["card_id"] == SPECIAL_CARD, "inter"].tolist()
    scored = frozen_predictions(frozen, logs, {}, {}, SESSION_GAP_MS, SizedRunner())
    assert scored.targets.drop(columns="fold").equals(frozen_phase)


@pytest.mark.slow
def test_freeze_and_score_through_the_real_driver():
    if not DRIVER_BINARY.exists():
        pytest.fail(f"{DRIVER_BINARY} is not built")
    driver = FsrsDriver(DRIVER_BINARY, run_subprocess)
    logs = synthetic_logs(n_cards=300)
    cutoff = middle_cutoff(logs)
    frozen = freeze(logs, cutoff, driver)
    assert freeze(logs, cutoff, driver)["conditions"] == frozen["conditions"]
    loaded = json.loads(json.dumps(frozen))
    assert loaded["conditions"] == frozen["conditions"]
    report = score(final(loaded, logs), logs, driver)
    assert report == score(final(frozen, logs), logs, driver)
    assert not report["interim"] and report["targets"]["inter"] == inter_after(frozen, logs)
    assert all(0 < row["log_loss"] < 1 for rows in report["metrics"].values() for row in rows)


def test_a_single_cluster_gives_no_interval_so_nothing_can_pass():
    logs = synthetic_logs()
    frozen = freeze(logs, middle_cutoff(logs))
    # No deck is known for any card here, so clustering by deck puts every review in one cluster.
    report = score(final(frozen, logs, cluster_column="deck_id", band_min_n=1), logs, OracleRunner(logs))
    assert all(row["clusters"] == 1 and row["low"] is None and row["high"] is None and row["outcome"] == OUTCOME_INDISTINGUISHABLE for row in report["comparisons"])
    assert report["verdicts"]["item_1"]["verdict"] == VERDICT_INCONCLUSIVE
    assert all(row["verdict"] is None for row in report["calibration"]["judged"]["bands"])
    assert report["verdicts"]["item_2"]["verdict"] == VERDICT_INCONCLUSIVE
