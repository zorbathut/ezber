import json
import os
import subprocess
from dataclasses import replace
from datetime import UTC, datetime

import pytest

from shuhari_research import cli
from shuhari_research.anki_collection import Collection
from shuhari_research.forward import METADATA_KEYS, frozen_validate
from shuhari_research.model_fsrs import run_subprocess
from shuhari_research.split import TooLittleData

from tests.support.histories import special_log, synthetic_logs
from tests.support.logs import rev
from tests.support.runners import SeedQualityRunner, SizedRunner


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


FROZEN_NOW = datetime(2026, 11, 10, 12, 0, 0, tzinfo=UTC)
# What `tool_metadata` returns; `code_version` comes from the repository.
TOOL = {"fsrs_revision": "a" * 40, "driver_sha256": "d" * 64, "training": "test training", "uv_lock_sha256": "e" * 64}
SOURCE = {"kind": "collection", "path": "/collections/test.anki2", "sha256": "c" * 64, "rollover_hour": 0, "local_offset_minutes_west": 360}



def test_a_source_names_its_file_relative_to_the_repository_root(tmp_path):
    path = tmp_path / "collection.anki2"
    path.write_bytes(b"collection")
    source = cli.collection_source(path, Collection(logs={}, note_of_card={}, deck_of_card={}, rollover_hour=4, local_offset_minutes_west=360))
    assert not os.path.isabs(source["path"]) and (cli.REPOSITORY_ROOT / source["path"]).resolve() == path.resolve()

def git_clean(argv, _):
    return (0, "abc123\n", "") if "rev-parse" in argv else (0, "", "")


def git_dirty(argv, _):
    return (0, "abc123\n", "") if "rev-parse" in argv else (0, "?? research/new.py\n", "")


def synthetic_collection(local_offset_minutes_west=360):
    logs = synthetic_logs()
    # Rollover at local midnight, six hours west of UTC: the 06:00 UTC rollover the synthetic history is built around.
    return Collection(logs=logs, note_of_card={card: card // 2 for card in logs}, deck_of_card={card: 1 for card in logs}, rollover_hour=0, local_offset_minutes_west=local_offset_minutes_west)


def middle_review_ms(collection):
    times = sorted(review.time_ms for log in collection.logs.values() for review in log)
    return times[len(times) // 2]


def git(*argv):
    subprocess.run(["git", *argv], check=True, capture_output=True)


def committed_frozen(tmp_path, cutoff_ms=None):
    """A frozen file of the synthetic collection, committed in a fresh repository."""
    repo = tmp_path / "repo"
    repo.mkdir(parents=True)
    git("init", "-q", str(repo))
    collection = synthetic_collection()
    path = repo / "frozen.json"
    cli.freeze_write(collection, SOURCE, path, middle_review_ms(collection) if cutoff_ms is None else cutoff_ms, 1, 1, None, SizedRunner(), TOOL, git_clean, FROZEN_NOW)
    git("-C", str(repo), "add", "frozen.json")
    git("-C", str(repo), "-c", "user.name=test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "commit", "-q", "-m", "freeze")
    return path, collection


def test_tool_metadata_and_the_code_version_are_what_a_frozen_file_records(tmp_path):
    binary = tmp_path / "fsrs-driver"
    binary.write_text("")
    assert set(cli.tool_metadata(binary)) | {"code_version"} == set(METADATA_KEYS)


def test_freeze_refuses_an_existing_output_before_fitting(tmp_path):
    out = tmp_path / "frozen.json"
    out.write_text("{}")
    runner = SizedRunner()
    with pytest.raises(cli.UserError, match="exists"):
        cli.freeze_write(synthetic_collection(), SOURCE, out, None, 1, 1, None, runner, TOOL, git_clean, FROZEN_NOW)
    assert runner.fits == [] and out.read_text() == "{}"


def test_freeze_refuses_uncommitted_research_code_before_fitting(tmp_path):
    runner = SizedRunner()
    with pytest.raises(cli.UserError, match="not committed"):
        cli.freeze_write(synthetic_collection(), SOURCE, tmp_path / "frozen.json", None, 1, 1, None, runner, TOOL, git_dirty, FROZEN_NOW)
    assert runner.fits == [] and not (tmp_path / "frozen.json").exists()


def test_freeze_of_a_history_with_nothing_to_fit_is_a_user_error(tmp_path):
    empty = replace(synthetic_collection(), logs={1: [rev(1000), rev(90_000_000)]})
    with pytest.raises(cli.UserError, match="nothing to fit"):
        cli.freeze_write(empty, SOURCE, tmp_path / "frozen.json", None, 1, 1, None, SizedRunner(), TOOL, git_clean, FROZEN_NOW)


def test_freeze_defaults_the_cutoff_to_the_last_review_and_records_its_provenance(tmp_path):
    collection = synthetic_collection()
    out = tmp_path / "nested" / "frozen.json"
    cli.freeze_write(collection, SOURCE, out, None, 1, 1, None, SizedRunner(), TOOL, git_clean, FROZEN_NOW)
    frozen = json.loads(out.read_text())
    frozen_validate(frozen)
    assert frozen["cutoff_ms"] == max(review.time_ms for log in collection.logs.values() for review in log) and frozen["reviews_after_cutoff_in_source"] == 0
    assert frozen["source"] == SOURCE and frozen["created_utc"] == "2026-11-10T12:00:00Z" and frozen["code_version"] == "abc123"
    assert {key: frozen[key] for key in TOOL} == TOOL


def test_freeze_with_several_seeds_and_a_post_hoc_reason_records_both(tmp_path):
    collection = synthetic_collection()
    out = tmp_path / "frozen.json"
    runner = SeedQualityRunner(collection.logs, {3: 0.8})
    cli.freeze_write(collection, SOURCE, out, None, 1, 4, "test-reason", runner, TOOL, git_clean, FROZEN_NOW)
    frozen = json.loads(out.read_text())
    frozen_validate(frozen)
    assert frozen["conditions"]["C4"]["seed"] == 3 and frozen["conditions"]["C4"]["seeds_tried"] == [1, 2, 3, 4]
    assert frozen["added_after_analysis"] is True and frozen["added_after_analysis_reason"] == "test-reason"


def test_freeze_arguments_are_checked_before_anything_runs():
    base = ["freeze", "--collection", "/c.anki2", "--out", "/o.json"]
    for extra in (
        ["--pre-registered", "--fit-seeds", "0"],
        ["--added-after-analysis", " "],
        # Exactly one of the two: a post-hoc file cannot be written unmarked.
        [],
        ["--pre-registered", "--added-after-analysis", "why"],
    ):
        with pytest.raises(SystemExit):
            cli.main([*base, *extra])


def test_score_reports_how_each_condition_was_fitted(tmp_path):
    path, collection = committed_frozen(tmp_path)
    report = json.loads((cli.score_write(path, collection, SOURCE, tmp_path / "scores", SizedRunner(), TOOL, run_subprocess, FROZEN_NOW) / "report.json").read_text())
    assert report["frozen"]["fits"] == {name: {"seed": 1, "seeds_tried": [1], "training_loss": report["frozen"]["fits"][name]["training_loss"]} for name in ("C1", "C4")}
    assert report["frozen"]["added_after_analysis_reason"] is None


def test_score_refuses_a_frozen_file_that_is_not_committed_as_it_is(tmp_path):
    collection = synthetic_collection()
    repo = tmp_path / "repo"
    repo.mkdir()
    git("init", "-q", str(repo))
    untracked = repo / "frozen.json"
    cli.freeze_write(collection, SOURCE, untracked, middle_review_ms(collection), 1, 1, None, SizedRunner(), TOOL, git_clean, FROZEN_NOW)
    with pytest.raises(cli.UserError, match="not committed"):
        cli.score_write(untracked, collection, SOURCE, tmp_path / "scores", SizedRunner(), TOOL, run_subprocess, FROZEN_NOW)
    path, collection = committed_frozen(tmp_path / "second")
    path.write_text(path.read_text().replace('"seed": 1,', '"seed": 2,'))
    with pytest.raises(cli.UserError, match="differs from its committed version"):
        cli.score_write(path, collection, SOURCE, tmp_path / "scores", SizedRunner(), TOOL, run_subprocess, FROZEN_NOW)
    outside = tmp_path / "outside" / "frozen.json"
    outside.parent.mkdir()
    outside.write_text("{}")
    with pytest.raises(cli.UserError, match="git"):
        cli.score_write(outside, collection, SOURCE, tmp_path / "scores", SizedRunner(), TOOL, run_subprocess, FROZEN_NOW)
    assert not (tmp_path / "scores").exists()


def test_score_writes_a_new_report_directory_and_never_overwrites_one(tmp_path):
    path, collection = committed_frozen(tmp_path)
    later = FROZEN_NOW.replace(day=30)
    report_dir = cli.score_write(path, collection, SOURCE, tmp_path / "scores", SizedRunner(), TOOL, run_subprocess, later)
    assert report_dir.parent == tmp_path / "scores"
    report = json.loads((report_dir / "report.json").read_text(), parse_constant=lambda name: pytest.fail(f"report.json holds {name}"))
    assert report["frozen"]["path"] == str(path) and report["frozen"]["sha256"] == cli.sha256_of(path) and len(report["frozen"]["git_blob"]) == 40
    assert report["targets"]["all"] > 0 and set(report["verdicts"]) == {"item_1", "item_2"} and report["interim"]
    assert (report_dir / "report.md").read_text().startswith("# ")
    before = (report_dir / "report.json").read_text()
    with pytest.raises(cli.UserError, match="exists"):
        cli.score_write(path, collection, SOURCE, tmp_path / "scores", SizedRunner(), TOOL, run_subprocess, later)
    assert (report_dir / "report.json").read_text() == before


def test_score_refuses_a_driver_built_from_another_fsrs_revision(tmp_path):
    path, collection = committed_frozen(tmp_path)
    with pytest.raises(cli.UserError, match="fsrs"):
        cli.score_write(path, collection, SOURCE, tmp_path / "scores", SizedRunner(), {**TOOL, "fsrs_revision": "b" * 40}, run_subprocess, FROZEN_NOW)
    assert not (tmp_path / "scores").exists()


def test_score_keeps_the_frozen_day_phase_and_notes_what_changed(tmp_path):
    path, collection = committed_frozen(tmp_path, cutoff_ms=special_log()[0].time_ms - 1)
    same = json.loads((cli.score_write(path, collection, SOURCE, tmp_path / "same", SizedRunner(), TOOL, run_subprocess, FROZEN_NOW) / "report.json").read_text())
    moved = replace(collection, local_offset_minutes_west=300)
    changed = json.loads((cli.score_write(path, moved, {**SOURCE, "local_offset_minutes_west": 300}, tmp_path / "changed", SizedRunner(), {**TOOL, "driver_sha256": "f" * 64, "uv_lock_sha256": "0" * 64}, run_subprocess, FROZEN_NOW) / "report.json").read_text())
    # The research code here is not the frozen file's made-up commit, so both reports note it.
    assert {note["kind"] for note in same["notes"]} == {"code_version"}
    assert {note["kind"] for note in changed["notes"]} == {"code_version", "local_offset_minutes_west", "driver_sha256", "uv_lock_sha256"}
    for key in ("next_day_at_s", "targets", "metrics", "comparisons", "calibration", "verdicts"):
        assert changed[key] == same[key], key
