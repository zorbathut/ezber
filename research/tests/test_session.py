import numpy as np
import pytest

from shuhari_research.session import session_ids

MIN = 60_000


def test_gap_at_or_below_threshold_stays_in_the_session():
    times = np.array([0, 10 * MIN, 40 * MIN, 40 * MIN + 1, 71 * MIN + 1])
    assert session_ids(times, gap_ms=30 * MIN).tolist() == [0, 0, 0, 0, 1]


def test_gap_above_threshold_starts_a_session():
    times = np.array([0, 30 * MIN + 1, 30 * MIN + 2])
    assert session_ids(times, gap_ms=30 * MIN).tolist() == [0, 1, 1]


def test_session_ids_rejects_unsorted_times():
    with pytest.raises(ValueError):
        session_ids(np.array([5, 1]), gap_ms=30 * MIN)
