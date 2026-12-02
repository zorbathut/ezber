//! Handing decks over: what the handover records, which cards that makes Shuhari's, the Anki rows that conflict with it, and the histories built from Anki's rows and Shuhari's events.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::collections::BTreeMap;

use shuhari_core::ErrorUser;
use shuhari_core::anki_read::{AnkiDeck, AnkiDeckKind, AnkiRevlog};
use shuhari_core::card_history::{CardInputs, cards_inputs, collection_inputs, fit_instances};
use shuhari_core::deck_handover::{CardEligibility, CardLeftTo, ConflictKind, cards_eligibility};
use shuhari_core::event::{EventBody, EventHandoverCard, EventRevealButton, card_id_anki};
use shuhari_core::history::{
    Grade, HistoryAnkiRow, HistoryCard, HistoryCorrection, HistoryResponse, HistoryShuhariReview,
};
use shuhari_core::session::Session;
use support::{
    AnkiFixture, FIXTURE_CARD_FILTERED, FIXTURE_DECK_DEFAULT, FIXTURE_DECK_FILTERED,
    FIXTURE_DECK_TURKISH, REVIEW_CARD_LEARNED, REVIEW_CARD_NEW_EARLY, REVIEW_CARD_NEW_LATE,
    REVIEW_CARD_SUSPENDED, REVIEW_LEARNED_FIRST_MS, REVIEW_LEARNED_SECOND_MS, SessionScene,
    card_turkish, error_user, note_basic, revlog_kind,
};

/// Every card of the latest import with its eligibility.
fn eligibility(session: &mut Session) -> BTreeMap<i64, CardEligibility> {
    let ledger = session.store().ledger().unwrap();
    cards_eligibility(session.store().index().unwrap(), &ledger).unwrap()
}

fn imported(scene: &SessionScene) -> Session {
    let mut session = scene.session_bare();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    session
}

#[test]
fn handover_lists_every_card_whose_home_is_the_deck_with_its_suspension() {
    let scene = SessionScene::new();
    let mut session = imported(&scene);
    let event = session.deck_handover(FIXTURE_DECK_TURKISH).unwrap().event;
    let EventBody::DeckHandover(handover) = event.body().unwrap() else {
        panic!("expected a handover")
    };
    let ledger = session.store().ledger().unwrap();
    assert_eq!(handover.deck_id, FIXTURE_DECK_TURKISH);
    assert_eq!(handover.deck_name, "a languages::Türkçe");
    assert_eq!(handover.import_event_id, ledger.imports[0].event_id);
    let card = |id: i64, suspended: bool| EventHandoverCard {
        card_id: card_id_anki(id),
        suspended,
        extra: Default::default(),
    };
    assert_eq!(
        handover.cards,
        vec![
            card(REVIEW_CARD_LEARNED, false),
            card(FIXTURE_CARD_FILTERED, false),
            card(REVIEW_CARD_NEW_LATE, false),
            card(REVIEW_CARD_NEW_EARLY, false),
            card(REVIEW_CARD_SUSPENDED, true),
        ],
        "the filtered deck's card belongs to its home deck"
    );
}

#[test]
fn eligible_cards_are_handed_over_renderable_and_not_suspended_at_handover() {
    let scene = SessionScene::new();
    let mut session = imported(&scene);
    assert!(
        eligibility(&mut session)
            .values()
            .all(|state| *state == CardEligibility::NotHandedOver)
    );
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    let states = eligibility(&mut session);
    assert_eq!(states[&REVIEW_CARD_LEARNED], CardEligibility::Eligible);
    assert_eq!(states[&REVIEW_CARD_NEW_EARLY], CardEligibility::Eligible);
    assert_eq!(states[&REVIEW_CARD_NEW_LATE], CardEligibility::Eligible);
    assert_eq!(
        states[&REVIEW_CARD_SUSPENDED],
        CardEligibility::SuspendedAtHandover
    );
    assert!(matches!(
        &states[&FIXTURE_CARD_FILTERED],
        CardEligibility::Unsupported(reason) if reason.contains("cloze")
    ));
    assert_eq!(states[&1_710_000_000_002], CardEligibility::NotHandedOver);
}

#[test]
fn anki_suspension_after_the_handover_is_ignored() {
    let scene = SessionScene::new();
    let mut session = imported(&scene);
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    let mut fixture = AnkiFixture::review_deck();
    for card in &mut fixture.cards {
        card.queue = if card.id == REVIEW_CARD_SUSPENDED {
            2
        } else {
            -1
        };
    }
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let states = eligibility(&mut session);
    assert_eq!(states[&REVIEW_CARD_LEARNED], CardEligibility::Eligible);
    assert_eq!(states[&REVIEW_CARD_NEW_EARLY], CardEligibility::Eligible);
    assert_eq!(
        states[&REVIEW_CARD_SUSPENDED],
        CardEligibility::SuspendedAtHandover,
        "unsuspending in Anki does not bring it in either"
    );
}

#[test]
fn a_card_joining_after_the_handover_counts_as_suspended_only_if_it_was_when_first_seen() {
    let scene = SessionScene::new();
    let mut session = imported(&scene);
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    let mut fixture = AnkiFixture::review_deck();
    fixture
        .notes
        .push(note_basic(1_705_000_000_007, "kedi", "cat"));
    fixture
        .notes
        .push(note_basic(1_705_000_000_008, "köpek", "dog"));
    let joined = 1_710_000_000_007;
    let joined_suspended = 1_710_000_000_008;
    fixture
        .cards
        .push(card_turkish(joined, 1_705_000_000_007, Some(9)));
    let mut suspended = card_turkish(joined_suspended, 1_705_000_000_008, Some(10));
    suspended.queue = -1;
    fixture.cards.push(suspended);
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let states = eligibility(&mut session);
    assert_eq!(states[&joined], CardEligibility::Eligible);
    assert_eq!(
        states[&joined_suspended],
        CardEligibility::SuspendedWhenFirstSeen
    );
    // Suspending the joined card in Anki later changes nothing; unsuspending the other does not bring it in.
    for card in &mut fixture.cards {
        if card.id == joined {
            card.queue = -1;
        } else if card.id == joined_suspended {
            card.queue = 0;
        }
    }
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let states = eligibility(&mut session);
    assert_eq!(states[&joined], CardEligibility::Eligible);
    assert_eq!(
        states[&joined_suspended],
        CardEligibility::SuspendedWhenFirstSeen
    );
}

#[test]
fn a_renderable_card_in_a_filtered_deck_is_its_home_decks() {
    let mut fixture = AnkiFixture::review_deck();
    let card = fixture
        .cards
        .iter_mut()
        .find(|card| card.id == REVIEW_CARD_LEARNED)
        .unwrap();
    card.did = FIXTURE_DECK_FILTERED;
    card.odid = FIXTURE_DECK_TURKISH;
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = imported(&scene);
    assert!(matches!(
        error_user(session.deck_handover(FIXTURE_DECK_FILTERED)),
        ErrorUser::DeckFiltered { .. }
    ));
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    assert_eq!(
        eligibility(&mut session)[&REVIEW_CARD_LEARNED],
        CardEligibility::Eligible
    );
}

#[test]
fn a_parent_deck_does_not_hand_over_its_children() {
    let mut fixture = AnkiFixture::review_deck();
    let parent = 1_700_000_000_000;
    fixture.decks.push(AnkiDeck {
        id: parent,
        name: "a languages".to_string(),
        mtime_secs: 1_700_000_000,
        usn: 0,
        kind: AnkiDeckKind::Normal,
    });
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = imported(&scene);
    let event = session.deck_handover(parent).unwrap().event;
    let EventBody::DeckHandover(handover) = event.body().unwrap() else {
        panic!("expected a handover")
    };
    assert!(handover.cards.is_empty());
    assert_eq!(
        eligibility(&mut session)[&REVIEW_CARD_LEARNED],
        CardEligibility::NotHandedOver
    );
}

#[test]
fn handover_refusals() {
    let scene = SessionScene::new();
    let mut session = scene.session_bare();
    assert!(matches!(
        error_user(session.deck_handover(FIXTURE_DECK_TURKISH)),
        ErrorUser::ImportNone
    ));
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert!(matches!(
        error_user(session.deck_handover(42)),
        ErrorUser::DeckUnknown { deck_id: 42 }
    ));
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    session.deck_handover(FIXTURE_DECK_DEFAULT).unwrap();
}

#[test]
fn handing_a_deck_over_again_refreshes_which_cards_anki_has_suspended() {
    let scene = SessionScene::new();
    let mut session = imported(&scene);
    let first_ms = session
        .deck_handover(FIXTURE_DECK_TURKISH)
        .unwrap()
        .event
        .time_ms;
    let mut fixture = AnkiFixture::review_deck();
    for card in &mut fixture.cards {
        if card.id == REVIEW_CARD_SUSPENDED {
            card.queue = 2;
        }
    }
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(
        eligibility(&mut session)[&REVIEW_CARD_SUSPENDED],
        CardEligibility::SuspendedAtHandover,
        "unsuspending in Anki alone changes nothing"
    );
    scene.clock.advance(support::DAY_MS);
    let refresh = session.deck_handover(FIXTURE_DECK_TURKISH).unwrap().event;
    assert_eq!(
        eligibility(&mut session)[&REVIEW_CARD_SUSPENDED],
        CardEligibility::Eligible
    );
    let ledger = session.store().ledger().unwrap();
    assert_eq!(ledger.handovers[&FIXTURE_DECK_TURKISH].len(), 2);
    assert_eq!(
        ledger.handovers[&FIXTURE_DECK_TURKISH][1].event_id,
        refresh.event_id
    );
    // The deck has been Shuhari's since the first handover: a row between the two is a conflict.
    fixture
        .revlog
        .push(revlog_kind(first_ms + 1, REVIEW_CARD_LEARNED, 3, 1));
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let conflicts = session.status().unwrap().conflicts;
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].since_ms, first_ms);
}

#[test]
fn cards_that_leave_a_handed_over_deck_and_decks_that_vanish_are_reported() {
    let scene = SessionScene::new();
    let mut session = imported(&scene);
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    session.deck_handover(FIXTURE_DECK_DEFAULT).unwrap();
    let mut fixture = AnkiFixture::review_deck();
    fixture.cards.retain(|card| card.id != REVIEW_CARD_NEW_LATE);
    for card in &mut fixture.cards {
        if card.id == REVIEW_CARD_LEARNED || card.did == FIXTURE_DECK_DEFAULT {
            card.did = 1_700_000_000_009;
        }
    }
    fixture.decks.retain(|deck| deck.id != FIXTURE_DECK_DEFAULT);
    fixture.decks.push(AnkiDeck {
        id: 1_700_000_000_009,
        name: "elsewhere".to_string(),
        mtime_secs: 1_700_000_000,
        usn: 0,
        kind: AnkiDeckKind::Normal,
    });
    fixture.write(&scene.scene.collection);
    let imported = session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(imported.summary.handover_cards_left, Some(3));
    assert_eq!(imported.summary.handover_decks_missing, Some(1));
    let status = session.status().unwrap();
    let left: Vec<(i64, i64, CardLeftTo)> = status
        .cards_left
        .iter()
        .map(|left| (left.card_id, left.deck_id, left.to.clone()))
        .collect();
    assert_eq!(
        left,
        vec![
            (
                REVIEW_CARD_LEARNED,
                FIXTURE_DECK_TURKISH,
                CardLeftTo::Deck(1_700_000_000_009)
            ),
            (
                1_710_000_000_002,
                FIXTURE_DECK_DEFAULT,
                CardLeftTo::Deck(1_700_000_000_009)
            ),
            (
                REVIEW_CARD_NEW_LATE,
                FIXTURE_DECK_TURKISH,
                CardLeftTo::Deleted
            ),
        ]
    );
    assert_eq!(status.decks_missing, vec![FIXTURE_DECK_DEFAULT]);
}

#[test]
fn a_card_joining_later_comes_under_shuhari_at_the_import_that_shows_it_in_the_deck() {
    let scene = SessionScene::new();
    let mut session = imported(&scene);
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    let joined = 1_710_000_000_007;
    let mut fixture = AnkiFixture::review_deck();
    fixture
        .notes
        .push(note_basic(1_705_000_000_007, "kedi", "cat"));
    fixture
        .cards
        .push(card_turkish(joined, 1_705_000_000_007, None));
    // Reviewed in Anki after the handover but before Shuhari saw it in the deck: ordinary history.
    fixture
        .revlog
        .push(revlog_kind(1_850_000_000_000, joined, 3, 0));
    fixture.write(&scene.scene.collection);
    scene.clock.set(1_860_000_000_000);
    let imported = session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(imported.summary.conflicts_kept, Some(0));
    fixture
        .revlog
        .push(revlog_kind(1_870_000_000_000, joined, 3, 1));
    fixture.write(&scene.scene.collection);
    scene.clock.set(1_880_000_000_000);
    let imported = session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(imported.summary.conflicts_kept, Some(1));
    let conflicts = session.status().unwrap().conflicts;
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].row.id, 1_870_000_000_000);
    assert!(conflicts[0].since_ms >= 1_860_000_000_000);
}

const AFTER_MS: i64 = 1_900_000_000_000;

/// The review deck with Anki rows added for the learned card after a handover made at about 1.8e12: a graded review, a reset and a rescheduling; and a graded row for the Default deck's card, which is not handed over.
fn fixture_conflicting() -> AnkiFixture {
    let mut fixture = AnkiFixture::review_deck();
    fixture.revlog.extend([
        revlog_kind(AFTER_MS, REVIEW_CARD_LEARNED, 2, 1),
        AnkiRevlog {
            factor: 0,
            ..revlog_kind(AFTER_MS + 1, REVIEW_CARD_LEARNED, 0, 4)
        },
        revlog_kind(AFTER_MS + 2, REVIEW_CARD_LEARNED, 0, 5),
        AnkiRevlog {
            factor: 0,
            ..revlog_kind(AFTER_MS + 4, REVIEW_CARD_LEARNED, 3, 3)
        },
        revlog_kind(AFTER_MS + 3, 1_710_000_000_002, 3, 1),
    ]);
    fixture
}

fn learned_inputs(session: &mut Session) -> CardInputs {
    collection_inputs(session.store())
        .unwrap()
        .inputs
        .cards
        .remove(&REVIEW_CARD_LEARNED)
        .unwrap()
}

fn times(inputs: &CardInputs) -> Vec<Vec<i64>> {
    inputs
        .history(REVIEW_CARD_LEARNED)
        .unwrap()
        .instances()
        .iter()
        .map(|instance| {
            instance
                .reviews()
                .iter()
                .map(|review| review.time_ms)
                .collect()
        })
        .collect()
}

#[test]
fn conflicts_after_the_handover_keep_graded_rows_and_drop_anki_scheduling() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let handover_ms = session.store().ledger().unwrap().handovers[&FIXTURE_DECK_TURKISH][0].time_ms;
    assert!(handover_ms < AFTER_MS);
    fixture_conflicting().write(&scene.scene.collection);
    let imported = session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(imported.summary.conflicts_kept, Some(1));
    // The reset, the rescheduling, and the cram review, which the history rule leaves out anyway.
    assert_eq!(imported.summary.conflicts_dropped, Some(3));
    let status = session.status().unwrap();
    let listed: Vec<(i64, ConflictKind)> = status
        .conflicts
        .iter()
        .map(|conflict| (conflict.row.id, conflict.kind))
        .collect();
    assert_eq!(
        listed,
        vec![
            (AFTER_MS, ConflictKind::Kept),
            (AFTER_MS + 1, ConflictKind::Dropped),
            (AFTER_MS + 2, ConflictKind::Dropped),
            (AFTER_MS + 4, ConflictKind::Dropped),
        ]
    );
    assert!(status.conflicts.iter().all(
        |conflict| conflict.since_ms == handover_ms && conflict.deck_id == FIXTURE_DECK_TURKISH
    ));
    // The reset is not in the history, so the learning run goes on through the kept review.
    assert_eq!(
        times(&learned_inputs(&mut session)),
        vec![vec![
            REVIEW_LEARNED_FIRST_MS,
            REVIEW_LEARNED_SECOND_MS,
            AFTER_MS
        ]]
    );
}

#[test]
fn rows_before_the_handover_are_no_conflicts() {
    let scene = SessionScene::with_fixture(&fixture_conflicting());
    let mut session = scene.session_bare();
    // Imported and handed over at about 1.8e12, but with the clock past every row.
    scene.clock.set(AFTER_MS + 10);
    let imported = session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(
        (
            imported.summary.conflicts_kept,
            imported.summary.conflicts_dropped
        ),
        (Some(0), Some(0))
    );
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    assert!(session.status().unwrap().conflicts.is_empty());
    // Without a handover to protect it, Anki's reset ends the run.
    let inputs = learned_inputs(&mut session);
    assert!(
        inputs
            .history(REVIEW_CARD_LEARNED)
            .unwrap()
            .current()
            .is_none()
    );
}

#[test]
fn vanished_rows_are_left_out_of_the_history() {
    let scene = SessionScene::new();
    let mut session = imported(&scene);
    let mut fixture = AnkiFixture::review_deck();
    fixture
        .revlog
        .retain(|row| row.id != REVIEW_LEARNED_SECOND_MS);
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(
        times(&learned_inputs(&mut session)),
        vec![vec![REVIEW_LEARNED_FIRST_MS]]
    );
}

#[test]
fn merged_anki_and_shuhari_histories_match_the_rule_applied_by_hand() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut answered = Vec::new();
    for button in [EventRevealButton::Show, EventRevealButton::Stuck] {
        // Long enough each time for the learned card to fall below the threshold.
        scene.clock.advance(3 * 365 * support::DAY_MS);
        let card = match session.review_next().unwrap() {
            shuhari_core::session::SessionNext::Presented(card) => card,
            other => panic!("{other:?}"),
        };
        assert_eq!(card.card_id, card_id_anki(REVIEW_CARD_LEARNED));
        session.review_shown(1).unwrap();
        let reveal_received_ms = scene.clock.peek();
        let stuck = button == EventRevealButton::Stuck;
        session.review_reveal(button, 2, vec![]).unwrap();
        let written = if stuck {
            // A stuck review is timed by the press, though written when the user moves on.
            let event = session.review_continue(3, 4, vec![]).unwrap().event;
            answered.push((
                event.event_id.clone(),
                event.seq,
                reveal_received_ms,
                HistoryResponse::Stuck,
            ));
            event
        } else {
            let received_ms = scene.clock.peek();
            let event = session
                .review_grade(Grade::Hard, false, 3, 4, vec![])
                .unwrap()
                .event;
            answered.push((
                event.event_id.clone(),
                event.seq,
                received_ms,
                HistoryResponse::Graded(Grade::Hard),
            ));
            event
        };
        assert!(written.time_ms > reveal_received_ms);
    }
    let correction = session
        .review_correct(&answered[0].0, Some(Grade::Easy), None)
        .unwrap()
        .event;
    // As the fixture's rows have them (`support::revlog_row`): a three-day interval, so the Learning row graduates the card.
    let anki = [
        HistoryAnkiRow {
            time_ms: REVIEW_LEARNED_FIRST_MS,
            kind: 0,
            ease: 3,
            factor: 2500,
            ivl: 3,
            taken_ms: 4_321,
        },
        HistoryAnkiRow {
            time_ms: REVIEW_LEARNED_SECOND_MS,
            kind: 1,
            ease: 3,
            factor: 2500,
            ivl: 3,
            taken_ms: 4_321,
        },
    ];
    let shuhari: Vec<HistoryShuhariReview> = answered
        .iter()
        // A store's own log with no clock stepping back folds in `seq` order: each event's place is its `seq` less one.
        .map(|(review_id, seq, time_ms, response)| HistoryShuhariReview {
            review_id: review_id.clone(),
            place: *seq - 1,
            time_ms: *time_ms,
            response: *response,
            guessed: false,
        })
        .collect();
    let corrections = [HistoryCorrection {
        review_id: answered[0].0.clone(),
        place: correction.seq - 1,
        grade: Some(Grade::Easy),
        guessed: None,
    }];
    let by_hand = HistoryCard::from_reviews(&anki, &shuhari, &corrections).unwrap();
    let inputs = learned_inputs(&mut session);
    assert_eq!(inputs.history(REVIEW_CARD_LEARNED).unwrap(), by_hand);
    assert_eq!(by_hand.instances().len(), 1);
    assert_eq!(
        by_hand.instances()[0]
            .reviews()
            .iter()
            .map(|review| review.grade)
            .collect::<Vec<_>>(),
        vec![Grade::Good, Grade::Good, Grade::Easy, Grade::Again]
    );
}

#[test]
fn fit_instances_are_ordered_by_numeric_card_id_then_time() {
    // As text "anki:10" sorts before "anki:9"; the fit must see 9 first.
    let learn = |id: i64, cid: i64| revlog_kind(id, cid, 3, 0);
    let review = |id: i64, cid: i64| revlog_kind(id, cid, 3, 1);
    let revlog = vec![
        learn(1_000, 10),
        review(2_000, 10),
        learn(1_500, 9),
        review(2_500, 9),
        learn(3_000, 9),
        learn(500, 100),
    ];
    let mut sorted = revlog.clone();
    sorted.sort_by_key(|row| row.id);
    let inputs = cards_inputs(&sorted, &[], &Default::default()).cards;
    let (instances, excluded) = fit_instances(&inputs);
    assert!(excluded.is_empty());
    let order: Vec<(i64, Vec<i64>)> = instances
        .into_iter()
        .map(|(card, instance)| {
            (
                card,
                instance
                    .reviews()
                    .iter()
                    .map(|review| review.time_ms)
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        order,
        vec![
            (9, vec![1_500, 2_500]),
            (9, vec![3_000]),
            (10, vec![1_000, 2_000]),
            (100, vec![500]),
        ]
    );
}
