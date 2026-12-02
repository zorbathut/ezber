from shuhari_research.anki_raw10k import _dataset_class, raw_user_parse
from shuhari_research.history import Review


def test_parses_a_dataset_message_and_sorts_each_card_by_time():
    dataset = _dataset_class()()
    for review_id, card_id, button, factor, taken, kind in ((3000, 11, 3, 2500, 4000, 1), (1000, 11, 1, 0, 9000, 0), (2000, 22, 0, 0, 0, 4)):
        dataset.revlogs.add(id=review_id, cid=card_id, usn=5, button_chosen=button, interval=-600, last_interval=-60, ease_factor=factor, taken_millis=taken, review_kind=kind)
    dataset.cards.add(id=11, note_id=501, deck_id=7)
    dataset.decks.add(id=7, parent_id=0, preset_id=1)
    dataset.next_day_at = 1_729_998_000
    user = raw_user_parse(dataset.SerializeToString())
    assert user.logs == {
        11: [Review(time_ms=1000, kind=0, rating=1, factor=0, taken_ms=9000), Review(time_ms=3000, kind=1, rating=3, factor=2500, taken_ms=4000)],
        22: [Review(time_ms=2000, kind=4, rating=0, factor=0, taken_ms=0)],
    }
    assert user.note_of_card == {11: 501} and user.deck_of_card == {11: 7}
    assert user.next_day_at_s == 1_729_998_000


def test_message_layout_matches_the_published_schema_field_numbers():
    # Encoded by hand: Dataset{ revlogs: [RevlogEntry{ id: 5, cid: 6, button_chosen: 3, taken_millis: 7, review_kind: 2 }], next_day_at: 9 }
    entry = bytes([0x08, 5, 0x10, 6, 0x20, 3, 0x40, 7, 0x48, 2])
    data = bytes([0x0A, len(entry)]) + entry + bytes([0x20, 9])
    user = raw_user_parse(data)
    assert user.logs == {6: [Review(time_ms=5, kind=2, rating=3, factor=0, taken_ms=7)]}
    assert user.next_day_at_s == 9
