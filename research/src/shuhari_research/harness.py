"""Reproduce published srs-benchmark figures from raw data, as end-to-end checks of this harness."""

from collections.abc import Mapping, Sequence

import numpy as np

from shuhari_research.backtest import CONDITIONS, FsrsRunner, instance_gaps, instances_from_logs, items_build, stream_times, targets_table
from shuhari_research.baseline import moving_average
from shuhari_research.history import Review, builder_view
from shuhari_research.metrics import log_loss

# srs-benchmark drops every review past this position in its card (twice its default max_seq_len of 64).
BENCHMARK_MAX_REVIEWS_PER_CARD = 128
BENCHMARK_FOLDS = 5


def benchmark_targets(logs: Mapping[int, Sequence[Review]]) -> list[tuple[int, int, int]]:
    """The reviews srs-benchmark predicts for one user under `--short --secs`, as (answer time, card id, recalled), in time order.

    Follows the published pipeline: the dataset builder's history rule, then srs-benchmark's fractional-time preprocessing (features/base.py), which keeps as targets the reviews up to the 128th of each card whose gap since the card's previous review is at least one whole second.
    """
    targets = []
    for card_id, card_log in logs.items():
        kept = builder_view(card_log)
        if kept is None:
            continue
        kept = kept[:BENCHMARK_MAX_REVIEWS_PER_CARD]
        for previous, current in zip(kept, kept[1:]):
            # The builder stores the gap truncated to whole seconds, and the benchmark keeps only positive gaps.
            if (current.time_ms - previous.time_ms) // 1000 > 0:
                targets.append((current.time_ms, card_id, int(current.rating > 1)))
    targets.sort()
    return targets


def benchmark_tested(targets: Sequence) -> int:
    """Index of the first target the benchmark scores: where scikit-learn's TimeSeriesSplit(5) starts testing."""
    return len(targets) - BENCHMARK_FOLDS * (len(targets) // (BENCHMARK_FOLDS + 1))


def benchmark_moving_average(logs: Mapping[int, Sequence[Review]]) -> tuple[int, float]:
    """The benchmark's MOVING-AVG result for one user: (reviews evaluated, log loss). It depends only on which reviews are targets and their order, so matching it exactly checks extraction and the benchmark's target selection."""
    targets = benchmark_targets(logs)
    y = np.array([outcome for _, _, outcome in targets])
    first = benchmark_tested(targets)
    predictions = moving_average(y, updates=np.ones(len(y), dtype=bool))
    return len(y) - first, log_loss(y[first:], predictions[first:])


def benchmark_default_fsrs7(logs: Mapping[int, Sequence[Review]], next_day_at_s: int, session_gap_ms: int, runner: FsrsRunner) -> tuple[int, int, float]:
    """Default-parameter FSRS-7 on the benchmark's scored reviews, predicted through this harness's own path: (benchmark reviews, of which we have a prediction, our log loss on those).

    Unlike the moving-average check this runs the code that produces results: instance splitting, exact gaps, request building and the driver. Needing no training, it should land within rounding of the benchmark's `FSRS-7-default-short-secs` figure; the remaining differences are the benchmark's truncation of gaps to whole seconds and the few cards whose history the two rules cut differently.
    """
    instances = instances_from_logs(logs)
    gaps = [instance_gaps(instance, next_day_at_s) for instance in instances]
    targets = targets_table(instances, gaps, next_day_at_s, stream_times(logs), session_gap_ms, note_of_card={}, deck_of_card={}, fsrs_start_ms=None)
    condition = CONDITIONS["C7"]
    targets["p"] = runner.predict([], items_build(instances, gaps, targets, condition.gap_kind, condition.binary_grades))
    ours = {(card_id, time_ms): (y, p) for card_id, time_ms, y, p in zip(targets["card_id"].tolist(), targets["time_ms"].tolist(), targets["y"].tolist(), targets["p"].tolist())}
    theirs = benchmark_targets(logs)
    scored = theirs[benchmark_tested(theirs) :]
    matched = [ours[(card_id, time_ms)] for time_ms, card_id, _ in scored if (card_id, time_ms) in ours]
    return len(scored), len(matched), log_loss(np.array([y for y, _ in matched]), np.array([p for _, p in matched]))
