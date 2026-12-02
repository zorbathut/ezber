import math

import numpy as np
import pytest

from shuhari_research.baseline import constant_prediction, moving_average


def test_constant_prediction_is_the_training_mean():
    assert constant_prediction(np.array([1, 1, 0, 1])) == pytest.approx(0.75)


def test_moving_average_starts_from_the_benchmark_state_and_steps_toward_outcomes():
    y = np.array([1, 0])
    p = moving_average(y, updates=np.array([True, True]))
    x0 = 1.2
    assert p[0] == pytest.approx(1 / (1 + math.exp(-x0)))
    x1 = x0 + 0.3 / (math.exp(x0) + 1)
    assert p[1] == pytest.approx(1 / (1 + math.exp(-x1)))


def test_moving_average_never_sees_the_outcome_it_predicts():
    rng = np.random.default_rng(0)
    y = rng.integers(0, 2, 50)
    updates = np.ones(50, dtype=bool)
    base = moving_average(y, updates)
    for k in (0, 17, 49):
        flipped = y.copy()
        flipped[k] = 1 - flipped[k]
        changed = moving_average(flipped, updates)
        assert changed[: k + 1].tolist() == base[: k + 1].tolist()
        if k < 49:
            assert changed[k + 1] != base[k + 1]


def test_moving_average_ignores_outcomes_where_updates_is_false():
    y = np.array([1, 0, 1, 1])
    updates = np.array([True, False, True, True])
    flipped = np.array([1, 1, 1, 1])
    assert moving_average(y, updates).tolist() == moving_average(flipped, updates).tolist()
    assert moving_average(y, updates)[2] == moving_average(y, updates)[1]
