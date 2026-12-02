"""Group a time-ordered review stream into sessions."""

import numpy as np


def session_ids(times_ms: np.ndarray, gap_ms: int) -> np.ndarray:
    """Session index for each review. A new session starts when the gap since the previous review exceeds `gap_ms`."""
    times_ms = np.asarray(times_ms, dtype=np.int64)
    gaps = np.diff(times_ms)
    if (gaps < 0).any():
        raise ValueError("review times must be sorted in ascending order")
    return np.concatenate([[0], np.cumsum(gaps > gap_ms)]).astype(np.int64)
