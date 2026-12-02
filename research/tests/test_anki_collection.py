import sqlite3

import pytest

from shuhari_research.anki_collection import CollectionError, collection_read
from shuhari_research.history import Review


def make_collection(path, config=(("rollover", b"4"), ("localOffset", b"360"))):
    connection = sqlite3.connect(path)
    connection.executescript(
        """
        CREATE TABLE revlog (id integer PRIMARY KEY, cid integer NOT NULL, usn integer NOT NULL, ease integer NOT NULL, ivl integer NOT NULL, lastIvl integer NOT NULL, factor integer NOT NULL, time integer NOT NULL, type integer NOT NULL);
        CREATE TABLE cards (id integer PRIMARY KEY, nid integer NOT NULL, did integer NOT NULL, odid integer NOT NULL);
        CREATE TABLE config (KEY text NOT NULL PRIMARY KEY, usn integer NOT NULL, mtime_secs integer NOT NULL, val blob NOT NULL) WITHOUT ROWID;
        """
    )
    connection.executemany("INSERT INTO revlog VALUES (?, ?, 0, ?, 1, 0, ?, ?, ?)", [(2000, 11, 3, 2500, 4000, 1), (1000, 11, 1, 0, 9000, 0), (1500, 22, 4, 0, 60000, 0)])
    connection.executemany("INSERT INTO cards VALUES (?, ?, ?, ?)", [(11, 501, 7, 0), (33, 502, 99, 8)])
    connection.executemany("INSERT INTO config VALUES (?, 0, 0, ?)", config)
    connection.commit()
    connection.close()


def test_reads_logs_oldest_first_including_deleted_cards(tmp_path):
    path = tmp_path / "collection.anki2"
    make_collection(path)
    collection = collection_read(path)
    assert collection.logs == {
        11: [Review(time_ms=1000, kind=0, rating=1, factor=0, taken_ms=9000), Review(time_ms=2000, kind=1, rating=3, factor=2500, taken_ms=4000)],
        22: [Review(time_ms=1500, kind=0, rating=4, factor=0, taken_ms=60000)],
    }
    assert 22 not in collection.note_of_card


def test_reads_notes_home_decks_and_rollover(tmp_path):
    path = tmp_path / "collection.anki2"
    make_collection(path)
    collection = collection_read(path)
    assert collection.note_of_card == {11: 501, 33: 502}
    assert collection.deck_of_card == {11: 7, 33: 8}
    assert (collection.rollover_hour, collection.local_offset_minutes_west) == (4, 360)


def test_leaves_no_files_beside_the_collection(tmp_path):
    path = tmp_path / "collection.anki2"
    make_collection(path)
    before = sorted(p.name for p in tmp_path.iterdir())
    collection_read(path)
    assert sorted(p.name for p in tmp_path.iterdir()) == before


def test_reads_a_path_containing_uri_special_characters(tmp_path):
    directory = tmp_path / "odd #name?"
    directory.mkdir()
    make_collection(directory / "collection.anki2")
    assert set(collection_read(directory / "collection.anki2").logs) == {11, 22}


def test_missing_rollover_setting_is_an_error(tmp_path):
    path = tmp_path / "collection.anki2"
    make_collection(path, config=(("localOffset", b"360"),))
    with pytest.raises(CollectionError, match="rollover"):
        collection_read(path)
