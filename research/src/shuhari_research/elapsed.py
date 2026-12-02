"""Elapsed time between two reviews of a card, in the representations the backtest compares."""

DAY_S = 86_400
DAY_MS = 86_400_000
MINUTE_MS = 60_000


def next_day_at_after(last_review_ms: int, rollover_hour: int, local_offset_minutes_west: int) -> int:
    """The first day rollover (Unix seconds) after the last review, from the collection's rollover hour and stored UTC offset.

    Only its time of day matters to `anki_day_difference`: Anki steps back from it in fixed days.
    """
    phase = (rollover_hour * 3600 + local_offset_minutes_west * 60) % DAY_S
    last_s = last_review_ms // 1000
    candidate = last_s - (last_s % DAY_S) + phase
    while candidate <= last_s:
        candidate += DAY_S
    return candidate


def _anki_days_before(time_ms: int, next_day_at_s: int) -> int:
    # Gives the same count as RevlogEntry::days_elapsed in Anki's rslib/src/scheduler/fsrs/params.rs, including the truncation of the timestamp to seconds and the clamp at zero.
    return max((next_day_at_s - time_ms // 1000) // DAY_S, 0)


def anki_day_index(time_ms: int, next_day_at_s: int) -> int:
    """A label for the Anki day a review falls in, increasing with time (it is zero or negative: the count of days before `next_day_at_s`, negated)."""
    return -_anki_days_before(time_ms, next_day_at_s)


def anki_day_difference(previous_ms: int, current_ms: int, next_day_at_s: int) -> int:
    """The whole-day gap Anki feeds to FSRS: the number of day rollovers between the two reviews."""
    return _anki_days_before(previous_ms, next_day_at_s) - _anki_days_before(current_ms, next_day_at_s)


def exact_days(previous_ms: int, current_ms: int) -> float:
    """Days between the two answers."""
    return (current_ms - previous_ms) / DAY_MS


def shown_days(previous_ms: int, current_ms: int, taken_ms: int) -> float:
    """Days from the previous answer to the moment the current card was shown.

    `taken_ms` is capped by Anki (60 s by default), so this overstates the gap for answers that took longer. Floored at one millisecond so a target never has a non-positive gap.
    """
    return max(current_ms - taken_ms - previous_ms, 1) / DAY_MS
