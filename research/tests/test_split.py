import numpy as np
import pytest

from shuhari_research.split import TooLittleData, fold_boundaries, fold_of

MIN = 60_000


def stream(n_sessions: int, per_session: int) -> np.ndarray:
    """Sessions of `per_session` reviews one minute apart, separated by two-hour gaps."""
    out = []
    t = 0
    for _ in range(n_sessions):
        for _ in range(per_session):
            out.append(t)
            t += MIN
        t += 120 * MIN
    return np.array(out)


def test_boundaries_never_fall_inside_a_session():
    times = stream(n_sessions=40, per_session=7)
    bounds = fold_boundaries(times, times, n_folds=5, min_gap_ms=30 * MIN)
    assert len(bounds) == 5 and bounds == sorted(set(bounds))
    session_starts = set(times[::7].tolist())
    assert all(b in session_starts for b in bounds)


def test_every_training_target_precedes_every_test_target_and_first_chunk_is_never_tested():
    times = stream(n_sessions=40, per_session=7)
    bounds = fold_boundaries(times, times, n_folds=5, min_gap_ms=30 * MIN)
    folds = fold_of(times, bounds)
    assert set(folds.tolist()) == {-1, 0, 1, 2, 3, 4}
    assert (folds[times < bounds[0]] == -1).all()
    for k in range(5):
        assert times[folds == k].min() >= bounds[k]
        assert times[folds < k].max() < bounds[k]
    assert (np.diff(folds) >= 0).all()


def test_folds_are_roughly_equal_before_snapping():
    times = stream(n_sessions=60, per_session=5)
    folds = fold_of(times, fold_boundaries(times, times, n_folds=5, min_gap_ms=30 * MIN))
    counts = [(folds == k).sum() for k in range(-1, 5)]
    assert max(counts) - min(counts) <= 10


def test_fold_boundaries_refuses_when_no_gap_is_available():
    times = np.arange(0, 600 * MIN, MIN)
    with pytest.raises(TooLittleData, match="no gap"):
        fold_boundaries(times, times, n_folds=5, min_gap_ms=30 * MIN)


def test_fold_boundaries_refuses_too_few_targets():
    times = stream(n_sessions=3, per_session=1)
    with pytest.raises(TooLittleData, match="too few"):
        fold_boundaries(times, times, n_folds=5, min_gap_ms=30 * MIN)
