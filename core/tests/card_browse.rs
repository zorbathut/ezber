//! Browsing the cards of the import in force (`card_browse`, `Session::browse_search`, `Session::browse_card`): the listing's contents and order, each search rule, every card's state, the text index kept until another import comes into force, a card's detail, and that nothing is written.

mod support;

use shuhari_core::ErrorUser;
use shuhari_core::anki_read::{AnkiField, AnkiNotetype, AnkiNotetypeKind, AnkiTemplate};
use shuhari_core::card_browse::{
    CARD_BROWSE_TEXT_CHARS, CardBrowseIndex, CardBrowseRow, CardBrowseSource, CardBrowseState,
    browse_fold,
};
use shuhari_core::event::{EventRevealButton, card_id_anki_parse};
use shuhari_core::history::{Grade, HistoryRowRole};
use shuhari_core::session::{Session, SessionBrowseJob, SessionNext};
use shuhari_core::store::AnkiImportReplace;
use support::{
    AnkiFixture, DAY_MS, FIXTURE_CARD_FILTERED, FIXTURE_DECK_TURKISH, FIXTURE_NOTETYPE_BASIC,
    MEDIA_HOUSE, REVIEW_CARD_LEARNED, REVIEW_CARD_NEW_EARLY, REVIEW_CARD_NEW_LATE,
    REVIEW_CARD_SUSPENDED, REVIEW_LEARNED_FIRST_MS, REVIEW_LEARNED_SECOND_MS, SESSION_MEDIA_BASE,
    SessionScene, card_turkish, error_user, note_basic, sha256_hex, tree_state,
};

/// The Default deck's card, not handed over: "ev", with a picture on its back.
const CARD_DEFAULT: i64 = 1_710_000_000_002;
const NOTETYPE_BACK_ONLY: i64 = 1_600_000_000_010;
const NOTETYPE_FRONT_LAST: i64 = 1_600_000_000_011;
const CARD_BACK_ONLY: i64 = 1_710_000_000_020;
const CARD_FRONT_LAST: i64 = 1_710_000_000_021;
const CARD_ISTANBUL: i64 = 1_710_000_000_022;
const NOTETYPE_GLUED: i64 = 1_600_000_000_012;
const NOTETYPE_INDENTED: i64 = 1_600_000_000_013;
const CARD_GLUED: i64 = 1_710_000_000_023;
const CARD_INDENTED: i64 = 1_710_000_000_024;

fn notetype_with_answer(id: i64, name: &str, a_format: &str) -> AnkiNotetype {
    AnkiNotetype {
        id,
        name: name.to_string(),
        mtime_secs: 1_600_000_300,
        usn: -1,
        kind: AnkiNotetypeKind::Normal,
        css: String::new(),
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
            a_format: a_format.to_string(),
        }],
    }
}

/// The review deck with a Basic field shown on neither side, "Hint", set on the learned card's note; and, new in its Turkish deck, a card whose answer template does not show the question ("a" / "apple"), one whose answer shows it last ("el" / "elma"), one whose answer puts the back straight after it with nothing between ("ev" / "ler"), one whose answer template shows it first after blank lines ("göz" / "eye"), and one whose question starts with a dotted capital İ.
fn browse_fixture() -> AnkiFixture {
    let mut fixture = AnkiFixture::review_deck();
    let basic = fixture
        .notetypes
        .iter_mut()
        .find(|notetype| notetype.id == FIXTURE_NOTETYPE_BASIC)
        .unwrap();
    basic.fields.push(AnkiField {
        ord: 2,
        name: "Hint".to_string(),
    });
    for note in &mut fixture.notes {
        if note.mid == FIXTURE_NOTETYPE_BASIC {
            note.fields.push(String::new());
        }
    }
    fixture.notes[0].fields[2] = "<b>mnemonic</b><div>kit</div>".to_string();
    fixture.notetypes.extend([
        notetype_with_answer(NOTETYPE_BACK_ONLY, "Back only", "{{Back}}"),
        notetype_with_answer(
            NOTETYPE_FRONT_LAST,
            "Front last",
            "{{Back}}<hr id=answer>{{FrontSide}}",
        ),
        notetype_with_answer(NOTETYPE_GLUED, "Glued", "{{FrontSide}}{{Back}}"),
        notetype_with_answer(
            NOTETYPE_INDENTED,
            "Indented",
            "\n  {{FrontSide}}\n\n<hr id=answer>\n\n{{Back}}",
        ),
    ]);
    let mut back_only = note_basic(1_705_000_000_020, "a", "apple");
    back_only.mid = NOTETYPE_BACK_ONLY;
    let mut front_last = note_basic(1_705_000_000_021, "el", "elma");
    front_last.mid = NOTETYPE_FRONT_LAST;
    let mut istanbul = note_basic(1_705_000_000_022, "İstanbul", "city");
    istanbul.fields.push(String::new());
    let mut glued = note_basic(1_705_000_000_023, "ev", "ler");
    glued.mid = NOTETYPE_GLUED;
    let mut indented = note_basic(1_705_000_000_024, "göz", "eye");
    indented.mid = NOTETYPE_INDENTED;
    fixture
        .notes
        .extend([back_only, front_last, istanbul, glued, indented]);
    fixture.cards.extend([
        card_turkish(CARD_BACK_ONLY, 1_705_000_000_020, Some(20)),
        card_turkish(CARD_FRONT_LAST, 1_705_000_000_021, Some(21)),
        card_turkish(CARD_ISTANBUL, 1_705_000_000_022, Some(22)),
        card_turkish(CARD_GLUED, 1_705_000_000_023, Some(23)),
        card_turkish(CARD_INDENTED, 1_705_000_000_024, Some(24)),
    ]);
    fixture
}

fn ids(rows: &[CardBrowseRow]) -> Vec<i64> {
    rows.iter().map(|row| row.card_id).collect()
}

fn found(session: &mut Session, query: &str) -> Vec<i64> {
    ids(&session.browse_search(query, 1_000).unwrap().rows)
}

fn row(session: &mut Session, card_id: i64) -> CardBrowseRow {
    session
        .browse_search("", 1_000)
        .unwrap()
        .rows
        .into_iter()
        .find(|row| row.card_id == card_id)
        .unwrap()
}

/// Puts up the scheduler's pick and grades it; its card id and review event id.
fn review(session: &mut Session, grade: Grade) -> (i64, String) {
    let SessionNext::Presented(presented) = session.review_next().unwrap() else {
        panic!("a card is up")
    };
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session.review_grade(grade, false, 3, 4, vec![]).unwrap();
    let event_id = session.review_last().unwrap().to_string();
    (card_id_anki_parse(&presented.card_id).unwrap(), event_id)
}

#[test]
fn every_card_is_listed_by_deck_then_question_with_its_text() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let listed = session.browse_search("", 1_000).unwrap();
    assert_eq!(listed.total, 6);
    let rows: Vec<(i64, &str, &str, &str)> = listed
        .rows
        .iter()
        .map(|row| {
            (
                row.card_id,
                row.deck.as_str(),
                row.question.as_str(),
                row.answer.as_str(),
            )
        })
        .collect();
    // Folded, "a languages::türkçe" sorts before "default". The cloze card cannot be rendered: it is listed by its first field, whose `{` sorts after letters, with no answer. A picture-only back leaves nothing after the question, so the answer is all of the answer's text.
    assert_eq!(
        rows,
        vec![
            (
                REVIEW_CARD_NEW_EARLY,
                "a languages::Türkçe",
                "ekmek",
                "bread"
            ),
            (
                REVIEW_CARD_SUSPENDED,
                "a languages::Türkçe",
                "elma",
                "apple"
            ),
            (REVIEW_CARD_LEARNED, "a languages::Türkçe", "kitap", "book"),
            (REVIEW_CARD_NEW_LATE, "a languages::Türkçe", "su", "water"),
            (
                FIXTURE_CARD_FILTERED,
                "a languages::Türkçe",
                "{{c1::Ankara}} is the capital",
                ""
            ),
            (CARD_DEFAULT, "Default", "ev", "ev"),
        ]
    );
}

#[test]
fn every_card_is_listed_with_its_state_and_reviews() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let states: Vec<(i64, CardBrowseState, u64)> = session
        .browse_search("", 1_000)
        .unwrap()
        .rows
        .iter()
        .map(|row| (row.card_id, row.status.state, row.status.reviews))
        .collect();
    let learned = states
        .iter()
        .find(|(card_id, _, _)| *card_id == REVIEW_CARD_LEARNED)
        .unwrap();
    let CardBrowseState::Scheduled {
        due_at_ms: Some(due_at_ms),
    } = learned.1
    else {
        panic!("the learned card is scheduled: {learned:?}")
    };
    // Learned three days apart two years before the session starts: long due.
    assert!(due_at_ms > REVIEW_LEARNED_SECOND_MS && due_at_ms < support::SESSION_START_MS);
    assert_eq!(
        states,
        vec![
            (REVIEW_CARD_NEW_EARLY, CardBrowseState::New, 0),
            (REVIEW_CARD_SUSPENDED, CardBrowseState::Suspended, 1),
            (REVIEW_CARD_LEARNED, learned.1, 2),
            (REVIEW_CARD_NEW_LATE, CardBrowseState::New, 0),
            (FIXTURE_CARD_FILTERED, CardBrowseState::Unsupported, 2),
            (CARD_DEFAULT, CardBrowseState::Anki, 2),
        ]
    );
}

/// A card Anki reset ("Forget") after reviews has no open learning run, as a new card has, but it has been reviewed: it is not called new.
#[test]
fn a_card_reset_in_anki_after_reviews_is_reset_not_new() {
    let mut fixture = AnkiFixture::review_deck();
    let mut reset =
        support::revlog_kind(REVIEW_LEARNED_SECOND_MS + DAY_MS, REVIEW_CARD_LEARNED, 0, 4);
    reset.factor = 0;
    fixture.revlog.push(reset);
    fixture.revlog.sort_by_key(|row| row.id);
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    let status = row(&mut session, REVIEW_CARD_LEARNED).status;
    assert_eq!(status.state, CardBrowseState::Reset);
    assert_eq!(status.reviews, 2);
    assert_eq!(
        row(&mut session, REVIEW_CARD_NEW_LATE).status.state,
        CardBrowseState::New
    );
}

#[test]
fn a_card_reviewed_with_no_model_is_unscheduled_and_one_never_reviewed_new() {
    let scene = SessionScene::new();
    let mut session = scene.session_bare();
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    assert_eq!(
        row(&mut session, REVIEW_CARD_LEARNED).status.state,
        CardBrowseState::Unscheduled
    );
    assert_eq!(
        row(&mut session, REVIEW_CARD_NEW_LATE).status.state,
        CardBrowseState::New
    );
}

#[test]
fn a_card_in_a_deck_not_handed_over_suspended_in_anki_is_suspended() {
    let mut fixture = AnkiFixture::review_deck();
    fixture
        .cards
        .iter_mut()
        .find(|card| card.id == CARD_DEFAULT)
        .unwrap()
        .queue = -1;
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    assert_eq!(
        row(&mut session, CARD_DEFAULT).status.state,
        CardBrowseState::Suspended
    );
}

#[test]
fn a_card_failed_on_its_first_day_is_learning() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let SessionNext::Presented(_) = session.review_new().unwrap() else {
        panic!("a new card is up")
    };
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Again, false, 3, 4, vec![])
        .unwrap();
    let status = row(&mut session, REVIEW_CARD_NEW_EARLY).status;
    assert_eq!(status.state, CardBrowseState::Learning);
    assert_eq!(status.reviews, 1);
}

#[test]
fn a_learned_card_failed_is_relearning() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let (card_id, _) = review(&mut session, Grade::Again);
    assert_eq!(card_id, REVIEW_CARD_LEARNED);
    let status = row(&mut session, REVIEW_CARD_LEARNED).status;
    assert_eq!(status.state, CardBrowseState::Relearning);
    assert_eq!(status.reviews, 3);
}

#[test]
fn a_search_is_case_insensitive_and_needs_every_word() {
    let scene = SessionScene::with_fixture(&browse_fixture());
    let mut session = scene.session();
    assert_eq!(found(&mut session, "KİTAP"), vec![REVIEW_CARD_LEARNED]);
    assert_eq!(found(&mut session, "Kitap"), vec![REVIEW_CARD_LEARNED]);
    assert_eq!(
        found(&mut session, "  kitap   BOOK "),
        vec![REVIEW_CARD_LEARNED]
    );
    assert_eq!(found(&mut session, "kitap water"), Vec::<i64>::new());
    // A dotted capital İ lowercases to an i with a combining dot, which the search drops.
    assert_eq!(found(&mut session, "istanbul"), vec![CARD_ISTANBUL]);
    assert_eq!(found(&mut session, "İSTANBUL"), vec![CARD_ISTANBUL]);
    // Not accent-insensitive: ç is not c.
    assert_eq!(found(&mut session, "turkce"), Vec::<i64>::new());
}

#[test]
fn a_search_reads_the_question_answer_fields_tags_and_deck() {
    let scene = SessionScene::with_fixture(&browse_fixture());
    let mut session = scene.session();
    assert_eq!(found(&mut session, "kita"), vec![REVIEW_CARD_LEARNED]);
    assert_eq!(found(&mut session, "ook"), vec![REVIEW_CARD_LEARNED]);
    // The Hint field is on neither side; its block tag reads as a space.
    assert_eq!(
        found(&mut session, "mnemonic kit"),
        vec![REVIEW_CARD_LEARNED]
    );
    assert_eq!(found(&mut session, "mnemonickit"), Vec::<i64>::new());
    assert_eq!(found(&mut session, "vocab"), vec![REVIEW_CARD_LEARNED]);
    // The deck's name, which every card of the Turkish deck has, the unsupported cloze card among them.
    let turkish = found(&mut session, "türkçe");
    assert_eq!(turkish.len(), 10);
    assert!(turkish.contains(&FIXTURE_CARD_FILTERED));
    assert_eq!(found(&mut session, "default"), vec![CARD_DEFAULT]);
    // A word never matches across two parts: the question "kitap" and the answer "book" are not "kitapbook".
    assert_eq!(found(&mut session, "apbo"), Vec::<i64>::new());
    assert_eq!(found(&mut session, "zzz"), Vec::<i64>::new());
}

#[test]
fn an_empty_query_lists_every_card_and_the_limit_caps_the_rows_not_the_total() {
    let scene = SessionScene::with_fixture(&browse_fixture());
    let mut session = scene.session();
    let all = session.browse_search("", 1_000).unwrap();
    assert_eq!(all.total, 11);
    assert_eq!(all.rows.len(), 11);
    assert_eq!(session.browse_search("   ", 1_000).unwrap(), all);
    let capped = session.browse_search("", 2).unwrap();
    assert_eq!(capped.total, 11);
    assert_eq!(ids(&capped.rows), ids(&all.rows[..2]));
    let turkish = session.browse_search("türkçe", 3).unwrap();
    assert_eq!(turkish.total, 10);
    assert_eq!(turkish.rows.len(), 3);
}

#[test]
fn the_question_is_taken_off_the_answer_only_where_the_answer_template_shows_it_first() {
    let scene = SessionScene::with_fixture(&browse_fixture());
    let mut session = scene.session();
    // `{{FrontSide}}` first: what follows it.
    assert_eq!(row(&mut session, REVIEW_CARD_LEARNED).answer, "book");
    // No `{{FrontSide}}`: the answer as it is, though it starts with the question's letters.
    assert_eq!(row(&mut session, CARD_BACK_ONLY).answer, "apple");
    // `{{FrontSide}}` last: the whole answer, though it starts with the question's letters.
    assert_eq!(row(&mut session, CARD_FRONT_LAST).answer, "elma el");
    // `{{FrontSide}}` first but the back straight after it: no word boundary to cut at, so the whole answer.
    assert_eq!(row(&mut session, CARD_GLUED).answer, "evler");
    // `{{FrontSide}}` first after blank lines: what follows it.
    assert_eq!(row(&mut session, CARD_INDENTED).answer, "eye");
}

#[test]
fn a_long_question_is_cut_in_the_row() {
    let mut fixture = AnkiFixture::review_deck();
    let long = "ğ".repeat(CARD_BROWSE_TEXT_CHARS + 5);
    fixture.notes[0].fields[0] = long.clone();
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    let question = row(&mut session, REVIEW_CARD_LEARNED).question;
    assert_eq!(question, format!("{}…", "ğ".repeat(CARD_BROWSE_TEXT_CHARS)));
    // The search reads the whole question.
    assert_eq!(found(&mut session, &long), vec![REVIEW_CARD_LEARNED]);
}

#[test]
fn the_text_index_is_built_once_per_import_and_the_states_follow_the_log() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    assert_eq!(session.browse_index_builds(), 0);
    let before = row(&mut session, REVIEW_CARD_LEARNED);
    found(&mut session, "kitap");
    found(&mut session, "su");
    assert_eq!(session.browse_index_builds(), 1);
    // A review changes the card's state, not the text index.
    review(&mut session, Grade::Good);
    let after = row(&mut session, REVIEW_CARD_LEARNED);
    assert_eq!(after.status.reviews, before.status.reviews + 1);
    assert_ne!(after.status.state, before.status.state);
    assert_eq!(session.browse_index_builds(), 1);
    // Another import comes into force: built again, with the new text.
    let mut fixture = AnkiFixture::review_deck();
    fixture.notes[0].fields[1] = "volume".to_string();
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert_eq!(found(&mut session, "volume"), vec![REVIEW_CARD_LEARNED]);
    assert_eq!(found(&mut session, "book"), Vec::<i64>::new());
    assert_eq!(session.browse_index_builds(), 2);
}

#[test]
fn with_no_import_nothing_is_listed_and_no_card_is_known() {
    let scene = SessionScene::new();
    let mut session = scene.session_bare();
    let listed = session.browse_search("", 10).unwrap();
    assert_eq!(listed.total, 0);
    assert!(listed.rows.is_empty());
    assert!(matches!(
        error_user(session.browse_card(REVIEW_CARD_LEARNED)),
        ErrorUser::CardUnknown { .. }
    ));
}

#[test]
fn a_card_not_in_the_import_in_force_is_unknown() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    assert!(matches!(
        error_user(session.browse_card(1_710_000_000_999)),
        ErrorUser::CardUnknown { .. }
    ));
}

#[test]
fn a_cards_detail_has_its_sides_note_history_and_prediction() {
    let scene = SessionScene::new();
    scene.scene.media_put("house.jpg", MEDIA_HOUSE);
    let mut session = scene.session();
    let (card_id, review_id) = review(&mut session, Grade::Good);
    assert_eq!(card_id, REVIEW_CARD_LEARNED);
    session
        .review_correct(&review_id, None, Some(true))
        .unwrap();
    let detail = session.browse_card(REVIEW_CARD_LEARNED).unwrap();
    assert_eq!(detail.deck, "a languages::Türkçe");
    assert_eq!(detail.notetype.as_deref(), Some("Basic"));
    assert_eq!(detail.tags, vec!["turkish", "vocab"]);
    let fields: Vec<(Option<&str>, &str)> = detail
        .fields
        .iter()
        .map(|field| (field.name.as_deref(), field.text.as_str()))
        .collect();
    assert_eq!(
        fields,
        vec![(Some("Front"), "kitap"), (Some("Back"), "book")]
    );
    let rendered = detail.rendered.as_ref().unwrap();
    assert!(rendered.question_document.contains("kitap"));
    assert!(rendered.answer_document.contains("book"));
    assert_eq!(detail.status.reviews, 3);
    assert_eq!(detail.anki_rows_dropped, 0);
    assert_eq!(detail.problem, None);
    let history: Vec<(Option<Grade>, CardBrowseSource)> = detail
        .history
        .iter()
        .map(|review| (review.grade, review.source))
        .collect();
    assert_eq!(
        history,
        vec![
            (
                Some(Grade::Good),
                CardBrowseSource::Anki {
                    kind: 0,
                    role: HistoryRowRole::Review
                }
            ),
            (
                Some(Grade::Good),
                CardBrowseSource::Anki {
                    kind: 1,
                    role: HistoryRowRole::Review
                }
            ),
            (
                Some(Grade::Good),
                CardBrowseSource::Shuhari {
                    stuck: false,
                    guessed: true,
                    corrected: true
                }
            ),
        ]
    );
    assert_eq!(detail.history[0].time_ms, REVIEW_LEARNED_FIRST_MS);
    assert_eq!(detail.history[1].time_ms, REVIEW_LEARNED_SECOND_MS);
    let prediction = detail.prediction.unwrap();
    assert!(prediction.recall_now > 0.0 && prediction.recall_now <= 1.0);
    // Its state is the row's.
    assert_eq!(row(&mut session, REVIEW_CARD_LEARNED).status, detail.status);
}

#[test]
fn a_cards_detail_shows_its_pictures_under_the_media_base() {
    let scene = SessionScene::new();
    scene.scene.media_put("house.jpg", MEDIA_HOUSE);
    let mut session = scene.session();
    let detail = session.browse_card(CARD_DEFAULT).unwrap();
    let answer = &detail.rendered.as_ref().unwrap().answer_document;
    let url = format!("{SESSION_MEDIA_BASE}{}/house.jpg", sha256_hex(MEDIA_HOUSE));
    assert!(answer.contains(&url), "{answer}");
    // Not handed over: no prediction, though it has Anki history.
    assert_eq!(detail.status.state, CardBrowseState::Anki);
    assert_eq!(detail.history.len(), 2);
    assert_eq!(detail.prediction, None);
}

#[test]
fn an_unsupported_cards_detail_says_why_and_still_has_its_note() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let detail = session.browse_card(FIXTURE_CARD_FILTERED).unwrap();
    assert!(!detail.rendered.unwrap_err().is_empty());
    assert_eq!(detail.status.state, CardBrowseState::Unsupported);
    assert_eq!(detail.fields[0].text, "{{c1::Ankara}} is the capital");
}

/// From a session opened afresh on the store (nothing built in memory: the first search builds the text index, the states and the live state), browsing changes no file of the store, the index's included.
#[test]
fn browsing_writes_nothing() {
    let scene = SessionScene::new();
    scene.scene.media_put("house.jpg", MEDIA_HOUSE);
    {
        let mut session = scene.session();
        review(&mut session, Grade::Good);
    }
    let mut session = scene.session_bare();
    let events = session.store().events().unwrap().len();
    let before = tree_state(&scene.scene.data);
    assert!(
        before.iter().any(|(path, _)| path == "index.db"),
        "{before:?}"
    );
    for query in ["", "kitap", "türkçe su"] {
        session.browse_search(query, 3).unwrap();
    }
    for card_id in [REVIEW_CARD_LEARNED, CARD_DEFAULT, FIXTURE_CARD_FILTERED] {
        session.browse_card(card_id).unwrap();
    }
    assert_eq!(session.browse_index_builds(), 1);
    assert_eq!(session.store().events().unwrap().len(), events);
    assert_eq!(tree_state(&scene.scene.data), before);
}

#[test]
fn folding_lowercases_drops_the_dot_of_a_dotted_i_and_keeps_accents() {
    assert_eq!(browse_fold("İstanbul ŞEKER"), "istanbul şeker");
    // NFD input comes out composed.
    assert_eq!(browse_fold("S\u{327}"), "ş");
    assert_eq!(browse_fold("I"), "i");
    // Folded as a whole string: a capital sigma at the end of a word is a final sigma.
    assert_eq!(browse_fold("ΟΔΟΣ ΟΔΟΣ"), "οδος οδος");
    assert_eq!(browse_fold("İSTANBUL'DA İ"), "istanbul'da i");
}

#[test]
fn a_text_index_built_on_another_thread_is_kept_only_for_the_import_in_force() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let SessionBrowseJob::Build(job) = session.browse_job().unwrap() else {
        panic!("nothing built yet")
    };
    let built = std::thread::spawn(move || job.run().unwrap())
        .join()
        .unwrap();
    assert!(session.browse_store(built).unwrap());
    assert_eq!(session.browse_index_builds(), 1);
    // Built already: nothing to do, and a search does not build it again.
    assert_eq!(session.browse_job().unwrap(), SessionBrowseJob::Ready);
    assert_eq!(found(&mut session, "kitap"), vec![REVIEW_CARD_LEARNED]);
    assert_eq!(session.browse_index_builds(), 1);
    // An index built for an import no longer in force is refused, and the next search builds the one for the import in force.
    let mut fixture = AnkiFixture::review_deck();
    fixture.notes[0].fields[1] = "volume".to_string();
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    let SessionBrowseJob::Build(job) = session.browse_job().unwrap() else {
        panic!("another import is in force")
    };
    let built = job.run().unwrap();
    fixture.notes[0].fields[1] = "tome".to_string();
    fixture.write(&scene.scene.collection);
    session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    assert!(!session.browse_store(built).unwrap());
    assert_eq!(found(&mut session, "tome"), vec![REVIEW_CARD_LEARNED]);
    assert_eq!(found(&mut session, "volume"), Vec::<i64>::new());
}

#[test]
fn one_text_index_build_at_a_time_per_import_and_a_stored_one_is_never_replaced() {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let SessionBrowseJob::Build(job) = session.browse_job().unwrap() else {
        panic!("nothing built yet")
    };
    // Claimed: another caller waits for this build rather than starting one of its own.
    assert_eq!(session.browse_job().unwrap(), SessionBrowseJob::Claimed);
    let import_event_id = job.import_event_id.clone();
    // A build that fails gives its claim back, and the next caller builds.
    session.browse_job_release(&import_event_id);
    let SessionBrowseJob::Build(job) = session.browse_job().unwrap() else {
        panic!("the claim was given back")
    };
    assert!(session.browse_store(job.run().unwrap()).unwrap());
    assert_eq!(session.browse_job().unwrap(), SessionBrowseJob::Ready);
    // An index built for the same import is not kept over the one stored.
    let again = CardBrowseIndex::build(session.store().index().unwrap(), import_event_id).unwrap();
    assert!(!session.browse_store(again).unwrap());
    assert_eq!(session.browse_index_builds(), 1);
    // Searching with a claim taken builds in place (the command-line tool and the tests do not wait).
    let scene = SessionScene::new();
    let mut session = scene.session();
    let SessionBrowseJob::Build(_) = session.browse_job().unwrap() else {
        panic!("nothing built yet")
    };
    assert_eq!(found(&mut session, "kitap"), vec![REVIEW_CARD_LEARNED]);
    assert_eq!(session.browse_job().unwrap(), SessionBrowseJob::Ready);
}

/// A card whose home deck the collection lacks is listed as one Shuhari cannot show, with why, and the rest of the listing stands.
#[test]
fn a_card_whose_deck_is_missing_cannot_be_shown_and_the_rest_are_listed() {
    const CARD_ORPHAN: i64 = 1_710_000_000_030;
    let mut fixture = AnkiFixture::review_deck();
    fixture
        .notes
        .push(note_basic(1_705_000_000_030, "yetim", "orphan"));
    let mut orphan = card_turkish(CARD_ORPHAN, 1_705_000_000_030, Some(30));
    orphan.did = 1_700_000_000_999;
    fixture.cards.push(orphan);
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    let listed = session.browse_search("", 1_000).unwrap();
    assert_eq!(listed.total, 7);
    let orphan = row(&mut session, CARD_ORPHAN);
    assert_eq!(orphan.status.state, CardBrowseState::Unsupported);
    assert_eq!(orphan.deck, "");
    assert_eq!(found(&mut session, "yetim"), vec![CARD_ORPHAN]);
    let detail = session.browse_card(CARD_ORPHAN).unwrap();
    let reason = detail.rendered.unwrap_err();
    assert!(reason.contains("1700000000999"), "{reason}");
    assert_eq!(row(&mut session, REVIEW_CARD_LEARNED).status.reviews, 2);
}
