"""The pre-registered frozen file against the snapshot it was fitted from, through the real driver: refitting it reproduces it, its training loss is the core's, and the snapshot is one it can be scored against. Needs the driver built and the owner's private snapshot at the path the frozen file names (it is not in the repository); fails, rather than skips, without them."""

import json
from pathlib import Path

import pytest

from shuhari_research import cli
from shuhari_research.forward import frozen_fit, frozen_validate, history_fingerprint

pytestmark = pytest.mark.slow

FROZEN = Path(__file__).resolve().parents[1] / "frozen" / "owner-2026-11-10.json"
# The core's `model_loss` of the same parameters on the same targets (`core/tests/model.rs`, PARITY_LOSS_FROZEN_C4); the two implementations must agree to 1e-6.
LOSS_FROZEN_C4 = 0.528_094_515


@pytest.fixture(scope="module")
def snapshot():
    if not cli.DRIVER_BINARY.exists():
        pytest.fail(f"{cli.DRIVER_BINARY} is not built")
    frozen = json.loads(FROZEN.read_text())
    path = cli.REPOSITORY_ROOT / frozen["source"]["path"]
    if not path.exists():
        pytest.fail(f"{path}, the snapshot the frozen file was fitted from, is not on this machine")
    assert cli.sha256_of(path) == frozen["source"]["sha256"]
    return frozen, path, cli.collection_load(path)


def test_the_pre_registered_file_is_scorable_against_its_own_snapshot(snapshot):
    frozen, _, collection = snapshot
    frozen_validate(frozen)
    assert history_fingerprint(collection.logs, frozen["cutoff_ms"]) == frozen["history"]
    assert cli.collection_next_day_at_s(collection) == frozen["next_day_at_s"]


def test_refitting_the_pre_registered_file_reproduces_it_and_its_training_loss_is_the_cores(snapshot):
    frozen, path, collection = snapshot
    from shuhari_research.model_fsrs import FsrsDriver, run_subprocess

    driver = FsrsDriver(cli.DRIVER_BINARY, run_subprocess)
    metadata = {key: frozen[key] for key in ("code_version", "driver_sha256", "fsrs_revision", "training", "uv_lock_sha256")}
    refit = frozen_fit(collection.logs, collection.note_of_card, collection.deck_of_card, cli.collection_next_day_at_s(collection), cli.SESSION_GAP_MS, frozen["cutoff_ms"], frozen["seed"], 1, driver, cli.collection_source(path, collection), metadata, frozen["created_utc"], None)
    for name in ("C1", "C4"):
        assert refit["conditions"][name]["parameters"] == frozen["conditions"][name]["parameters"], name
        assert refit["conditions"][name]["training_targets"] == frozen["conditions"][name]["training_targets"], name
    loss = refit["conditions"]["C4"]["training_loss"]
    print(f"research training loss of the frozen C4: {loss:.9f}")
    assert loss == pytest.approx(LOSS_FROZEN_C4, abs=1e-6)
