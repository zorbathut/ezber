"""Is there a transient state that makes every card in a sitting look weak, and is it bounded by sessions?

Works on one condition's out-of-fold predictions. Each review's residual is its outcome minus its predicted recall. If a learner's state varies from sitting to sitting, the residuals of other cards reviewed just before should help predict the current one.

Slow drift is the main thing that can pass for such a state: a model refitted only a few times goes stale between fits, and a learner's overall level wanders over weeks. So drift is part of the null model here (a rolling mean over the days before the sitting), and the claims about sittings are also compared with placebo sittings cut at the wrong places.
"""

from dataclasses import dataclass

import numpy as np
import pandas as pd

from shuhari_research.analysis_compare import PRACTICAL_BAR, cluster_bootstrap_mean
from shuhari_research.metrics import clip, log_loss_each

# Test folds whose predictions are used to fit the calibration and state models; the later folds are only scored.
TUNING_FOLDS = (0, 1)
# Column order of `state_features`.
FEATURE_ROLLING, FEATURE_PREVIOUS, FEATURE_IN_SESSION = 0, 1, 2
FEATURES = ("rolling", "previous_session", "in_session")

# Calibration offsets: only the most-reviewed decks get their own, the rest share one, and each offset is shrunk toward zero. Without this a deck with a handful of reviews can push its predictions to certainty.
CALIBRATION_MAX_DECKS = 30
CALIBRATION_RIDGE = 10.0
NO_RIDGE = 1e-6


def logit(p: np.ndarray) -> np.ndarray:
    p = clip(p)
    return np.log(p / (1 - p))


def sigmoid(x: np.ndarray) -> np.ndarray:
    return 1 / (1 + np.exp(-x))


def logistic_fit_offset(design: np.ndarray, y: np.ndarray, offset: np.ndarray, ridge: np.ndarray) -> np.ndarray:
    """Coefficients of a logistic regression whose linear predictor is `offset + design @ beta`, by Newton's method with step halving.

    `ridge` is the L2 penalty on each coefficient: a coefficient with penalty r is shrunk as if it had a zero-mean prior of standard deviation 1/sqrt(r) logits. Step halving keeps the iteration from overshooting when the features are nearly collinear, which plain Newton steps do on some histories.
    """
    penalty = np.diag(ridge)

    def objective(beta: np.ndarray) -> float:
        linear = offset + design @ beta
        return float(np.sum(np.logaddexp(0.0, linear) - y * linear) + 0.5 * beta @ penalty @ beta)

    beta = np.zeros(design.shape[1])
    value = objective(beta)
    for _ in range(200):
        mean = sigmoid(offset + design @ beta)
        step = np.linalg.solve(design.T @ (design * (mean * (1 - mean))[:, None]) + penalty, design.T @ (y - mean) - penalty @ beta)
        scale = 1.0
        while objective(beta + scale * step) > value and scale > 1e-8:
            scale /= 2
        beta = beta + scale * step
        new_value = objective(beta)
        if value - new_value < 1e-10 * (1 + abs(value)):
            return beta
        value = new_value
    raise RuntimeError("logistic regression did not converge")


def calibrated(p: np.ndarray, y: np.ndarray, kind: np.ndarray, deck: np.ndarray, tuning: np.ndarray) -> np.ndarray:
    """Predictions after per-review-kind and per-deck offsets fitted on the tuning rows, so that a sitting dominated by one kind of card or one deck is not mistaken for a bad state.

    The offsets are shrunk, and only the `CALIBRATION_MAX_DECKS` decks with the most tuning reviews get one; every other deck, including any not seen in tuning, gets none.
    """
    columns = [np.ones(len(p))]
    ridge = [NO_RIDGE]
    kinds = np.unique(kind[tuning])
    decks, deck_counts = np.unique(deck[tuning], return_counts=True)
    largest_decks = decks[np.argsort(-deck_counts, kind="stable")][:CALIBRATION_MAX_DECKS]
    for values, levels in ((kind, kinds), (deck, largest_decks)):
        columns += [(values == level).astype(np.float64) for level in levels]
        ridge += [CALIBRATION_RIDGE] * len(levels)
    design = np.stack(columns, axis=1)
    beta = logistic_fit_offset(design[tuning], y[tuning], logit(p[tuning]), np.array(ridge))
    return sigmoid(logit(p) + design @ beta)


def window_stats(times: np.ndarray, values: np.ndarray, groups: np.ndarray, low: np.ndarray, high: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """For each row, the sum and count of `values` over rows with `low <= time < high` that belong to a different group. `times` must be ascending."""
    cumulative = np.concatenate([[0.0], np.cumsum(values)])
    start = np.searchsorted(times, low, side="left")
    stop = np.maximum(np.searchsorted(times, high, side="left"), start)
    total = cumulative[stop] - cumulative[start]
    count = (stop - start).astype(np.float64)
    order = np.argsort(groups, kind="stable")
    bounds = np.flatnonzero(np.diff(groups[order])) + 1
    for members in np.split(order, bounds):
        member_times = times[members]
        member_cumulative = np.concatenate([[0.0], np.cumsum(values[members])])
        a = np.searchsorted(member_times, low[members], side="left")
        b = np.maximum(np.searchsorted(member_times, high[members], side="left"), a)
        total[members] -= member_cumulative[b] - member_cumulative[a]
        count[members] -= b - a
    return total, count


def state_features(times: np.ndarray, residual: np.ndarray, groups: np.ndarray, session: np.ndarray, shrink: float, rolling_ms: int) -> np.ndarray:
    """Three shrunken mean residuals per row, each over other cards only, in the column order of `FEATURES`: the `rolling_ms` before the current session began; the whole previous session; and earlier in the same session.

    Every window ends before the row's own time, so no feature sees the row's outcome or anything after it.
    """
    starts_of = pd.Series(times).groupby(session).min()
    session_start = starts_of.reindex(session).to_numpy()
    previous_start = starts_of.shift(1).reindex(session).to_numpy()
    previous_low = np.where(np.isnan(previous_start), session_start, previous_start).astype(np.int64)
    session_start = session_start.astype(np.int64)
    windows = [(session_start - rolling_ms, session_start), (previous_low, session_start), (session_start, times)]
    features = []
    for low, high in windows:
        total, count = window_stats(times, residual, groups, low, high)
        features.append(total / (count + shrink))
    return np.stack(features, axis=1)


def placebo_sessions(session: np.ndarray, rng: np.random.Generator) -> np.ndarray:
    """A fake segmentation of the same stream: the real session sizes in shuffled order, re-cut over the rows in time order from a random starting offset.

    The offset matters: without it, a stream whose sessions are all the same size would be re-cut at exactly the real boundaries. The block that the offset splits becomes two blocks, one at each end.
    """
    _, sizes = np.unique(session, return_counts=True)
    blocks = np.roll(np.repeat(np.arange(len(sizes)), rng.permutation(sizes)), int(rng.integers(1, len(session))))
    return np.concatenate([[0], np.cumsum(np.diff(blocks) != 0)])


def session_intercept_sd(y: np.ndarray, p: np.ndarray, session: np.ndarray, groups: np.ndarray, min_cards: int) -> float:
    """Method-of-moments estimate of the standard deviation, in logits, of a per-session shift in recall.

    Uses one review per card per session, because repeats of a card within a sitting are not independent evidence about the sitting. Sessions with fewer than `min_cards` cards are left out. Slow drift inflates this just as a real per-sitting shift does, so it only means something next to its value under placebo sessions.
    """
    first = ~pd.DataFrame({"session": session, "group": groups}).duplicated().to_numpy()
    frame = pd.DataFrame({"session": session[first], "score": (y - p)[first], "information": (p * (1 - p))[first]})
    per_session = frame.groupby("session").agg(score=("score", "sum"), information=("information", "sum"), cards=("score", "size"))
    per_session = per_session[per_session["cards"] >= min_cards]
    if per_session.empty:
        return float("nan")
    shift = per_session["score"] / per_session["information"]
    variance = float((per_session["information"] * (shift**2 - 1 / per_session["information"])).sum() / per_session["information"].sum())
    return max(variance, 0.0) ** 0.5


@dataclass(frozen=True)
class StateLosses:
    """Per-review log loss on the scored rows under nested models, and the full model's coefficients."""

    base: np.ndarray  # calibrated predictions only
    drift: np.ndarray  # plus the rolling term
    without_in_session: np.ndarray  # plus the previous-session term
    full: np.ndarray  # plus the in-session term
    coefficients: np.ndarray


def state_losses(y: np.ndarray, p0: np.ndarray, features: np.ndarray, tuning: np.ndarray, scored: np.ndarray) -> StateLosses:
    """Fit each nested model on the tuning rows and score it on the scored rows."""
    offset = logit(p0)
    ones = np.ones((len(y), 1))

    def fit_and_score(columns: list[int]) -> tuple[np.ndarray, np.ndarray]:
        design = np.hstack([ones, features[:, columns]])
        beta = logistic_fit_offset(design[tuning], y[tuning], offset[tuning], np.full(design.shape[1], NO_RIDGE))
        return log_loss_each(y[scored], sigmoid(offset[scored] + design[scored] @ beta)), beta

    drift, _ = fit_and_score([FEATURE_ROLLING])
    without_in_session, _ = fit_and_score([FEATURE_ROLLING, FEATURE_PREVIOUS])
    full, beta = fit_and_score([FEATURE_ROLLING, FEATURE_PREVIOUS, FEATURE_IN_SESSION])
    return StateLosses(base=log_loss_each(y[scored], p0[scored]), drift=drift, without_in_session=without_in_session, full=full, coefficients=beta)


def carry_over(frame: pd.DataFrame, residual: np.ndarray, p0: np.ndarray, groups: np.ndarray, clusters: np.ndarray, n_resamples: int, seed: int) -> dict:
    """After a sitting that went badly for the other cards in it, is a card's next review, in a later sitting, recalled more often than predicted?

    A card's next review is judged against the other cards in that same later sitting, so that a learner's level drifting over weeks cancels out. A positive difference means reviews that follow a bad sitting are under-predicted, i.e. the model read too much into that sitting. "Bad" is the worst quarter of sittings by the other cards' mean shift.
    """
    data = pd.DataFrame({"session": frame["session"].to_numpy(), "group": groups, "instance": frame["instance"].to_numpy(), "cluster": clusters, "residual": residual, "information": p0 * (1 - p0), "one": 1.0})
    session_totals = data.groupby("session")[["residual", "information", "one"]].transform("sum")
    own = data.groupby(["session", "group"])[["residual", "information", "one"]].transform("sum")
    others_information = session_totals["information"] - own["information"]
    others_count = session_totals["one"] - own["one"]
    # How the sitting went for the other cards, in logits (a one-step estimate), and their plain mean residual.
    data["others_shift"] = (session_totals["residual"] - own["residual"]) / others_information.where(others_information > 0)
    data["relative"] = data["residual"] - (session_totals["residual"] - own["residual"]) / others_count.where(others_count > 0)
    data["next_relative"] = data.groupby("instance")["relative"].shift(-1)
    data["next_session"] = data.groupby("instance")["session"].shift(-1)
    pairs = data[(data["next_session"] > data["session"]) & data["others_shift"].notna() & data["next_relative"].notna()]
    empty = {"pairs": int(len(pairs)), "bad_pairs": 0, "difference": float("nan"), "low": float("nan"), "high": float("nan")}
    if len(pairs) < 40:
        return empty
    per_session_shift = (data.groupby("session")["residual"].sum() / data.groupby("session")["information"].sum()).reindex(pairs["session"].unique())
    bad = (pairs["others_shift"] <= per_session_shift.quantile(0.25)).to_numpy()
    if bad.all() or not bad.any():
        return empty
    outcome = pairs["next_relative"].to_numpy()
    _, cluster_index = np.unique(pairs["cluster"].to_numpy(), return_inverse=True)
    sums = np.stack([np.bincount(cluster_index, weights=outcome * bad), np.bincount(cluster_index, weights=bad.astype(float)), np.bincount(cluster_index, weights=outcome * ~bad), np.bincount(cluster_index, weights=(~bad).astype(float))])
    rng = np.random.default_rng(seed)
    draws = rng.integers(0, sums.shape[1], size=(n_resamples, sums.shape[1]))
    resampled = sums[:, draws].sum(axis=2)
    with np.errstate(invalid="ignore", divide="ignore"):
        differences = resampled[0] / resampled[1] - resampled[2] / resampled[3]
    low, high = np.nanquantile(differences, [0.025, 0.975])
    return {"pairs": int(len(pairs)), "bad_pairs": int(bad.sum()), "difference": float(outcome[bad].mean() - outcome[~bad].mean()), "low": float(low), "high": float(high)}


@dataclass(frozen=True)
class SessionSettings:
    shrink: float  # pseudo-count pulling each mean residual toward zero
    rolling_ms: int  # length of the window before the current session
    n_placebo: int
    n_resamples: int
    seed: int
    min_cards: int  # sessions with fewer distinct cards are left out of the intercept estimate


def session_analysis(targets: pd.DataFrame, p: pd.Series, settings: SessionSettings) -> dict:
    """Run the whole analysis for one set of predictions.

    `targets` holds the targets with `target_id, time_ms, y, fold, card_id, note_id, deck_id, kind, instance, session, anki_day`; `p` maps target id to prediction for the tested ones. Intervals come from resampling whole Anki days. That respects dependence within a day but not the dependence the multi-day rolling window creates across days, so they are somewhat too narrow.
    """
    frame = targets[targets["fold"] >= 0].sort_values("time_ms", kind="stable").reset_index(drop=True)
    y = frame["y"].to_numpy(dtype=np.float64)
    raw = p.reindex(frame["target_id"]).to_numpy(dtype=np.float64)
    if np.isnan(raw).any():
        raise ValueError("predictions are missing for some tested targets")
    times = frame["time_ms"].to_numpy(dtype=np.int64)
    session = frame["session"].to_numpy()
    # Reviews of the same note are excluded from each other's features; where the note is unknown (deleted cards), the card stands in for it, so siblings of a deleted note are not excluded from each other.
    groups = np.where(frame["note_id"].to_numpy() >= 0, frame["note_id"].to_numpy(), -frame["card_id"].to_numpy() - 1)
    tuning = frame["fold"].isin(TUNING_FOLDS).to_numpy()
    scored = ~tuning
    days = frame["anki_day"].to_numpy()

    p0 = calibrated(raw, y, frame["kind"].to_numpy(), frame["deck_id"].to_numpy(), tuning)
    residual = y - p0
    losses = state_losses(y, p0, state_features(times, residual, groups, session, settings.shrink, settings.rolling_ms), tuning, scored)

    def interval(per_review: np.ndarray) -> tuple[float, float, float]:
        return cluster_bootstrap_mean(per_review, days[scored], settings.n_resamples, settings.seed)

    drift = interval(losses.base - losses.drift)
    state = interval(losses.drift - losses.full)
    in_session = interval(losses.without_in_session - losses.full)
    real_sd = session_intercept_sd(y, p0, session, groups, settings.min_cards)

    rng = np.random.default_rng(settings.seed)
    placebo_state, placebo_in_session, placebo_sds = [], [], []
    for _ in range(settings.n_placebo):
        fake = placebo_sessions(session, rng)
        fake_losses = state_losses(y, p0, state_features(times, residual, groups, fake, settings.shrink, settings.rolling_ms), tuning, scored)
        placebo_state.append(float((fake_losses.drift - fake_losses.full).mean()))
        placebo_in_session.append(float((fake_losses.without_in_session - fake_losses.full).mean()))
        placebo_sds.append(session_intercept_sd(y, p0, fake, groups, settings.min_cards))
    state_placebo_95th = float(np.quantile(placebo_state, 0.95))
    in_session_placebo_95th = float(np.quantile(placebo_in_session, 0.95))

    return {
        "sessions_scored": int(len(np.unique(session[scored]))),
        "days_scored": int(len(np.unique(days[scored]))),
        "reviews_scored": int(scored.sum()),
        "coefficients": dict(zip(("intercept", *FEATURES), losses.coefficients.tolist())),
        # How much a rolling mean of recent days' residuals improves prediction. Not evidence of a transient state: a stale model or a wandering overall level produces it.
        "drift": {"gain": drift[0], "low": drift[1], "high": drift[2]},
        # What the two sitting-level terms add once drift is accounted for. `real` is the pre-registered size-and-interval rule; `beyond_placebo` says the gain is larger than under sittings cut at the wrong places, which is what separates a sitting-level state from any time-local dependence.
        "state_effect": {
            "gain": state[0],
            "low": state[1],
            "high": state[2],
            "placebo_mean": float(np.mean(placebo_state)),
            "placebo_95th": state_placebo_95th,
            "real": bool(state[1] > 0 and state[0] >= PRACTICAL_BAR),
            "beyond_placebo": bool(state[0] > state_placebo_95th),
        },
        "in_session_term": {
            "gain": in_session[0],
            "low": in_session[1],
            "high": in_session[2],
            "placebo_mean": float(np.mean(placebo_in_session)),
            "placebo_95th": in_session_placebo_95th,
            "bounded_by_sessions": bool(in_session[1] > 0 and in_session[0] > in_session_placebo_95th),
        },
        "session_intercept_sd_logits": {"real": real_sd, "placebo_mean": float(np.nanmean(placebo_sds)), "placebo_95th": float(np.nanquantile(placebo_sds, 0.95))},
        "carry_over": carry_over(frame, residual, p0, groups, days, settings.n_resamples, settings.seed),
    }
