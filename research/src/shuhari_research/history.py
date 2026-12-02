"""Turn one card's raw review log into the histories a memory model is fitted on."""

from collections.abc import Mapping, Sequence
from dataclasses import dataclass

# Values of Anki's revlog `type` column (RevlogReviewKind).
KIND_LEARNING = 0
KIND_REVIEW = 1
KIND_RELEARNING = 2
KIND_FILTERED = 3
KIND_MANUAL = 4
KIND_RESCHEDULED = 5

# SM-2 never sets an ease below 1300; with FSRS on, Anki stores difficulty in the same column as a value from 100 to 1100.
FSRS_ERA_MAX_FACTOR = 1100


@dataclass(frozen=True, slots=True)
class Review:
    """One revlog row. `time_ms` is when the answer button was pressed; `rating` 0 means not graded by the user."""

    time_ms: int
    kind: int
    rating: int
    factor: int
    taken_ms: int


def review_is_cram(review: Review) -> bool:
    """A review in a filtered deck with rescheduling off: Anki logs it with a zero factor and it does not affect scheduling."""
    return review.kind == KIND_FILTERED and review.factor == 0


def review_is_reset(review: Review) -> bool:
    """A "Forget" action, which returns the card to new."""
    return review.kind == KIND_MANUAL and review.factor == 0


def fsrs_era_start_ms(logs: Mapping[int, Sequence[Review]]) -> int | None:
    """When FSRS began scheduling a collection: the earliest graded review logged with an FSRS difficulty. None if FSRS was never on."""
    times = [review.time_ms for reviews in logs.values() for review in reviews if review.rating > 0 and 0 < review.factor <= FSRS_ERA_MAX_FACTOR]
    return min(times) if times else None


def cram_count(log: Sequence[Review]) -> int:
    return sum(1 for review in log if review_is_cram(review))


def instances_from_log(log: Sequence[Review]) -> list[list[Review]]:
    """Split a card's time-ordered log into one history per learning run.

    A new instance starts at each graded Learning row that does not directly follow another graded Learning row, which covers both a card's first introduction and a later reset that was never logged. A logged reset ends the current instance. Rows before the first learning run, ungraded rows and cram rows are dropped; cram rows do not interrupt a learning run, matching Anki.

    Unlike Anki's own conversion, which keeps only the last run and so depends on what happens to the card later, this uses nothing from a row's future.
    """
    instances: list[list[Review]] = []
    current: list[Review] | None = None
    previous_was_learning = False
    for review in log:
        if review_is_cram(review):
            continue
        if review_is_reset(review):
            current = None
            previous_was_learning = False
            continue
        graded = review.rating > 0
        is_learning = graded and review.kind == KIND_LEARNING
        if is_learning and not previous_was_learning:
            current = []
            instances.append(current)
        if graded and current is not None:
            current.append(review)
        previous_was_learning = is_learning
    return instances


def builder_view(log: Sequence[Review]) -> list[Review] | None:
    """The history the published Anki research dataset keeps for a card, or None if it drops the card.

    Gives the same result as anki-revlogs-dataset-builder: discard ungraded and cram rows, then keep everything from the last learning start onward, where a learning start is a Learning row not preceded by another Learning row. Used only to reproduce published benchmark figures.
    """
    rows = [review for review in log if review.rating >= 1 and not review_is_cram(review)]
    last_start = None
    for index, review in enumerate(rows):
        if review.kind == KIND_LEARNING and (index == 0 or rows[index - 1].kind != KIND_LEARNING):
            last_start = index
    if last_start is None:
        return None
    return rows[last_start:]
