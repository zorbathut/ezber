import numpy as np
import pandas as pd
import pytest

from shuhari_research.analysis_compare import cluster_bootstrap_mean, condition_metrics, paired_difference


def make(n=4000, seed=0):
    rng = np.random.default_rng(seed)
    truth = rng.uniform(0.3, 0.95, n)
    y = (rng.uniform(size=n) < truth).astype(int)
    targets = pd.DataFrame({"target_id": np.arange(n), "y": y, "fold": np.where(np.arange(n) < n // 6, -1, 0), "card_id": rng.integers(0, 200, n), "anki_days": rng.integers(0, 10, n), "n_inter": rng.integers(1, 8, n), "lapses": rng.integers(0, 3, n)})
    tested = targets.loc[targets["fold"] >= 0, "target_id"].to_numpy()

    def predictions(name, p, seed_id=1):
        return pd.DataFrame({"condition": name, "seed": seed_id, "target_id": tested, "fold": 0, "p": p[tested], "fallback": "none"})

    return targets, truth, predictions


def test_identical_predictions_have_zero_difference():
    targets, truth, predictions = make()
    table = pd.concat([predictions("A", truth), predictions("B", truth)])
    row = paired_difference(targets, table, "A", "B", pd.Series(True, index=targets.index), "card_id", n_resamples=200, seed=1)
    assert (row["difference"], row["low"], row["high"], row["real"]) == (0.0, 0.0, 0.0, False)


def test_a_clearly_better_model_is_reported_as_real_and_negative():
    targets, truth, predictions = make()
    table = pd.concat([predictions("good", truth), predictions("flat", np.full(len(truth), targets["y"].mean()))])
    row = paired_difference(targets, table, "good", "flat", pd.Series(True, index=targets.index), "card_id", n_resamples=500, seed=1)
    assert row["difference"] < -0.01 and row["high"] < 0 and row["real"]
    assert row["n"] == (targets["fold"] >= 0).sum()


def test_a_tiny_difference_is_not_real_even_if_its_interval_excludes_zero():
    targets, truth, predictions = make(n=120_000)
    table = pd.concat([predictions("A", truth), predictions("B", np.clip(truth + 0.022, 0, 1))])
    row = paired_difference(targets, table, "A", "B", pd.Series(True, index=targets.index), "card_id", n_resamples=500, seed=1)
    assert row["high"] < 0 and abs(row["difference"]) < 0.003 and not row["real"]


def test_differences_average_over_seeds_and_respect_the_mask():
    targets, truth, predictions = make()
    worse = np.clip(truth - 0.2, 0.01, 1)
    table = pd.concat([predictions("A", truth, 1), predictions("A", worse, 2), predictions("B", truth, 1)])
    mask = targets["anki_days"] >= 5
    row = paired_difference(targets, table, "A", "B", mask, "card_id", n_resamples=200, seed=1)
    assert row["n"] == (mask & (targets["fold"] >= 0)).sum()
    only_worse = paired_difference(targets, pd.concat([predictions("A", worse, 2), predictions("B", truth, 1)]), "A", "B", mask, "card_id", n_resamples=200, seed=1)
    assert row["difference"] == pytest.approx(only_worse["difference"] / 2)


def test_bootstrap_is_reproducible_and_widens_when_clusters_are_few():
    rng = np.random.default_rng(3)
    values = rng.normal(0.1, 1.0, 2000) + np.repeat(rng.normal(0, 1.0, 20), 100)
    many = cluster_bootstrap_mean(values, np.arange(2000), n_resamples=1000, seed=7)
    few = cluster_bootstrap_mean(values, np.repeat(np.arange(20), 100), n_resamples=1000, seed=7)
    assert many == cluster_bootstrap_mean(values, np.arange(2000), n_resamples=1000, seed=7)
    assert (few[2] - few[1]) > 3 * (many[2] - many[1])
    assert many[1] < many[0] < many[2]


def test_condition_metrics_reports_seed_spread_and_certain_failures():
    targets, truth, predictions = make()
    certain = truth.copy()
    certain[targets.index[targets["fold"] >= 0][:10]] = 1.0
    table = pd.concat([predictions("A", truth, 1), predictions("A", certain, 2)])
    row = condition_metrics(targets, table, "A", pd.Series(True, index=targets.index))
    assert row["seeds"] == 2 and row["n"] == (targets["fold"] >= 0).sum()
    assert row["log_loss_seed_min"] <= row["log_loss"] <= row["log_loss_seed_max"]
    assert row["at_upper"] == 5.0 and 0 <= row["near_certain_failed"] <= row["near_certain"]


def test_missing_predictions_are_an_error():
    targets, truth, predictions = make()
    table = predictions("A", truth).iloc[5:]
    with pytest.raises(ValueError, match="missing predictions"):
        condition_metrics(targets, table, "A", pd.Series(True, index=targets.index))
