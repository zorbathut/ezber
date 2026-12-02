import math

import numpy as np
import pytest

from shuhari_research.metrics import CLIP, auc, calibration_table, clip_counts, log_loss, log_loss_each, rmse_bins, rmse_bins_keys


def test_log_loss_matches_hand_computation():
    y = np.array([1, 0, 1])
    p = np.array([0.9, 0.2, 0.5])
    expected = -(math.log(0.9) + math.log(0.8) + math.log(0.5)) / 3
    assert log_loss(y, p) == pytest.approx(expected)
    assert log_loss_each(y, p).tolist() == pytest.approx([-math.log(0.9), -math.log(0.8), -math.log(0.5)])


def test_log_loss_clips_certain_predictions_instead_of_going_infinite():
    y = np.array([0, 1])
    p = np.array([1.0, 0.0])
    assert log_loss(y, p) == pytest.approx(-math.log(CLIP))


def test_clip_counts_reports_predictions_at_the_clip_and_their_failures():
    y = np.array([0, 1, 1, 0])
    p = np.array([1.0, 1.0, 0.5, 0.0])
    assert clip_counts(y, p) == {"at_upper": 2, "at_upper_failed": 1, "at_lower": 1, "at_lower_recalled": 0}


def test_auc_handles_ties():
    y = np.array([0, 1, 0, 1])
    p = np.array([0.5, 0.5, 0.2, 0.9])
    # Pairs (positive, negative): (0.5,0.5)=tie .5, (0.5,0.2)=1, (0.9,0.5)=1, (0.9,0.2)=1 -> 3.5/4
    assert auc(y, p) == pytest.approx(0.875)


def test_auc_is_nan_when_only_one_outcome_is_present():
    assert math.isnan(auc(np.array([1, 1]), np.array([0.3, 0.6])))


def test_rmse_bin_edges_follow_the_benchmark():
    keys = rmse_bins_keys(anki_days=np.array([0, 1, 3, 4, 13, 14]), n_inter=np.array([1, 2, 3, 4, 6, 7]), lapses=np.array([0, 1, 2, 2, 3, 6]))
    assert keys[0].tolist() == [0.0, 2.48, 2.48, 8.98, 8.98, 32.5]
    assert keys[1].tolist() == [2, 4, 4, 7, 7, 13]
    assert keys[2].tolist() == [0, 2, 3, 3, 5, 9]


def test_rmse_bins_matches_hand_computation():
    y = np.array([1, 0, 1, 0])
    p = np.array([0.8, 0.6, 0.9, 0.5])
    anki_days = np.array([1, 3, 5, 1])
    n_inter = np.array([2, 3, 2, 2])
    lapses = np.array([0, 0, 0, 1])
    # Bin A holds rows 0 and 1 (mean y .5, mean p .7, weight 2); rows 2 and 3 are alone in their bins.
    expected = math.sqrt((2 * 0.2**2 + 1 * 0.1**2 + 1 * 0.5**2) / 4)
    assert rmse_bins(y, p, anki_days, n_inter, lapses) == pytest.approx(expected)


def test_calibration_table_buckets_by_exact_elapsed_time():
    y = np.array([1, 0, 1, 1])
    p = np.array([0.9, 0.7, 0.6, 0.8])
    days = np.array([5 / 1440, 5 / 1440, 2.0, 45.0])
    table = calibration_table(y, p, days)
    rows = {row["bucket"]: row for row in table}
    assert rows["under 10 min"]["n"] == 2
    assert rows["under 10 min"]["observed"] == pytest.approx(0.5)
    assert rows["under 10 min"]["predicted"] == pytest.approx(0.8)
    assert rows["1 to 3 days"]["n"] == 1 and rows["over 30 days"]["n"] == 1
    assert [row["bucket"] for row in table] == ["under 10 min", "10 min to 1 hour", "1 hour to 1 day", "1 to 3 days", "3 to 30 days", "over 30 days"]
