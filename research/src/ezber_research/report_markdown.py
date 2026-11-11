"""Render a per-user report and an across-user summary as Markdown."""

import math

from ezber_research.report import SET_ALL, SET_INTER


def _cell(value) -> str:
    if isinstance(value, bool):
        return "yes" if value else "no"
    if isinstance(value, float):
        return "" if math.isnan(value) else f"{value:.4f}"
    return str(value)


def _table(headers: list[str], rows: list[list]) -> str:
    lines = ["| " + " | ".join(headers) + " |", "| " + " | ".join("---" for _ in headers) + " |"]
    lines += ["| " + " | ".join(_cell(value) for value in row) + " |" for row in rows]
    return "\n".join(lines)


def _difference_cells(row: dict) -> list:
    if row.get("too_few"):
        return [row["n"], "too few", "", "", "", "", ""]
    return [row["n"], row["difference"], row["low"], row["high"], row["seed_min"], row["seed_max"], row["real"]]


DIFFERENCE_HEADERS = ["n", "A − B", "low", "high", "seed min", "seed max", "real"]


def report_markdown(report: dict, title: str, notes: list[str]) -> str:
    settings = report["settings"]
    out = [f"# {title}", ""]
    out.append(f"Tested targets: {report['targets'][SET_INTER]} on a later Anki day (`inter`), {report['targets'][SET_ALL]} in total (`all`). Recall rate: {report['recall'][SET_INTER]:.3f} and {report['recall'][SET_ALL]:.3f}.")
    out.append(f"A difference counts as real only if its 95% interval excludes zero and it is at least {settings['practical_bar']} in log loss. Negative differences mean the first-named condition predicts better. Intervals for model comparisons resample cards ({settings['n_resamples']} resamples); they respect dependence within a card but not within a sitting or over calendar time.")
    out.append("Share of answers by grade (1 Again, 2 Hard, 3 Good, 4 Easy): " + ", ".join(f"{grade}: {share:.3f}" for grade, share in report["grades"].items()) + ".")
    out.append(f"{report['under_12_hours']['n']} `inter` targets came under 12 hours after the previous review, and {report['under_12_hours']['failed']} of them failed. A model fed whole-day gaps treats these as no time passed, so the comparisons involving C3r are also given without them.")
    out += [f"Note: {note}" for note in notes]
    for set_name, rows in report["metrics"].items():
        out += ["", f"## Metrics on `{set_name}`", ""]
        out.append(
            _table(
                ["condition", "n", "seeds", "log loss", "seed min", "seed max", "AUC", "RMSE(bins)", "p > 0.999", "of which failed", "clipped high", "of which failed"],
                [[r["condition"], r["n"], int(r["seeds"]), r["log_loss"], r["log_loss_seed_min"], r["log_loss_seed_max"], r["auc"], r["rmse_bins"], int(r["near_certain"]), int(r["near_certain_failed"]), int(r["at_upper"]), int(r["at_upper_failed"])] for r in rows],
            )
        )
    out += ["", "## Paired comparisons", ""]
    out.append(_table(["A", "B", "set", *DIFFERENCE_HEADERS, "what it isolates"], [[r["a"], r["b"], r["set"], *_difference_cells(r), r["meaning"]] for r in report["comparisons"]]))
    if report["not_run"]:
        out += ["", "Not computed, because a condition was not run: " + "; ".join(f"{r['a']} − {r['b']} on {r['set']}" for r in report["not_run"]) + "."]
    for key, label, column in (("by_disagreement", "By how Anki's day count relates to elapsed time (`inter`)", "bucket"), ("by_era", "By scheduler era (`inter`)", "era"), ("by_fold", "By fold (`inter`)", "fold")):
        out += ["", f"## {label}", ""]
        out.append(_table(["A", "B", column, *DIFFERENCE_HEADERS], [[r["a"], r["b"], r[column], *_difference_cells(r)] for r in report[key]]))
    for key, label, column in (("metrics_by_fold", "Log loss by fold (`inter`)", "fold"), ("metrics_by_era", "Log loss by scheduler era (`inter`)", "era")):
        levels = sorted({r[column] for r in report[key]})
        conditions = sorted({r["condition"] for r in report[key]})
        value = {(r["condition"], r[column]): r["log_loss"] for r in report[key]}
        count = {r[column]: r["n"] for r in report[key]}
        out += ["", f"## {label}", ""]
        out.append(_table(["condition", *[f"{level} (n={count[level]})" for level in levels]], [[name, *[value.get((name, level), float("nan")) for level in levels]] for name in conditions]))
    if "session" in report:
        out += ["", f"## Calibration of {settings['session_condition']} by exact elapsed time", ""]
        out.append(_table(["elapsed", "n", "observed", "predicted", "log loss"], [[r["bucket"], r["n"], r["observed"], r["predicted"], r["log_loss"]] for r in report["calibration"]]))
        out += ["", f"## Calibration of {settings['session_condition']} by predicted recall", ""]
        out.append(_table(["predicted band", "n", "observed", "predicted"], [[r["band"], r["n"], r["observed"], r["predicted"]] for r in report["calibration_by_prediction"]]))
        out += ["", "## Residual by minutes into the session", "", "Descriptive only: confounded by what is shown when, and by people stopping when a sitting goes badly.", ""]
        out.append(_table(["minutes", "n", "mean residual", "recall"], [[r["minutes"], r["n"], r["mean_residual"], r["recall"]] for r in report["minutes_into_session"]]))
        out += ["", "## Transient state", ""]
        out.append(
            f"Built on {settings['session_condition']}'s predictions. Drift is the gain from a {settings['session_rolling_days']}-day rolling mean of other cards' residuals, and is not evidence of a per-sitting state. The state gain is what the previous-session and in-session terms add on top of it. Placebo columns repeat the measurement with sittings cut at the wrong places ({settings['n_placebo']} times). Intervals resample whole Anki days and are somewhat too narrow."
        )
        out.append("")
        out.append(
            _table(
                ["session gap (min)", "sessions", "days", "reviews", "drift gain", "low", "high", "state gain", "low", "high", "placebo 95th", "real", "beyond placebo", "in-session gain", "low", "high", "placebo 95th", "bounded by sessions"],
                [
                    [
                        r["gap_minutes"],
                        r["sessions_scored"],
                        r["days_scored"],
                        r["reviews_scored"],
                        r["drift"]["gain"],
                        r["drift"]["low"],
                        r["drift"]["high"],
                        r["state_effect"]["gain"],
                        r["state_effect"]["low"],
                        r["state_effect"]["high"],
                        r["state_effect"]["placebo_95th"],
                        r["state_effect"]["real"],
                        r["state_effect"]["beyond_placebo"],
                        r["in_session_term"]["gain"],
                        r["in_session_term"]["low"],
                        r["in_session_term"]["high"],
                        r["in_session_term"]["placebo_95th"],
                        r["in_session_term"]["bounded_by_sessions"],
                    ]
                    for r in report["session"]
                ],
            )
        )
        out.append("")
        out.append(
            _table(
                ["session gap (min)", "session SD (logits)", "placebo mean", "placebo 95th", "carry-over", "low", "high", "pairs", "after bad sittings"],
                [
                    [
                        r["gap_minutes"],
                        r["session_intercept_sd_logits"]["real"],
                        r["session_intercept_sd_logits"]["placebo_mean"],
                        r["session_intercept_sd_logits"]["placebo_95th"],
                        r["carry_over"]["difference"],
                        r["carry_over"]["low"],
                        r["carry_over"]["high"],
                        r["carry_over"]["pairs"],
                        r["carry_over"]["bad_pairs"],
                    ]
                    for r in report["session"]
                ],
            )
        )
        out += ["", "Coefficients of the full state model: " + "; ".join(f"{r['gap_minutes']} min: " + ", ".join(f"{name} {value:+.2f}" for name, value in r["coefficients"].items()) for r in report["session"]) + "."]
    return "\n".join(out) + "\n"


def aggregate_markdown(summary: dict, title: str) -> str:
    lines = [f"# {title}", "", f"{summary['users']} users, each counted equally. Differences are in log loss; negative means the first-named condition predicts better. Intervals are 95%, from resampling users."]
    if summary["excluded"]:
        lines += ["", f"{len(summary['excluded'])} sampled users were left out of everything: " + "; ".join(f"{row['user']} ({row['reason']})" for row in summary["excluded"]) + "."]
    if summary["failed"]:
        lines += ["", f"{len(summary['failed'])} sampled users FAILED with an error and are missing: " + ", ".join(str(row["user"]) for row in summary["failed"]) + ". See summary.json."]
    has_owner = any("owner" in row for row in summary["comparisons"])
    headers = ["A", "B", "set", "users", "mean A − B", "low", "high", "median", "share A better", "share real, A better", "share real, A worse", *(["owner", "share of users below owner"] if has_owner else []), "what it isolates"]
    rows = []
    for row in summary["comparisons"]:
        cells = [row["a"], row["b"], row["set"], row["users"], row["mean"], row["low"], row["high"], row["median"], row["share_a_better"], row["share_real_and_a_better"], row["share_real_and_a_worse"]]
        if has_owner:
            cells += [row.get("owner", ""), row.get("share_of_users_below_owner", "")]
        rows.append([*cells, row["meaning"]])
    lines += ["", "## Paired comparisons", "", _table(headers, rows)]
    headers = ["session gap (min)", "users", "drift gain (median)", "state gain (mean)", "low", "high", "median", "share real and beyond placebo", "in-session gain (mean)", "low", "high", "median", "share bounded by sessions", "median session SD minus placebo", "carry-over (mean)", "low", "high", "median", "users with pairs"]
    rows = []
    for row in summary["session"]:
        carry = row["carry_over"] or {"mean": float("nan"), "low": float("nan"), "high": float("nan"), "median": float("nan")}
        rows.append(
            [
                row["gap_minutes"],
                row["users"],
                row["drift_gain"]["median"],
                row["state_gain"]["mean"],
                row["state_gain"]["low"],
                row["state_gain"]["high"],
                row["state_gain"]["median"],
                row["share_state_real_beyond_placebo"],
                row["in_session_gain"]["mean"],
                row["in_session_gain"]["low"],
                row["in_session_gain"]["high"],
                row["in_session_gain"]["median"],
                row["share_bounded_by_sessions"],
                row["session_sd_excess_median"],
                carry["mean"],
                carry["low"],
                carry["high"],
                carry["median"],
                row["carry_over_users"],
            ]
        )
    lines += ["", "## Transient state", "", _table(headers, rows)]
    return "\n".join(lines) + "\n"
