"""Read review history and day-rollover settings from an Anki collection file, without modifying it."""

import json
import sqlite3
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import quote

from shuhari_research.history import Review


class CollectionError(Exception):
    """The file is not a collection this tool can use."""


@dataclass(frozen=True)
class Collection:
    # Every revlog row per card id, oldest first, including rows for cards since deleted.
    logs: dict[int, list[Review]]
    # Note id and home deck id for cards that still exist. Deleted cards are absent.
    note_of_card: dict[int, int]
    deck_of_card: dict[int, int]
    rollover_hour: int
    local_offset_minutes_west: int


def _config_int(connection: sqlite3.Connection, key: str) -> int:
    row = connection.execute("SELECT val FROM config WHERE key = ?", (key,)).fetchone()
    if row is None:
        raise CollectionError(f"collection has no {key!r} setting; cannot reproduce Anki's day boundaries")
    return int(json.loads(row[0]))


def collection_read(path: Path) -> Collection:
    """Load a collection. The file is opened immutable, so not even a journal or lock file is created beside it.

    Only tables without Anki's custom `unicase` collation are touched, so the stock SQLite build can read them.
    """
    connection = sqlite3.connect(f"file:{quote(str(path))}?mode=ro&immutable=1", uri=True)
    try:
        logs: dict[int, list[Review]] = {}
        for card_id, time_ms, kind, rating, factor, taken_ms in connection.execute("SELECT cid, id, type, ease, factor, time FROM revlog ORDER BY cid, id"):
            logs.setdefault(card_id, []).append(Review(time_ms=time_ms, kind=kind, rating=rating, factor=factor, taken_ms=taken_ms))
        note_of_card = {}
        deck_of_card = {}
        # A card sitting in a filtered deck keeps its home deck in `odid`.
        for card_id, note_id, deck_id, original_deck_id in connection.execute("SELECT id, nid, did, odid FROM cards"):
            note_of_card[card_id] = note_id
            deck_of_card[card_id] = original_deck_id or deck_id
        return Collection(
            logs=logs,
            note_of_card=note_of_card,
            deck_of_card=deck_of_card,
            rollover_hour=_config_int(connection, "rollover"),
            local_offset_minutes_west=_config_int(connection, "localOffset"),
        )
    finally:
        connection.close()
