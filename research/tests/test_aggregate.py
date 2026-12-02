import pytest

from shuhari_research.aggregate import aggregate_reports, bootstrap_mean_over_users
from shuhari_research.report_markdown import aggregate_markdown


def report(difference, real, state_real=True, beyond=True, carry=0.01, sd=(0.4, 0.3)):
    return {
        "comparisons": [{"a": "C4i", "b": "C3", "set": "inter", "meaning": "exact time", "difference": difference, "real": real}],
        "session": [
            {
                "gap_minutes": 30,
                "drift": {"gain": 0.001},
                "state_effect": {"gain": 0.004, "real": state_real, "beyond_placebo": beyond},
                "in_session_term": {"gain": 0.002, "bounded_by_sessions": state_real},
                "session_intercept_sd_logits": {"real": sd[0], "placebo_mean": sd[1]},
                "carry_over": {"difference": carry},
            }
        ],
    }


def test_users_count_equally_and_shares_are_reported():
    reports = {1: report(-0.010, True), 2: report(-0.002, False, beyond=False), 3: report(0.006, True), 4: report(-0.004, True, state_real=False, carry=float("nan"))}
    summary = aggregate_reports(reports, owner=report(-0.003, True), n_resamples=200, seed=1)
    row = summary["comparisons"][0]
    assert row["users"] == 4 and row["mean"] == pytest.approx(-0.0025) and row["median"] == pytest.approx(-0.003)
    assert row["low"] <= row["mean"] <= row["high"]
    assert row["share_a_better"] == 0.75 and row["share_real_and_a_better"] == 0.5 and row["share_real_and_a_worse"] == 0.25
    assert row["owner"] == -0.003 and row["share_of_users_below_owner"] == 0.5
    session = summary["session"][0]
    # A state effect counts only where it is both real by the size rule and larger than under placebo sittings.
    assert session["share_state_real_beyond_placebo"] == 0.5 and session["share_bounded_by_sessions"] == 0.75
    assert session["carry_over_users"] == 3 and session["session_sd_excess_median"] == pytest.approx(0.1)
    assert session["drift_gain"]["mean"] == pytest.approx(0.001) and session["state_gain"]["median"] == pytest.approx(0.004)


def test_owner_is_optional_and_markdown_lists_exclusions_and_failures():
    summary = aggregate_reports({1: report(-0.01, True), 2: report(0.0, False)}, owner=None, n_resamples=50, seed=1)
    assert "owner" not in summary["comparisons"][0]
    summary["excluded"] = [{"user": 9, "reason": "too few targets"}]
    summary["failed"] = [{"user": 12, "error": "Traceback"}]
    text = aggregate_markdown(summary, "Sample")
    assert "9 (too few targets)" in text and "FAILED" in text and "12" in text
    assert "## Transient state" in text and "share of users below owner" not in text


def test_bootstrap_over_users_is_reproducible():
    values = [0.1, -0.2, 0.05, 0.3, -0.1]
    assert bootstrap_mean_over_users(values, 300, 4) == bootstrap_mean_over_users(values, 300, 4)
