import json
import os

import pytest

from ezber_research import cli
from ezber_research.split import TooLittleData


def test_fsrs_revision_is_read_from_the_driver_lock_file():
    revision = cli.fsrs_revision()
    assert len(revision) == 40 and set(revision) <= set("0123456789abcdef")


def test_fsrs_revision_refuses_a_lock_file_without_the_git_pin(tmp_path, monkeypatch):
    lock = tmp_path / "Cargo.lock"
    lock.write_text('[[package]]\nname = "fsrs"\nversion = "7.0.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n')
    monkeypatch.setattr(cli, "DRIVER_LOCK", lock)
    with pytest.raises(cli.UserError, match="git revision"):
        cli.fsrs_revision()


def test_a_driver_older_than_its_lock_file_is_refused(tmp_path, monkeypatch):
    binary, lock = tmp_path / "fsrs-driver", tmp_path / "Cargo.lock"
    binary.write_text("")
    lock.write_text("")
    os.utime(binary, (1_000, 1_000))
    os.utime(lock, (2_000, 2_000))
    monkeypatch.setattr(cli, "DRIVER_BINARY", binary)
    monkeypatch.setattr(cli, "DRIVER_LOCK", lock)
    with pytest.raises(cli.UserError, match="older than"):
        cli.driver_binary()
    os.utime(binary, (3_000, 3_000))
    assert cli.driver_binary() == binary


def test_code_version_marks_an_uncommitted_working_tree():
    def clean(argv, _):
        return (0, "abc123\n", "") if "rev-parse" in argv else (0, "", "")

    def dirty(argv, _):
        return (0, "abc123\n", "") if "rev-parse" in argv else (0, " M research/x.py\n", "")

    assert cli.code_version(clean) == "abc123"
    assert cli.code_version(dirty) == "abc123+uncommitted"


def job(tmp_path, user=7):
    return (tmp_path, user, ["C4"], [1], tmp_path / f"user-{user}", 10, 1, 1)


def test_a_user_with_too_little_data_is_excluded_with_the_reason(tmp_path, monkeypatch):
    def too_little(*_):
        raise TooLittleData("3 targets are too few for 5 folds")

    monkeypatch.setattr(cli, "run_raw_user", too_little)
    outcome = cli._sample_user_job(job(tmp_path))
    assert outcome == {"user": 7, "status": "excluded", "reason": "3 targets are too few for 5 folds"}
    assert json.loads((tmp_path / "user-7" / "outcome.json").read_text()) == outcome


@pytest.mark.expects_log
def test_any_other_error_is_a_failure_not_an_exclusion(tmp_path, monkeypatch):
    def broken(*_):
        raise ValueError("a bug, not a property of the data")

    monkeypatch.setattr(cli, "run_raw_user", broken)
    outcome = cli._sample_user_job(job(tmp_path))
    assert outcome["status"] == "failed" and "a bug, not a property of the data" in outcome["error"]


def test_a_user_whose_fit_fell_back_is_excluded_and_not_reported(tmp_path, monkeypatch):
    run_dir = tmp_path / "user-7" / "run"

    def fell_back(*_):
        run_dir.mkdir(parents=True)
        (run_dir / "run.json").write_text(json.dumps({"fallbacks": [{"condition": "C1", "seed": 1, "fold": 0, "fallback": "initial-only"}]}))
        return run_dir

    def must_not_report(*_):
        raise AssertionError("a run with fallbacks must not be reported")

    monkeypatch.setattr(cli, "run_raw_user", fell_back)
    monkeypatch.setattr(cli, "report_run", must_not_report)
    outcome = cli._sample_user_job(job(tmp_path))
    assert outcome["status"] == "excluded" and "untrained parameters" in outcome["reason"]


def comparison_report(difference):
    return {"comparisons": [{"a": "C4i", "b": "C3", "set": "inter", "meaning": "exact time", "difference": difference, "real": True}], "session": []}


def write_outcomes(root, owner_difference=None):
    for user, difference in ((1, -0.01), (2, 0.004)):
        run_dir = root / f"user-{user}" / "run"
        run_dir.mkdir(parents=True)
        (run_dir / "report.json").write_text(json.dumps(comparison_report(difference)))
        (root / f"user-{user}" / "outcome.json").write_text(json.dumps({"user": user, "status": "ok", "run_dir": str(run_dir)}))
    (root / "user-3").mkdir()
    (root / "user-3" / "outcome.json").write_text(json.dumps({"user": 3, "status": "excluded", "reason": "too few"}))
    (root / "user-4").mkdir()
    (root / "user-4" / "outcome.json").write_text(json.dumps({"user": 4, "status": "failed", "error": "Traceback ..."}))


def test_summary_is_rebuilt_from_outcomes_and_counts_failures(tmp_path):
    write_outcomes(tmp_path)
    path, failed = cli.summarise_sample(tmp_path, owner_run_dir=None, n_resamples=20, bootstrap_seed=1)
    summary = json.loads((tmp_path / "summary.json").read_text())
    assert failed == 1 and path == tmp_path / "summary.md"
    assert summary["users"] == 2 and summary["comparisons"][0]["mean"] == pytest.approx(-0.003)
    assert summary["excluded"] == [{"user": 3, "reason": "too few"}] and [row["user"] for row in summary["failed"]] == [4]


def test_summary_places_the_owner_and_refuses_an_unreported_owner_run(tmp_path):
    sample = tmp_path / "sample"
    sample.mkdir()
    write_outcomes(sample)
    owner = tmp_path / "owner"
    owner.mkdir()
    with pytest.raises(cli.UserError, match="report"):
        cli.summarise_sample(sample, owner, n_resamples=20, bootstrap_seed=1)
    (owner / "report.json").write_text(json.dumps(comparison_report(0.0)))
    cli.summarise_sample(sample, owner, n_resamples=20, bootstrap_seed=1)
    row = json.loads((sample / "summary.json").read_text())["comparisons"][0]
    assert row["owner"] == 0.0 and row["share_of_users_below_owner"] == 0.5


def test_relative_paths_are_refused():
    with pytest.raises(SystemExit):
        cli.main(["report", "--run-dir", "relative/run", "--resamples", "1", "--placebos", "1", "--bootstrap-seed", "1"])
