"""Read one user's file from the raw anki-revlogs-10k export."""

from dataclasses import dataclass
from functools import cache
from pathlib import Path

from shuhari_research.history import Review


@dataclass(frozen=True)
class RawUser:
    logs: dict[int, list[Review]]
    note_of_card: dict[int, int]
    deck_of_card: dict[int, int]
    # The collection's next day rollover when it was exported, Unix seconds.
    next_day_at_s: int


@cache
def _dataset_class():
    """Message class for the export's `anki.stats.Dataset`, declared here field by field.

    The layout follows `stats.proto` in anki-revlogs-dataset-builder. Declaring it in code avoids both copying that file into this repository and needing `protoc` at run time. `review_kind` is an enum on the wire and is read as its integer value.
    """
    from google.protobuf import descriptor_pb2, descriptor_pool, message_factory

    field = descriptor_pb2.FieldDescriptorProto
    file = descriptor_pb2.FileDescriptorProto(name="shuhari_research/anki_raw10k.proto", package="shuhari_research.raw10k", syntax="proto3")

    def message(name: str, fields: list[tuple[str, int, int]]):
        descriptor = file.message_type.add(name=name)
        for field_name, number, field_type in fields:
            descriptor.field.add(name=field_name, number=number, type=field_type, label=field.LABEL_OPTIONAL)
        return descriptor

    message(
        "RevlogEntry",
        [
            ("id", 1, field.TYPE_INT64),
            ("cid", 2, field.TYPE_INT64),
            ("usn", 3, field.TYPE_INT32),
            ("button_chosen", 4, field.TYPE_UINT32),
            ("interval", 5, field.TYPE_INT32),
            ("last_interval", 6, field.TYPE_INT32),
            ("ease_factor", 7, field.TYPE_UINT32),
            ("taken_millis", 8, field.TYPE_UINT32),
            ("review_kind", 9, field.TYPE_INT32),
        ],
    )
    message("CardEntry", [("id", 1, field.TYPE_INT64), ("note_id", 2, field.TYPE_INT64), ("deck_id", 3, field.TYPE_INT64)])
    message("DeckEntry", [("id", 1, field.TYPE_INT64), ("parent_id", 2, field.TYPE_INT64), ("preset_id", 3, field.TYPE_INT64)])
    dataset = message("Dataset", [("next_day_at", 4, field.TYPE_INT64)])
    for name, number, type_name in (("revlogs", 1, "RevlogEntry"), ("cards", 2, "CardEntry"), ("decks", 3, "DeckEntry")):
        dataset.field.add(name=name, number=number, type=field.TYPE_MESSAGE, label=field.LABEL_REPEATED, type_name=f".shuhari_research.raw10k.{type_name}")
    pool = descriptor_pool.DescriptorPool()
    pool.Add(file)
    return message_factory.GetMessageClass(pool.FindMessageTypeByName("shuhari_research.raw10k.Dataset"))


def raw_user_parse(data: bytes) -> RawUser:
    dataset = _dataset_class()()
    dataset.ParseFromString(data)
    logs: dict[int, list[Review]] = {}
    for entry in dataset.revlogs:
        logs.setdefault(entry.cid, []).append(Review(time_ms=entry.id, kind=entry.review_kind, rating=entry.button_chosen, factor=entry.ease_factor, taken_ms=entry.taken_millis))
    for reviews in logs.values():
        reviews.sort(key=lambda review: review.time_ms)
    return RawUser(
        logs=logs,
        note_of_card={card.id: card.note_id for card in dataset.cards},
        deck_of_card={card.id: card.deck_id for card in dataset.cards},
        next_day_at_s=dataset.next_day_at,
    )


def raw_user_read(path: Path) -> RawUser:
    return raw_user_parse(path.read_bytes())
