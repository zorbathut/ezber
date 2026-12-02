"""Stand-ins for the FSRS driver."""

import numpy as np

from shuhari_research.model_fsrs import FitResult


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


class SeedQualityRunner(SizedRunner):
    """A SizedRunner whose predictions get better with a seed's quality (0 to 1, by default 0): each is quality * (0.99 if the review was recalled else 0.01) + (1 - quality) * 0.5, so a higher quality has a lower log loss and equal qualities tie. The seeds in `fallback_seeds` fall back to untrained parameters."""

    def __init__(self, logs, quality, fallback_seeds=()):
        super().__init__()
        self.recalled = {review.time_ms: review.rating > 1 for log in logs.values() for review in log}
        self.quality = quality
        self.fallback_seeds = set(fallback_seeds)

    def fit(self, model, seed, items):
        fitted = super().fit(model, seed, items)
        return FitResult(parameters=fitted.parameters, fallback="default" if seed in self.fallback_seeds else "none")

    def predict(self, parameters, items):
        super().predict(parameters, items)
        quality = self.quality.get(int(parameters[1]), 0.0)
        oracle = np.array([0.99 if self.recalled[time_ms] else 0.01 for *_, time_ms in items["prefixes"]])
        return quality * oracle + (1 - quality) * 0.5
