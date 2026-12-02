"""Round trips through the real fsrs-driver binary. Build it first: `cargo build --release` in research/fsrs-driver."""

from pathlib import Path

import pytest

from shuhari_research.model_fsrs import DriverError, FsrsDriver, run_subprocess

pytestmark = pytest.mark.slow

BINARY = Path(__file__).resolve().parents[1] / "fsrs-driver" / "target" / "release" / "fsrs-driver"


@pytest.fixture
def driver():
    if not BINARY.exists():
        pytest.fail(f"{BINARY} is not built")
    return FsrsDriver(BINARY, run_subprocess)


def synthetic_items(cards: int, reviews: int) -> dict:
    out_cards = []
    prefixes = []
    for card in range(cards):
        history = []
        time_ms = card * 1000
        for review in range(reviews):
            rating = 1 if (card * 7 + review * 13) % 5 == 0 else 3
            gap = 0.0 if review == 0 else 1.0 + (card + review) % 6 + 0.25
            time_ms += int(gap * 86_400_000)
            history.append([rating, gap])
            if review > 0:
                prefixes.append([card, review + 1, time_ms])
        out_cards.append({"card_id": card, "reviews": history})
    prefixes.sort(key=lambda prefix: prefix[2])
    return {"cards": out_cards, "prefixes": prefixes}


def test_fit_then_predict_round_trip(driver):
    items = synthetic_items(cards=60, reviews=12)
    for model, n_parameters in ((6, 21), (7, 34)):
        fitted = driver.fit(model=model, seed=3, items=items)
        assert fitted.fallback == "none" and len(fitted.parameters) == n_parameters
        p = driver.predict(fitted.parameters, items)
        assert len(p) == len(items["prefixes"]) and ((p > 0) & (p <= 1)).all()


def test_fit_is_reproducible_for_a_seed(driver):
    items = synthetic_items(cards=60, reviews=12)
    assert driver.fit(7, 3, items).parameters == driver.fit(7, 3, items).parameters


def test_too_little_data_is_reported_as_a_fallback(driver):
    assert driver.fit(7, 1, synthetic_items(cards=3, reviews=5)).fallback == "default"


def test_empty_parameters_mean_default_fsrs7_with_fractional_time(driver):
    def p_at(gap):
        return driver.predict([], {"cards": [{"card_id": 1, "reviews": [[3, 0.0], [3, gap]]}], "prefixes": [[0, 2, 0]]})[0]

    assert p_at(0.1) > p_at(0.49) > p_at(0.51) > p_at(1.0)


def test_a_one_review_prefix_is_refused(driver):
    with pytest.raises(DriverError, match="at least 2 reviews"):
        driver.predict([], {"cards": [{"card_id": 1, "reviews": [[3, 0.0], [3, 1.0]]}], "prefixes": [[0, 1, 0]]})


def test_different_seeds_give_different_fits(driver):
    # FSRS-6's seed only orders its training batches, so it needs several batches of 512 items before it shows.
    items = synthetic_items(cards=300, reviews=12)
    assert driver.fit(7, 1, items).parameters != driver.fit(7, 2, items).parameters
    assert driver.fit(6, 1, items).parameters != driver.fit(6, 2, items).parameters
