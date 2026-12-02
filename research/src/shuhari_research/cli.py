"""Command-line entry point for the backtests. All data paths are given explicitly and absolutely."""

import argparse
import hashlib
import json
import logging
import os
import random
import re
import sys
import traceback
from collections.abc import Mapping, Sequence
from datetime import UTC, datetime
from pathlib import Path

from shuhari_research.model_fsrs import FallbackError, ProcessRunner, run_subprocess

log = logging.getLogger("shuhari_research")

RESEARCH_ROOT = Path(__file__).resolve().parents[2]
REPOSITORY_ROOT = RESEARCH_ROOT.parent
DRIVER_LOCK = RESEARCH_ROOT / "fsrs-driver" / "Cargo.lock"
DRIVER_BINARY = RESEARCH_ROOT / "fsrs-driver" / "target" / "release" / "fsrs-driver"
N_FOLDS = 5
SESSION_GAP_MS = 30 * 60 * 1000
# fsrs-rs's TrainingConfig::default() drops training items with a history longer than this.
TRAINING_MAX_HISTORY = 256
# The benchmark result files the harness check compares against, inside srs-benchmark's result directory.
BENCHMARK_MOVING_AVERAGE = "MOVING-AVG-short-secs.jsonl"
BENCHMARK_DEFAULT_FSRS7 = "FSRS-7-default-short-secs.jsonl"
# Our default-parameter FSRS-7 should match the benchmark's to within the effect of its whole-second gap truncation.
DEFAULT_FSRS7_TOLERANCE = 1.5e-3
OUTCOME_FILE = "outcome.json"
# Appended to the commit by `code_version` when the research tree has changes the commit does not hold.
CODE_UNCOMMITTED = "+uncommitted"


TRAINING_DESCRIPTION = f"fsrs-rs TrainingConfig::default() with the seed set: each model version uses its own epochs and learning rate, batch size 512, and training items with more than {TRAINING_MAX_HISTORY} reviews of history are dropped; enable_short_term on; no scheduling penalties"
# The seed `freeze` fits with unless told otherwise: the first seed of the owner's backtest.
FREEZE_SEED = 1


class UserError(Exception):
    """A mistake in how the tool was invoked or in the files it was pointed at; printed without a traceback."""


def absolute_path(text: str) -> Path:
    path = Path(text)
    if not path.is_absolute():
        raise argparse.ArgumentTypeError(f"{text!r} must be an absolute path")
    return path


def positive_int(text: str) -> int:
    value = int(text)
    if value < 1:
        raise argparse.ArgumentTypeError(f"{text!r} is not a positive count")
    return value


def reason_text(text: str) -> str:
    if not text.strip():
        raise argparse.ArgumentTypeError("the reason is empty")
    return text


def comma_list(text: str) -> list[str]:
    return [part for part in text.split(",") if part]


def sha256_of(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def fsrs_revision() -> str:
    """The fsrs-rs commit the driver's lock file pins."""
    match = re.search(r'name = "fsrs"\nversion = "[^"]+"\nsource = "git\+[^#"]+#([0-9a-f]{40})"', DRIVER_LOCK.read_text())
    if match is None:
        raise UserError(f"could not find the fsrs git revision in {DRIVER_LOCK}")
    return match.group(1)


def driver_binary() -> Path:
    """The built driver, refused if it is missing or older than the lock file that says what it should be built from."""
    if not DRIVER_BINARY.exists():
        raise UserError(f"{DRIVER_BINARY} is not built; run `cargo build --release` in {DRIVER_BINARY.parents[2]}")
    if DRIVER_BINARY.stat().st_mtime < DRIVER_LOCK.stat().st_mtime:
        raise UserError(f"{DRIVER_BINARY} is older than {DRIVER_LOCK}; rebuild it with `cargo build --release`")
    return DRIVER_BINARY


def code_version(run_process: ProcessRunner) -> str:
    """The repository commit the research code is at, marked if the working tree differs from it."""
    code, head, stderr = run_process(["git", "-C", str(RESEARCH_ROOT), "rev-parse", "HEAD"], "")
    if code != 0:
        raise UserError(f"could not read the repository commit: {stderr.strip()}")
    code, status, stderr = run_process(["git", "-C", str(RESEARCH_ROOT), "status", "--porcelain", "--", "."], "")
    if code != 0:
        raise UserError(f"could not read the repository status: {stderr.strip()}")
    return head.strip() + (CODE_UNCOMMITTED if status.strip() else "")


def tool_metadata(binary: Path) -> dict:
    """What produced a result apart from the research code's version: the library revision, driver build, training settings and locked dependencies."""
    return {
        "fsrs_revision": fsrs_revision(),
        "driver_sha256": sha256_of(binary),
        "training": TRAINING_DESCRIPTION,
        "uv_lock_sha256": sha256_of(RESEARCH_ROOT / "uv.lock"),
    }


def collection_load(path: Path):
    """Read an Anki collection, turning a file the reader cannot use into a user error."""
    from shuhari_research.anki_collection import CollectionError, collection_read

    try:
        return collection_read(path)
    except CollectionError as error:
        raise UserError(str(error)) from error


def source_path_text(path: Path) -> str:
    """A data file's path as a source records it: relative to the repository root, so that a committed frozen file names no home directory. It resolves from `REPOSITORY_ROOT` of a checkout at the same depth."""
    return os.path.relpath(path, REPOSITORY_ROOT)


def collection_source(path: Path, collection) -> dict:
    return {"kind": "collection", "path": source_path_text(path), "sha256": sha256_of(path), "rollover_hour": collection.rollover_hour, "local_offset_minutes_west": collection.local_offset_minutes_west}


def collection_next_day_at_s(collection) -> int:
    """The day rollover after the collection's last review, which fixes Anki's day boundaries for every review in it."""
    from shuhari_research.elapsed import next_day_at_after

    return next_day_at_after(collection_last_review_ms(collection), collection.rollover_hour, collection.local_offset_minutes_west)


def collection_last_review_ms(collection) -> int:
    return max(review.time_ms for reviews in collection.logs.values() for review in reviews)


def raw10k_sample(archive: Path, out_dir: Path, seed: int, count: int, run_process: ProcessRunner) -> list[int]:
    """Extract a seeded uniform sample of users' files from the raw archive into `out_dir`, and return their ids in sample order."""
    code, stdout, stderr = run_process(["7z", "l", "-ba", str(archive)], "")
    if code != 0:
        raise UserError(f"could not list {archive}: {stderr.strip()}")
    user_ids = sorted(int(Path(line.split()[-1]).stem) for line in stdout.splitlines() if line.strip().endswith(".revlog"))
    if count > len(user_ids):
        raise UserError(f"asked for {count} users but the archive holds {len(user_ids)}")
    sample = random.Random(seed).sample(user_ids, count)
    out_dir.mkdir(parents=True, exist_ok=False)
    code, _, stderr = run_process(["7z", "x", "-y", f"-o{out_dir}", str(archive), *[f"revlogs/{user}.revlog" for user in sample]], "")
    if code != 0:
        raise UserError(f"extraction from {archive} failed: {stderr.strip()}")
    (out_dir / "sample.json").write_text(json.dumps({"archive": str(archive), "seed": seed, "users": sample}))
    return sample


def sample_users(raw_dir: Path) -> list[int]:
    sample_file = raw_dir / "sample.json"
    if not sample_file.exists():
        raise UserError(f"{raw_dir} has no sample.json; create it with the raw10k-sample command")
    return json.loads(sample_file.read_text())["users"]


def published_rows(path: Path) -> dict[int, tuple[int, float]]:
    if not path.exists():
        raise UserError(f"{path} does not exist; point --benchmark-results at srs-benchmark's result directory")
    rows = (json.loads(line) for line in path.read_text().splitlines())
    return {row["user"]: (row["size"], row["metrics"]["LogLoss"]) for row in rows}


def harness_check(raw_dir: Path, benchmark_results: Path, count: int) -> bool:
    """Compare this harness with srs-benchmark's published per-user rows, two ways. True if every user passes both.

    The moving average must match exactly (reviews evaluated, and log loss to the published six decimals). Default-parameter FSRS-7, predicted through the production path, must match within `DEFAULT_FSRS7_TOLERANCE`.
    """
    from shuhari_research.anki_raw10k import raw_user_read
    from shuhari_research.harness import benchmark_default_fsrs7, benchmark_moving_average
    from shuhari_research.model_fsrs import FsrsDriver

    moving = published_rows(benchmark_results / BENCHMARK_MOVING_AVERAGE)
    default = published_rows(benchmark_results / BENCHMARK_DEFAULT_FSRS7)
    runner = FsrsDriver(driver_binary(), run_subprocess)
    all_pass = True
    for user in sample_users(raw_dir)[:count]:
        if user not in moving or user not in default:
            raise UserError(f"the benchmark results have no row for user {user}")
        raw = raw_user_read(raw_dir / "revlogs" / f"{user}.revlog")
        size, loss = benchmark_moving_average(raw.logs)
        exact = size == moving[user][0] and abs(loss - moving[user][1]) < 5e-7
        scored, matched, fsrs_loss = benchmark_default_fsrs7(raw.logs, raw.next_day_at_s, SESSION_GAP_MS, runner)
        close = scored == default[user][0] and abs(fsrs_loss - default[user][1]) < DEFAULT_FSRS7_TOLERANCE
        all_pass &= exact and close
        print(
            f"user {user:>5}  moving average: size {size} vs {moving[user][0]}, log loss {loss:.6f} vs {moving[user][1]:.6f} {'ok' if exact else 'MISMATCH'}"
            f"  |  default FSRS-7: {matched} of {scored} reviews matched (benchmark {default[user][0]}), log loss {fsrs_loss:.4f} vs {default[user][1]:.4f} {'ok' if close else 'MISMATCH'}"
        )
    return all_pass


def backtest_to_run_dir(
    logs: Mapping[int, Sequence],
    note_of_card: Mapping[int, int],
    deck_of_card: Mapping[int, int],
    next_day_at_s: int,
    source: dict,
    condition_names: Sequence[str],
    seeds: Sequence[int],
    out_root: Path,
) -> Path:
    """Run the backtest for one user and write targets, predictions, the review stream and `run.json` to a new run directory under `out_root`."""
    import numpy as np

    from shuhari_research.backtest import CONDITIONS, backtest_run
    from shuhari_research.history import cram_count, fsrs_era_start_ms
    from shuhari_research.model_fsrs import FsrsDriver

    binary = driver_binary()
    unknown = [name for name in condition_names if name not in CONDITIONS]
    if unknown:
        raise UserError(f"unknown conditions {unknown}; known: {sorted(CONDITIONS)}")
    config = {
        "source": source,
        "conditions": list(condition_names),
        "seeds": list(seeds),
        "n_folds": N_FOLDS,
        "session_gap_ms": SESSION_GAP_MS,
        "next_day_at_s": next_day_at_s,
        **tool_metadata(binary),
        "code_version": code_version(run_subprocess),
    }
    run_id = datetime.now(UTC).strftime("%Y%m%dT%H%M%SZ") + "-" + hashlib.sha256(json.dumps(config, sort_keys=True).encode()).hexdigest()[:8]
    result = backtest_run(logs, note_of_card, deck_of_card, next_day_at_s, [CONDITIONS[name] for name in condition_names], seeds, N_FOLDS, SESSION_GAP_MS, FsrsDriver(binary, run_subprocess))
    fallbacks = result.predictions.loc[result.predictions["fallback"] != "none", ["condition", "seed", "fold", "fallback"]].drop_duplicates()
    targets = result.targets
    run_dir = out_root / run_id
    run_dir.mkdir(parents=True, exist_ok=False)
    targets.to_parquet(run_dir / "targets.parquet", index=False)
    result.predictions.to_parquet(run_dir / "predictions.parquet", index=False)
    np.save(run_dir / "stream_times_ms.npy", result.stream_times_ms)
    summary = {
        **config,
        "run_id": run_id,
        "fold_boundaries_ms": result.boundaries,
        "fsrs_era_start_ms": fsrs_era_start_ms(logs),
        "cards": len(logs),
        "reviews": sum(len(reviews) for reviews in logs.values()),
        "cram_rows": sum(cram_count(reviews) for reviews in logs.values()),
        "targets": len(targets),
        "targets_inter": int(targets["inter"].sum()),
        "targets_tested": int((targets["fold"] >= 0).sum()),
        "targets_beyond_training_cap": int((targets["position"] >= TRAINING_MAX_HISTORY).sum()),
        "fallbacks": fallbacks.to_dict(orient="records"),
    }
    (run_dir / "run.json").write_text(json.dumps(summary, indent=2))
    return run_dir


def run_fallbacks(run_dir: Path) -> list[dict]:
    return json.loads((run_dir / "run.json").read_text())["fallbacks"]


def run_owner(collection_path: Path, condition_names: Sequence[str], seeds: Sequence[int], out_root: Path) -> Path:
    """Backtest an Anki collection. Any fit that fell back to untrained parameters fails the run, after it has been written for inspection."""
    collection = collection_load(collection_path)
    source = collection_source(collection_path, collection)
    run_dir = backtest_to_run_dir(collection.logs, collection.note_of_card, collection.deck_of_card, collection_next_day_at_s(collection), source, condition_names, seeds, out_root)
    if fallbacks := run_fallbacks(run_dir):
        raise FallbackError(f"untrained parameters were returned for {fallbacks}; the run is in {run_dir}")
    return run_dir


def run_raw_user(raw_dir: Path, user: int, condition_names: Sequence[str], seeds: Sequence[int], out_root: Path) -> Path:
    from shuhari_research.anki_raw10k import raw_user_read

    path = raw_dir / "revlogs" / f"{user}.revlog"
    raw = raw_user_read(path)
    source = {"kind": "raw10k", "path": source_path_text(path), "sha256": sha256_of(path), "user": user}
    return backtest_to_run_dir(raw.logs, raw.note_of_card, raw.deck_of_card, raw.next_day_at_s, source, condition_names, seeds, out_root)


def report_run(run_dir: Path, n_resamples: int, n_placebo: int, bootstrap_seed: int) -> Path:
    """Write `report.json` and `report.md` into a run directory from its targets and predictions."""
    import numpy as np
    import pandas as pd

    from shuhari_research.report import report_build
    from shuhari_research.report_markdown import report_markdown

    if not (run_dir / "run.json").exists():
        raise UserError(f"{run_dir} is not a run directory (no run.json)")
    run = json.loads((run_dir / "run.json").read_text())
    targets = pd.read_parquet(run_dir / "targets.parquet")
    predictions = pd.read_parquet(run_dir / "predictions.parquet")
    report = report_build(targets, predictions, np.load(run_dir / "stream_times_ms.npy"), n_resamples, n_placebo, bootstrap_seed)
    (run_dir / "report.json").write_text(json.dumps(report, indent=2))
    notes = []
    if run["cram_rows"]:
        notes.append(f"{run['cram_rows']} reviews in a filtered deck with rescheduling off were dropped from histories. They are real exposures; no run that keeps them as history has been made.")
    if run["targets_beyond_training_cap"]:
        notes.append(f"{run['targets_beyond_training_cap']} targets have more than {TRAINING_MAX_HISTORY} earlier reviews; the library leaves such items out of training, though they are still predicted and scored.")
    if run["fallbacks"]:
        notes.append(f"UNTRAINED PARAMETERS were returned for {len(run['fallbacks'])} fits; comparisons involving those conditions are not valid.")
    source = run["source"]
    title = f"Backtest {run['run_id']}: {source['kind']} {source.get('user', Path(source['path']).name)}"
    (run_dir / "report.md").write_text(report_markdown(report, title, notes))
    return run_dir / "report.md"


def code_version_committed(run_process: ProcessRunner) -> str:
    """The commit the research code is at, refused unless the research tree holds nothing the commit does not: a frozen file must name code that can be checked out."""
    version = code_version(run_process)
    if version.endswith(CODE_UNCOMMITTED):
        raise UserError(f"{RESEARCH_ROOT} has changes that are not committed (see `git status -- {RESEARCH_ROOT}`); commit or stash them first, so that the frozen file names the code that produced it")
    return version


def frozen_committed_blob(frozen_path: Path, run_process: ProcessRunner) -> str:
    """The git blob of a frozen file, refused unless the file is committed at HEAD and identical to what was committed: only a file that cannot have been edited since it was frozen is scored."""
    code, top, stderr = run_process(["git", "-C", str(frozen_path.parent), "rev-parse", "--show-toplevel"], "")
    if code != 0:
        raise UserError(f"{frozen_path} is not inside a git repository ({stderr.strip()}); a frozen file is scored only once it is committed")
    top_path = Path(top.strip())
    relative = frozen_path.resolve().relative_to(top_path.resolve()).as_posix()
    code, committed, _ = run_process(["git", "-C", str(top_path), "rev-parse", "--verify", "--quiet", f"HEAD:{relative}"], "")
    if code != 0:
        raise UserError(f"{frozen_path} is not committed at HEAD of {top_path}; commit it before scoring it")
    code, actual, stderr = run_process(["git", "-C", str(top_path), "hash-object", "--no-filters", str(frozen_path)], "")
    if code != 0:
        raise UserError(f"could not hash {frozen_path}: {stderr.strip()}")
    if actual.strip() != committed.strip():
        raise UserError(f"{frozen_path} differs from its committed version at HEAD; restore it with `git -C {top_path} checkout -- {relative}`")
    return committed.strip()


def freeze_write(collection, source: dict, out_path: Path, cutoff_ms: int | None, seed: int, fit_seeds: int, added_after_analysis: str | None, runner, metadata: dict, run_process: ProcessRunner, now: datetime) -> dict:
    """Fit the frozen conditions on a collection's history up to the cutoff (by default its last review) and write them, with the rules they will be judged by, to a new file. The proposed model is fitted with `fit_seeds` seeds from `seed` on, keeping the lowest training loss; `added_after_analysis` marks a file made after its snapshot was analysed, with the reason (see `forward.frozen_fit`). Refused unless the research code is committed."""
    from shuhari_research.forward import frozen_fit, utc_text
    from shuhari_research.split import TooLittleData

    if out_path.exists():
        raise UserError(f"{out_path} already exists; a frozen file is never overwritten")
    version = code_version_committed(run_process)
    if cutoff_ms is None:
        cutoff_ms = collection_last_review_ms(collection)
    try:
        frozen = frozen_fit(collection.logs, collection.note_of_card, collection.deck_of_card, collection_next_day_at_s(collection), SESSION_GAP_MS, cutoff_ms, seed, fit_seeds, runner, source, {**metadata, "code_version": version}, utc_text(now), added_after_analysis)
    except TooLittleData as error:
        raise UserError(f"{source['path']} has nothing to fit on: {error}") from error
    out_path.parent.mkdir(parents=True, exist_ok=True)
    try:
        with out_path.open("x") as handle:
            handle.write(json.dumps(frozen, indent=2, sort_keys=True, allow_nan=False) + "\n")
    except FileExistsError as error:
        raise UserError(f"{out_path} already exists; a frozen file is never overwritten") from error
    return frozen


def score_write(frozen_path: Path, collection, source: dict, out_dir: Path, runner, metadata: dict, run_process: ProcessRunner, now: datetime) -> Path:
    """Score a committed frozen file on a later collection into a new directory under `out_dir`, holding `report.json` and `report.md`."""
    from shuhari_research.forward import frozen_added_after_analysis, frozen_fits, frozen_score, frozen_validate, utc_text, utc_text_ms
    from shuhari_research.report_markdown import forward_markdown
    from shuhari_research.split import TooLittleData

    blob = frozen_committed_blob(frozen_path, run_process)
    try:
        frozen = json.loads(frozen_path.read_text())
    except json.JSONDecodeError as error:
        raise UserError(f"{frozen_path} is not a frozen file: {error}") from error
    frozen_validate(frozen)
    if metadata["fsrs_revision"] != frozen["fsrs_revision"]:
        raise UserError(f"the driver is built from fsrs {metadata['fsrs_revision']} but the parameters were frozen under fsrs {frozen['fsrs_revision']}; rebuild the driver at the frozen revision")
    current = {**metadata, "code_version": code_version(run_process)}
    notes = []
    for key in ("rollover_hour", "local_offset_minutes_west"):
        if source[key] != frozen["source"][key]:
            notes.append({"kind": key, "text": f"The collection's {key} is now {source[key]}; it was {frozen['source'][key]} when frozen. Anki days here are the frozen ones, as the parameters were fitted on them."})
    for key, what in (("driver_sha256", "driver binary"), ("code_version", "research code"), ("uv_lock_sha256", "locked Python dependencies")):
        if current[key] != frozen[key]:
            notes.append({"kind": key, "text": f"The {what} differs from when the parameters were frozen ({key} {current[key]} now, {frozen[key]} then)."})
    try:
        report = frozen_score(frozen, collection.logs, collection.note_of_card, collection.deck_of_card, SESSION_GAP_MS, runner)
    except TooLittleData as error:
        raise UserError(f"{source['path']} has nothing to score: {error}") from error
    report = {
        **report,
        "frozen": {"path": str(frozen_path), "git_blob": blob, "sha256": sha256_of(frozen_path), "source": frozen["source"], "created_utc": frozen["created_utc"], "fits": frozen_fits(frozen), "added_after_analysis_reason": frozen_added_after_analysis(frozen), "code_version": frozen["code_version"]},
        "source": source,
        "scored_utc": utc_text(now),
        "last_review_utc": utc_text_ms(collection_last_review_ms(collection)),
        "tool": current,
        "notes": notes,
    }
    report_dir = out_dir / f"scored-{now.astimezone(UTC).strftime('%Y%m%dT%H%M%SZ')}-{source['sha256'][:8]}"
    try:
        report_dir.mkdir(parents=True, exist_ok=False)
    except FileExistsError as error:
        raise UserError(f"{report_dir} already exists; a report is never overwritten") from error
    (report_dir / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False))
    (report_dir / "report.md").write_text(forward_markdown(report, f"Forward check of {frozen_path.name} on {Path(source['path']).name}"))
    return report_dir


def _sample_user_job(job: tuple) -> dict:
    """Backtest and report one sampled user, and record what happened in the user's directory so that the summary can be rebuilt without rerunning."""
    from shuhari_research.split import TooLittleData

    raw_dir, user, condition_names, seeds, user_root, n_resamples, n_placebo, bootstrap_seed = job
    user_root.mkdir(parents=True, exist_ok=False)
    try:
        run_dir = run_raw_user(raw_dir, user, condition_names, seeds, user_root)
        if run_fallbacks(run_dir):
            outcome = {"user": user, "status": "excluded", "reason": "a fit fell back to untrained parameters", "run_dir": str(run_dir)}
        else:
            report_run(run_dir, n_resamples, n_placebo, bootstrap_seed)
            outcome = {"user": user, "status": "ok", "run_dir": str(run_dir)}
    except TooLittleData as error:
        # Expected for some users of a large sample. They are listed in the summary as excluded.
        outcome = {"user": user, "status": "excluded", "reason": str(error)}
    except Exception:  # noqa: BLE001 - one user's failure must not discard the others' finished work; it is recorded, logged, and fails the command.
        log.error("user %d failed:\n%s", user, traceback.format_exc())
        outcome = {"user": user, "status": "failed", "error": traceback.format_exc()}
    (user_root / OUTCOME_FILE).write_text(json.dumps(outcome, indent=2))
    return outcome


def summarise_sample(out_root: Path, owner_run_dir: Path | None, n_resamples: int, bootstrap_seed: int) -> tuple[Path, int]:
    """Write the across-user summary from the per-user outcomes already in `out_root`. Returns the summary path and how many users failed."""
    from shuhari_research.aggregate import aggregate_reports
    from shuhari_research.report_markdown import aggregate_markdown

    outcomes = [json.loads(path.read_text()) for path in sorted(out_root.glob(f"user-*/{OUTCOME_FILE}"))]
    if not outcomes:
        raise UserError(f"{out_root} holds no per-user outcomes")
    reports = {outcome["user"]: json.loads((Path(outcome["run_dir"]) / "report.json").read_text()) for outcome in outcomes if outcome["status"] == "ok"}
    if not reports:
        raise UserError("no sampled user could be analysed")
    owner = None
    if owner_run_dir is not None:
        if not (owner_run_dir / "report.json").exists():
            raise UserError(f"{owner_run_dir} has no report.json; run the report command on it first")
        owner = json.loads((owner_run_dir / "report.json").read_text())
    summary = aggregate_reports(reports, owner, n_resamples, bootstrap_seed)
    summary["excluded"] = [{"user": outcome["user"], "reason": outcome["reason"]} for outcome in outcomes if outcome["status"] == "excluded"]
    summary["failed"] = [{"user": outcome["user"], "error": outcome["error"]} for outcome in outcomes if outcome["status"] == "failed"]
    summary["settings"] = {"n_resamples": n_resamples, "bootstrap_seed": bootstrap_seed, "owner_run_dir": str(owner_run_dir) if owner_run_dir else None}
    (out_root / "summary.json").write_text(json.dumps(summary, indent=2))
    (out_root / "summary.md").write_text(aggregate_markdown(summary, f"10k sample: {len(reports)} users in {out_root.name}"))
    return out_root / "summary.md", len(summary["failed"])


def run_raw_sample(raw_dir: Path, count: int, condition_names: Sequence[str], seeds: Sequence[int], out_root: Path, n_resamples: int, n_placebo: int, bootstrap_seed: int, workers: int) -> None:
    """Backtest and report the first `count` users of an extracted sample, each into its own directory under a new `out_root`."""
    from concurrent.futures import ProcessPoolExecutor

    users = sample_users(raw_dir)[:count]
    driver_binary()
    out_root.mkdir(parents=True, exist_ok=False)
    jobs = [(raw_dir, user, list(condition_names), list(seeds), out_root / f"user-{user}", n_resamples, n_placebo, bootstrap_seed) for user in users]
    with ProcessPoolExecutor(max_workers=workers) as pool:
        list(pool.map(_sample_user_job, jobs))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="shuhari-research")
    commands = parser.add_subparsers(dest="command", required=True)

    sample = commands.add_parser("raw10k-sample", help="extract a seeded sample of users from the raw 10k archive")
    sample.add_argument("--archive", type=absolute_path, required=True)
    sample.add_argument("--out-dir", type=absolute_path, required=True, help="must not exist yet; name it after the seed")
    sample.add_argument("--seed", type=int, required=True)
    sample.add_argument("--count", type=int, required=True)

    check = commands.add_parser("harness-check", help="reproduce srs-benchmark's published per-user rows")
    check.add_argument("--raw-dir", type=absolute_path, required=True)
    check.add_argument("--benchmark-results", type=absolute_path, required=True, help="srs-benchmark's result directory")
    check.add_argument("--count", type=int, required=True)

    owner = commands.add_parser("run-owner", help="backtest an Anki collection file")
    owner.add_argument("--collection", type=absolute_path, required=True)
    raw = commands.add_parser("run-raw-user", help="backtest one user from an extracted raw 10k sample")
    raw.add_argument("--raw-dir", type=absolute_path, required=True)
    raw.add_argument("--user", type=int, required=True)
    batch = commands.add_parser("run-raw-sample", help="backtest, report and summarise many users of an extracted raw 10k sample")
    batch.add_argument("--raw-dir", type=absolute_path, required=True)
    batch.add_argument("--count", type=int, required=True, help="how many users of the sample, in sample order")
    batch.add_argument("--workers", type=int, required=True)
    for run in (owner, raw, batch):
        run.add_argument("--conditions", type=comma_list, required=True, help="comma-separated condition names, e.g. C1,C3,C3r,C4i,C4")
        run.add_argument("--seeds", type=lambda text: [int(part) for part in comma_list(text)], required=True, help="comma-separated training seeds")
        run.add_argument("--out-root", type=absolute_path, required=True, help="for one user, a new run directory is created inside; for a sample, this directory itself is created and must not exist")

    report = commands.add_parser("report", help="analyse a finished run")
    report.add_argument("--run-dir", type=absolute_path, required=True)
    summarise = commands.add_parser("summarise-sample", help="rebuild the across-user summary of a finished sample run")
    summarise.add_argument("--out-root", type=absolute_path, required=True)
    for analysed in (report, batch):
        analysed.add_argument("--placebos", type=int, required=True, help="placebo session segmentations")
    for analysed in (report, batch, summarise):
        analysed.add_argument("--resamples", type=int, required=True, help="bootstrap resamples per interval")
        analysed.add_argument("--bootstrap-seed", type=int, required=True)
    for summarised in (batch, summarise):
        summarised.add_argument("--owner-run-dir", type=absolute_path, help="a reported owner run, to place the owner in each distribution")

    freeze = commands.add_parser("freeze", help="fit the proposed model and its rival on a collection up to a cutoff and freeze them with their scoring rules; needs a committed research tree, and every device synced before the snapshot")
    freeze.add_argument("--collection", type=absolute_path, required=True)
    freeze.add_argument("--out", type=absolute_path, required=True, help="the frozen file to create; never overwritten")
    freeze.add_argument("--cutoff-ms", type=int, help="fit on reviews answered at or before this time (Unix ms); default the collection's last review")
    freeze.add_argument("--seed", type=int, default=FREEZE_SEED, help=f"training seed of the rival, and the first of the proposed model's (default {FREEZE_SEED}, the owner backtest's first)")
    freeze.add_argument("--fit-seeds", type=positive_int, default=1, help="fit the proposed model with this many seeds from --seed on and keep the lowest training loss (default 1)")
    # One of the two is required, so that a file made after looking at its snapshot cannot be written without saying so.
    registration = freeze.add_mutually_exclusive_group(required=True)
    registration.add_argument("--pre-registered", action="store_true", help="the file is frozen before its snapshot's history was analysed: a pre-registered check")
    registration.add_argument("--added-after-analysis", type=reason_text, metavar="REASON", help="the file is made after its snapshot had been analysed, so it is not a pre-registered check; the reason is recorded and leads every report")
    scored = commands.add_parser("score-frozen", help="score a committed frozen file on the reviews a later collection has after its cutoff; sync every device before taking the snapshot")
    scored.add_argument("--frozen", type=absolute_path, required=True)
    scored.add_argument("--collection", type=absolute_path, required=True)
    scored.add_argument("--out-dir", type=absolute_path, required=True, help="a new report directory is created inside")

    args = parser.parse_args(argv)
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    try:
        if args.command == "raw10k-sample":
            users = raw10k_sample(args.archive, args.out_dir, args.seed, args.count, run_subprocess)
            print(f"extracted {len(users)} users to {args.out_dir}")
            return 0
        if args.command == "harness-check":
            return 0 if harness_check(args.raw_dir, args.benchmark_results, args.count) else 1
        if args.command == "report":
            print(report_run(args.run_dir, args.resamples, args.placebos, args.bootstrap_seed))
            return 0
        if args.command == "run-owner":
            print(run_owner(args.collection, args.conditions, args.seeds, args.out_root))
            return 0
        if args.command == "run-raw-user":
            print(run_raw_user(args.raw_dir, args.user, args.conditions, args.seeds, args.out_root))
            return 0
        if args.command in ("run-raw-sample", "summarise-sample"):
            if args.command == "run-raw-sample":
                run_raw_sample(args.raw_dir, args.count, args.conditions, args.seeds, args.out_root, args.resamples, args.placebos, args.bootstrap_seed, args.workers)
            path, failed = summarise_sample(args.out_root, args.owner_run_dir, args.resamples, args.bootstrap_seed)
            print(path)
            if failed:
                print(f"error: {failed} users failed; see {path}", file=sys.stderr)
                return 1
            return 0
        if args.command in ("freeze", "score-frozen"):
            from shuhari_research.forward import ForwardError
            from shuhari_research.model_fsrs import FsrsDriver

            collection = collection_load(args.collection)
            source = collection_source(args.collection, collection)
            binary = driver_binary()
            runner = FsrsDriver(binary, run_subprocess)
            try:
                if args.command == "freeze":
                    freeze_write(collection, source, args.out, args.cutoff_ms, args.seed, args.fit_seeds, args.added_after_analysis, runner, tool_metadata(binary), run_subprocess, datetime.now(UTC))
                    print(args.out)
                else:
                    print(score_write(args.frozen, collection, source, args.out_dir, runner, tool_metadata(binary), run_subprocess, datetime.now(UTC)) / "report.md")
            except ForwardError as error:
                raise UserError(str(error)) from error
            return 0
    except (UserError, FallbackError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    raise AssertionError(f"unhandled command {args.command}")


if __name__ == "__main__":
    sys.exit(main())
