mod support;

use rusqlite::Connection;
use shuhari_core::ErrorUser;
use shuhari_core::event::{EventBody, EventImport, event_payload_parse, event_payload_write};
use shuhari_core::store::AnkiImportReplace;
use shuhari_core::store::{StoreOpenMode, StorePaths};
use shuhari_core::store_event::{EventRecord, event_export_jsonl};
use support::{Scene, error_user, store_open, store_open_mode};

fn log_connection(scene: &Scene) -> Connection {
    Connection::open(StorePaths::new(&scene.data).log).expect("log opens")
}

fn scene_with_one_import() -> Scene {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .expect("import succeeds");
    scene
}

/// Appends a row as another writer might, bypassing our API.
fn foreign_insert(scene: &Scene, event_id: &str, kind: &str, payload: &str) {
    log_connection(scene)
        .execute(
            "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload) VALUES (?1, 'other-device', 1, 1900000000000, -300, ?2, ?3)",
            [event_id, kind, payload],
        )
        .unwrap();
}

fn own_import_payload(scene: &Scene) -> String {
    log_connection(scene)
        .query_row("SELECT payload FROM event WHERE seq = 1", [], |row| {
            row.get(0)
        })
        .unwrap()
}

/// `text` with one more field appended before the closing brace.
fn with_field(text: &str, field: &str) -> String {
    format!("{},{field}}}", &text[..text.len() - 1])
}

fn export(events: &[EventRecord]) -> String {
    let mut out = Vec::new();
    event_export_jsonl(events, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn event_update_fails_at_sql_level() {
    let scene = scene_with_one_import();
    let connection = log_connection(&scene);
    assert!(
        connection
            .execute("UPDATE event SET kind = 'tampered'", [])
            .is_err(),
        "UPDATE on the event table must be refused"
    );
    let kind: String = connection
        .query_row("SELECT kind FROM event", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kind, "import");
}

#[test]
fn event_delete_fails_at_sql_level() {
    let scene = scene_with_one_import();
    let connection = log_connection(&scene);
    assert!(
        connection.execute("DELETE FROM event", []).is_err(),
        "DELETE on the event table must be refused"
    );
    let count: i64 = connection
        .query_row("SELECT count(*) FROM event", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn event_insert_or_replace_cannot_overwrite() {
    let scene = scene_with_one_import();
    let connection = log_connection(&scene);
    let result = connection.execute(
        "INSERT OR REPLACE INTO event (seq, event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload) VALUES (1, 'other', 'd', 1, 0, 0, 'tampered', '{}')",
        [],
    );
    assert!(result.is_err(), "replacing an existing row must be refused");
    let kind: String = connection
        .query_row("SELECT kind FROM event WHERE seq = 1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kind, "import");
}

#[test]
fn event_payload_must_be_a_json_object() {
    let scene = scene_with_one_import();
    let connection = log_connection(&scene);
    for payload in [
        "not json",
        "[1, 2]",
        "\"text\"",
        "{\"a\": \"raw\ttab\"}",
        "{a: 1}",
    ] {
        let result = connection.execute("INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload) VALUES ('e2', 'd', 1, 0, 0, 'later', ?1)", [payload]);
        assert!(result.is_err(), "{payload:?} must be refused");
    }
}

// A payload of a kind this version does not know, formatted unlike our own writer, with numbers no f64 holds exactly.
const FOREIGN_UNKNOWN_KIND: &str = r#"{"zeta": 1.50, "alpha": [1, 2, {"nested": null}], "big": 123456789012345678901234567890, "tiny": 1e-400, "text": "ünïcode"}"#;

#[test]
fn event_unknown_kind_and_fields_survive_read_and_export() {
    let scene = scene_with_one_import();
    let added = r#""added_by_a_newer_version" : {"x": [true, 2.50, 18446744073709551616, 0.1000000000000000055511151231257827]}"#;
    let import_foreign = with_field(&own_import_payload(&scene), added);
    foreign_insert(
        &scene,
        "foreign-1",
        "kind-from-the-future",
        FOREIGN_UNKNOWN_KIND,
    );
    foreign_insert(&scene, "foreign-2", "import", &import_foreign);

    let store = store_open(&scene.data);
    let events = store.events().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[1].kind, "kind-from-the-future");
    assert_eq!(events[1].payload, FOREIGN_UNKNOWN_KIND);
    assert_eq!(events[2].payload, import_foreign);
    assert_eq!(
        events[1].body().unwrap(),
        EventBody::Unknown {
            kind: "kind-from-the-future".to_string(),
            payload: FOREIGN_UNKNOWN_KIND.to_string()
        }
    );
    let EventBody::Import(import) = events[2].body().unwrap() else {
        panic!("expected an import")
    };
    assert_eq!(
        import.extra.get("added_by_a_newer_version"),
        Some(r#"{"x": [true, 2.50, 18446744073709551616, 0.1000000000000000055511151231257827]}"#)
    );
    // The typed view writes the unknown field back out character for character.
    let rewritten = event_payload_write(&import).unwrap();
    assert!(rewritten.ends_with(r#","added_by_a_newer_version":{"x": [true, 2.50, 18446744073709551616, 0.1000000000000000055511151231257827]}}"#), "{rewritten}");
    assert_eq!(
        event_payload_parse::<EventImport>(&rewritten).unwrap(),
        import
    );

    let exported = export(&events);
    let lines: Vec<&str> = exported.lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(exported.ends_with('\n'));
    // The payload text is carried byte for byte, not re-serialised.
    assert!(
        lines[1].ends_with(&format!("\"payload\":{FOREIGN_UNKNOWN_KIND}}}")),
        "{}",
        lines[1]
    );
    assert!(
        lines[2].ends_with(&format!("\"payload\":{import_foreign}}}")),
        "{}",
        lines[2]
    );
    for (line, event) in lines.iter().zip(&events) {
        let parsed: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(parsed["seq"], event.seq);
        assert_eq!(parsed["event_id"], event.event_id.as_str());
        assert_eq!(parsed["device_id"], event.device_id.as_str());
        assert_eq!(parsed["format_version"], event.format_version);
        assert_eq!(parsed["time_ms"], event.time_ms);
        assert_eq!(parsed["utc_offset_minutes"], event.utc_offset_minutes);
        assert_eq!(parsed["kind"], event.kind.as_str());
    }
}

#[test]
fn event_export_puts_a_multi_line_payload_on_one_line() {
    let scene = scene_with_one_import();
    let pretty = "{\r\n  \"a\": [\n    1,\n    \"two\\nlines\"\n  ]\n}";
    foreign_insert(&scene, "foreign-1", "pretty-kind", pretty);
    let store = store_open(&scene.data);
    let exported = export(&store.events().unwrap());
    let lines: Vec<&str> = exported.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines[1].ends_with(&format!(
            "\"payload\":{}}}",
            pretty.replace(['\n', '\r'], " ")
        )),
        "{}",
        lines[1]
    );
    let parsed: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
    assert_eq!(
        parsed["payload"],
        serde_json::json!({"a": [1, "two\nlines"]})
    );
}

#[test]
fn event_unreadable_known_kind_is_listed_and_fails_nothing() {
    let scene = scene_with_one_import();
    let own = own_import_payload(&scene);
    // Duplicate keys, and a lone surrogate in a field the typed view reads: valid JSON text, but not a payload this version can read as an import.
    let duplicate = with_field(&own, "\"revlog_new\": 5");
    let surrogate = own.replacen("\"source_path\":\"", "\"source_path\":\"\\ud800", 1);
    foreign_insert(&scene, "foreign-1", "import", &duplicate);
    foreign_insert(&scene, "foreign-2", "import", &surrogate);

    let mut store = store_open_mode(&scene.data, StoreOpenMode::Existing)
        .expect("an unreadable event does not stop the store opening");
    let events = store.events().unwrap();
    assert_eq!(events.len(), 3);
    match error_user(events[1].body()) {
        ErrorUser::EventInvalid { seq, .. } => assert_eq!(seq, 2),
        other => panic!("expected EventInvalid, got {other:?}"),
    }
    assert!(matches!(
        error_user(events[2].body()),
        ErrorUser::EventInvalid { seq: 3, .. }
    ));
    // Export does not need the typed view and passes both through.
    let exported = export(&events);
    assert!(exported.contains(&duplicate));
    assert!(exported.contains(&surrogate));
    // The index is built from the imports this version can read; the others are listed by the ledger, not fatal.
    assert_eq!(store.index().unwrap().imports().unwrap().len(), 1);
    let unreadable: Vec<i64> = store
        .ledger()
        .unwrap()
        .unreadable
        .iter()
        .map(|event| event.seq)
        .collect();
    assert_eq!(unreadable, [2, 3]);
}

#[test]
fn event_import_payload_round_trips_through_typed_view() {
    let scene = scene_with_one_import();
    let store = store_open(&scene.data);
    let events = store.events().unwrap();
    let EventBody::Import(import) = events[0].body().unwrap() else {
        panic!("expected an import")
    };
    assert!(
        import.extra.is_empty(),
        "our own writer adds no fields the typed view does not know: {:?}",
        import.extra
    );
    assert_eq!(
        event_payload_write(&import).unwrap(),
        events[0].payload,
        "our writer's output is reproduced exactly"
    );
}

#[test]
fn event_ids_are_unique_and_rows_carry_writer_identity() {
    let scene = Scene::new();
    let mut store = store_open(&scene.data);
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    store
        .anki_import(&scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let events = store.events().unwrap();
    assert_eq!(events.len(), 2);
    assert_ne!(events[0].event_id, events[1].event_id);
    assert_eq!(
        events[0].event_id.len(),
        36,
        "event ids are UUID text: {}",
        events[0].event_id
    );
    for event in &events {
        assert_eq!(event.device_id, store.device_id());
        assert_eq!(
            event.format_version,
            shuhari_core::store_event::EVENT_FORMAT_VERSION
        );
        assert_eq!(
            event.utc_offset_minutes,
            i64::from(support::FAKE_CLOCK_OFFSET_MINUTES)
        );
    }
    assert!(events[0].seq < events[1].seq);
    assert!(events[0].time_ms < events[1].time_ms);
}

#[test]
fn event_export_states_an_origin_only_for_an_event_received_from_another_store() {
    let scene = scene_with_one_import();
    let store = store_open(&scene.data);
    let own = store.events().unwrap().remove(0);
    let received = EventRecord {
        origin_seq: Some(41),
        ..own.clone()
    };
    let lines = export(&[own, received]);
    let lines: Vec<serde_json::Value> = lines
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(lines[0].get("origin_seq").is_none(), "{}", lines[0]);
    assert_eq!(lines[1]["origin_seq"], 41);
}

/// The check made before an insert (by a merge, or by a server) takes exactly the payloads the table's CHECK takes.
#[test]
fn event_payload_check_agrees_with_the_table() {
    let scene = scene_with_one_import();
    let connection = log_connection(&scene);
    let payloads = [
        "{}",
        " {\"a\": 1} \n",
        "{\"a\":1,\"a\":2}",
        "{\"s\":\"\\ud800\"}",
        "{\"n\":1.5e3}",
        "[]",
        "\"text\"",
        "1",
        "null",
        "",
        "{",
        "{\"a\":1}{}",
        "{'a':1}",
        "{\"a\":NaN}",
    ];
    for (index, payload) in payloads.iter().enumerate() {
        let valid = shuhari_core::store_event::event_payload_valid(&connection, payload).unwrap();
        let inserted = connection
            .execute(
                "INSERT INTO event (event_id, device_id, format_version, time_ms, utc_offset_minutes, kind, payload) VALUES (?1, 'other-device', 1, 1900000000000, 0, 'test-kind', ?2)",
                rusqlite::params![format!("test-payload-{index}"), payload],
            )
            .is_ok();
        assert_eq!(valid, inserted, "{payload:?}");
    }
}
