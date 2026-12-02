"""Expanding-window time-series folds whose boundaries fall between sessions."""

import numpy as np

from shuhari_research.session import session_ids


class TooLittleData(ValueError):
    """A review history that cannot be cut into the requested folds. Expected for some users of a large sample, who are then left out."""


def fold_boundaries(target_times_ms: np.ndarray, review_times_ms: np.ndarray, n_folds: int, min_gap_ms: int) -> list[int]:
    """Timestamps that start each test fold.

    The targets are cut into `n_folds + 1` equal-count chunks the way scikit-learn's TimeSeriesSplit does (the first chunk is only ever trained on), and each cut is then moved to the nearest session start in the full review stream, so that one sitting is never split between a model's training data and its test data.
    """
    target_times_ms = np.asarray(target_times_ms, dtype=np.int64)
    review_times_ms = np.asarray(review_times_ms, dtype=np.int64)
    n = len(target_times_ms)
    test_size = n // (n_folds + 1)
    if test_size == 0:
        raise TooLittleData(f"{n} targets are too few for {n_folds} folds")
    sessions = session_ids(review_times_ms, min_gap_ms)
    session_starts = review_times_ms[1:][np.diff(sessions) > 0]
    if len(session_starts) == 0:
        raise TooLittleData(f"the review stream has no gap longer than {min_gap_ms} ms to place a fold boundary in")
    boundaries = []
    for k in range(n_folds):
        ideal = target_times_ms[n - (n_folds - k) * test_size]
        boundaries.append(int(session_starts[np.argmin(np.abs(session_starts - ideal))]))
    if boundaries != sorted(set(boundaries)):
        raise TooLittleData(f"fold boundaries collapsed onto the same session start: {boundaries}")
    return boundaries


def fold_of(times_ms: np.ndarray, boundaries: list[int]) -> np.ndarray:
    """Test fold of each time: -1 before the first boundary (never tested), otherwise the index of the last boundary at or before it."""
    return np.searchsorted(np.asarray(boundaries, dtype=np.int64), np.asarray(times_ms, dtype=np.int64), side="right") - 1
