"""Score conditions and compare pairs of them on identical targets."""

import numpy as np
import pandas as pd

from shuhari_research.metrics import auc, clip_counts, log_loss, log_loss_each, rmse_bins

# A difference in log loss counts as real only if its interval excludes zero and it is at least this large: half the published gap between FSRS-6 and FSRS-7.
PRACTICAL_BAR = 0.003
NEAR_CERTAIN = 0.999
# The quantiles of the bootstrap distribution that bound a 95% interval.
INTERVAL_QUANTILES = (0.025, 0.975)


def seed_mean_loss(targets: pd.DataFrame, predictions: pd.DataFrame, condition: str) -> pd.Series:
    """Per-target log loss of a condition, averaged over its training seeds, indexed by target id."""
    rows = predictions[predictions["condition"] == condition].merge(targets[["target_id", "y"]], on="target_id")
    if rows.empty:
        raise ValueError(f"no predictions for condition {condition!r}")
    rows["loss"] = log_loss_each(rows["y"].to_numpy(), rows["p"].to_numpy())
    return rows.groupby("target_id")["loss"].mean()


def condition_metrics(targets: pd.DataFrame, predictions: pd.DataFrame, condition: str, mask: pd.Series) -> dict:
    """Metrics of one condition on the tested targets selected by `mask`, averaged over seeds, with the spread of log loss across seeds."""
    selected = targets[mask & (targets["fold"] >= 0)]
    per_seed = []
    for seed, rows in predictions[predictions["condition"] == condition].groupby("seed"):
        scored = selected.merge(rows[["target_id", "p"]], on="target_id")
        if len(scored) != len(selected):
            raise ValueError(f"{condition} seed {seed} is missing predictions for {len(selected) - len(scored)} targets")
        y = scored["y"].to_numpy()
        p = scored["p"].to_numpy()
        near_certain = p > NEAR_CERTAIN
        per_seed.append(
            {
                "log_loss": log_loss(y, p),
                "auc": auc(y, p),
                "rmse_bins": rmse_bins(y, p, scored["anki_days"].to_numpy(), scored["n_inter"].to_numpy(), scored["lapses"].to_numpy()),
                "near_certain": int(near_certain.sum()),
                "near_certain_failed": int((near_certain & (y == 0)).sum()),
                **clip_counts(y, p),
            }
        )
    if not per_seed:
        raise ValueError(f"no predictions for condition {condition!r}")
    frame = pd.DataFrame(per_seed)
    out = {"condition": condition, "n": len(selected), "seeds": len(frame), **frame.mean().to_dict()}
    out["log_loss_seed_min"] = float(frame["log_loss"].min())
    out["log_loss_seed_max"] = float(frame["log_loss"].max())
    return out


def cluster_bootstrap_mean(values: np.ndarray, clusters: np.ndarray, n_resamples: int, seed: int) -> tuple[float, float, float]:
    """Mean of `values` with a 95% interval from resampling whole clusters, so that reviews sharing a cluster are not treated as independent."""
    values = np.asarray(values, dtype=np.float64)
    _, cluster_index = np.unique(clusters, return_inverse=True)
    sums = np.bincount(cluster_index, weights=values)
    counts = np.bincount(cluster_index).astype(np.float64)
    rng = np.random.default_rng(seed)
    draws = rng.integers(0, len(sums), size=(n_resamples, len(sums)))
    means = sums[draws].sum(axis=1) / counts[draws].sum(axis=1)
    low, high = np.quantile(means, list(INTERVAL_QUANTILES))
    return float(values.mean()), float(low), float(high)


def paired_difference(targets: pd.DataFrame, predictions: pd.DataFrame, condition_a: str, condition_b: str, mask: pd.Series, cluster_column: str, n_resamples: int, seed: int) -> dict:
    """Log loss of A minus log loss of B on the same targets; negative means A predicts better.

    The interval comes from a paired bootstrap over `cluster_column`. `real` applies the pre-registered rule: the interval excludes zero and the size reaches the practical bar.
    """
    selected = targets[mask & (targets["fold"] >= 0)].set_index("target_id")
    difference = (seed_mean_loss(targets, predictions, condition_a) - seed_mean_loss(targets, predictions, condition_b)).reindex(selected.index)
    if difference.isna().any():
        raise ValueError(f"{condition_a} and {condition_b} do not both cover the selected targets")
    mean, low, high = cluster_bootstrap_mean(difference.to_numpy(), selected[cluster_column].to_numpy(), n_resamples, seed)
    excludes_zero = low > 0 or high < 0
    by_seed = seed_differences(targets, predictions, condition_a, condition_b, selected.index)
    return {
        "a": condition_a,
        "b": condition_b,
        "n": len(selected),
        "difference": mean,
        "low": low,
        "high": high,
        "seed_min": min(by_seed),
        "seed_max": max(by_seed),
        "real": bool(excludes_zero and abs(mean) >= PRACTICAL_BAR),
    }


def seed_differences(targets: pd.DataFrame, predictions: pd.DataFrame, condition_a: str, condition_b: str, target_ids: pd.Index) -> list[float]:
    """Mean log-loss difference A minus B for each training seed of A, on the given targets. A condition with a single seed (a baseline, or default parameters) is used as it is against every seed of the other."""
    outcomes = targets.set_index("target_id")["y"].reindex(target_ids).to_numpy()

    def losses_by_seed(condition: str) -> dict[int, np.ndarray]:
        rows = predictions[predictions["condition"] == condition]
        return {int(seed): log_loss_each(outcomes, group.set_index("target_id")["p"].reindex(target_ids).to_numpy()) for seed, group in rows.groupby("seed")}

    a, b = losses_by_seed(condition_a), losses_by_seed(condition_b)
    if len(a) == 1 and len(b) > 1:
        a = {seed: next(iter(a.values())) for seed in b}
    if len(b) == 1:
        b = {seed: next(iter(b.values())) for seed in a}
    if set(a) != set(b):
        raise ValueError(f"{condition_a} and {condition_b} were run with different seeds: {sorted(a)} and {sorted(b)}")
    return [float((a[seed] - b[seed]).mean()) for seed in sorted(a)]


def describe_difference(row: dict) -> str:
    direction = "better" if row["difference"] < 0 else "worse"
    verdict = "real" if row["real"] else ("not distinguishable from zero" if row["low"] <= 0 <= row["high"] else "below the practical bar")
    return f"{row['a']} is {abs(row['difference']):.4f} {direction} than {row['b']} [{row['low']:+.4f}, {row['high']:+.4f}] on {row['n']} targets: {verdict}"
