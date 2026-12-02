import json
from pathlib import Path

import numpy as np
import pytest

from shuhari_research.model_fsrs import DriverError, FsrsDriver

ITEMS = {"cards": [{"card_id": 7, "reviews": [[3, 0.0], [1, 2.5]]}], "prefixes": [[0, 2, 1000]]}


class FakeProcess:
    def __init__(self, code=0, stdout="", stderr=""):
        self.calls = []
        self.result = (code, stdout, stderr)

    def __call__(self, argv, stdin_text):
        self.calls.append((argv, json.loads(stdin_text)))
        return self.result


def test_fit_sends_the_items_and_returns_parameters_and_fallback():
    process = FakeProcess(stdout=json.dumps({"parameters": [0.1, 0.2], "fallback": "none"}))
    result = FsrsDriver(Path("/bin/driver"), process).fit(model=7, seed=5, items=ITEMS)
    assert process.calls == [(["/bin/driver", "fit", "--model", "7", "--seed", "5"], ITEMS)]
    assert result.parameters == [0.1, 0.2] and result.fallback == "none"


def test_fit_surfaces_a_fallback():
    process = FakeProcess(stdout=json.dumps({"parameters": [0.1], "fallback": "initial-only"}))
    assert FsrsDriver(Path("d"), process).fit(model=6, seed=1, items=ITEMS).fallback == "initial-only"


def test_fit_refuses_an_unknown_fallback_state():
    process = FakeProcess(stdout=json.dumps({"parameters": [0.1], "fallback": "partial"}))
    with pytest.raises(DriverError, match="unknown fallback"):
        FsrsDriver(Path("d"), process).fit(model=6, seed=1, items=ITEMS)


def test_predict_sends_parameters_with_the_items():
    process = FakeProcess(stdout=json.dumps({"p": [0.75]}))
    p = FsrsDriver(Path("d"), process).predict([1.0, 2.0], ITEMS)
    assert process.calls == [(["d", "predict"], {"parameters": [1.0, 2.0], **ITEMS})]
    assert isinstance(p, np.ndarray) and p.tolist() == [0.75]


def test_predict_refuses_a_wrong_number_of_predictions():
    process = FakeProcess(stdout=json.dumps({"p": [0.75, 0.5]}))
    with pytest.raises(DriverError, match="2 predictions for 1 items"):
        FsrsDriver(Path("d"), process).predict([], ITEMS)


def test_driver_failure_raises_with_its_message():
    process = FakeProcess(code=1, stderr="fsrs-driver: card 7: rating 9 is not in 1..=4\n")
    with pytest.raises(DriverError, match="rating 9"):
        FsrsDriver(Path("d"), process).predict([], ITEMS)
