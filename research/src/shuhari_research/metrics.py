"""Prediction metrics, computed the same way for every condition."""

import math

import numpy as np
from sklearn.metrics import roc_auc_score

# Every prediction is clipped to [CLIP, 1 - CLIP] before scoring, so that a model which outputs exactly 0 or 1 gets a large finite penalty that does not depend on floating-point epsilon.
CLIP = 1e-6

CALIBRATION_BUCKETS = [
    ("under 10 min", 10 / 1440),
    ("10 min to 1 hour", 1 / 24),
    ("1 hour to 1 day", 1.0),
    ("1 to 3 days", 3.0),
    ("3 to 30 days", 30.0),
    ("over 30 days", math.inf),
]


def clip(p: np.ndarray) -> np.ndarray:
    return np.clip(np.asarray(p, dtype=np.float64), CLIP, 1 - CLIP)


def log_loss_each(y: np.ndarray, p: np.ndarray) -> np.ndarray:
    """Per-review log loss, for paired comparisons."""
    y = np.asarray(y, dtype=np.float64)
    p = clip(p)
    return -(y * np.log(p) + (1 - y) * np.log(1 - p))


def log_loss(y: np.ndarray, p: np.ndarray) -> float:
    return float(log_loss_each(y, p).mean())


def clip_counts(y: np.ndarray, p: np.ndarray) -> dict[str, int]:
    """How many predictions sit at the clip, and how many of those were wrong: the cases where clipping, not the model, sets the score."""
    y = np.asarray(y)
    p = np.asarray(p, dtype=np.float64)
    upper = p >= 1 - CLIP
    lower = p <= CLIP
    return {
        "at_upper": int(upper.sum()),
        "at_upper_failed": int((upper & (y == 0)).sum()),
        "at_lower": int(lower.sum()),
        "at_lower_recalled": int((lower & (y == 1)).sum()),
    }


def auc(y: np.ndarray, p: np.ndarray) -> float:
    """Area under the ROC curve; NaN when only one outcome is present, where it is undefined."""
    y = np.asarray(y)
    if len(np.unique(y)) < 2:
        return math.nan
    return float(roc_auc_score(y, np.asarray(p, dtype=np.float64)))


def _log_bin(values: np.ndarray, scale: float, base: float, digits: int) -> np.ndarray:
    return np.round(scale * np.power(base, np.floor(np.log(values) / np.log(base))), digits)


def rmse_bins_keys(anki_days: np.ndarray, n_inter: np.ndarray, lapses: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """The three bin labels of srs-benchmark's RMSE(bins) (utils.py, rmse_matrix): elapsed whole days, count of interday reviews, and count of prior lapses, each on a log scale."""
    days_bin = _log_bin(np.maximum(np.asarray(anki_days, dtype=np.float64), 1e-6), 2.48, 3.62, 2)
    n_bin = _log_bin(np.asarray(n_inter, dtype=np.float64), 1.99, 1.89, 0).astype(np.int64)
    lapses = np.asarray(lapses, dtype=np.float64)
    lapse_bin = np.where(lapses == 0, 0, _log_bin(np.maximum(lapses, 1), 1.65, 1.73, 0)).astype(np.int64)
    return days_bin, n_bin, lapse_bin


def rmse_bins(y: np.ndarray, p: np.ndarray, anki_days: np.ndarray, n_inter: np.ndarray, lapses: np.ndarray) -> float:
    """Calibration error across the benchmark's bins: the count-weighted RMS gap between mean prediction and mean outcome per bin.

    Bins are always built from Anki day counts, whatever time representation the model was fed, so that conditions are compared on identical bins. All same-day targets share one time bin, so this metric cannot see sub-day calibration.
    """
    y = np.asarray(y, dtype=np.float64)
    p = np.asarray(p, dtype=np.float64)
    keys = np.stack(rmse_bins_keys(anki_days, n_inter, lapses), axis=1)
    _, inverse, counts = np.unique(keys, axis=0, return_inverse=True, return_counts=True)
    inverse = inverse.reshape(-1)
    mean_y = np.bincount(inverse, weights=y) / counts
    mean_p = np.bincount(inverse, weights=p) / counts
    return float(np.sqrt(np.sum(counts * (mean_y - mean_p) ** 2) / counts.sum()))


def calibration_table(y: np.ndarray, p: np.ndarray, exact_days: np.ndarray) -> list[dict]:
    """Observed against predicted recall by exact elapsed time, including the sub-day buckets RMSE(bins) cannot resolve."""
    y = np.asarray(y, dtype=np.float64)
    p = np.asarray(p, dtype=np.float64)
    exact_days = np.asarray(exact_days, dtype=np.float64)
    rows = []
    lower = -math.inf
    for name, upper in CALIBRATION_BUCKETS:
        mask = (exact_days >= lower) & (exact_days < upper)
        n = int(mask.sum())
        rows.append(
            {
                "bucket": name,
                "n": n,
                "observed": float(y[mask].mean()) if n else math.nan,
                "predicted": float(p[mask].mean()) if n else math.nan,
                "log_loss": log_loss(y[mask], p[mask]) if n else math.nan,
            }
        )
        lower = upper
    return rows
