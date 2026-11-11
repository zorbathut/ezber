"""Run the reference FSRS implementation through the fsrs-driver binary."""

import json
import subprocess
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

import numpy as np

# (argv, stdin text) -> (return code, stdout, stderr)
ProcessRunner = Callable[[list[str], str], tuple[int, str, str]]

FALLBACKS = ("none", "default", "initial-only")


class DriverError(RuntimeError):
    """The driver rejected a request or failed."""


class FallbackError(Exception):
    """The FSRS library returned untrained parameters for at least one fit, so the run's comparisons are not what they claim to be."""


@dataclass(frozen=True)
class FitResult:
    parameters: list[float]
    # "none" if the library trained; otherwise which untrained parameters it silently returned.
    fallback: str


def run_subprocess(argv: list[str], stdin_text: str) -> tuple[int, str, str]:
    """The production process runner."""
    done = subprocess.run(argv, input=stdin_text, capture_output=True, text=True, check=False)
    return done.returncode, done.stdout, done.stderr


class FsrsDriver:
    """Fits and queries FSRS-6 and FSRS-7.

    `items` is `{"cards": [{"card_id", "reviews": [[rating, gap_days], ...]}], "prefixes": [[card_index, len, time_ms], ...]}`: each prefix is one review to fit or predict, given the reviews before it on that card.
    """

    def __init__(self, binary: Path, run_process: ProcessRunner):
        self._binary = str(binary)
        self._run_process = run_process

    def _call(self, args: list[str], request: dict) -> dict:
        code, stdout, stderr = self._run_process([self._binary, *args], json.dumps(request))
        if code != 0:
            raise DriverError(f"fsrs-driver {' '.join(args)} failed: {stderr.strip()}")
        return json.loads(stdout)

    def fit(self, model: int, seed: int, items: dict) -> FitResult:
        response = self._call(["fit", "--model", str(model), "--seed", str(seed)], items)
        if response["fallback"] not in FALLBACKS:
            raise DriverError(f"fsrs-driver reported an unknown fallback state: {response['fallback']!r}")
        return FitResult(parameters=response["parameters"], fallback=response["fallback"])

    def predict(self, parameters: list[float], items: dict) -> np.ndarray:
        """Recall probability for each prefix. An empty parameter list means the library's default FSRS-7 parameters."""
        response = self._call(["predict"], {"parameters": parameters, **items})
        p = np.asarray(response["p"], dtype=np.float64)
        if len(p) != len(items["prefixes"]):
            raise DriverError(f"fsrs-driver returned {len(p)} predictions for {len(items['prefixes'])} items")
        return p
