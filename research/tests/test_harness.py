import math

import numpy as np
import pytest

from shuhari_research.harness import benchmark_default_fsrs7, benchmark_moving_average, benchmark_targets

from tests.support.logs import DAY_MS, MINUTE_MS, learn, rev, reset


def card_log(start_ms, n_reviews, ratings=None):
    log = [learn(start_ms)]
    for index in range(1, n_reviews):
        log.append(rev(start_ms + index * DAY_MS, rating=(ratings[index] if ratings else 3)))
    return log


def test_benchmark_moving_average_scores_only_the_tail_the_benchmark_tests():
    # 13 targets: TimeSeriesSplit(5) tests 5 chunks of 13 // 6 = 2, so the first 3 targets are never scored.
    logs = {1: card_log(0, 14)}
    size, loss = benchmark_moving_average(logs)
    assert size == 10
    assert 0 < loss < -math.log(1 / (1 + math.exp(-1.2)))  # all recalled, so better than the starting state


def test_benchmark_moving_average_drops_sub_second_gaps_and_reviews_past_the_cap():
    base = card_log(0, 14)
    with_fast_repeat = base + [rev(base[-1].time_ms + 999)]
    assert benchmark_moving_average({1: with_fast_repeat})[0] == benchmark_moving_average({1: base})[0]
    long = card_log(0, 200)
    # 127 targets survive the 128-review cap: 5 * (127 // 6) = 105 scored.
    assert benchmark_moving_average({1: long})[0] == 105


def test_benchmark_moving_average_skips_cards_the_builder_drops():
    logs = {1: card_log(0, 14), 2: [rev(0), rev(DAY_MS), rev(2 * DAY_MS)]}
    assert benchmark_moving_average(logs) == pytest.approx(benchmark_moving_average({1: card_log(0, 14)}))


class DefaultOnlyRunner:
    """Stands in for the driver: accepts only default-parameter prediction and returns a fixed value per item."""

    def __init__(self):
        self.requests = []

    def predict(self, parameters, items):
        assert parameters == []
        self.requests.append(items)
        return np.full(len(items["prefixes"]), 0.8)


def test_benchmark_targets_are_time_ordered_and_carry_the_card():
    logs = {1: card_log(1000, 3), 2: card_log(0, 3, ratings=[3, 1, 3])}
    assert benchmark_targets(logs) == [(DAY_MS, 2, 0), (DAY_MS + 1000, 1, 1), (2 * DAY_MS, 2, 1), (2 * DAY_MS + 1000, 1, 1)]


def test_default_fsrs7_check_scores_the_benchmarks_tail_through_the_production_path():
    logs = {1: card_log(0, 14)}
    runner = DefaultOnlyRunner()
    scored, matched, loss = benchmark_default_fsrs7(logs, next_day_at_s=40 * 86_400, session_gap_ms=30 * MINUTE_MS, runner=runner)
    assert (scored, matched) == (10, 10)
    assert loss == pytest.approx(-math.log(0.8))
    # Every target was sent, with exact gaps in days.
    (request,) = runner.requests
    assert len(request["prefixes"]) == 13 and [gap for _, gap in request["cards"][0]["reviews"]] == [0.0] + [1.0] * 13


def test_default_fsrs7_check_reports_benchmark_reviews_this_harness_does_not_predict():
    # The dataset builder keeps reviews after a reset when no new learning run follows; this harness ends the instance at the reset.
    log = card_log(0, 14)
    log = log[:10] + [reset(log[9].time_ms + 1000)] + log[10:]
    scored, matched, _ = benchmark_default_fsrs7({1: log}, next_day_at_s=40 * 86_400, session_gap_ms=30 * MINUTE_MS, runner=DefaultOnlyRunner())
    assert scored == 10 and matched == 6
