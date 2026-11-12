//! The session's live state is a cache of what the log says: after any sequence of steps (grades marked as guesses or not, stuck presses, abandonments at every phase, corrections of the grade, the mark or both, lapses and their returns, working ahead, clock jumps forward and back by days or minutes, imports, settings and handover refreshes), it equals the state a fresh session builds from the log, and a fresh session can always schedule.

mod support;

use ezber_core::event::{EventBody, EventFocusLapse, EventRevealButton, EventSchedulerReason};
use ezber_core::history::Grade;
use ezber_core::scheduler::SchedulerAsk;
use ezber_core::session::{Session, SessionNext};
use ezber_core::{Error, ErrorUser};
use support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, REVIEW_CARD_LEARNED, REVIEW_CARD_SUSPENDED,
    SESSION_MEDIA_BASE, SessionScene,
};

/// xorshift64*: deterministic, so a failing seed can be replayed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn grade(rng: &mut Rng) -> Grade {
    [Grade::Again, Grade::Hard, Grade::Good, Grade::Easy][rng.below(4) as usize]
}

fn lapses(rng: &mut Rng) -> Vec<EventFocusLapse> {
    (0..rng.below(2))
        .map(|index| EventFocusLapse {
            lost_ms: index as i64,
            regained_ms: (rng.below(2) == 0).then_some(index as i64 + 1),
            extra: Default::default(),
        })
        .collect()
}

/// Whether a step's outcome is one a well-behaved caller may see: success, or a step refused as out of order.
fn acceptable<T>(result: Result<T, Error>, step: &str) {
    match result {
        Ok(_) | Err(Error::SessionTransition { .. }) => {}
        Err(other) => panic!("{step}: {other:?}"),
    }
}

/// What a run did, to show the steps reached what the test is about.
#[derive(Default)]
struct Reached {
    /// Reviews the log ended with marked as guesses.
    reviews_guessed: u64,
    /// Reviews of cards picked as lapse returns, and ahead of time.
    lapse_returns: u64,
    ahead: u64,
    /// Corrections that started or ended a pending lapse return.
    corrections_lapse: u64,
}

fn lapse_returns_pending(session: &mut Session) -> usize {
    session
        .peek(SchedulerAsk::Next)
        .unwrap()
        .decision
        .survey
        .lapse_returns()
        .pending
}

fn run(seed: u64, steps: usize) -> Reached {
    let scene = SessionScene::new();
    let mut session = scene.session();
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut fixture = AnkiFixture::review_deck();
    let mut reached = Reached::default();
    for step in 0..steps {
        let action = rng.below(22);
        let label = format!("seed {seed} step {step} action {action}");
        match action {
            0 | 1 => acceptable(session.review_next(), &label),
            2 => acceptable(session.review_new(), &label),
            3 => acceptable(session.review_shown(rng.below(1_000) as i64), &label),
            4 => acceptable(
                session.review_reveal(EventRevealButton::Show, 5, lapses(&mut rng)),
                &label,
            ),
            5 => acceptable(
                session.review_reveal(EventRevealButton::Stuck, 5, lapses(&mut rng)),
                &label,
            ),
            6 => acceptable(
                session.review_grade(grade(&mut rng), rng.below(2) == 0, 6, 7, lapses(&mut rng)),
                &label,
            ),
            7 => acceptable(session.review_continue(6, 7, lapses(&mut rng)), &label),
            8 => {
                let answer_shown = (rng.below(2) == 0).then_some(6);
                acceptable(
                    session.review_abandon(answer_shown, lapses(&mut rng)),
                    &label,
                )
            }
            9 => {
                let reviews: Vec<String> = session
                    .store()
                    .events()
                    .unwrap()
                    .into_iter()
                    .filter(|event| matches!(event.body(), Ok(EventBody::Review(_))))
                    .map(|event| event.event_id)
                    .collect();
                if !reviews.is_empty() {
                    let review = &reviews[rng.below(reviews.len() as u64) as usize];
                    let mark = Some(rng.below(2) == 0);
                    let (grade, guessed) = match rng.below(3) {
                        0 => (Some(grade(&mut rng)), None),
                        1 => (None, mark),
                        _ => (Some(grade(&mut rng)), mark),
                    };
                    let pending = lapse_returns_pending(&mut session);
                    match session.review_correct(review, grade, guessed) {
                        // Marking a stuck press that no correction has graded is refused, writing nothing.
                        Ok(_) | Err(Error::User(ErrorUser::GuessStuck { .. })) => {}
                        Err(other) => panic!("{label}: {other:?}"),
                    }
                    if lapse_returns_pending(&mut session) != pending {
                        reached.corrections_lapse += 1;
                    }
                }
            }
            10 => scene
                .clock
                .advance(1_000 * (1 + rng.below(10 * 86_400) as i64)),
            11 => scene
                .clock
                .advance(-1_000 * (1 + rng.below(2 * 86_400) as i64)),
            12 => scene.clock.step_set(rng.below(3) as i64 * 500),
            13 => {
                // Anki suspends or unsuspends a card, or logs a review, and the collection is imported again.
                match rng.below(3) {
                    0 => {
                        for card in &mut fixture.cards {
                            if card.id == REVIEW_CARD_SUSPENDED || card.id == REVIEW_CARD_LEARNED {
                                card.queue = if card.queue == -1 { 2 } else { -1 };
                            }
                        }
                    }
                    1 => {
                        let id = scene.clock.peek() - rng.below(1_000_000) as i64;
                        if fixture.revlog.iter().all(|row| row.id != id) {
                            fixture.revlog.push(support::revlog_kind(
                                id,
                                REVIEW_CARD_LEARNED,
                                rng.below(5) as i64,
                                rng.below(6) as i64,
                            ));
                        }
                    }
                    _ => {}
                }
                fixture.write(&scene.scene.collection);
                session.anki_import(&scene.scene.collection).unwrap();
            }
            14 => {
                let threshold = [0.5, 0.85, 0.95][rng.below(3) as usize];
                let gap = [0, 60_000, 3_600_000][rng.below(3) as usize];
                session
                    .settings_set(&support::settings_scheduler(Some(threshold), Some(gap)))
                    .unwrap();
            }
            15 => {
                session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
            }
            16 => acceptable(session.review_ahead(), &label),
            // Minutes, around a lapse's return.
            17 => scene.clock.advance(60_000 * (1 + rng.below(15) as i64)),
            // A whole review, from whichever ask, so that cards get learned, lapse and return.
            _ => {
                let next = match rng.below(3) {
                    0 => session.review_next(),
                    1 => session.review_ahead(),
                    _ => session.review_new(),
                };
                if let Ok(SessionNext::Presented(_)) = next {
                    session.review_shown(1).unwrap();
                    session
                        .review_reveal(EventRevealButton::Show, 2, Vec::new())
                        .unwrap();
                    session
                        .review_grade(grade(&mut rng), rng.below(4) == 0, 3, 4, Vec::new())
                        .unwrap();
                } else {
                    acceptable(next, &label);
                }
            }
        }
        assert_eq!(
            session.live_verify().unwrap(),
            Vec::<String>::new(),
            "{label}: the live state drifted from the log"
        );
    }
    let phase = session.phase();
    reached.reviews_guessed = session.status().unwrap().reviews_guessed;
    for event in session.store().events().unwrap() {
        if let Ok(EventBody::Review(review)) = event.body() {
            match review.scheduler.pick_reason {
                Some(EventSchedulerReason::LapseReturn) => reached.lapse_returns += 1,
                Some(EventSchedulerReason::Ahead) => reached.ahead += 1,
                _ => {}
            }
        }
    }
    let mut fresh = Session::new(
        session.into_store(),
        ezber_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    match fresh.review_next() {
        Ok(SessionNext::Presented(_) | SessionNext::Nothing(_)) => {}
        Err(error) => {
            panic!("seed {seed} (ended {phase:?}): a fresh session cannot schedule: {error:?}")
        }
    }
    reached
}

#[test]
fn live_state_always_equals_a_fresh_build_from_the_log() {
    let mut total = Reached::default();
    for seed in 1..=40 {
        let reached = run(seed, 80);
        total.reviews_guessed += reached.reviews_guessed;
        total.lapse_returns += reached.lapse_returns;
        total.ahead += reached.ahead;
        total.corrections_lapse += reached.corrections_lapse;
    }
    eprintln!(
        "reached: {} guessed, {} lapse returns, {} ahead, {} corrections starting or ending a return",
        total.reviews_guessed, total.lapse_returns, total.ahead, total.corrections_lapse
    );
    assert!(
        total.reviews_guessed > 0,
        "the steps ended with reviews marked as guesses"
    );
    assert!(total.lapse_returns > 0, "the steps reviewed lapse returns");
    assert!(total.ahead > 0, "the steps worked ahead");
    assert!(
        total.corrections_lapse > 0,
        "the steps corrected lapses into being and out"
    );
}
