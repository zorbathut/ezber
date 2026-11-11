"""Stand-ins for the FSRS driver."""

import numpy as np

from ezber_research.model_fsrs import FitResult


class FakeRunner:
    """Records every request. Each fit returns distinct parameters (model, seed, how many fits so far); every prediction is 0.5."""

    def __init__(self, fallback="none"):
        self.fits = []
        self.predicts = []
        self.fallback = fallback

    def fit(self, model, seed, items):
        self.fits.append((model, seed, items))
        return FitResult(parameters=[float(model), float(seed), float(len(self.fits))], fallback=self.fallback)

    def predict(self, parameters, items):
        self.predicts.append((parameters, items))
        return np.full(len(items["prefixes"]), 0.5)


class SizedRunner(FakeRunner):
    """A FakeRunner whose fits return as many parameters as the real model version has: (model, seed, how many fits so far), then 0.5s."""

    def fit(self, model, seed, items):
        super().fit(model, seed, items)
        return FitResult(parameters=[float(model), float(seed), float(len(self.fits))] + [0.5] * ({6: 21, 7: 34}[model] - 3), fallback=self.fallback)
