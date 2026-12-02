"""Builders for review logs used across tests."""

from shuhari_research.history import KIND_FILTERED, KIND_LEARNING, KIND_MANUAL, KIND_RELEARNING, KIND_REVIEW, Review

MINUTE_MS = 60_000
HOUR_MS = 60 * MINUTE_MS
DAY_MS = 24 * HOUR_MS


def review(time_ms: int, kind: int, rating: int, factor: int = 2500, taken_ms: int = 5_000) -> Review:
    return Review(time_ms=time_ms, kind=kind, rating=rating, factor=factor, taken_ms=taken_ms)


def learn(time_ms: int, rating: int = 3) -> Review:
    return review(time_ms, KIND_LEARNING, rating, factor=0)


def rev(time_ms: int, rating: int = 3) -> Review:
    return review(time_ms, KIND_REVIEW, rating)


def relearn(time_ms: int, rating: int = 3) -> Review:
    return review(time_ms, KIND_RELEARNING, rating)


def cram(time_ms: int, rating: int = 3) -> Review:
    return review(time_ms, KIND_FILTERED, rating, factor=0)


def early(time_ms: int, rating: int = 3) -> Review:
    return review(time_ms, KIND_FILTERED, rating, factor=2500)


def reset(time_ms: int) -> Review:
    return review(time_ms, KIND_MANUAL, 0, factor=0, taken_ms=0)


def set_due(time_ms: int) -> Review:
    return review(time_ms, KIND_MANUAL, 0, factor=2500, taken_ms=0)
