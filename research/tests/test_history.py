from shuhari_research.history import builder_view, cram_count, fsrs_era_start_ms, instances_from_log, Review

from tests.support.logs import DAY_MS, MINUTE_MS, cram, early, learn, relearn, reset, rev, set_due


def times(instance):
    return [r.time_ms for r in instance]


def test_single_learning_run_is_one_instance():
    log = [learn(0), learn(10 * MINUTE_MS), rev(DAY_MS), rev(4 * DAY_MS, rating=1), relearn(4 * DAY_MS + MINUTE_MS)]
    assert [times(i) for i in instances_from_log(log)] == [times(log)]


def test_rows_before_the_first_learning_run_are_dropped():
    log = [rev(0), rev(DAY_MS), learn(2 * DAY_MS), rev(3 * DAY_MS)]
    assert [times(i) for i in instances_from_log(log)] == [[2 * DAY_MS, 3 * DAY_MS]]


def test_card_with_no_learning_row_yields_nothing():
    assert instances_from_log([rev(0), rev(DAY_MS)]) == []


def test_relearned_card_yields_two_instances_and_the_first_is_unaffected():
    first = [learn(0), rev(DAY_MS), rev(3 * DAY_MS)]
    second = [learn(10 * DAY_MS), rev(11 * DAY_MS)]
    assert [times(i) for i in instances_from_log(first + second)] == [times(first), times(second)]
    assert [times(i) for i in instances_from_log(first)] == [times(first)]


def test_reset_ends_the_instance_and_later_rows_wait_for_a_learning_run():
    log = [learn(0), rev(DAY_MS), reset(2 * DAY_MS), rev(3 * DAY_MS), learn(4 * DAY_MS), rev(5 * DAY_MS)]
    assert [times(i) for i in instances_from_log(log)] == [[0, DAY_MS], [4 * DAY_MS, 5 * DAY_MS]]


def test_cram_rows_are_dropped_and_do_not_break_a_learning_run():
    log = [learn(0), cram(MINUTE_MS), learn(2 * MINUTE_MS), rev(DAY_MS), cram(DAY_MS + MINUTE_MS), rev(2 * DAY_MS)]
    assert [times(i) for i in instances_from_log(log)] == [[0, 2 * MINUTE_MS, DAY_MS, 2 * DAY_MS]]
    assert cram_count(log) == 2


def test_early_filtered_deck_review_is_kept():
    log = [learn(0), rev(DAY_MS), early(2 * DAY_MS), rev(5 * DAY_MS)]
    assert [times(i) for i in instances_from_log(log)] == [times(log)]


def test_ungraded_rows_are_dropped_without_ending_the_instance():
    log = [learn(0), rev(DAY_MS), set_due(2 * DAY_MS), rev(3 * DAY_MS)]
    assert [times(i) for i in instances_from_log(log)] == [[0, DAY_MS, 3 * DAY_MS]]


def test_ungraded_row_between_learning_rows_starts_a_new_run():
    log = [learn(0), set_due(MINUTE_MS), learn(2 * MINUTE_MS), rev(DAY_MS)]
    assert [times(i) for i in instances_from_log(log)] == [[0], [2 * MINUTE_MS, DAY_MS]]


def test_builder_view_keeps_rows_from_the_last_learning_start():
    log = [learn(0), rev(DAY_MS), learn(10 * DAY_MS), learn(10 * DAY_MS + MINUTE_MS), rev(11 * DAY_MS)]
    assert times(builder_view(log)) == [10 * DAY_MS, 10 * DAY_MS + MINUTE_MS, 11 * DAY_MS]


def test_builder_view_ignores_resets_and_ungraded_rows_when_finding_runs():
    log = [learn(0), set_due(MINUTE_MS), learn(2 * MINUTE_MS), reset(DAY_MS), rev(2 * DAY_MS), cram(3 * DAY_MS)]
    assert times(builder_view(log)) == [0, 2 * MINUTE_MS, 2 * DAY_MS]


def test_fsrs_era_starts_at_the_first_graded_review_carrying_an_fsrs_difficulty():
    sm2 = [learn(0), rev(DAY_MS)]
    fsrs = [Review(time_ms=5 * DAY_MS, kind=1, rating=3, factor=640, taken_ms=1), Review(time_ms=3 * DAY_MS, kind=5, rating=0, factor=500, taken_ms=0)]
    assert fsrs_era_start_ms({1: sm2}) is None
    assert fsrs_era_start_ms({1: sm2, 2: fsrs}) == 5 * DAY_MS


def test_builder_view_is_none_without_a_learning_row():
    assert builder_view([rev(0), rev(DAY_MS)]) is None
