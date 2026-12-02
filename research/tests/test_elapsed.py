import pytest

from shuhari_research.elapsed import anki_day_difference, anki_day_index, exact_days, next_day_at_after, shown_days

DAY_S = 86_400
# Rollover at 06:00 UTC (local midnight at UTC-6). Any instant with that phase works as next_day_at.
NEXT_DAY_AT = 1_000 * DAY_S + 6 * 3600


def at(day: int, seconds_after_rollover: int) -> int:
    """Milliseconds for a moment `seconds_after_rollover` into Anki day `day`."""
    return (day * DAY_S + 6 * 3600 + seconds_after_rollover) * 1000


def test_two_minutes_across_the_rollover_is_one_anki_day():
    assert anki_day_difference(at(10, DAY_S - 60), at(11, 60), NEXT_DAY_AT) == 1


def test_twenty_three_hours_inside_one_anki_day_is_zero():
    assert anki_day_difference(at(10, 600), at(10, 600 + 23 * 3600), NEXT_DAY_AT) == 0


def test_exact_days_are_fractional():
    assert exact_days(at(10, 0), at(12, 43_200)) == pytest.approx(2.5)
    assert exact_days(at(10, DAY_S - 60), at(11, 60)) == pytest.approx(120 / DAY_S)


def test_day_boundaries_sit_at_the_same_utc_time_of_day_throughout_history():
    # Anki steps back 86,400 s at a time from next_day_at, so a boundary 200 days earlier sits at the same UTC time of day. It does not follow local clock changes. The boundary instant itself belongs to the earlier day.
    just_before = at(800, -1)
    just_after = at(800, 1)
    assert anki_day_difference(just_before, just_after, NEXT_DAY_AT) == 1
    one_hour_in = at(800, 3600)
    assert anki_day_difference(just_after, one_hour_in, NEXT_DAY_AT) == 0


def test_anki_day_index_increases_with_time_and_changes_at_the_rollover():
    assert anki_day_index(at(10, DAY_S - 60), NEXT_DAY_AT) + 1 == anki_day_index(at(11, 60), NEXT_DAY_AT)
    assert anki_day_index(at(10, 600), NEXT_DAY_AT) == anki_day_index(at(10, 600 + 23 * 3600), NEXT_DAY_AT)


def test_reviews_after_next_day_at_clamp_to_day_zero():
    assert anki_day_difference(at(999, 100), at(1005, 100), NEXT_DAY_AT) == 0


def test_shown_days_subtracts_the_answer_duration():
    assert shown_days(at(10, 0), at(10, 600), taken_ms=30_000) == pytest.approx(570 / DAY_S)


def test_shown_days_never_goes_below_one_millisecond():
    assert shown_days(at(10, 0), at(10, 20), taken_ms=60_000) == pytest.approx(1 / 86_400_000)


def test_next_day_at_after_has_the_rollover_phase_and_follows_the_last_review():
    last_ms = at(500, 12_345)
    nda = next_day_at_after(last_ms, rollover_hour=0, local_offset_minutes_west=360)
    assert nda % DAY_S == 6 * 3600
    assert 0 < nda - last_ms // 1000 <= DAY_S
