"""Combine per-user reports from the 10k sample into across-user summaries."""

import numpy as np


def bootstrap_mean_over_users(values: np.ndarray, n_resamples: int, seed: int) -> tuple[float, float, float]:
    """Unweighted mean across users with a 95% interval from resampling users."""
    values = np.asarray(values, dtype=np.float64)
    rng = np.random.default_rng(seed)
    means = values[rng.integers(0, len(values), size=(n_resamples, len(values)))].mean(axis=1)
    low, high = np.quantile(means, [0.025, 0.975])
    return float(values.mean()), float(low), float(high)


def aggregate_reports(reports: dict[int, dict], owner: dict | None, n_resamples: int, seed: int) -> dict:
    """Across-user summary of every paired comparison and of the session analysis.

    `reports` maps user id to that user's report. Every user counts equally. If `owner` is given, each comparison also says what share of sampled users had a smaller (more negative) difference than the owner.
    """
    out: dict = {"users": len(reports), "comparisons": [], "session": []}
    keys: list[tuple[str, str, str]] = []
    for report in reports.values():
        for row in report["comparisons"]:
            key = (row["a"], row["b"], row["set"])
            if key not in keys:
                keys.append(key)
    owner_rows = {(row["a"], row["b"], row["set"]): row for row in owner["comparisons"]} if owner else {}
    for key in keys:
        rows = [row for report in reports.values() for row in report["comparisons"] if (row["a"], row["b"], row["set"]) == key]
        differences = np.array([row["difference"] for row in rows])
        mean, low, high = bootstrap_mean_over_users(differences, n_resamples, seed)
        entry = {
            "a": key[0],
            "b": key[1],
            "set": key[2],
            "meaning": rows[0]["meaning"],
            "users": len(rows),
            "mean": mean,
            "low": low,
            "high": high,
            "median": float(np.median(differences)),
            "share_a_better": float((differences < 0).mean()),
            "share_real_and_a_better": float(np.mean([row["real"] and row["difference"] < 0 for row in rows])),
            "share_real_and_a_worse": float(np.mean([row["real"] and row["difference"] > 0 for row in rows])),
        }
        if key in owner_rows:
            entry["owner"] = owner_rows[key]["difference"]
            entry["share_of_users_below_owner"] = float((differences < owner_rows[key]["difference"]).mean())
        out["comparisons"].append(entry)
    gaps = sorted({row["gap_minutes"] for report in reports.values() for row in report.get("session", [])})
    for gap in gaps:
        rows = [row for report in reports.values() for row in report.get("session", []) if row["gap_minutes"] == gap]
        sd_excess = np.array([row["session_intercept_sd_logits"]["real"] - row["session_intercept_sd_logits"]["placebo_mean"] for row in rows])
        carry = np.array([row["carry_over"]["difference"] for row in rows])
        carry = carry[~np.isnan(carry)]

        def over_users(values: list[float]) -> dict:
            # The median is reported beside the mean because one user whose state model generalises badly can move the mean a long way.
            return {**dict(zip(("mean", "low", "high"), bootstrap_mean_over_users(np.array(values), n_resamples, seed))), "median": float(np.median(values))}

        out["session"].append(
            {
                "gap_minutes": gap,
                "users": len(rows),
                "drift_gain": over_users([row["drift"]["gain"] for row in rows]),
                "state_gain": over_users([row["state_effect"]["gain"] for row in rows]),
                "share_state_real_beyond_placebo": float(np.mean([row["state_effect"]["real"] and row["state_effect"]["beyond_placebo"] for row in rows])),
                "in_session_gain": over_users([row["in_session_term"]["gain"] for row in rows]),
                "share_bounded_by_sessions": float(np.mean([row["in_session_term"]["bounded_by_sessions"] for row in rows])),
                "session_sd_excess_median": float(np.nanmedian(sd_excess)),
                "carry_over": over_users(carry.tolist()) if len(carry) else None,
                "carry_over_users": int(len(carry)),
            }
        )
    return out
