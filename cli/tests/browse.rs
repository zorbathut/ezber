//! `shuhari-cli browse`, driven as a user would: the listing of a search with its total, and one card's detail; neither writes anything.

use std::process::Command;

use shuhari_core::test_support::{REVIEW_CARD_LEARNED, SessionScene, tree_state};

const CLI: &str = env!("CARGO_BIN_EXE_shuhari-cli");

/// Runs `shuhari-cli` with `args`; its standard output, or a failure with everything it printed.
fn cli(args: &[&str]) -> Result<String, String> {
    let output = Command::new(CLI).args(args).output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    if output.status.success() {
        Ok(stdout)
    } else {
        assert!(!stderr.contains("panicked"), "{stderr}");
        Err(format!("{stdout}{stderr}"))
    }
}

/// The review deck imported, its Turkish deck handed over and a model loaded, with no session left open.
fn scene() -> SessionScene {
    let scene = SessionScene::new();
    drop(scene.session());
    scene
}

#[test]
fn browse_lists_the_cards_a_search_finds_up_to_the_limit_with_the_total() {
    let scene = scene();
    let data = scene.scene.data.to_str().unwrap();
    let out = cli(&[
        "browse",
        "--data-dir",
        data,
        "--query",
        "TÜRKÇE",
        "--limit",
        "2",
    ])
    .unwrap();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3, "{out}");
    // In the listing's order: ekmek, then elma (suspended at the handover).
    let fields: Vec<Vec<&str>> = lines[..2]
        .iter()
        .map(|line| line.split('\t').collect())
        .collect();
    assert_eq!(fields[0][0], "anki:1710000000005");
    assert_eq!(fields[0][1], "a languages::Türkçe");
    assert_eq!(fields[0][3], "ekmek");
    assert_eq!(fields[1][0], "anki:1710000000006");
    assert_eq!(fields[1][3], "elma");
    assert_ne!(fields[0][2], fields[1][2]);
    assert!(lines[2].contains('2') && lines[2].contains('5'), "{out}");
    let all = cli(&["browse", "--data-dir", data]).unwrap();
    assert_eq!(all.lines().count(), 7, "{all}");
    assert!(!all.lines().last().unwrap().contains('\t'));
}

#[test]
fn browse_card_shows_one_cards_detail_and_writes_nothing() {
    let scene = scene();
    let data = scene.scene.data.to_str().unwrap();
    let before: Vec<_> = tree_state(&scene.scene.data)
        .into_iter()
        .filter(|(path, _)| !path.starts_with("index"))
        .collect();
    let card = format!("anki:{REVIEW_CARD_LEARNED}");
    let out = cli(&["browse", "--data-dir", data, "--card", &card]).unwrap();
    for expected in [
        "kitap",
        "book",
        "Basic",
        "a languages::Türkçe",
        "vocab",
        "Front",
        "Back",
    ] {
        assert!(out.contains(expected), "{expected} in {out}");
    }
    // The card line and its two Anki reviews, each on a line of its own.
    assert_eq!(
        out.lines().filter(|line| line.contains("anki")).count(),
        3,
        "{out}"
    );
    let after: Vec<_> = tree_state(&scene.scene.data)
        .into_iter()
        .filter(|(path, _)| !path.starts_with("index"))
        .collect();
    assert_eq!(after, before);
    let unknown = cli(&["browse", "--data-dir", data, "--card", "anki:1"]).unwrap_err();
    assert!(unknown.contains("anki:1"), "{unknown}");
    assert!(
        cli(&[
            "browse",
            "--data-dir",
            data,
            "--card",
            &card,
            "--query",
            "x"
        ])
        .is_err()
    );
}

/// With a variable of the name it read before the rename from Ezber set, the tool refuses to start, naming the variable that replaces it, and touches nothing.
#[test]
fn a_variable_of_the_name_before_the_rename_refuses_start() {
    let scene = scene();
    let data = scene.scene.data.to_str().unwrap();
    let before = tree_state(&scene.scene.data);
    let output = Command::new(CLI)
        .args(["browse", "--data-dir", data])
        .env("EZBER_DATA_DIR", data)
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        stderr.contains("EZBER_DATA_DIR") && stderr.contains("SHUHARI_DATA_DIR"),
        "{stderr}"
    );
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert_eq!(tree_state(&scene.scene.data), before);
    assert!(cli(&["browse", "--data-dir", data]).is_ok());
}
