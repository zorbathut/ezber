import numpy as np
import pytest

from ezber_research.backtest import CONDITIONS, UNKNOWN_ID, backtest_run, instance_gaps, instances_from_logs, sessions_of, stream_times, targets_table
from ezber_research.history import Review
from ezber_research.model_fsrs import FitResult
from ezber_research.split import TooLittleData

from tests.support.histories import NEXT_DAY_AT_S, SPECIAL_CARD, special_log, synthetic_logs
from tests.support.logs import MINUTE_MS

SESSION_GAP_MS = 30 * MINUTE_MS


class FakeRunner:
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


def run(condition_names, seeds=(1,), runner=None, logs=None):
    runner = runner or FakeRunner()
    logs = logs or synthetic_logs()
    notes = {card_id: card_id // 2 for card_id in logs if card_id % 3}
    decks = {card_id: card_id % 2 for card_id in logs if card_id % 3}
    result = backtest_run(logs, notes, decks, NEXT_DAY_AT_S, [CONDITIONS[name] for name in condition_names], list(seeds), n_folds=5, session_gap_ms=SESSION_GAP_MS, runner=runner)
    return result, runner


def special_reviews(items, instances):
    """The reviews sent for the special card in a request, or None if it is absent."""
    index = next(i for i, instance in enumerate(instances) if instance.card_id == SPECIAL_CARD)
    return next((card["reviews"] for card in items["cards"] if card["card_id"] == index), None)


def last_request_with_special(requests, instances):
    return next(reviews for reviews in (special_reviews(items, instances) for *_, items in reversed(requests)) if reviews is not None and len(reviews) == 3)


def test_gaps_differ_by_representation_for_the_special_card():
    gaps = instance_gaps(instances_from_logs({SPECIAL_CARD: special_log()})[0], NEXT_DAY_AT_S)
    assert gaps["anki"] == [0.0, 1.0, 2.0]
    assert gaps["rounded"] == [0.0, 0.0, 3.0]
    assert gaps["exact"] == pytest.approx([0.0, 10 / 1440, 2.6])
    assert gaps["shown"] == pytest.approx([0.0, 10 / 1440 - 5 / 86_400, 2.6 - 30 / 86_400])


ANKI_GAPS = [0.0, 1.0, 2.0]
EXACT_GAPS = [0.0, 10 / 1440, 2.6]
SHOWN_GAPS = [0.0, 10 / 1440 - 5 / 86_400, 2.6 - 30 / 86_400]


@pytest.mark.parametrize(
    ("name", "expected"),
    [("C1", ANKI_GAPS), ("C3", ANKI_GAPS), ("C6", ANKI_GAPS), ("C3r", [0.0, 0.0, 3.0]), ("C4i", EXACT_GAPS), ("C4", EXACT_GAPS), ("C5", EXACT_GAPS), ("C7", EXACT_GAPS), ("C4s", SHOWN_GAPS)],
)
def test_each_condition_is_fed_its_time_representation(name, expected):
    logs = synthetic_logs()
    _, runner = run([name], logs=logs)
    reviews = last_request_with_special(runner.predicts, instances_from_logs(logs))
    assert [gap for _, gap in reviews] == pytest.approx(expected)


def test_model_version_follows_the_condition():
    _, runner = run(["C1", "C4"])
    assert [model for model, _, _ in runner.fits] == [6] * 5 + [7] * 5
    _, runner = run(["C6", "C5"])
    assert [model for model, _, _ in runner.fits] == [6] * 5 + [7] * 5


def test_binary_condition_collapses_hard_and_easy():
    logs = synthetic_logs()
    _, runner = run(["C4", "C5"], logs=logs)
    four = {rating for _, _, items in runner.fits[:5] for card in items["cards"] for rating, _ in card["reviews"]}
    two = {rating for _, _, items in runner.fits[5:] for card in items["cards"] for rating, _ in card["reviews"]}
    assert {2, 4} & four and two == {1, 3}
    assert [rating for rating, _ in last_request_with_special(runner.predicts[5:], instances_from_logs(logs))] == [3, 3, 3]


def test_training_set_is_interday_targets_or_all_targets():
    result, runner = run(["C4i", "C4"])
    targets = result.targets.set_index("time_ms")
    for (_, _, items), boundary in zip(runner.fits[:5], result.boundaries):
        days = [targets.loc[time_ms, "anki_days"] for _, _, time_ms in items["prefixes"]]
        assert min(days) >= 1
        assert len(days) == ((result.targets["time_ms"] < boundary) & result.targets["inter"]).sum()
    for (_, _, items), boundary in zip(runner.fits[5:], result.boundaries):
        days = [targets.loc[time_ms, "anki_days"] for _, _, time_ms in items["prefixes"]]
        assert min(days) == 0
        assert len(days) == (result.targets["time_ms"] < boundary).sum()


def test_fit_requests_contain_nothing_at_or_after_the_boundary():
    logs = synthetic_logs()
    instances = instances_from_logs(logs)
    result, runner = run(["C4"], logs=logs)
    for (_, _, items), boundary in zip(runner.fits, result.boundaries):
        assert max(time_ms for _, _, time_ms in items["prefixes"]) < boundary
        assert [time_ms for _, _, time_ms in items["prefixes"]] == sorted(time_ms for _, _, time_ms in items["prefixes"])
        for card in items["cards"]:
            sent = instances[card["card_id"]].reviews[: len(card["reviews"])]
            assert all(review.time_ms < boundary for review in sent)


def test_predictions_use_the_parameters_fitted_for_that_fold():
    _, runner = run(["C4"], seeds=(1, 2))
    fitted = [FitResult([7.0, float(seed), float(n)], "none").parameters for n, (_, seed, _) in enumerate(runner.fits, start=1)]
    assert [parameters for parameters, _ in runner.predicts] == fitted


def test_unfitted_condition_never_fits_and_predicts_with_library_defaults():
    result, runner = run(["C7"], seeds=(1, 2, 3))
    assert runner.fits == []
    assert [parameters for parameters, _ in runner.predicts] == [[]] * 5
    assert set(result.predictions.loc[result.predictions["condition"] == "C7", "seed"]) == {0}


def test_every_tested_target_gets_one_prediction_per_condition_and_seed():
    result, _ = run(["C1", "C4"], seeds=(1, 2))
    tested = set(result.targets.loc[result.targets["fold"] >= 0, "target_id"])
    assert (result.targets["fold"] == -1).any()
    for (condition, seed), group in result.predictions.groupby(["condition", "seed"]):
        assert set(group["target_id"]) == tested and len(group) == len(tested), (condition, seed)
    assert set(result.predictions["condition"]) == {"C1", "C4", "B1-inter", "B1-all", "B2a", "B2i"}
    merged = result.predictions.merge(result.targets[["target_id", "fold"]], on="target_id", suffixes=("", "_target"))
    assert (merged["fold"] == merged["fold_target"]).all()


def test_a_fallback_is_recorded_with_the_predictions():
    result, _ = run(["C4"], runner=FakeRunner(fallback="default"))
    assert set(result.predictions.loc[result.predictions["condition"] == "C4", "fallback"]) == {"default"}


def test_constant_baseline_uses_only_outcomes_before_the_fold():
    result, _ = run([])
    targets = result.targets
    constant = result.predictions[result.predictions["condition"] == "B1-all"].merge(targets, on="target_id")
    for fold, boundary in enumerate(result.boundaries):
        expected = targets.loc[targets["time_ms"] < boundary, "y"].mean()
        assert constant.loc[constant["fold_x"] == fold, "p"].unique().tolist() == pytest.approx([expected])
    inter = result.predictions[result.predictions["condition"] == "B1-inter"].merge(targets, on="target_id")
    expected = targets.loc[(targets["time_ms"] < result.boundaries[0]) & targets["inter"], "y"].mean()
    assert inter.loc[inter["fold_x"] == 0, "p"].unique().tolist() == pytest.approx([expected])


def test_targets_table_counts_interday_reviews_and_lapses_and_assigns_sessions():
    logs = {5: synthetic_logs(n_cards=1)[1000]}
    instances = instances_from_logs(logs)
    gaps = [instance_gaps(instance, NEXT_DAY_AT_S) for instance in instances]
    table = targets_table(instances, gaps, NEXT_DAY_AT_S, stream_times(logs), SESSION_GAP_MS, note_of_card={5: 77}, deck_of_card={}, fsrs_start_ms=logs[5][4].time_ms)
    # Reviews: learn(Again), learn +10 min, +1 d, +3 d (Hard), +7 d (Again), relearn +10 min, +15 d.
    assert table["anki_days"].tolist() == [0, 1, 3, 7, 0, 15]
    assert table["inter"].tolist() == [False, True, True, True, False, True]
    assert table["note_id"].tolist() == [77] * 6 and table["deck_id"].tolist() == [UNKNOWN_ID] * 6
    # The era changes at the review whose time was given as the start of FSRS scheduling.
    assert table["era"].tolist() == ["sm2", "sm2", "sm2", "fsrs", "fsrs", "fsrs"]
    assert table["anki_day"].diff().dropna().tolist() == [1, 3, 7, 0, 15]
    assert table["y"].tolist() == [1, 1, 1, 0, 1, 1]
    assert table["n_inter"].tolist() == [1, 2, 3, 4, 4, 5]
    # The first Again has no gap before it, so only the +7 d lapse counts, and only for later reviews.
    assert table["lapses"].tolist() == [0, 0, 0, 0, 1, 1]
    assert table["session"].tolist() == [0, 1, 2, 3, 3, 4]
    # Later reviews are timed from the first learning step, so the gap after the ten-minute second step is ten minutes short of a whole day.
    assert table["exact_days"].tolist() == pytest.approx([10 / 1440, 1 - 10 / 1440, 3.0, 7.0, 10 / 1440, 15 - 10 / 1440])
    assert (table["time_ms"].diff().dropna() > 0).all() and table["target_id"].tolist() == list(range(6))


def test_note_deck_and_era_reach_the_targets_through_a_run():
    result, _ = run([])
    targets = result.targets
    known = targets["card_id"] % 3 != 0
    assert (targets.loc[known, "note_id"] == targets.loc[known, "card_id"] // 2).all()
    assert (targets.loc[~known, ["note_id", "deck_id"]] == UNKNOWN_ID).all().all()
    assert set(targets["era"]) == {"sm2"}


def test_sessions_can_be_recut_from_the_stream_at_another_gap():
    result, _ = run([])
    times = result.targets["time_ms"].to_numpy()
    assert np.array_equal(sessions_of(times, result.stream_times_ms, SESSION_GAP_MS), result.targets["session"].to_numpy())
    # A lapse and its relearning step ten minutes later are one session at 30 minutes and two at 5.
    assert sessions_of(times, result.stream_times_ms, 5 * MINUTE_MS).max() > result.targets["session"].max()


def test_a_history_with_nothing_to_predict_is_too_little_data():
    only_reviews = {1: [Review(time_ms=1000, kind=1, rating=3, factor=2500, taken_ms=1), Review(time_ms=90_000_000, kind=1, rating=3, factor=2500, taken_ms=1)]}
    with pytest.raises(TooLittleData, match="no card"):
        backtest_run(only_reviews, {}, {}, NEXT_DAY_AT_S, [], [1], n_folds=5, session_gap_ms=SESSION_GAP_MS, runner=FakeRunner())
