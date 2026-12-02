import numpy as np
import pandas as pd
import pytest

from shuhari_research.analysis_session import SessionSettings, calibrated, carry_over, logit, placebo_sessions, session_analysis, session_intercept_sd, state_features, window_stats

MIN = 60_000
DAY = 86_400_000
SETTINGS = SessionSettings(shrink=5.0, rolling_ms=7 * DAY, n_placebo=20, n_resamples=300, seed=1, min_cards=5)


def test_window_stats_excludes_the_rows_own_group_and_uses_half_open_windows():
    times = np.array([0, 10, 20, 30, 40])
    values = np.array([1.0, 2.0, 4.0, 8.0, 16.0])
    groups = np.array([1, 2, 1, 2, 3])
    low = np.zeros(5, dtype=np.int64)
    total, count = window_stats(times, values, groups, low, times)
    # Row 2 (group 1) sees row 1 but not row 0, its own group; row 4 sees everything earlier.
    assert total.tolist() == [0.0, 1.0, 2.0, 5.0, 15.0]
    assert count.tolist() == [0.0, 1.0, 1.0, 2.0, 4.0]
    total, count = window_stats(times, values, groups, np.full(5, 10), np.full(5, 30))
    assert total.tolist() == [2.0, 4.0, 2.0, 4.0, 6.0] and count.tolist() == [1.0, 1.0, 1.0, 1.0, 2.0]


def stream(n_sessions=4, per_session=5):
    times = np.concatenate([s * DAY + np.arange(per_session) * MIN for s in range(n_sessions)])
    session = np.repeat(np.arange(n_sessions), per_session)
    groups = np.arange(len(times))
    return times, session, groups


def test_features_use_only_strictly_earlier_reviews():
    times, session, groups = stream()
    rng = np.random.default_rng(0)
    residual = rng.normal(size=len(times))
    base = state_features(times, residual, groups, session, shrink=1.0, rolling_ms=7 * DAY)
    for k in (0, 7, 12):
        changed = residual.copy()
        changed[k] += 5.0
        after = state_features(times, changed, groups, session, shrink=1.0, rolling_ms=7 * DAY)
        assert np.array_equal(after[: k + 1], base[: k + 1])
        assert not np.array_equal(after[k + 1 :], base[k + 1 :])


def test_feature_windows_cover_the_days_before_the_previous_session_and_the_session_so_far():
    times, session, groups = stream(n_sessions=3, per_session=2)
    residual = np.array([1.0, 2.0, 4.0, 8.0, 16.0, 32.0])
    features = state_features(times, residual, groups, session, shrink=0.0001, rolling_ms=7 * DAY)
    # Last row: rolling is rows 0 to 3; previous session is rows 2 and 3; earlier in its session is row 4.
    assert features[5] == pytest.approx([3.75, 6.0, 16.0], rel=1e-3)
    # First session has nothing before it.
    assert features[0].tolist() == [0.0, 0.0, 0.0]


def test_same_group_is_excluded_from_its_own_features():
    times, session, _ = stream(n_sessions=2, per_session=4)
    residual = np.ones(len(times))
    same_card = np.zeros(len(times), dtype=np.int64)
    assert np.array_equal(state_features(times, residual, same_card, session, shrink=1.0, rolling_ms=7 * DAY), np.zeros((len(times), 3)))


def test_placebo_sessions_are_contiguous_blocks_of_the_real_sizes_cut_elsewhere():
    session = np.repeat(np.arange(5), [3, 1, 6, 2, 4])
    fake = placebo_sessions(session, np.random.default_rng(2))
    assert len(fake) == len(session) and fake[0] == 0 and set(np.diff(fake).tolist()) <= {0, 1}
    sizes = np.unique(fake, return_counts=True)[1].tolist()
    # One real size is split in two by the starting offset; the rest survive whole.
    assert len(sizes) in (5, 6) and sum(sizes) == 16


def test_placebo_sessions_differ_from_the_real_ones_even_when_all_sessions_are_the_same_size():
    session = np.repeat(np.arange(10), 6)
    rng = np.random.default_rng(3)
    # A random offset lands on a real boundary one time in six here, so most draws, not all, must differ.
    assert sum(not np.array_equal(placebo_sessions(session, rng), session) for _ in range(60)) >= 40


def synthetic(session_sd: float, seed: int, n_sessions: int = 360, per_session: int = 30, drift_amplitude: float = 0.0, n_decks: int = 2, sessions_per_day: int = 1):
    """A stream where the model's predictions are exactly right except for a per-session shift in logits of standard deviation `session_sd`, and a slow sinusoidal drift of the given amplitude over a 60-day period."""
    rng = np.random.default_rng(seed)
    n = n_sessions * per_session
    session = np.repeat(np.arange(n_sessions), per_session)
    day = session // sessions_per_day
    times = day * DAY + (session % sessions_per_day) * 180 * MIN + np.tile(np.arange(per_session), n_sessions) * MIN
    cards = np.concatenate([rng.choice(3000, per_session, replace=False) for _ in range(n_sessions)])
    p = rng.uniform(0.5, 0.95, n)
    shift = rng.normal(0, session_sd, n_sessions)[session] + drift_amplitude * np.sin(2 * np.pi * day / 60.0)
    truth = 1 / (1 + np.exp(-(np.log(p / (1 - p)) + shift)))
    y = (rng.uniform(size=n) < truth).astype(int)
    targets = pd.DataFrame(
        {
            "target_id": np.arange(n),
            "time_ms": times,
            "y": y,
            "fold": np.minimum(np.arange(n) * 6 // n, 5) - 1,
            "card_id": cards,
            "note_id": np.where(cards % 2 == 0, cards + 10_000, -1),
            "deck_id": cards % n_decks,
            "kind": cards % 3,
            "instance": cards,
            "session": session,
            "anki_day": day,
        }
    )
    tested = targets["fold"] >= 0
    return targets, pd.Series(p[tested], index=targets.loc[tested, "target_id"])


def test_a_planted_session_effect_is_detected_and_sized():
    targets, p = synthetic(session_sd=0.8, seed=11)
    result = session_analysis(targets, p, SETTINGS)
    assert result["state_effect"]["real"] and result["state_effect"]["beyond_placebo"]
    assert result["in_session_term"]["bounded_by_sessions"]
    assert result["session_intercept_sd_logits"]["real"] == pytest.approx(0.8, abs=0.2)
    assert result["session_intercept_sd_logits"]["real"] > result["session_intercept_sd_logits"]["placebo_95th"]
    assert result["coefficients"]["in_session"] > 0
    assert result["reviews_scored"] == (targets["fold"] >= 2).sum()
    assert result["days_scored"] == result["sessions_scored"] == 180


def test_a_planted_session_effect_is_detected_with_several_sessions_a_day():
    targets, p = synthetic(session_sd=0.8, seed=15, sessions_per_day=3)
    result = session_analysis(targets, p, SETTINGS)
    assert result["days_scored"] * 3 == result["sessions_scored"]
    assert result["state_effect"]["real"] and result["in_session_term"]["bounded_by_sessions"]


def test_no_effect_is_found_where_none_was_planted():
    targets, p = synthetic(session_sd=0.0, seed=12)
    result = session_analysis(targets, p, SETTINGS)
    assert not result["state_effect"]["real"]
    assert not result["in_session_term"]["bounded_by_sessions"]
    assert result["session_intercept_sd_logits"]["real"] < 0.2
    assert result["carry_over"]["low"] <= 0 <= result["carry_over"]["high"]


@pytest.mark.parametrize("seed", [1, 2])
def test_slow_drift_alone_is_not_reported_as_a_session_effect(seed):
    targets, p = synthetic(session_sd=0.0, seed=seed, drift_amplitude=0.6)
    result = session_analysis(targets, p, SETTINGS)
    # The drift itself is found, by the rolling term.
    assert result["drift"]["low"] > 0
    assert not (result["state_effect"]["real"] and result["state_effect"]["beyond_placebo"])
    assert not result["in_session_term"]["bounded_by_sessions"]
    assert result["session_intercept_sd_logits"]["real"] < 1.1 * result["session_intercept_sd_logits"]["placebo_95th"]
    # A 95% interval misses zero one time in twenty by chance, so this checks size, not the interval: over 60 simulated histories the statistic averaged 0.0001.
    assert abs(result["carry_over"]["difference"]) < 0.05


def test_many_small_decks_do_not_create_a_session_effect():
    targets, p = synthetic(session_sd=0.0, seed=16, n_decks=400)
    result = session_analysis(targets, p, SETTINGS)
    assert result["session_intercept_sd_logits"]["real"] < 0.1
    assert not result["state_effect"]["real"]


def test_calibration_offsets_are_shrunk_and_limited_to_the_largest_decks():
    rng = np.random.default_rng(7)
    n = 6000
    p = np.full(n, 0.77)
    y = (rng.uniform(size=n) < 0.77).astype(float)
    deck = rng.integers(0, 40, n)
    tuning = np.arange(n) < 3000
    # Deck 99: three tuning reviews, all recalled. Unshrunk, its offset would run off toward certainty.
    deck[:3] = 99
    y[:3] = 1.0
    deck[3000:3050] = 99
    # Deck 7: recalled much more often than predicted, with plenty of evidence.
    y[(deck == 7) & (rng.uniform(size=n) < 0.9)] = 1.0
    adjusted = calibrated(p, y, np.zeros(n, dtype=int), deck, tuning)
    shift = logit(adjusted) - logit(p)
    assert np.abs(shift[deck == 99]).max() < 0.3
    assert shift[deck == 7].min() > 0.5
    assert np.abs(shift).max() < 3


def test_tuning_ignores_outcomes_in_the_scored_folds():
    targets, p = synthetic(session_sd=0.5, seed=13, n_sessions=120)
    changed = targets.copy()
    late = changed["fold"] >= 2
    changed.loc[late, "y"] = 1 - changed.loc[late, "y"]
    settings = SessionSettings(shrink=5.0, rolling_ms=7 * DAY, n_placebo=1, n_resamples=50, seed=1, min_cards=5)
    assert session_analysis(targets, p, settings)["coefficients"] == session_analysis(changed, p, settings)["coefficients"]


def test_session_intercept_sd_counts_each_card_once_per_session():
    rng = np.random.default_rng(5)
    n_sessions, cards = 200, 20
    session = np.repeat(np.arange(n_sessions), cards * 3)
    groups = np.tile(np.repeat(np.arange(cards), 3), n_sessions)
    p = np.full(len(session), 0.8)
    # Each card's three reviews in a session share one outcome: perfectly correlated repeats, and no session effect at all.
    y = np.repeat((rng.uniform(size=n_sessions * cards) < 0.8).astype(float), 3)
    assert session_intercept_sd(y, p, session, groups, min_cards=5) < 0.25


def carry_over_frame(rebound: float):
    """200 first sittings of 10 cards, alternately bad and good for every card in them; each card's next review is in its own later sitting alongside 10 unrelated cards. After a bad sitting the next residual is `rebound`."""
    rows = []
    for s in range(200):
        bad = s % 2 == 0
        for c in range(10):
            card = s * 10 + c
            rows.append((s, card, card, -0.3 if bad else 0.1))
            rows.append((200 + s, card, card, rebound if bad else 0.0))
        for filler in range(10):
            card = 1_000_000 + s * 10 + filler
            rows.append((200 + s, card, card, 0.0))
    frame = pd.DataFrame(rows, columns=["session", "instance", "group", "residual"])
    return frame, frame["residual"].to_numpy(), np.full(len(frame), 0.8), frame["group"].to_numpy(), frame["session"].to_numpy()


def test_carry_over_finds_under_prediction_after_bad_sittings():
    frame, residual, p0, groups, clusters = carry_over_frame(rebound=0.2)
    result = carry_over(frame, residual, p0, groups, clusters, n_resamples=300, seed=1)
    assert result["pairs"] == 2000 and result["bad_pairs"] == 1000
    # A rebounding card sits 0.2 above ten fillers at 0 and level with its nine companions: 0.2 - (9 * 0.2) / 19.
    assert result["difference"] == pytest.approx(0.2 - 1.8 / 19)
    assert result["low"] > 0


def test_carry_over_is_zero_when_next_reviews_do_not_depend_on_the_earlier_sitting():
    frame, residual, p0, groups, clusters = carry_over_frame(rebound=0.0)
    result = carry_over(frame, residual, p0, groups, clusters, n_resamples=300, seed=1)
    assert result["difference"] == pytest.approx(0.0) and result["low"] <= 0 <= result["high"]


def test_carry_over_ignores_a_level_shared_by_the_whole_later_sitting():
    frame, residual, p0, groups, clusters = carry_over_frame(rebound=0.0)
    drifted = residual + np.where(frame["session"] >= 200, 0.15 * np.sin(frame["session"] / 9.0), 0.0)
    result = carry_over(frame, drifted, p0, groups, clusters, n_resamples=300, seed=1)
    assert result["difference"] == pytest.approx(0.0, abs=1e-9)


def test_missing_predictions_are_an_error():
    targets, p = synthetic(session_sd=0.0, seed=14, n_sessions=60)
    with pytest.raises(ValueError, match="missing"):
        session_analysis(targets, p.iloc[10:], SETTINGS)


def test_logistic_fit_recovers_coefficients_and_survives_nearly_collinear_features():
    from shuhari_research.analysis_session import logistic_fit_offset

    rng = np.random.default_rng(21)
    n = 20_000
    x = rng.normal(size=n)
    offset = rng.normal(size=n)
    y = (rng.uniform(size=n) < 1 / (1 + np.exp(-(offset + 0.3 + 0.8 * x)))).astype(float)
    beta = logistic_fit_offset(np.stack([np.ones(n), x], axis=1), y, offset, np.full(2, 1e-6))
    assert beta == pytest.approx([0.3, 0.8], abs=0.06)
    # Two almost identical columns: the individual coefficients are not determined, but the fit must finish and their sum must be right.
    twin = x + rng.normal(scale=1e-6, size=n)
    beta = logistic_fit_offset(np.stack([np.ones(n), x, twin], axis=1), y, offset, np.full(3, 1e-6))
    assert beta[1] + beta[2] == pytest.approx(0.8, abs=0.06)
