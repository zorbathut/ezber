//! Shared test support: a synthetic Anki collection builder, a fake clock and a fake random source, and file-state helpers.
//!
//! The builder declares its own protobuf messages, independently of the core's reader, so a wrong field number in either shows up as a test failure rather than cancelling out. Anki's table layout is the core's one copy (`anki_read::ANKI_SCHEMA_18`).

#![allow(dead_code)]

use shuhari_core::store::AnkiImportReplace;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use prost::Message;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use shuhari_core::anki_read::{
    AnkiCard, AnkiDeck, AnkiDeckKind, AnkiField, AnkiNote, AnkiNotetype, AnkiNotetypeKind,
    AnkiRevlog, AnkiTemplate,
};
use shuhari_core::env::{Clock, Moment, Random};
use shuhari_core::event::EventClient;
use shuhari_core::store::{Store, StoreOpenMode};

pub const FAKE_CLOCK_START_MS: i64 = 1_800_000_000_000;
pub const FAKE_CLOCK_STEP_MS: i64 = 1_000;
pub const FAKE_CLOCK_OFFSET_MINUTES: i32 = 180;

/// A clock that starts at a fixed moment and advances by a fixed step on every reading.
pub struct ClockFake {
    next_ms: i64,
}

impl ClockFake {
    pub fn new() -> ClockFake {
        ClockFake {
            next_ms: FAKE_CLOCK_START_MS,
        }
    }

    pub fn starting_at(time_ms: i64) -> ClockFake {
        ClockFake { next_ms: time_ms }
    }
}

impl Clock for ClockFake {
    fn now(&mut self) -> Moment {
        let moment = Moment {
            time_ms: self.next_ms,
            utc_offset_minutes: FAKE_CLOCK_OFFSET_MINUTES,
        };
        self.next_ms += FAKE_CLOCK_STEP_MS;
        moment
    }
}

/// A clock whose time the test sets; every reading also advances it by a fixed step, so successive readings differ. Clones share one time.
#[derive(Clone)]
pub struct ClockManual {
    state: std::sync::Arc<std::sync::Mutex<(i64, i64)>>,
}

impl ClockManual {
    pub fn new(time_ms: i64, step_ms: i64) -> ClockManual {
        ClockManual {
            state: std::sync::Arc::new(std::sync::Mutex::new((time_ms, step_ms))),
        }
    }

    pub fn set(&self, time_ms: i64) {
        self.state.lock().unwrap().0 = time_ms;
    }

    pub fn advance(&self, by_ms: i64) {
        self.state.lock().unwrap().0 += by_ms;
    }

    /// How far each later reading advances the clock.
    pub fn step_set(&self, step_ms: i64) {
        self.state.lock().unwrap().1 = step_ms;
    }

    /// The time the next reading will give.
    pub fn peek(&self) -> i64 {
        self.state.lock().unwrap().0
    }
}

impl Clock for ClockManual {
    fn now(&mut self) -> Moment {
        let mut state = self.state.lock().unwrap();
        let time_ms = state.0;
        state.0 += state.1;
        Moment {
            time_ms,
            utc_offset_minutes: FAKE_CLOCK_OFFSET_MINUTES,
        }
    }
}

/// Deterministic "random" bytes: a seed in the first eight bytes and a counter in the last eight.
pub struct RandomFake {
    seed: u64,
    counter: u64,
}

impl RandomFake {
    pub fn new(seed: u64) -> RandomFake {
        RandomFake { seed, counter: 0 }
    }
}

impl Random for RandomFake {
    fn bytes_16(&mut self) -> [u8; 16] {
        self.counter += 1;
        let mut bytes = [0u8; 16];
        bytes[..8].copy_from_slice(&self.seed.to_be_bytes());
        bytes[8..].copy_from_slice(&self.counter.to_be_bytes());
        bytes
    }
}

/// The client test stores write as.
pub fn client_test() -> EventClient {
    EventClient {
        name: "shuhari-test".to_string(),
        version: "0.0.0-test".to_string(),
        build: None,
        extra: Default::default(),
    }
}

/// Opens (creating if needed) a store with a fake clock starting at `time_ms` and a fake random source.
pub fn store_open_at(dir: &Path, time_ms: i64, seed: u64) -> Store {
    Store::open(
        dir,
        StoreOpenMode::CreateIfMissing,
        Box::new(ClockFake::starting_at(time_ms)),
        Box::new(RandomFake::new(seed)),
        client_test(),
    )
    .expect("store opens")
}

/// Makes every append to the store's log fail (as a full disk would), or stops doing so, by a trigger added from outside.
pub fn log_append_fail(data: &Path, fail: bool) {
    let connection = Connection::open(data.join("shuhari.db")).expect("log opens");
    let sql = if fail {
        "CREATE TRIGGER test_append_fail BEFORE INSERT ON event BEGIN SELECT RAISE(ABORT, 'test: appending fails'); END;"
    } else {
        "DROP TRIGGER test_append_fail;"
    };
    connection.execute_batch(sql).expect("trigger changed");
}

/// Opens (creating if needed) a store driven by `clock`.
pub fn store_open_clock(dir: &Path, clock: &ClockManual, seed: u64) -> Store {
    Store::open(
        dir,
        StoreOpenMode::CreateIfMissing,
        Box::new(clock.clone()),
        Box::new(RandomFake::new(seed)),
        client_test(),
    )
    .expect("store opens")
}

/// Writes a research frozen file (the fields `model-load` reads) whose condition C4 has `parameters`.
pub fn frozen_write(path: &Path, parameters: &[f32]) {
    let frozen = serde_json::json!({
        "format_version": 1,
        "fsrs_revision": shuhari_core::model::MODEL_FSRS_REVISION,
        "seed": 1,
        "cutoff_ms": 1_720_000_000_000_i64,
        "conditions": {
            "C1": {"model": 6, "gap_kind": "anki", "parameters": [0.5], "training_targets": 3},
            "C4": {"model": 7, "gap_kind": "exact", "parameters": parameters, "training_targets": 5}
        },
        "other": "ignored"
    });
    std::fs::write(path, serde_json::to_vec_pretty(&frozen).unwrap()).expect("frozen file written");
}

/// Test data: FSRS-7 parameters of the other kind of fit than the frozen ones, whose long-range recall levels off (a fit of the owner's history with seed 37, recall a year after two passes about 0.80).
pub const FIT_FLAT_PARAMETERS: [f32; 34] = [
    0.0001,
    2.8316293,
    3.893594,
    11.118982,
    6.0580406,
    0.3185444,
    3.7668345,
    1.8709497,
    0.12693796,
    1.3238039,
    0.65077627,
    0.671578,
    0.8484253,
    0.7644323,
    1.0002011,
    0.66201437,
    0.0002289664,
    3.3594015,
    0.5881822,
    0.44361278,
    2.048482,
    0.6143903,
    1.2957445,
    0.03978816,
    0.013698343,
    0.52137923,
    0.8414315,
    0.1762106,
    0.72454596,
    0.20212515,
    0.6912594,
    0.40909207,
    0.59970903,
    0.032725446,
];

pub fn store_open(dir: &Path) -> Store {
    store_open_at(dir, FAKE_CLOCK_START_MS, 1)
}

pub fn store_open_mode(dir: &Path, mode: StoreOpenMode) -> Result<Store, shuhari_core::Error> {
    Store::open(
        dir,
        mode,
        Box::new(ClockFake::new()),
        Box::new(RandomFake::new(2)),
        client_test(),
    )
}

/// A change of the scheduler's two settings only, the others kept.
pub fn settings_scheduler(
    recall_threshold: Option<f32>,
    reshow_gap_ms: Option<i64>,
) -> shuhari_core::settings::SettingsChange {
    shuhari_core::settings::SettingsChange {
        recall_threshold,
        reshow_gap_ms,
        ..Default::default()
    }
}

/// A user error's variant, or a panic naming what came back instead.
pub fn error_user<T>(result: Result<T, shuhari_core::Error>) -> shuhari_core::ErrorUser {
    match result {
        Err(shuhari_core::Error::User(error)) => error,
        Err(other) => panic!("expected a user error, got {other:?}"),
        Ok(_) => panic!("expected a user error, got success"),
    }
}

// Protobuf messages for the blobs Anki stores, written here from `proto/anki/notetypes.proto` and `decks.proto`. They carry a few fields the core does not read, so the reader is shown to skip them.
mod proto {
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct NotetypeConfig {
        #[prost(int32, tag = "1")]
        pub kind: i32,
        #[prost(uint32, tag = "2")]
        pub sort_field_idx: u32,
        #[prost(string, tag = "3")]
        pub css: String,
        #[prost(string, tag = "5")]
        pub latex_pre: String,
        #[prost(string, tag = "6")]
        pub latex_post: String,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct FieldConfig {
        #[prost(bool, tag = "1")]
        pub sticky: bool,
        #[prost(string, tag = "3")]
        pub font_name: String,
        #[prost(uint32, tag = "4")]
        pub font_size: u32,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct TemplateConfig {
        #[prost(string, tag = "1")]
        pub q_format: String,
        #[prost(string, tag = "2")]
        pub a_format: String,
        #[prost(string, tag = "3")]
        pub q_format_browser: String,
        #[prost(int64, tag = "5")]
        pub target_deck_id: i64,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct DeckCommon {
        #[prost(bool, tag = "1")]
        pub study_collapsed: bool,
        #[prost(uint32, tag = "3")]
        pub last_day_studied: u32,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct DeckNormal {
        #[prost(int64, tag = "1")]
        pub config_id: i64,
        #[prost(string, tag = "4")]
        pub description: String,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct DeckFiltered {
        #[prost(bool, tag = "1")]
        pub reschedule: bool,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct DeckKindContainer {
        #[prost(oneof = "DeckKind", tags = "1, 2")]
        pub kind: Option<DeckKind>,
    }

    #[derive(Clone, PartialEq, prost::Oneof)]
    pub enum DeckKind {
        #[prost(message, tag = "1")]
        Normal(DeckNormal),
        #[prost(message, tag = "2")]
        Filtered(DeckFiltered),
    }
}

#[derive(Clone, Debug)]
pub struct AnkiGrave {
    pub oid: i64,
    pub kind: i64,
    pub usn: i64,
}

/// The content of a synthetic collection; `write` lays it out as a schema-18 file.
#[derive(Clone, Debug)]
pub struct AnkiFixture {
    pub schema_version: i64,
    pub revlog: Vec<AnkiRevlog>,
    pub cards: Vec<AnkiCard>,
    pub notes: Vec<AnkiNote>,
    pub decks: Vec<AnkiDeck>,
    pub notetypes: Vec<AnkiNotetype>,
    pub graves: Vec<AnkiGrave>,
}

pub const FIXTURE_DECK_DEFAULT: i64 = 1;
pub const FIXTURE_DECK_TURKISH: i64 = 1_700_000_000_001;
pub const FIXTURE_DECK_FILTERED: i64 = 1_700_000_000_002;
pub const FIXTURE_NOTETYPE_BASIC: i64 = 1_600_000_000_001;
pub const FIXTURE_NOTETYPE_CLOZE: i64 = 1_600_000_000_002;
/// The card that sits in the filtered deck, with the Turkish deck as its home.
pub const FIXTURE_CARD_FILTERED: i64 = 1_710_000_000_003;

pub fn revlog_row(id: i64, cid: i64, ease: i64) -> AnkiRevlog {
    AnkiRevlog {
        id,
        cid,
        usn: 5,
        ease,
        ivl: 3,
        last_ivl: 1,
        factor: 2500,
        time: 4_321,
        kind: 1,
    }
}

impl AnkiFixture {
    /// Three notes and cards over two note types and three decks (one filtered), seven revlog rows and two graves.
    pub fn standard() -> AnkiFixture {
        let basic = AnkiNotetype {
            id: FIXTURE_NOTETYPE_BASIC,
            name: "Basic".to_string(),
            mtime_secs: 1_600_000_100,
            usn: -1,
            kind: AnkiNotetypeKind::Normal,
            css: ".card {\n font-family: arial;\n}\n".to_string(),
            fields: vec![
                AnkiField {
                    ord: 0,
                    name: "Front".to_string(),
                },
                AnkiField {
                    ord: 1,
                    name: "Back".to_string(),
                },
            ],
            templates: vec![AnkiTemplate {
                ord: 0,
                name: "Card 1".to_string(),
                q_format: "{{Front}}".to_string(),
                a_format: "{{FrontSide}}\n\n<hr id=answer>\n\n{{Back}}".to_string(),
            }],
        };
        let cloze = AnkiNotetype {
            id: FIXTURE_NOTETYPE_CLOZE,
            name: "cloze".to_string(),
            mtime_secs: 1_600_000_200,
            usn: 3,
            kind: AnkiNotetypeKind::Cloze,
            css: ".card { color: black; }".to_string(),
            fields: vec![
                AnkiField {
                    ord: 0,
                    name: "Text".to_string(),
                },
                AnkiField {
                    ord: 1,
                    name: "Back Extra".to_string(),
                },
            ],
            templates: vec![AnkiTemplate {
                ord: 0,
                name: "Cloze".to_string(),
                q_format: "{{cloze:Text}}".to_string(),
                a_format: "{{cloze:Text}}<br>{{Back Extra}}".to_string(),
            }],
        };
        // Names chosen so that binary and case-insensitive order differ ("a…" < "B…" only case-insensitively), which makes `PRAGMA integrity_check` depend on the `unicase` collation being right.
        let decks = vec![
            AnkiDeck {
                id: FIXTURE_DECK_DEFAULT,
                name: "Default".to_string(),
                mtime_secs: 1_600_000_000,
                usn: 0,
                kind: AnkiDeckKind::Normal,
            },
            AnkiDeck {
                id: FIXTURE_DECK_TURKISH,
                name: "a languages\u{1f}Türkçe".to_string(),
                mtime_secs: 1_700_000_000,
                usn: 2,
                kind: AnkiDeckKind::Normal,
            },
            AnkiDeck {
                id: FIXTURE_DECK_FILTERED,
                name: "Bfiltered".to_string(),
                mtime_secs: 1_700_000_100,
                usn: -1,
                kind: AnkiDeckKind::Filtered,
            },
        ];
        let notes = vec![
            AnkiNote {
                id: 1_705_000_000_001,
                guid: "gUiD1".to_string(),
                mid: FIXTURE_NOTETYPE_BASIC,
                mod_secs: 1_705_000_001,
                usn: 4,
                tags: " turkish vocab ".to_string(),
                fields: vec!["kitap".to_string(), "book".to_string()],
                csum: 11,
                flags: 0,
                data: String::new(),
            },
            AnkiNote {
                id: 1_705_000_000_002,
                guid: "gUiD2".to_string(),
                mid: FIXTURE_NOTETYPE_BASIC,
                mod_secs: 1_705_000_002,
                usn: 4,
                tags: String::new(),
                fields: vec!["ev".to_string(), "<img src=\"house.jpg\">".to_string()],
                csum: 12,
                flags: 0,
                data: String::new(),
            },
            AnkiNote {
                id: 1_705_000_000_003,
                guid: "gUiD3".to_string(),
                mid: FIXTURE_NOTETYPE_CLOZE,
                mod_secs: 1_705_000_003,
                usn: -1,
                tags: " cloze ".to_string(),
                fields: vec!["{{c1::Ankara}} is the capital".to_string(), String::new()],
                csum: 13,
                flags: 0,
                data: String::new(),
            },
        ];
        let card = |id: i64, nid: i64, did: i64, odid: i64| AnkiCard {
            id,
            nid,
            did,
            ord: 0,
            mod_secs: 1_710_000_000,
            usn: 6,
            kind: 2,
            queue: 2,
            due: 950,
            ivl: 30,
            factor: 2500,
            reps: 7,
            lapses: 1,
            left: 0,
            odue: if odid != 0 { 940 } else { 0 },
            odid,
            flags: 0,
            data: "{\"s\":12.5,\"d\":5.1}".to_string(),
        };
        let cards = vec![
            card(
                1_710_000_000_001,
                1_705_000_000_001,
                FIXTURE_DECK_TURKISH,
                0,
            ),
            card(
                1_710_000_000_002,
                1_705_000_000_002,
                FIXTURE_DECK_DEFAULT,
                0,
            ),
            card(
                FIXTURE_CARD_FILTERED,
                1_705_000_000_003,
                FIXTURE_DECK_FILTERED,
                FIXTURE_DECK_TURKISH,
            ),
        ];
        let revlog = vec![
            revlog_row(1_720_000_000_001, 1_710_000_000_001, 3),
            revlog_row(1_720_000_000_002, 1_710_000_000_001, 1),
            revlog_row(1_720_000_000_003, 1_710_000_000_002, 3),
            revlog_row(1_720_000_000_004, 1_710_000_000_002, 4),
            revlog_row(1_720_000_000_005, FIXTURE_CARD_FILTERED, 2),
            revlog_row(1_720_000_000_006, FIXTURE_CARD_FILTERED, 3),
            // A review of a card since deleted: its row stays in the revlog.
            revlog_row(1_720_000_000_007, 1_710_000_000_099, 3),
        ];
        let graves = vec![
            AnkiGrave {
                oid: 1_710_000_000_099,
                kind: 0,
                usn: 9,
            },
            AnkiGrave {
                oid: 1_705_000_000_099,
                kind: 1,
                usn: 9,
            },
        ];
        AnkiFixture {
            schema_version: 18,
            revlog,
            cards,
            notes,
            decks,
            notetypes: vec![basic, cloze],
            graves,
        }
    }

    pub fn revlog_mut(&mut self, id: i64) -> &mut AnkiRevlog {
        self.revlog
            .iter_mut()
            .find(|row| row.id == id)
            .expect("fixture has that revlog row")
    }

    /// Writes the collection to `path`, replacing any file there, and leaves it closed and marked WAL as Anki does.
    pub fn write(&self, path: &Path) {
        self.write_with_collation(path, unicase_compare);
    }

    /// `write`, with the indexes on `COLLATE unicase` columns built by `compare` instead of the real comparison: a different `compare` yields a collection whose indexes fail the integrity check.
    pub fn write_with_collation(&self, path: &Path, compare: fn(&str, &str) -> std::cmp::Ordering) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let file = path_with_suffix(path, suffix);
            if file.exists() {
                std::fs::remove_file(&file).expect("old fixture file removed");
            }
        }
        let connection = Connection::open(path).expect("fixture database created");
        connection
            .create_collation("unicase", compare)
            .expect("collation registered");
        let mode: String = connection
            .query_row("PRAGMA journal_mode = wal", [], |row| row.get(0))
            .expect("journal mode set");
        assert_eq!(mode, "wal");
        connection
            .execute_batch(shuhari_core::anki_read::ANKI_SCHEMA_18)
            .expect("schema created");
        connection
            .execute(
                "INSERT INTO col VALUES (1, 1600000000, 1700000000000, 1700000000000, ?1, 0, 0, 0, '', '', '', '', '')",
                [self.schema_version],
            )
            .expect("col row");
        connection
            .execute(
                "INSERT INTO config VALUES ('rollover', 0, 0, CAST('4' AS BLOB))",
                [],
            )
            .expect("config row");
        connection
            .execute(
                "INSERT INTO deck_config VALUES (1, 'Default', 0, 0, x'')",
                [],
            )
            .expect("deck_config row");
        connection
            .execute("INSERT INTO tags VALUES ('turkish', 0, 0, NULL)", [])
            .expect("tag row");
        for row in &self.revlog {
            connection
                .execute(
                    "INSERT INTO revlog (id, cid, usn, ease, ivl, lastIvl, factor, time, type) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    rusqlite::params![row.id, row.cid, row.usn, row.ease, row.ivl, row.last_ivl, row.factor, row.time, row.kind],
                )
                .expect("revlog row");
        }
        for card in &self.cards {
            connection
                .execute(
                    "INSERT INTO cards (id, nid, did, ord, mod, usn, type, queue, due, ivl, factor, reps, lapses, left, odue, odid, flags, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
                    rusqlite::params![card.id, card.nid, card.did, card.ord, card.mod_secs, card.usn, card.kind, card.queue, card.due, card.ivl, card.factor, card.reps, card.lapses, card.left, card.odue, card.odid, card.flags, card.data],
                )
                .expect("card row");
        }
        for note in &self.notes {
            connection
                .execute(
                    "INSERT INTO notes (id, guid, mid, mod, usn, tags, flds, sfld, csum, flags, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    rusqlite::params![note.id, note.guid, note.mid, note.mod_secs, note.usn, note.tags, note.fields.join("\u{1f}"), note.fields[0], note.csum, note.flags, note.data],
                )
                .expect("note row");
        }
        for deck in &self.decks {
            let kind = match deck.kind {
                AnkiDeckKind::Normal => proto::DeckKind::Normal(proto::DeckNormal {
                    config_id: 1,
                    description: "a description".to_string(),
                }),
                AnkiDeckKind::Filtered => {
                    proto::DeckKind::Filtered(proto::DeckFiltered { reschedule: true })
                }
            };
            let kind = proto::DeckKindContainer { kind: Some(kind) }.encode_to_vec();
            let common = proto::DeckCommon {
                study_collapsed: true,
                last_day_studied: 1_000,
            }
            .encode_to_vec();
            connection
                .execute("INSERT INTO decks (id, name, mtime_secs, usn, common, kind) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", rusqlite::params![deck.id, deck.name, deck.mtime_secs, deck.usn, common, kind])
                .expect("deck row");
        }
        for notetype in &self.notetypes {
            let kind = match notetype.kind {
                AnkiNotetypeKind::Normal => 0,
                AnkiNotetypeKind::Cloze => 1,
            };
            let config = proto::NotetypeConfig {
                kind,
                sort_field_idx: 0,
                css: notetype.css.clone(),
                latex_pre: "\\documentclass{article}".to_string(),
                latex_post: "\\end{document}".to_string(),
            }
            .encode_to_vec();
            connection
                .execute("INSERT INTO notetypes (id, name, mtime_secs, usn, config) VALUES (?1, ?2, ?3, ?4, ?5)", rusqlite::params![notetype.id, notetype.name, notetype.mtime_secs, notetype.usn, config])
                .expect("notetype row");
            for field in &notetype.fields {
                let config = proto::FieldConfig {
                    sticky: false,
                    font_name: "Arial".to_string(),
                    font_size: 20,
                }
                .encode_to_vec();
                connection
                    .execute(
                        "INSERT INTO fields (ntid, ord, name, config) VALUES (?1, ?2, ?3, ?4)",
                        rusqlite::params![notetype.id, field.ord, field.name, config],
                    )
                    .expect("field row");
            }
            for template in &notetype.templates {
                let config = proto::TemplateConfig {
                    q_format: template.q_format.clone(),
                    a_format: template.a_format.clone(),
                    q_format_browser: String::new(),
                    target_deck_id: 0,
                }
                .encode_to_vec();
                connection
                    .execute("INSERT INTO templates (ntid, ord, name, mtime_secs, usn, config) VALUES (?1, ?2, ?3, 0, 0, ?4)", rusqlite::params![notetype.id, template.ord, template.name, config])
                    .expect("template row");
            }
        }
        for grave in &self.graves {
            connection
                .execute(
                    "INSERT INTO graves (oid, type, usn) VALUES (?1, ?2, ?3)",
                    rusqlite::params![grave.oid, grave.kind, grave.usn],
                )
                .expect("grave row");
        }
        connection.close().expect("fixture closed");
        for suffix in ["-wal", "-shm"] {
            assert!(
                !path_with_suffix(path, suffix).exists(),
                "a clean close of a WAL database leaves no {suffix}"
            );
        }
    }
}

pub fn unicase_compare(a: &str, b: &str) -> std::cmp::Ordering {
    unicase::UniCase::new(a).cmp(&unicase::UniCase::new(b))
}

/// Runs SQL against a collection file, as a third-party tool might, and closes it again.
pub fn collection_execute(path: &Path, sql: &str) {
    let connection = Connection::open(path).expect("collection opens");
    connection
        .create_collation("unicase", unicase_compare)
        .expect("collation registered");
    connection.execute_batch(sql).expect("SQL runs");
    connection.close().expect("collection closes");
}

pub fn path_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[derive(Debug, PartialEq, Eq)]
pub struct FileState {
    pub len: u64,
    pub modified: std::time::SystemTime,
    pub sha256: String,
}

/// Name → size, modification time and content hash of every file directly in `dir`.
pub fn dir_state(dir: &Path) -> BTreeMap<String, FileState> {
    let mut state = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("dir readable") {
        let entry = entry.expect("dir entry");
        let metadata = entry.metadata().expect("metadata");
        let sha256 = if metadata.is_file() {
            sha256_hex(&std::fs::read(entry.path()).expect("file readable"))
        } else {
            String::new()
        };
        state.insert(
            entry.file_name().to_string_lossy().into_owned(),
            FileState {
                len: metadata.len(),
                modified: metadata.modified().expect("mtime"),
                sha256,
            },
        );
    }
    state
}

/// Every path under `dir` (relative, `/`-separated, sorted) with its content hash, or `dir/` for a directory: to show a tree was left exactly as it was. A store's `lock` held by an open store reads as `held` on Windows, which refuses to read a locked file; it holds nothing.
pub fn tree_state(dir: &Path) -> Vec<(String, String)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).expect("dir readable") {
            let path = entry.expect("dir entry").path();
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if path.is_dir() {
                out.push((format!("{relative}/"), String::new()));
                walk(root, &path, out);
            } else {
                let hash = match std::fs::read(&path) {
                    Ok(bytes) => sha256_hex(&bytes),
                    // ERROR_LOCK_VIOLATION
                    Err(error)
                        if cfg!(windows)
                            && relative == "lock"
                            && error.raw_os_error() == Some(33) =>
                    {
                        "held".to_string()
                    }
                    Err(error) => panic!("{} unreadable: {error}", path.display()),
                };
                out.push((relative, hash));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// Sorted names of the files in `dir`; empty when it does not exist.
pub fn dir_names(dir: &Path) -> Vec<String> {
    if !dir.exists() {
        return Vec::new();
    }
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("dir readable")
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// A temporary directory holding a `User 1` profile directory (with a space, like the real one) with the standard collection in it, and an empty data directory beside it.
pub struct Scene {
    pub root: tempfile::TempDir,
    pub collection: PathBuf,
    pub data: PathBuf,
}

impl Scene {
    /// Anki's media folder for the scene's collection; not created until a file is put there.
    pub fn media_dir(&self) -> PathBuf {
        self.collection.with_extension("media")
    }

    /// Writes one file into the media folder, creating the folder if needed.
    pub fn media_put(&self, name: &str, bytes: &[u8]) {
        std::fs::create_dir_all(self.media_dir()).expect("media folder");
        std::fs::write(self.media_dir().join(name), bytes).expect("media file written");
    }

    pub fn new() -> Scene {
        Scene::with_fixture(&AnkiFixture::standard())
    }

    pub fn with_fixture(fixture: &AnkiFixture) -> Scene {
        let root = tempfile::tempdir().expect("temp dir");
        let profile = root.path().join("User 1");
        std::fs::create_dir(&profile).expect("profile dir");
        let collection = profile.join("collection.anki2");
        fixture.write(&collection);
        let data = root.path().join("shuhari data");
        Scene {
            root,
            collection,
            data,
        }
    }
}

/// The bytes of `house.jpg` in `Scene::with_media`.
pub const MEDIA_HOUSE: &[u8] = b"house image bytes";

impl AnkiFixture {
    /// The standard fixture with more media references (`AnkiFixture::media_referenced`).
    pub fn media() -> AnkiFixture {
        AnkiFixture::standard().media_referenced()
    }

    /// The fixture with more media references: a sound on note 1's back, a missing image on note 1's front, and an image in the Basic note type's CSS, besides the image on note 2's back.
    pub fn media_referenced(mut self) -> AnkiFixture {
        self.notes[0].fields = vec![
            "kitap <img src=\"gone.png\">".to_string(),
            "book [sound:kitap.mp3]".to_string(),
        ];
        self.notetypes[0].css = ".card { background: url(\"paper.jpg\"); }".to_string();
        self
    }
}

impl Scene {
    /// `AnkiFixture::media` with its media folder (`Scene::media_files_put`).
    pub fn with_media() -> Scene {
        let scene = Scene::with_fixture(&AnkiFixture::media());
        scene.media_files_put();
        scene
    }

    /// Fills the media folder with three of the files `AnkiFixture::media_referenced` references (`gone.png` is missing) and one no card references, `unreferenced.jpg`.
    pub fn media_files_put(&self) {
        self.media_put("house.jpg", MEDIA_HOUSE);
        self.media_put("kitap.mp3", b"sound");
        self.media_put("paper.jpg", b"paper");
        self.media_put("unreferenced.jpg", b"never referenced");
    }
}

/// Cards of `AnkiFixture::review_deck`, all with the Turkish deck as home.
pub const REVIEW_CARD_LEARNED: i64 = 1_710_000_000_001;
/// A new card, second in Anki's new-card order.
pub const REVIEW_CARD_NEW_LATE: i64 = 1_710_000_000_004;
/// A new card, first in Anki's new-card order.
pub const REVIEW_CARD_NEW_EARLY: i64 = 1_710_000_000_005;
/// Learned, and suspended in Anki.
pub const REVIEW_CARD_SUSPENDED: i64 = 1_710_000_000_006;
pub const REVIEW_LEARNED_FIRST_MS: i64 = 1_720_000_000_001;
pub const REVIEW_LEARNED_SECOND_MS: i64 = 1_720_259_200_001;
pub const DAY_MS: i64 = 86_400_000;

pub fn note_basic(id: i64, front: &str, back: &str) -> AnkiNote {
    AnkiNote {
        id,
        guid: format!("guid{id}"),
        mid: FIXTURE_NOTETYPE_BASIC,
        mod_secs: 1_705_000_100,
        usn: 4,
        tags: String::new(),
        fields: vec![front.to_string(), back.to_string()],
        csum: 0,
        flags: 0,
        data: String::new(),
    }
}

/// A card of the Turkish deck on note `nid`: new (Anki's type 0, queue 0) at position `due`, or learned (type 2, queue 2).
pub fn card_turkish(id: i64, nid: i64, new_due: Option<i64>) -> AnkiCard {
    AnkiCard {
        id,
        nid,
        did: FIXTURE_DECK_TURKISH,
        ord: 0,
        mod_secs: 1_710_000_000,
        usn: 6,
        kind: if new_due.is_some() { 0 } else { 2 },
        queue: if new_due.is_some() { 0 } else { 2 },
        due: new_due.unwrap_or(950),
        ivl: if new_due.is_some() { 0 } else { 30 },
        factor: if new_due.is_some() { 0 } else { 2500 },
        reps: 0,
        lapses: 0,
        left: 0,
        odue: 0,
        odid: 0,
        flags: 0,
        data: String::new(),
    }
}

pub fn revlog_kind(id: i64, cid: i64, ease: i64, kind: i64) -> AnkiRevlog {
    AnkiRevlog {
        kind,
        ..revlog_row(id, cid, ease)
    }
}

impl AnkiFixture {
    /// The standard fixture made into a deck worth reviewing: in the Turkish deck, one learned card (a Learning and a Review row, both Good, three days apart), two new cards, one learned card suspended in Anki, and the unsupported cloze card sitting in the filtered deck. The Default deck keeps its one card.
    pub fn review_deck() -> AnkiFixture {
        let mut fixture = AnkiFixture::standard();
        fixture.revlog.retain(|row| row.cid != REVIEW_CARD_LEARNED);
        fixture.revlog.extend([
            revlog_kind(REVIEW_LEARNED_FIRST_MS, REVIEW_CARD_LEARNED, 3, 0),
            revlog_kind(REVIEW_LEARNED_SECOND_MS, REVIEW_CARD_LEARNED, 3, 1),
            revlog_kind(1_720_000_001_000, REVIEW_CARD_SUSPENDED, 3, 0),
        ]);
        fixture.revlog.sort_by_key(|row| row.id);
        fixture.notes.extend([
            note_basic(1_705_000_000_004, "su", "water"),
            note_basic(1_705_000_000_005, "ekmek", "bread"),
            note_basic(1_705_000_000_006, "elma", "apple"),
        ]);
        let mut suspended = card_turkish(REVIEW_CARD_SUSPENDED, 1_705_000_000_006, None);
        suspended.queue = -1;
        fixture.cards.extend([
            card_turkish(REVIEW_CARD_NEW_LATE, 1_705_000_000_004, Some(5)),
            card_turkish(REVIEW_CARD_NEW_EARLY, 1_705_000_000_005, Some(3)),
            suspended,
        ]);
        fixture
    }
}

/// The first of the cards `review_deck_wide` adds.
pub const WIDE_CARD_FIRST: i64 = 1_730_000_000_000;

impl AnkiFixture {
    /// The review deck with `learned` more learned cards in the Turkish deck, each passed on a Learning row and again on a Review row two to six days later (by its place), so that the collection has enough cards past their first day for the indicator's reference rate.
    pub fn review_deck_wide(learned: i64) -> AnkiFixture {
        let mut fixture = AnkiFixture::review_deck();
        for index in 0..learned {
            let note_id = 1_730_100_000_000 + index;
            fixture.notes.push(note_basic(
                note_id,
                &format!("söz {index}"),
                &format!("word {index}"),
            ));
            fixture
                .cards
                .push(card_turkish(WIDE_CARD_FIRST + index, note_id, None));
            let first_ms = 1_720_100_000_000 + index * 1_000;
            fixture.revlog.extend([
                revlog_kind(first_ms, WIDE_CARD_FIRST + index, 3, 0),
                revlog_kind(
                    first_ms + (2 + index % 5) * DAY_MS,
                    WIDE_CARD_FIRST + index,
                    3,
                    1,
                ),
            ]);
        }
        fixture.revlog.sort_by_key(|row| row.id);
        fixture
    }
}

impl AnkiFixture {
    /// The fixture with every basic note's back set to `back`, so that every card with an answer answers alike in its deck: of the guessable kind wherever its history makes it one, in a deck of enough cards.
    pub fn answers_alike(mut self, back: &str) -> AnkiFixture {
        for note in &mut self.notes {
            if note.mid == FIXTURE_NOTETYPE_BASIC {
                note.fields[1] = back.to_string();
            }
        }
        self
    }
}

/// Of the wide deck's 40 learned cards in `guessable_alike_fixture`, the first this many answer alike: with the deck's four other cards with an answer, 20 of 44, a common answer.
pub const GUESSABLE_ALIKE: i64 = 20;

/// The wide deck of 40 learned cards, the first `GUESSABLE_ALIKE` answering alike ("Evet") and the rest each its own answer. Every learned card was passed on first sight in Anki and never failed, so its answer alone says whether it is of the guessable kind.
pub fn guessable_alike_fixture() -> AnkiFixture {
    let mut fixture = AnkiFixture::review_deck_wide(40);
    for note in &mut fixture.notes {
        if (0..GUESSABLE_ALIKE).contains(&(note.id - 1_730_100_000_000)) {
            note.fields[1] = "Evet".to_string();
        }
    }
    fixture
}

/// The note of a card `review_deck_wide` added.
pub fn wide_note_of(card_id: i64) -> i64 {
    card_id - WIDE_CARD_FIRST + 1_730_100_000_000
}

/// A scene with the review deck, a store driven by a manual clock, and a frozen file holding FSRS-7's default parameters.
pub struct SessionScene {
    pub scene: Scene,
    pub clock: ClockManual,
    pub frozen: PathBuf,
}

pub const SESSION_START_MS: i64 = 1_800_000_000_000;

pub const SESSION_MEDIA_BASE: &str = "shuharimedia://localhost/";

impl SessionScene {
    pub fn new() -> SessionScene {
        SessionScene::with_fixture(&AnkiFixture::review_deck())
    }

    pub fn with_fixture(fixture: &AnkiFixture) -> SessionScene {
        let scene = Scene::with_fixture(fixture);
        let frozen = scene.root.path().join("frozen.json");
        frozen_write(&frozen, &shuhari_core::model::MODEL_DEFAULT_PARAMETERS);
        SessionScene {
            scene,
            clock: ClockManual::new(SESSION_START_MS, 1_000),
            frozen,
        }
    }

    /// A session on the scene's store (created if needed), nothing else done.
    pub fn session_bare(&self) -> shuhari_core::session::Session {
        shuhari_core::session::Session::new(
            store_open_clock(&self.scene.data, &self.clock, 7),
            shuhari_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
        )
    }

    /// A session after importing the collection, handing over the Turkish deck and loading the frozen file.
    pub fn session(&self) -> shuhari_core::session::Session {
        let mut session = self.session_bare();
        session
            .anki_import(&self.scene.collection, AnkiImportReplace::IfNoDeckImport)
            .expect("import");
        session
            .deck_handover(FIXTURE_DECK_TURKISH)
            .expect("handover");
        session.model_load_frozen(&self.frozen).expect("model load");
        session
    }
}

impl AnkiFixture {
    /// The review deck plus the revlog of 60 deleted cards with 12 reviews each (failing on a fixed pattern, whole-day gaps): enough for a fit that trains rather than falls back.
    pub fn trainable() -> AnkiFixture {
        let mut fixture = AnkiFixture::review_deck();
        for card in 0..60_i64 {
            let mut time_ms = 1_700_000_000_000 + card * 1_000;
            for review in 0..12_i64 {
                if review > 0 {
                    time_ms += (1 + (card + review) % 6) * DAY_MS;
                }
                let ease = if (card * 7 + review * 13) % 5 == 0 {
                    1
                } else {
                    3
                };
                let kind = if review == 0 { 0 } else { 1 };
                fixture
                    .revlog
                    .push(revlog_kind(time_ms, 1_650_000_000_000 + card, ease, kind));
            }
        }
        fixture.revlog.sort_by_key(|row| row.id);
        fixture
    }
}

/// A copy of the store at `data` holding only the events before `seq`, as the log stood when a decision recorded at `seq` was made (nothing else was appended while that card was up).
pub fn store_copy_before(data: &std::path::Path, seq: i64, to: &std::path::Path) {
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    copy(data, to);
    let paths = shuhari_core::store::StorePaths::new(to);
    // A fixture's copy not opened yet keeps the log's name from before the rename from Ezber.
    let log = if paths.log.exists() {
        paths.log
    } else {
        paths.log_legacy
    };
    let connection = rusqlite::Connection::open(log).unwrap();
    let trigger: String = connection
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'event_append_only_delete'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    connection
        .execute_batch("DROP TRIGGER event_append_only_delete")
        .unwrap();
    connection
        .execute("DELETE FROM event WHERE seq >= ?1", [seq])
        .unwrap();
    connection.execute_batch(&trigger).unwrap();
}

/// Whether a replay works a recorded figure out again exactly. The frozen stores were recorded on glibc Linux, where every figure a decision records is worked out again bit for bit. Elsewhere the f64 figures derived from the model (the indicator's rates `u` and `u_ref`, its cost of waiting, efficiencies and the reference minute) differ at the scale of an `f32`'s rounding: fsrs-rs works the model out in `f32` with `exp`, `ln` and `powf`, and the core uses `f64` `ln` and `powf` of its own, all of which go to the platform's maths library (glibc against the MSVC runtime, say), and the indicator's integral and the efficiency table carry those differences into the figures. A difference beyond the tolerance is not rounding to be tolerated by widening it: it is a discrete outcome that went the other way on that platform (a draw or a bin boundary within rounding of a recall), which these replays are right to report. Everything discrete (the pick, the order, the counts, the level) and the model's own `f32` recalls are compared exactly on every platform.
pub const REPLAY_FIGURES_EXACT: bool = cfg!(all(target_os = "linux", target_env = "gnu"));

/// Off `REPLAY_FIGURES_EXACT`, how far a derived figure worked out again may stray from the record, relative to the larger of the two, or absolute (in the figure's own units: card-days, card-days per minute, or the efficiency's ratio) below 1, as a rate whose terms cancel sits near 0 while its error stays the terms'. Eight `f32` epsilons: the model's recalls are `f32`, each a few rounding errors off between maths libraries, and the largest difference measured, replaying the frozen stores under maths that rounds as the MSVC runtime does, was 9.2e-8 relative, under one epsilon.
pub const REPLAY_FIGURE_TOLERANCE: f64 = 8.0 * f32::EPSILON as f64;

/// Whether `again`, a figure derived from the model worked out again, agrees with `recorded`, the record's: equal under `REPLAY_FIGURES_EXACT`, else within `REPLAY_FIGURE_TOLERANCE`. One stated and the other not never agree.
pub fn replay_figure_agrees(recorded: Option<f64>, again: Option<f64>) -> bool {
    match (recorded, again) {
        (Some(recorded), Some(again)) if !REPLAY_FIGURES_EXACT => {
            (recorded - again).abs()
                <= REPLAY_FIGURE_TOLERANCE * recorded.abs().max(again.abs()).max(1.0)
        }
        (recorded, again) => recorded == again,
    }
}

/// Efficiency tables `records_rebuilt_check` built, by their key's digest: a table is a pure function of its key on one platform's floating-point maths, so one built for an earlier record serves every later one of the same key.
pub type RecordTables = BTreeMap<String, shuhari_core::efficiency::EfficiencyTable>;

/// What `records_rebuilt_check` checked of one review's record.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordRebuilt {
    pub reason: shuhari_core::event::EventSchedulerReason,
    pub user_override: bool,
    pub efficiency: shuhari_core::session::SessionRecordEfficiency,
    /// The rules it was worked out under: of the study counted against the day's target, and of the guessable kind.
    pub counted: shuhari_core::study::StudyCounted,
    pub guessable: shuhari_core::guessable::GuessableRule,
    /// The minimum its indicator was read against.
    pub minimum: shuhari_core::indicator::IndicatorMinimum,
}

/// Works every review's decision in `events` (the log of the store at `data`) that this store made (not one received from another) out again from the log before it, as it had arrived here, under the rules its record states for the study counted against the day's target and for the guessable kind, its indicator read against the minimum the record states, and checks that the record says what that gives: the pick, its place and recall, the counts, the first cards of each reason with their efficiencies, the confirmation delay and assignment, the indicator, and the efficiency estimate. The table, which lives in the index, is built again (with `recipe`, the one the session looked for) when the record names one, or taken from `tables` when one of its key was built before (and kept there when built here); a record that names none is worked out with no table. A record naming a table of another key than the one built here cannot have its efficiencies checked, and the check fails, since here the same code wrote it.
///
/// The log before a review is everything before it less what was appended while its card was up (`session` allows imports, handovers, settings and models then, and corrections), which the decision did not see. The log does not say when a card was put up, so each cut through the run of such events just before the review is tried, the latest first; the record must be worked out exactly at one of them, its figures derived from the model as `replay_figure_agrees` takes them.
pub fn records_rebuilt_check(
    data: &Path,
    events: &[shuhari_core::store_event::EventRecord],
    recipe: Option<shuhari_core::efficiency::EfficiencyRecipe>,
    tables: &mut RecordTables,
) -> Vec<RecordRebuilt> {
    use shuhari_core::event::{
        EventBody, EventDeckHandover, EventImport, EventModelFit, EventModelFitKept, EventPayload,
        EventReviewCorrection, EventSettings,
    };
    let while_up = [
        EventImport::KIND,
        EventDeckHandover::KIND,
        EventSettings::KIND,
        EventModelFit::KIND,
        EventModelFitKept::KIND,
        EventReviewCorrection::KIND,
    ];
    let mut checked = Vec::new();
    for (index, event) in events.iter().enumerate() {
        let Ok(EventBody::Review(review)) = event.body() else {
            continue;
        };
        // Decided on the store that wrote it, from the log there; checked there.
        if event.origin_seq.is_some() {
            continue;
        }
        let mut cuts = vec![event.seq];
        cuts.extend(
            events[..index]
                .iter()
                .rev()
                .take_while(|before| while_up.contains(&before.kind.as_str()))
                .map(|before| before.seq),
        );
        let mut failures = Vec::new();
        let found = cuts.iter().find_map(|&cut| {
            match record_rebuilt(data, cut, event.seq, &review, recipe.as_ref(), tables) {
                Ok(rebuilt) => Some(rebuilt),
                Err(failure) => {
                    failures.push(format!("cut before seq {cut}: {failure}"));
                    None
                }
            }
        });
        checked.push(found.unwrap_or_else(|| panic!("{}", failures.join("\n"))));
    }
    checked
}

/// `records_rebuilt_check` for one review (at `seq`) worked out from the log before `cut`.
fn record_rebuilt(
    data: &Path,
    cut: i64,
    seq: i64,
    review: &shuhari_core::event::EventReview,
    recipe: Option<&shuhari_core::efficiency::EfficiencyRecipe>,
    tables: &mut RecordTables,
) -> Result<RecordRebuilt, String> {
    use shuhari_core::efficiency::EfficiencyStatus;
    use shuhari_core::event::{EVENT_PACED_REASONS, EventSchedulerReason};
    use shuhari_core::scheduler::{SchedulerAsk, SchedulerChoice};
    use shuhari_core::session::{Session, SessionRecordEfficiency, session_record_efficiency};
    macro_rules! same {
        ($left:expr, $right:expr, $what:expr) => {{
            let (left, right) = (&$left, &$right);
            if left != right {
                return Err(format!(
                    "seq {seq}: {}: recorded {left:?}, worked out {right:?}",
                    $what
                ));
            }
        }};
    }
    let record = &review.scheduler;
    let reason = record.pick_reason.clone().unwrap();
    let root = tempfile::tempdir().unwrap();
    let again_data = root.path().join("data");
    store_copy_before(data, cut, &again_data);
    if record.efficiency.is_none() {
        // No table at the decision: none here either. The index is rebuilt on opening, without one. (A fixture's store keeps no index.)
        let index = again_data.join("index.db");
        if index.exists() {
            std::fs::remove_file(index).unwrap();
        }
    }
    let clock = ClockManual::new(record.decided_ms, 1_000);
    let mut again = Session::new(
        store_open_clock(&again_data, &clock, 9),
        shuhari_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    if let Some(recipe) = recipe {
        again.efficiency_recipe_set(recipe.clone());
    }
    // Under the rule the decision counted study against the day's target by, as its record states.
    let counted = shuhari_core::session::session_record_study_counted(record)
        .map_err(|why| format!("seq {seq}: {why}"))?;
    again.study_counted_set(counted);
    // And under the rule by which it took cards to be of the guessable kind; their answers are those of the import in force then, as the log before the cut holds no later one.
    let guessable = shuhari_core::session::session_record_guessable_rule(record)
        .map_err(|why| format!("seq {seq}: {why}"))?;
    again.guessable_rule_set(guessable);
    // And under the rule by which its intake charged new cards' first days.
    let intake_cost = shuhari_core::session::session_record_intake_cost(record)
        .map_err(|why| format!("seq {seq}: {why}"))?;
    again.intake_cost_set(intake_cost);
    // An earlier cut can leave the log without what the decision needed (a model, an import): a mismatch at that cut, not a failure of the check.
    let status = again
        .efficiency_status()
        .map_err(|error| format!("seq {seq}: {error}"))?;
    let check = session_record_efficiency(record, &status).unwrap();
    match &check {
        SessionRecordEfficiency::NotEstimated => {
            if matches!(status.status, EfficiencyStatus::Ready { .. }) {
                return Err(format!("seq {seq}: no table at the decision, one here"));
            }
        }
        SessionRecordEfficiency::Same => {
            if !matches!(status.status, EfficiencyStatus::Ready { .. }) {
                let digest = status.key.digest().unwrap();
                let table = match tables.get(&digest) {
                    Some(table) => table.clone(),
                    None => {
                        let table = again
                            .efficiency_job()
                            .unwrap()
                            .run(std::num::NonZeroUsize::new(2).unwrap(), &|| {})
                            .unwrap();
                        tables.insert(digest, table.clone());
                        table
                    }
                };
                assert_eq!(
                    again.efficiency_store(&table).unwrap(),
                    shuhari_core::session::SessionEfficiencyStored::Kept,
                    "seq {seq}"
                );
            }
        }
        SessionRecordEfficiency::Other { recorded, here } => {
            return Err(format!(
                "seq {seq}: the record's table {recorded} is not the one in use here, {here}: its efficiencies cannot be checked"
            ));
        }
    }
    let counts = record.offered_counts.as_ref().unwrap();
    clock.set(record.decided_ms);
    let ask = match (&reason, record.user_override) {
        (EventSchedulerReason::New, true) => SchedulerAsk::New,
        _ => SchedulerAsk::Next,
    };
    let outlook = again
        .peek(ask, shuhari_core::indicator::IndicatorMinimum::Setting)
        .map_err(|error| format!("seq {seq}: {error}"))?;
    // A record written before the charges were recorded states none, and was decided by the fixed one.
    if let Some(intake_cost) = &record.intake_cost {
        same!(*intake_cost, outlook.intake_cost, "the intake's charges");
    }
    let decision = outlook.decision;
    let survey = &decision.survey;
    same!(record.decided_ms, survey.now_ms, "the moment");
    // The record's confirmation delay and assignment are the picked card's, as the rebuilt store works them out: under the setting in force at the decision, the delay it fixes, or, randomised, the arm of the card's first assignment in the log, from a review or an abandonment, or else its own draw on this device.
    let (arm, draw) = {
        use shuhari_core::event::{EventAssignmentExperiment, EventBody, EventLearningConfirm};
        use shuhari_core::scheduler::{SchedulerConfirmArm, scheduler_confirm_draw};
        let ledger = again.store().ledger().unwrap();
        match shuhari_core::settings::Settings::current(&ledger).learning_confirm {
            EventLearningConfirm::Fixed1m => (SchedulerConfirmArm::Minute1, None),
            EventLearningConfirm::Fixed10m => (SchedulerConfirmArm::Minutes10, None),
            EventLearningConfirm::Randomised => {
                let events = again.store().events().unwrap();
                let first = shuhari_core::event_ledger::events_fold_order(&events)
                    .into_iter()
                    .find_map(|event| {
                        let scheduler = match event.body() {
                            Ok(EventBody::Review(before)) if before.card_id == review.card_id => {
                                before.scheduler
                            }
                            Ok(EventBody::ReviewAbandoned(before))
                                if before.card_id == review.card_id =>
                            {
                                before.scheduler
                            }
                            _ => return None,
                        };
                        let assignment = scheduler.assignment?;
                        (assignment.experiment
                            == Some(EventAssignmentExperiment::LearningConfirmDelay))
                        .then_some(assignment.draw)
                        .flatten()
                    });
                let draw = first.unwrap_or_else(|| {
                    scheduler_confirm_draw(again.store().device_id(), &review.card_id)
                });
                (SchedulerConfirmArm::of_draw(draw), Some(draw))
            }
            other => {
                return Err(format!(
                    "seq {seq}: a confirmation setting this check does not know: {other:?}"
                ));
            }
        }
    };
    if let Some(confirm_ms) = record.learning_confirm_ms {
        same!(confirm_ms, arm.delay_ms(), "the confirmation delay");
        same!(
            record
                .assignment
                .as_ref()
                .and_then(|assignment| assignment.draw),
            draw,
            "the assignment's draw"
        );
    }
    let SchedulerChoice::Card(pick) = &decision.choice else {
        return Err(format!("seq {seq}: no pick is made again"));
    };
    same!(
        (
            review.card_id.as_str(),
            record.place.unwrap(),
            record.predicted_recall,
        ),
        (
            pick.card_id.as_str(),
            pick.place as u64,
            pick.offer.predicted_recall(),
        ),
        "the pick"
    );
    let card_efficiency = record
        .efficiency
        .as_ref()
        .and_then(|efficiency| efficiency.card);
    if !replay_figure_agrees(card_efficiency, pick.offer.efficiency()) {
        return Err(format!(
            "seq {seq}: the pick's efficiency: recorded {card_efficiency:?}, worked out {:?}",
            pick.offer.efficiency()
        ));
    }
    // What the indicator said, for the scheduler's own choice at that moment whatever was asked, read against the minimum the record states.
    let minimum = shuhari_core::session::session_record_indicator_minimum(record)
        .map_err(|why| format!("seq {seq}: {why}"))?;
    clock.set(record.decided_ms);
    let indicator = again
        .peek(SchedulerAsk::Next, minimum)
        .map_err(|error| format!("seq {seq}: {error}"))?
        .indicator
        .ok_or_else(|| format!("seq {seq}: no indicator"))?;
    let mut rebuilt =
        shuhari_core::session::indicator_record_again(record, &indicator, pick).unwrap();
    // The figures derived from the model as `replay_figure_agrees` takes them: one that agrees is taken as recorded, and the record compared whole.
    if let Some(recorded) = &record.indicator {
        for (recorded, again) in [
            (recorded.u, &mut rebuilt.u),
            (recorded.u_ref, &mut rebuilt.u_ref),
            (recorded.cost_day_card_days, &mut rebuilt.cost_day_card_days),
            (recorded.efficiency, &mut rebuilt.efficiency),
        ] {
            if replay_figure_agrees(recorded, *again) {
                *again = recorded;
            }
        }
    }
    same!(record.indicator, Some(rebuilt), "the indicator");
    match record
        .efficiency
        .as_ref()
        .filter(|efficiency| efficiency.estimated())
    {
        Some(efficiency) => {
            let Some(efficient) = indicator.efficient() else {
                return Err(format!("seq {seq}: estimated there, not here"));
            };
            let reference = Some(efficient.reference.card_days_per_minute);
            if !replay_figure_agrees(efficiency.reference, reference)
                || efficiency.reference_states != Some(efficient.reference.states as u64)
            {
                return Err(format!(
                    "seq {seq}: the reference minute: recorded {:?}, worked out {:?}",
                    (efficiency.reference, efficiency.reference_states),
                    (reference, efficient.reference.states),
                ));
            }
        }
        None => {
            if indicator.efficient().is_some() {
                return Err(format!("seq {seq}: estimated here, not there"));
            }
        }
    }
    for reason in &EVENT_PACED_REASONS {
        let offered: Vec<(&str, Option<f32>, Option<f64>)> = survey
            .offered
            .iter()
            .filter(|offered| EventSchedulerReason::from(offered.offer.reason()) == *reason)
            .map(|offered| {
                (
                    offered.card_id.as_str(),
                    offered.offer.predicted_recall(),
                    offered.offer.efficiency(),
                )
            })
            .collect();
        same!(
            counts.count(reason).unwrap(),
            offered.len() as u64,
            format!("the count for {:?}", reason.as_str())
        );
        let listed: Vec<(&str, Option<f32>, Option<f64>)> = record
            .candidates
            .iter()
            .filter(|candidate| candidate.reason.as_ref() == Some(reason))
            .map(|candidate| {
                (
                    candidate.card_id.as_str(),
                    candidate.predicted_recall,
                    candidate.efficiency,
                )
            })
            .collect();
        // Listed in offer order: the first of each tier, and the pick appended should it lie beyond them.
        let mut on_offer = offered.iter();
        if !listed.iter().all(|listed| {
            on_offer.any(|offered| {
                (offered.0, offered.1) == (listed.0, listed.1)
                    && replay_figure_agrees(listed.2, offered.2)
            })
        }) {
            return Err(format!(
                "seq {seq}: the record lists {listed:?} for {:?}, not in the order of {offered:?}",
                reason.as_str()
            ));
        }
    }
    Ok(RecordRebuilt {
        reason,
        user_override: record.user_override,
        efficiency: check,
        counted,
        guessable,
        minimum,
    })
}

/// The target of the early sitting (`early_sitting`): room for one first day at the start, none once the first new card has failed its first showing, and room again once it is recalled, unless the early reviews count.
pub const EARLY_SITTING_TARGET_MINUTES: f64 = 1.25;

/// The scene of the early sitting: the review deck with eight more learned cards.
pub fn early_sitting_fixture() -> AnkiFixture {
    AnkiFixture::review_deck_wide(8)
}

/// A review of the card `next` put up, thought about for `think_ms`, graded `grade`; its reason.
fn early_sitting_review(
    scene: &SessionScene,
    session: &mut shuhari_core::session::Session,
    next: shuhari_core::session::SessionNext,
    think_ms: i64,
    grade: shuhari_core::history::Grade,
) -> shuhari_core::event::EventSchedulerReason {
    let shuhari_core::session::SessionNext::Presented(card) = next else {
        panic!("a card is up")
    };
    session.review_shown(1_800_000_100_000).unwrap();
    scene.clock.advance(think_ms);
    session
        .review_reveal(
            shuhari_core::event::EventRevealButton::Show,
            1_800_000_101_000,
            vec![],
        )
        .unwrap();
    session
        .review_grade(grade, false, 1_800_000_101_200, 1_800_000_102_000, vec![])
        .unwrap();
    card.scheduler.pick_reason.clone().unwrap()
}

/// Before the early sitting, with no new cards by themselves: every learned card reviewed and passed; then, a day or more later, when every one of them is on offer not yet due and none is due, the target set to `EARLY_SITTING_TARGET_MINUTES`.
pub fn early_sitting_prepare(scene: &SessionScene, session: &mut shuhari_core::session::Session) {
    use shuhari_core::scheduler::{SchedulerAsk, SchedulerReason};
    use shuhari_core::session::SessionNext;
    session
        .settings_set(&shuhari_core::settings::SettingsChange {
            daily_target_minutes: Some(0.0),
            ..Default::default()
        })
        .unwrap();
    let start_ms = scene.clock.peek();
    let mut learned = 0;
    loop {
        let next = session.review_next().unwrap();
        if let SessionNext::Nothing(_) = next {
            break;
        }
        let reason = early_sitting_review(
            scene,
            session,
            next,
            5_000,
            shuhari_core::history::Grade::Good,
        );
        assert_eq!(reason, shuhari_core::event::EventSchedulerReason::Due);
        learned += 1;
    }
    assert_eq!(learned, 9);
    let survey = session
        .peek(
            SchedulerAsk::Next,
            shuhari_core::indicator::IndicatorMinimum::Setting,
        )
        .unwrap()
        .decision
        .survey;
    let early_at_ms = survey
        .waiting
        .iter()
        .filter(|waiting| waiting.kind != shuhari_core::scheduler::SchedulerKind::New)
        .map(|waiting| waiting.until_ms.unwrap())
        .max()
        .unwrap();
    scene.clock.set(early_at_ms.max(start_ms + 25 * 3_600_000));
    let survey = session
        .peek(
            SchedulerAsk::Next,
            shuhari_core::indicator::IndicatorMinimum::Setting,
        )
        .unwrap()
        .decision
        .survey;
    assert_eq!(
        (
            survey.offered_count(SchedulerReason::Due),
            survey.offered_count(SchedulerReason::EarlyUnestimated)
        ),
        (0, 9),
        "{survey:?}"
    );
    session
        .settings_set(&shuhari_core::settings::SettingsChange {
            daily_target_minutes: Some(EARLY_SITTING_TARGET_MINUTES),
            ..Default::default()
        })
        .unwrap();
}

/// The early sitting, after `early_sitting_prepare`: the first new card, failed; cards not yet due, passed, while it waits out its re-show gap; its re-show, passed; then the scheduler's next picks, passed, up to and including a second new card or two picks, whichever comes first. Returns the reasons picked, in order. Under the rule in force the second new card comes at once after the re-show: the early reviews did not count toward the target. Had they counted, it would not have.
pub fn early_sitting(
    scene: &SessionScene,
    session: &mut shuhari_core::session::Session,
) -> Vec<shuhari_core::event::EventSchedulerReason> {
    use shuhari_core::event::EventSchedulerReason;
    use shuhari_core::history::Grade;
    let mut reasons = Vec::new();
    let next = session.review_next().unwrap();
    reasons.push(early_sitting_review(
        scene,
        session,
        next,
        10_000,
        Grade::Again,
    ));
    assert_eq!(reasons[0], EventSchedulerReason::New);
    let mut after_reshow = None;
    while after_reshow.is_none_or(|picks| picks < 2) {
        let next = session.review_next().unwrap();
        let think_ms = match &next {
            shuhari_core::session::SessionNext::Presented(card) => match card.scheduler.pick_reason
            {
                Some(EventSchedulerReason::EarlyUnestimated) => 15_000,
                _ => 3_000,
            },
            shuhari_core::session::SessionNext::Nothing(nothing) => {
                panic!("nothing on offer: {nothing:?}")
            }
        };
        let reason = early_sitting_review(scene, session, next, think_ms, Grade::Good);
        reasons.push(reason.clone());
        match reason {
            EventSchedulerReason::Learning => after_reshow = Some(0),
            EventSchedulerReason::New => break,
            _ => after_reshow = after_reshow.map(|picks| picks + 1),
        }
    }
    reasons
}

/// A review of the card `next` put up, passed after `think_ms`: the presented card.
fn minimum_sitting_review(
    scene: &SessionScene,
    session: &mut shuhari_core::session::Session,
    next: shuhari_core::session::SessionNext,
    grade: shuhari_core::history::Grade,
) -> shuhari_core::session::SessionPresented {
    let shuhari_core::session::SessionNext::Presented(card) = next else {
        panic!("a card is up")
    };
    session.review_shown(1_800_000_100_000).unwrap();
    scene.clock.advance(3_000);
    session
        .review_reveal(
            shuhari_core::event::EventRevealButton::Show,
            1_800_000_101_000,
            vec![],
        )
        .unwrap();
    session
        .review_grade(grade, false, 1_800_000_101_200, 1_800_000_102_000, vec![])
        .unwrap();
    scene.clock.advance(2_000);
    *card
}

/// The scene of the minimum sitting: the review deck with twelve more learned cards.
pub fn minimum_sitting_fixture() -> AnkiFixture {
    AnkiFixture::review_deck_wide(12)
}

/// Before the minimum sitting, with no new cards by themselves and the efficiency table of `recipe` built: every learned card, long overdue, reviewed, all but three failed (so that they are not of the guessable kind) and their returns passed; then, an hour at a time from two days later, until two or more cards are due, and the efficiency cut-offs set between the four highest efficiencies of the cards not yet due that count, so that each early card reviewed moves the level down a step.
pub fn minimum_sitting_prepare(
    scene: &SessionScene,
    session: &mut shuhari_core::session::Session,
    recipe: shuhari_core::efficiency::EfficiencyRecipe,
) {
    use shuhari_core::history::Grade;
    use shuhari_core::indicator::IndicatorMinimum;
    use shuhari_core::scheduler::{SchedulerAsk, SchedulerChoice, SchedulerReason};
    use shuhari_core::settings::SettingsChange;
    session.efficiency_recipe_set(recipe);
    session
        .settings_set(&SettingsChange {
            daily_target_minutes: Some(0.0),
            ..Default::default()
        })
        .unwrap();
    session
        .efficiency_build(std::num::NonZeroUsize::new(2).unwrap())
        .unwrap();
    for index in 0..13 {
        let next = session.review_next().unwrap();
        let card = minimum_sitting_review(
            scene,
            session,
            next,
            if index < 3 { Grade::Good } else { Grade::Again },
        );
        assert_eq!(
            card.scheduler.pick_reason,
            Some(shuhari_core::event::EventSchedulerReason::Due)
        );
    }
    let clear = |session: &mut shuhari_core::session::Session| loop {
        let outlook = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap();
        let SchedulerChoice::Card(pick) = &outlook.decision.choice else {
            return;
        };
        if !pick.offer.reason().ready() {
            return;
        }
        let next = session.review_next().unwrap();
        minimum_sitting_review(scene, session, next, Grade::Good);
    };
    let start = scene.clock.peek();
    for at_ms in [11 * 60_000, 12 * 3_600_000 + 15 * 60_000, 48 * 3_600_000] {
        scene.clock.set(start + at_ms);
        clear(session);
    }
    let due = |session: &mut shuhari_core::session::Session| {
        session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .decision
            .survey
            .offered_count(SchedulerReason::Due)
    };
    let mut hours = 0;
    while due(session) < 2 {
        hours += 1;
        assert!(hours < 30 * 24, "no two cards due within a month");
        scene.clock.advance(3_600_000);
    }
    let indicator = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .indicator
        .unwrap();
    let mut values: Vec<f64> = indicator
        .efficient()
        .unwrap()
        .cards
        .iter()
        .filter(|card| !card.guessable)
        .filter_map(|card| card.efficiency)
        .collect();
    values.sort_by(|a, b| b.total_cmp(a));
    values.dedup();
    assert!(values.len() >= 4, "{values:?}");
    let between = |index: usize| (values[index] + values[index + 1]) / 2.0;
    assert!(between(2) > 0.0, "{values:?}");
    session
        .settings_set(&SettingsChange {
            efficiency_good: Some(between(0)),
            efficiency_fair: Some(between(1)),
            efficiency_low: Some(between(2)),
            ..Default::default()
        })
        .unwrap();
}

/// A pick of the minimum sitting: the card put up, and the reading for deciding whether to start, read just before it.
pub struct MinimumPick {
    pub card: shuhari_core::session::SessionPresented,
    pub starting: shuhari_core::indicator::Indicator,
}

/// The minimum sitting, after `minimum_sitting_prepare`: the scheduler's picks, each passed, from the due cards through the cards not yet due, up to and including the first pick at which neither a due card nor one not yet due at the low cut-off or better is on offer. What is picked does not depend on the readings.
pub fn minimum_sitting(
    scene: &SessionScene,
    session: &mut shuhari_core::session::Session,
) -> Vec<MinimumPick> {
    use shuhari_core::history::Grade;
    use shuhari_core::indicator::IndicatorMinimum;
    use shuhari_core::scheduler::SchedulerAsk;
    let mut picks = Vec::new();
    loop {
        assert!(picks.len() < 40, "the sitting does not end");
        let starting = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap()
            .indicator
            .unwrap();
        let next = session.review_next().unwrap();
        let card = minimum_sitting_review(scene, session, next, Grade::Good);
        let amounts = card.indicator.amounts;
        let last = amounts.memory_saving_minutes == 0.0 && amounts.early.unwrap().low.cards == 0;
        picks.push(MinimumPick { card, starting });
        if last {
            return picks;
        }
    }
}

/// A mailbox, as a relay between stores would be: it numbers events as they reach it, from 1, keeps the first copy of each event id and passes over any other, and gives everything after a number in the order it numbered them.
#[derive(Clone)]
pub struct Mailbox {
    pub id: String,
    events: Vec<shuhari_core::store_event::EventWire>,
}

impl Mailbox {
    pub fn new(id: &str) -> Mailbox {
        Mailbox {
            id: id.to_string(),
            events: Vec::new(),
        }
    }

    pub fn put(&mut self, events: &[shuhari_core::store_event::EventWire]) {
        for event in events {
            if self
                .events
                .iter()
                .all(|held| held.event_id != event.event_id)
            {
                self.events.push(event.clone());
            }
        }
    }

    /// The events after its number `after`, each with its number.
    pub fn after(&self, after: i64) -> Vec<(i64, shuhari_core::store_event::EventWire)> {
        (1_i64..)
            .zip(self.events.iter().cloned())
            .skip(after.max(0) as usize)
            .collect()
    }

    /// How many events it holds.
    pub fn count(&self) -> usize {
        self.events.len()
    }
}

/// Sends `mailbox` up to `limit` of the events `session`'s store wrote and has not sent it, and records them sent; returns how many.
pub fn mailbox_send(
    session: &mut shuhari_core::session::Session,
    mailbox: &mut Mailbox,
    limit: usize,
) -> usize {
    let unsent = session.store().events_unsent(&mailbox.id).unwrap();
    let sent = &unsent[..unsent.len().min(limit)];
    if let Some(last) = sent.last() {
        mailbox.put(sent);
        session
            .store()
            .events_sent_record(&mailbox.id, last.number)
            .unwrap();
    }
    sent.len()
}

/// Merges into `session` up to `limit` of the events `mailbox` holds after the last it gave the store; None when it had none to give.
pub fn mailbox_receive(
    session: &mut shuhari_core::session::Session,
    mailbox: &Mailbox,
    limit: usize,
) -> Option<shuhari_core::store::EventsMerged> {
    let after = session
        .store()
        .mailbox_cursors(&mailbox.id)
        .unwrap()
        .received_through;
    let batch: Vec<(i64, shuhari_core::store_event::EventWire)> =
        mailbox.after(after).into_iter().take(limit).collect();
    let through = batch.last()?.0;
    Some(
        session
            .events_merge(&batch, &[], &mailbox.id, through)
            .expect("merge"),
    )
}

/// Copies the files events name (snapshots, media and media lists) from the store at `from` to the one at `to`, as file sync is to: every file of those directories `to` lacks.
pub fn store_files_copy(from: &Path, to: &Path) {
    for dir in ["snapshots", "media", "media-manifests"] {
        let from_dir = from.join(dir);
        if !from_dir.exists() {
            continue;
        }
        let to_dir = to.join(dir);
        std::fs::create_dir_all(&to_dir).unwrap();
        for entry in std::fs::read_dir(&from_dir).unwrap() {
            let entry = entry.unwrap();
            let target = to_dir.join(entry.file_name());
            if !target.exists() {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
}

/// The most rounds an exchange, or every device's exchange in turn, may take before a test fails for it.
pub const SYNC_EXCHANGE_ROUNDS_MAX: usize = 20;

/// A device for sync tests: a store of its own, in its own directory, with its own clock and its own random seed (equal seeds would give equal device and event ids).
pub struct SyncDevice {
    pub data: PathBuf,
    pub clock: ClockManual,
    pub session: shuhari_core::session::Session,
}

impl SyncDevice {
    /// Opens (creating if needed) the store at `data` with a clock at `start_ms` and the random seed `seed`.
    pub fn open(data: &Path, start_ms: i64, seed: u64) -> SyncDevice {
        let clock = ClockManual::new(start_ms, 1_000);
        let session = shuhari_core::session::Session::new(
            store_open_clock(data, &clock, seed),
            shuhari_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
        );
        SyncDevice {
            data: data.to_path_buf(),
            clock,
            session,
        }
    }

    /// Closes the store and opens it again with the random seed `seed`.
    pub fn reopen(self, seed: u64) -> SyncDevice {
        let SyncDevice {
            data,
            clock,
            session,
        } = self;
        drop(session);
        let session = shuhari_core::session::Session::new(
            store_open_clock(&data, &clock, seed),
            shuhari_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
        );
        SyncDevice {
            data,
            clock,
            session,
        }
    }

    /// Sends and receives through `mailbox` until neither has anything for the other, copying the files events name from `files_from` first; returns how many events went either way that the other side did not hold.
    pub fn exchange(&mut self, mailbox: &mut Mailbox, files_from: &[&Path]) -> usize {
        for from in files_from {
            store_files_copy(from, &self.data);
        }
        let mut moved = 0;
        // Each round can only send this store's marker of the last: a few rounds settle it, and a store that keeps finding something to send or receive is a bug, which must fail rather than hang.
        for _ in 0..SYNC_EXCHANGE_ROUNDS_MAX {
            let held = mailbox.count();
            mailbox_send(&mut self.session, mailbox, usize::MAX);
            moved += mailbox.count() - held;
            let merged = mailbox_receive(&mut self.session, mailbox, usize::MAX);
            let arrived = merged.map_or(0, |merged| merged.arrived.len());
            moved += arrived;
            if mailbox.count() == held && arrived == 0 {
                return moved;
            }
        }
        panic!("an exchange did not settle in {SYNC_EXCHANGE_ROUNDS_MAX} rounds");
    }

    /// The event ids of the store's log in fold order.
    pub fn fold_ids(&mut self) -> Vec<String> {
        let events = self.session.store().events().unwrap();
        shuhari_core::event_ledger::events_fold_order(&events)
            .into_iter()
            .map(|event| event.event_id.clone())
            .collect()
    }
}

// Deck packages (`.apkg`), laid out as Anki's `colpkg/export.rs` writes the current format (package version 3), with protobuf messages written here from `proto/anki/import_export.proto`.
mod package_proto {
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct PackageMetadata {
        #[prost(int32, tag = "1")]
        pub version: i32,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct MediaEntries {
        #[prost(message, repeated, tag = "1")]
        pub entries: Vec<MediaEntry>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct MediaEntry {
        #[prost(string, tag = "1")]
        pub name: String,
        #[prost(uint32, tag = "2")]
        pub size: u32,
        #[prost(bytes = "vec", tag = "3")]
        pub sha1: Vec<u8>,
        #[prost(uint32, optional, tag = "255")]
        pub legacy_zip_filename: Option<u32>,
    }
}

/// The Turkish deck of `collection` as Anki exports a deck: its cards (one sitting in a filtered deck back in its home), their notes and note types, the Default deck and the Turkish one, and the cards' revlog.
pub fn turkish_export(collection: &AnkiFixture) -> AnkiFixture {
    let mut export = collection.clone();
    export
        .cards
        .retain(|card| card.deck_home() == FIXTURE_DECK_TURKISH);
    for card in &mut export.cards {
        if card.odid != 0 {
            card.did = card.odid;
            card.odid = 0;
            card.odue = 0;
        }
    }
    let notes: Vec<i64> = export.cards.iter().map(|card| card.nid).collect();
    export.notes.retain(|note| notes.contains(&note.id));
    let mids: Vec<i64> = export.notes.iter().map(|note| note.mid).collect();
    export
        .notetypes
        .retain(|notetype| mids.contains(&notetype.id));
    export
        .decks
        .retain(|deck| deck.id == FIXTURE_DECK_DEFAULT || deck.id == FIXTURE_DECK_TURKISH);
    let cards: Vec<i64> = export.cards.iter().map(|card| card.id).collect();
    export.revlog.retain(|row| cards.contains(&row.cid));
    export.graves.clear();
    deck_parents_add(&mut export);
    export
}

/// Adds the parent decks a collection lacks (`A` for `A::B`), as Anki always has them, each with the next id above every deck's.
pub fn deck_parents_add(fixture: &mut AnkiFixture) {
    let mut names: Vec<String> = fixture.decks.iter().map(|deck| deck.name.clone()).collect();
    let mut next = fixture.decks.iter().map(|deck| deck.id).max().unwrap_or(0) + 1;
    let wanted: Vec<String> = fixture
        .decks
        .iter()
        .flat_map(|deck| {
            let components: Vec<&str> = deck.name.split('\u{1f}').collect();
            (1..components.len())
                .map(|end| components[..end].join("\u{1f}"))
                .collect::<Vec<_>>()
        })
        .collect();
    for parent in wanted {
        if names
            .iter()
            .any(|name| unicase_compare(name, &parent).is_eq())
        {
            continue;
        }
        fixture.decks.push(AnkiDeck {
            id: next,
            name: parent.clone(),
            mtime_secs: 1_700_000_000,
            usn: 0,
            kind: AnkiDeckKind::Normal,
        });
        names.push(parent);
        next += 1;
    }
}

/// One member of a package as written: its name and bytes, as they go into the zip (compressed already where the format compresses them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageMember {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// One entry of a package's media list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageMediaEntry {
    pub name: String,
    pub size: u32,
    pub sha1: Vec<u8>,
}

impl PackageMediaEntry {
    /// The entry Anki writes for a file of these bytes.
    pub fn of(name: &str, bytes: &[u8]) -> PackageMediaEntry {
        use sha1::Digest;
        PackageMediaEntry {
            name: name.to_string(),
            size: bytes.len() as u32,
            sha1: sha1::Sha1::digest(bytes).to_vec(),
        }
    }
}

pub fn zstd_encode(bytes: &[u8]) -> Vec<u8> {
    zstd::encode_all(bytes, 0).expect("zstd encodes")
}

/// The `meta` member's bytes for a package version.
pub fn package_meta_encode(version: i32) -> Vec<u8> {
    use prost::Message;
    package_proto::PackageMetadata { version }.encode_to_vec()
}

/// The `media` member's bytes (compressed) for a media list.
pub fn package_media_list_encode(entries: &[PackageMediaEntry]) -> Vec<u8> {
    use prost::Message;
    zstd_encode(
        &package_proto::MediaEntries {
            entries: entries
                .iter()
                .map(|entry| package_proto::MediaEntry {
                    name: entry.name.clone(),
                    size: entry.size,
                    sha1: entry.sha1.clone(),
                    legacy_zip_filename: None,
                })
                .collect(),
        }
        .encode_to_vec(),
    )
}

/// A deck package: a collection and media files, as Anki exports them.
#[derive(Clone, Debug)]
pub struct PackageFixture {
    pub collection: AnkiFixture,
    /// Name and bytes, in the media list's order.
    pub media: Vec<(String, Vec<u8>)>,
}

impl PackageFixture {
    pub fn new(collection: AnkiFixture) -> PackageFixture {
        PackageFixture {
            collection,
            media: Vec::new(),
        }
    }

    pub fn with_media(mut self, name: &str, bytes: &[u8]) -> PackageFixture {
        self.media.push((name.to_string(), bytes.to_vec()));
        self
    }

    /// The members Anki writes, in its order: `meta`, the collection (zstd), the placeholder collection, the media files (each zstd, named by its place in the list) and the media list.
    pub fn members(&self) -> Vec<PackageMember> {
        let root = tempfile::tempdir().expect("temp dir");
        let collection = root.path().join("collection.anki2");
        self.collection.write(&collection);
        let mut members = vec![
            PackageMember {
                name: "meta".to_string(),
                bytes: package_meta_encode(3),
            },
            PackageMember {
                name: "collection.anki21b".to_string(),
                bytes: zstd_encode(&std::fs::read(&collection).expect("collection read")),
            },
            PackageMember {
                name: "collection.anki2".to_string(),
                bytes: b"placeholder collection for older Anki versions".to_vec(),
            },
        ];
        for (index, (_, bytes)) in self.media.iter().enumerate() {
            members.push(PackageMember {
                name: index.to_string(),
                bytes: zstd_encode(bytes),
            });
        }
        members.push(PackageMember {
            name: "media".to_string(),
            bytes: package_media_list_encode(&self.media_entries()),
        });
        members
    }

    pub fn media_entries(&self) -> Vec<PackageMediaEntry> {
        self.media
            .iter()
            .map(|(name, bytes)| PackageMediaEntry::of(name, bytes))
            .collect()
    }

    /// Writes the package to `path`, replacing any file there.
    pub fn write(&self, path: &Path) {
        package_members_write(path, &self.members());
    }
}

/// Writes members, each stored uncompressed as Anki stores them, into a zip at `path`.
pub fn package_members_write(path: &Path, members: &[PackageMember]) {
    use std::io::Write;
    let file = std::fs::File::create(path).expect("package created");
    let mut zip = zip::ZipWriter::new(file);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for member in members {
        zip.start_file(member.name.as_str(), options)
            .expect("member started");
        zip.write_all(&member.bytes).expect("member written");
    }
    zip.finish().expect("package finished");
}

/// Rewrites a written zip's bytes: `from`, a member name, becomes `to` (of the same length) in its local header and the central directory, which a zip writer would not produce itself.
pub fn package_member_rename(path: &Path, from: &str, to: &str) {
    assert_eq!(from.len(), to.len());
    let bytes = std::fs::read(path).expect("package read");
    let mut patched = bytes.clone();
    let mut renamed = 0;
    for (signature, name_at, length_at) in [(b"PK\x03\x04", 30, 26), (b"PK\x01\x02", 46, 28)] {
        for at in 0..bytes.len().saturating_sub(name_at) {
            if &bytes[at..at + 4] != signature {
                continue;
            }
            let length =
                u16::from_le_bytes([bytes[at + length_at], bytes[at + length_at + 1]]) as usize;
            if &bytes[at + name_at..at + name_at + length] == from.as_bytes() {
                patched[at + name_at..at + name_at + length].copy_from_slice(to.as_bytes());
                renamed += 1;
            }
        }
    }
    assert_eq!(renamed, 2, "the member's two headers were renamed");
    std::fs::write(path, patched).expect("package rewritten");
}

/// Rewrites a written zip's bytes so that the member `name` claims to be deflated, in its local header and the central directory.
pub fn package_member_mark_deflated(path: &Path, name: &str) {
    let bytes = std::fs::read(path).expect("package read");
    let mut patched = bytes.clone();
    let mut marked = 0;
    for (signature, name_at, length_at, method_at) in
        [(b"PK\x03\x04", 30, 26, 8), (b"PK\x01\x02", 46, 28, 10)]
    {
        for at in 0..bytes.len().saturating_sub(name_at) {
            if &bytes[at..at + 4] != signature {
                continue;
            }
            let length =
                u16::from_le_bytes([bytes[at + length_at], bytes[at + length_at + 1]]) as usize;
            if &bytes[at + name_at..at + name_at + length] == name.as_bytes() {
                patched[at + method_at..at + method_at + 2].copy_from_slice(&8u16.to_le_bytes());
                marked += 1;
            }
        }
    }
    assert_eq!(marked, 2, "the member's two headers were marked");
    std::fs::write(path, patched).expect("package rewritten");
}

/// The dear deck of `deck_cost_fixture`.
pub const DECK_COST_DEAR: i64 = 1_700_000_000_050;
/// Its new cards, first in the new-card order of the collection, and its learned ones.
pub const DECK_COST_DEAR_NEW_FIRST: i64 = 1_740_000_000_000;
pub const DECK_COST_DEAR_LEARNED_FIRST: i64 = 1_740_000_001_000;
/// How many of each the dear deck has.
pub const DECK_COST_DEAR_NEW: i64 = 3;
pub const DECK_COST_DEAR_LEARNED: i64 = 10;

/// Two decks of very different first-day cost: the wide Turkish deck of 40 learned cards, each learned on one Learning row of 4.3 seconds (`revlog_row`), with its two new cards; and a dear deck (`DECK_COST_DEAR`) of `DECK_COST_DEAR_LEARNED` cards each failed twice and passed on its first day under Anki, every row a full minute, and `DECK_COST_DEAR_NEW` new cards that come before the Turkish ones in the new-card order.
pub fn deck_cost_fixture() -> AnkiFixture {
    let mut fixture = AnkiFixture::review_deck_wide(40);
    fixture.decks.push(AnkiDeck {
        id: DECK_COST_DEAR,
        name: "Dear".to_string(),
        mtime_secs: 1_700_000_000,
        usn: 0,
        kind: AnkiDeckKind::Normal,
    });
    let dear_card = |id: i64, nid: i64, new_due: Option<i64>| AnkiCard {
        did: DECK_COST_DEAR,
        ..card_turkish(id, nid, new_due)
    };
    for index in 0..DECK_COST_DEAR_NEW {
        let note_id = 1_740_100_000_000 + index;
        fixture.notes.push(note_basic(
            note_id,
            &format!("zor {index}"),
            &format!("hard {index}"),
        ));
        fixture.cards.push(dear_card(
            DECK_COST_DEAR_NEW_FIRST + index,
            note_id,
            Some(index - 10),
        ));
    }
    for index in 0..DECK_COST_DEAR_LEARNED {
        let note_id = 1_740_200_000_000 + index;
        let card_id = DECK_COST_DEAR_LEARNED_FIRST + index;
        fixture.notes.push(note_basic(
            note_id,
            &format!("çok zor {index}"),
            &format!("very hard {index}"),
        ));
        fixture.cards.push(dear_card(card_id, note_id, None));
        let first_ms = 1_720_200_000_000 + index * 3_600_000;
        for (step, ease, ivl) in [(0, 1, -60), (1, 1, -60), (2, 3, 1)] {
            fixture.revlog.push(AnkiRevlog {
                ivl,
                time: 60_000,
                ..revlog_kind(first_ms + step * 60_000, card_id, ease, 0)
            });
        }
    }
    fixture.revlog.sort_by_key(|row| row.id);
    fixture
}
