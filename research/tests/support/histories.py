"""A small synthetic review history with known structure, for orchestration tests."""

from shuhari_research.history import Review

from tests.support.logs import DAY_MS, HOUR_MS, MINUTE_MS, learn, relearn, rev

# Rollover at 06:00 UTC, i.e. local midnight at UTC-6.
ROLLOVER_UTC_MS = 6 * HOUR_MS
NEXT_DAY_AT_S = 400 * 86_400 + 6 * 3600

# A card whose gaps make every time representation differ:
#   learned five minutes before a rollover, reviewed five minutes after it (Anki: 1 day; exact: ten minutes; rounded: 0),
#   then 2.6 days later, taking 30 s to answer (Anki: 2 rollovers crossed; rounded: 3; exact: 2.6).
SPECIAL_CARD = 999_000


def special_log() -> list[Review]:
    start = 20 * DAY_MS + ROLLOVER_UTC_MS - 5 * MINUTE_MS
    second = start + 10 * MINUTE_MS
    third = second + int(2.6 * DAY_MS)
    return [learn(start), Review(time_ms=second, kind=1, rating=2, factor=2500, taken_ms=5_000), Review(time_ms=third, kind=1, rating=4, factor=2500, taken_ms=30_000)]


def synthetic_logs(n_cards: int = 40) -> dict[int, list[Review]]:
    """Cards introduced on successive days in an evening sitting, each with a same-day second step and four later reviews.

    Every third review of every card is a lapse followed ten minutes later by a relearning step, so there are same-day targets throughout.
    """
    logs = {}
    for card in range(n_cards):
        # The per-card second offset keeps every answer time unique, as millisecond revlog ids are.
        t = card * DAY_MS + ROLLOVER_UTC_MS + 18 * HOUR_MS + (card % 7) * MINUTE_MS + card * 1000
        log = [learn(t, rating=1), learn(t + 10 * MINUTE_MS)]
        for step, gap_days in enumerate((1, 3, 7, 15)):
            t += gap_days * DAY_MS
            if step == 2:
                log += [rev(t, rating=1), relearn(t + 10 * MINUTE_MS)]
            else:
                log.append(rev(t, rating=2 if step == 1 else 3))
        logs[1000 + card] = log
    logs[SPECIAL_CARD] = special_log()
    return logs
