//! What browsing costs on a collection of 20,000 cards over 20 decks, every deck handed over and half the cards with two Anki reviews: building the text index, the first search after an import (the text index, every card's state and the live state), the same split as the app does it (the text index read under the lock, built off it, kept and searched under it), searches once those are kept, the states worked out again after a review, a card's detail, and one scheduler survey for comparison. A measurement, not a check: `cargo test --release -p shuhari-core --test card_browse_measure -- --ignored --nocapture`.

mod support;

use std::time::Instant;

use shuhari_core::anki_read::{AnkiDeck, AnkiDeckKind};
use shuhari_core::card_browse::CardBrowseIndex;
use shuhari_core::event::EventRevealButton;
use shuhari_core::history::Grade;
use shuhari_core::indicator::IndicatorMinimum;
use shuhari_core::scheduler::SchedulerAsk;
use shuhari_core::session::SessionNext;
use shuhari_core::store::AnkiImportReplace;
use support::{AnkiFixture, DAY_MS, SessionScene, card_turkish, note_basic, revlog_kind};

const DECKS: i64 = 20;
const CARDS: i64 = 20_000;
const DECK_FIRST: i64 = 1_740_000_000_000;

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1_000.0
}

#[test]
#[ignore = "a measurement; run in release"]
fn card_browse_measure() {
    let mut fixture = AnkiFixture::review_deck();
    for deck in 0..DECKS {
        fixture.decks.push(AnkiDeck {
            id: DECK_FIRST + deck,
            name: format!("Measure\u{1f}Deck {deck:02}"),
            mtime_secs: 1_700_000_000,
            usn: 0,
            kind: AnkiDeckKind::Normal,
        });
    }
    for index in 0..CARDS {
        let note_id = 1_750_000_000_000 + index;
        let mut note = note_basic(
            note_id,
            &format!(
                "<div>söz {index}</div><div><img src=\"picture-{}.jpg\"></div>",
                index % 500
            ),
            &format!(
                "word {index} <i>meaning</i> of something longer, to give the answer a sentence's length"
            ),
        );
        note.tags = format!(" measure tag{} ", index % 50);
        fixture.notes.push(note);
        let card_id = 1_760_000_000_000 + index;
        let reviewed = index % 2 == 0;
        let mut card = card_turkish(card_id, note_id, (!reviewed).then_some(index));
        card.did = DECK_FIRST + index % DECKS;
        fixture.cards.push(card);
        if reviewed {
            let first_ms = 1_720_100_000_000 + index * 1_000;
            fixture.revlog.extend([
                revlog_kind(first_ms, card_id, 3, 0),
                revlog_kind(first_ms + (2 + index % 5) * DAY_MS, card_id, 3, 1),
            ]);
        }
    }
    fixture.revlog.sort_by_key(|row| row.id);
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session_bare();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    for deck in 0..DECKS {
        session.deck_handover(DECK_FIRST + deck).unwrap();
    }
    session.model_load_frozen(&scene.frozen).unwrap();
    let import = session
        .store()
        .index()
        .unwrap()
        .import_latest()
        .unwrap()
        .unwrap();
    let start = Instant::now();
    let built = CardBrowseIndex::build(session.store().index().unwrap(), import.event_id).unwrap();
    let build_ms = ms(start);
    assert_eq!(built.entries.len() as i64, CARDS + 6);
    let start = Instant::now();
    let first = session.browse_search("", 300).unwrap();
    let first_ms = ms(start);
    assert_eq!(first.total as i64, CARDS + 6);
    let start = Instant::now();
    session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Zero)
        .unwrap();
    let survey_ms = ms(start);
    // As the app does it after an import, the live state already built by Home: the job read under the lock, run off it, stored under it, then the search.
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Zero)
        .unwrap();
    let start = Instant::now();
    let shuhari_core::session::SessionBrowseJob::Build(job) = session.browse_job().unwrap() else {
        panic!("another import is in force")
    };
    let job_read_ms = ms(start);
    let start = Instant::now();
    let built = job.run().unwrap();
    let job_run_ms = ms(start);
    let start = Instant::now();
    assert!(session.browse_store(built).unwrap());
    session.browse_search("", 300).unwrap();
    let stored_search_ms = ms(start);
    let search = |session: &mut shuhari_core::session::Session, query: &str| {
        let start = Instant::now();
        let found = session.browse_search(query, 300).unwrap();
        (ms(start), found.total)
    };
    let (empty_ms, _) = search(&mut session, "");
    let (one_ms, one_total) = search(&mut session, "19999");
    let (three_ms, three_total) = search(&mut session, "söz deck 07 meaning");
    let (none_ms, none_total) = search(&mut session, "zzzz");
    let SessionNext::Presented(_) = session.review_next().unwrap() else {
        panic!("a card is up")
    };
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
    let (after_review_ms, _) = search(&mut session, "söz");
    let start = Instant::now();
    session.browse_card(1_760_000_000_000).unwrap();
    let detail_ms = ms(start);
    assert_eq!(session.browse_index_builds(), 2);
    println!("cards: {}", CARDS + 6);
    println!("text index build alone: {build_ms:.1} ms");
    println!("first search after the import (text index, states, live state): {first_ms:.1} ms");
    println!("one scheduler survey (peek): {survey_ms:.1} ms");
    println!(
        "after another import, the live state built: the job read under the lock {job_read_ms:.1} ms, run off it {job_run_ms:.1} ms, stored and the first search (the states) under it {stored_search_ms:.1} ms"
    );
    println!("empty query: {empty_ms:.2} ms");
    println!("one word ({one_total} found): {one_ms:.2} ms");
    println!("four words ({three_total} found): {three_ms:.2} ms");
    println!("no match ({none_total} found): {none_ms:.2} ms");
    println!("first search after a review (states again): {after_review_ms:.1} ms");
    println!("a card's detail: {detail_ms:.1} ms");
}
