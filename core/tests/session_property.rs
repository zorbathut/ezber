//! The session's live state is a cache of what the log says: after any sequence of steps (grades marked as guesses or not, stuck presses, abandonments at every phase, corrections of the grade, the mark or both, lapses and their returns, first days with their re-shows, confirmations and holds, the confirmation delay randomised or fixed, study time against a target that holds new cards back, scripted reviews, working ahead, clock jumps forward and back by days or minutes, imports, settings and handover refreshes), it equals the state a fresh session builds from the log (and the index's efficiency table), and a fresh session can always schedule.

mod support;

use std::num::NonZeroUsize;

use ezber_core::efficiency::EfficiencyRecipe;
use ezber_core::event::{
    EventBody, EventFocusLapse, EventLearningConfirm, EventRevealButton, EventSchedulerReason,
};
use ezber_core::history::Grade;
use ezber_core::scheduler::{SchedulerAsk, SchedulerWait};
use ezber_core::session::{Session, SessionNext};
use ezber_core::settings::SettingsChange;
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
    /// Reviews of learners and of confirmations; decisions that found a card held after its confirmation, or new cards held back by the intake; reviews written with an assignment.
    learning: u64,
    learning_confirm: u64,
    learning_followup: u64,
    followup_offered: u64,
    held: u64,
    intake_closed: u64,
    assigned: u64,
    /// Decisions made with study counted against the target.
    studied: u64,
    /// Decisions with the indicator's reference rate known, and steps that changed it.
    reference_known: u64,
    reference_changed: u64,
    /// Decisions with efficiency estimated, and the cards estimated in them.
    efficiency_ready: u64,
    efficiency_cards: u64,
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

/// `steps` random steps from `seed` on a scene of `fixture`; with `efficiency`, the session looks for tables of that recipe, and one is built before the first step.
fn run(
    seed: u64,
    steps: usize,
    mut fixture: AnkiFixture,
    efficiency: Option<EfficiencyRecipe>,
) -> Reached {
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    if let Some(recipe) = efficiency {
        session.efficiency_recipe_set(recipe);
        session
            .efficiency_build(NonZeroUsize::new(2).unwrap())
            .unwrap();
    }
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut reached = Reached::default();
    let mut reference_last = None;
    for step in 0..steps {
        let action = rng.below(24);
        let label = format!("seed {seed} step {step} action {action}");
        match action {
            0 | 1 => acceptable(session.review_next(false), &label),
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
            // Days now and then, for lapses; otherwise up to a minute and a half, for a first day's steps.
            10 if rng.below(4) == 0 => scene
                .clock
                .advance(1_000 * (1 + rng.below(10 * 86_400) as i64)),
            10 => scene.clock.advance(1_000 * (1 + rng.below(90) as i64)),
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
                let confirm = [
                    EventLearningConfirm::Randomised,
                    EventLearningConfirm::Fixed1m,
                    EventLearningConfirm::Fixed10m,
                ][rng.below(3) as usize]
                    .clone();
                let target = [0.0, 2.0, 20.0, 60.0][rng.below(4) as usize];
                session
                    .settings_set(&SettingsChange {
                        learning_confirm: Some(confirm),
                        daily_target_minutes: Some(target),
                        ..support::settings_scheduler(Some(threshold), Some(gap))
                    })
                    .unwrap();
            }
            15 => {
                session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
            }
            16 => acceptable(session.review_ahead(), &label),
            // Minutes, around a lapse's return or a confirmation; hours, around a hold.
            17 | 21 => scene.clock.advance(60_000 * (1 + rng.below(15) as i64)),
            19 => scene.clock.advance(3_600_000 * (6 + rng.below(8) as i64)),
            20 => session.scripted_set(rng.below(4) == 0),
            // A whole review, from whichever ask, so that cards get learned, lapse and return.
            _ => {
                let next = match rng.below(3) {
                    0 => session.review_next(false),
                    1 => session.review_ahead(),
                    _ => session.review_new(),
                };
                if let Ok(SessionNext::Presented(_)) = next {
                    session.review_shown(1).unwrap();
                    // Time to think, which counts as study (up to a minute) unless the review is scripted.
                    scene.clock.advance(1_000 * rng.below(90) as i64);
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
        if let Ok(outlook) = session.peek(SchedulerAsk::Next) {
            let indicator = outlook.indicator.as_ref().unwrap();
            if let ezber_core::indicator::IndicatorEfficiency::Ready(efficient) =
                &indicator.efficiency
            {
                reached.efficiency_ready += 1;
                reached.efficiency_cards += efficient.cards.len() as u64;
            }
            let reference = indicator.reference;
            reached.reference_known += u64::from(reference.u_ref().is_some());
            reached.reference_changed +=
                u64::from(reference_last.is_some_and(|last| last != reference));
            reference_last = Some(reference);
            let survey = &outlook.decision.survey;
            reached.intake_closed += u64::from(!survey.intake.admitted);
            reached.studied += u64::from(survey.intake.study_minutes > 0.0);
            reached.held += u64::from(
                survey
                    .waiting
                    .iter()
                    .any(|waiting| matches!(waiting.wait, SchedulerWait::LearningHold { .. })),
            );
            reached.followup_offered += survey
                .offered_count(ezber_core::scheduler::SchedulerReason::LearningFollowup)
                as u64;
        }
    }
    // Then, past any hold, a few of the scheduler's own picks, so that cards held after their confirmation come back for their follow-ups.
    acceptable(session.review_abandon(None, Vec::new()), "the end");
    scene.clock.advance(13 * 3_600_000);
    for step in 0..4 {
        if let Ok(SessionNext::Presented(_)) = session.review_next(false) {
            session.review_shown(1).unwrap();
            session
                .review_reveal(EventRevealButton::Show, 2, Vec::new())
                .unwrap();
            session
                .review_grade(grade(&mut rng), false, 3, 4, Vec::new())
                .unwrap();
        }
        assert_eq!(
            session.live_verify().unwrap(),
            Vec::<String>::new(),
            "seed {seed}, after the end, step {step}: the live state drifted from the log"
        );
    }
    let phase = session.phase();
    reached.reviews_guessed = session.status().unwrap().reviews_guessed;
    for event in session.store().events().unwrap() {
        if let Ok(EventBody::Review(review)) = event.body() {
            match review.scheduler.pick_reason {
                Some(EventSchedulerReason::LapseReturn) => reached.lapse_returns += 1,
                Some(EventSchedulerReason::Ahead) => reached.ahead += 1,
                Some(EventSchedulerReason::Learning) => reached.learning += 1,
                Some(EventSchedulerReason::LearningConfirm) => reached.learning_confirm += 1,
                Some(EventSchedulerReason::LearningFollowup) => reached.learning_followup += 1,
                _ => {}
            }
            reached.assigned += u64::from(review.scheduler.assignment.is_some());
        }
    }
    let mut fresh = Session::new(
        session.into_store(),
        ezber_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    match fresh.review_next(false) {
        Ok(SessionNext::Presented(_) | SessionNext::Nothing(_) | SessionNext::BelowGood(_)) => {}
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
        let reached = run(seed, 120, AnkiFixture::review_deck(), None);
        total.reviews_guessed += reached.reviews_guessed;
        total.lapse_returns += reached.lapse_returns;
        total.ahead += reached.ahead;
        total.corrections_lapse += reached.corrections_lapse;
        total.learning += reached.learning;
        total.learning_confirm += reached.learning_confirm;
        total.learning_followup += reached.learning_followup;
        total.followup_offered += reached.followup_offered;
        total.held += reached.held;
        total.intake_closed += reached.intake_closed;
        total.assigned += reached.assigned;
        total.studied += reached.studied;
    }
    eprintln!(
        "reached: {} guessed, {} lapse returns, {} ahead, {} corrections starting or ending a return, {} learning, {} confirmations, {} follow-ups ({} decisions with one on offer), {} decisions with a card held, {} with the intake closed, {} with study counted, {} reviews with an assignment",
        total.reviews_guessed,
        total.lapse_returns,
        total.ahead,
        total.corrections_lapse,
        total.learning,
        total.learning_confirm,
        total.learning_followup,
        total.followup_offered,
        total.held,
        total.intake_closed,
        total.studied,
        total.assigned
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
    assert!(total.learning > 0, "the steps reviewed learners");
    assert!(
        total.learning_confirm > 0,
        "the steps reviewed confirmations"
    );
    assert!(
        total.held > 0,
        "the steps held cards after their confirmation"
    );
    // Follow-ups are reviewed in `session_first_day`; here it is enough that the live state carries cards through the end of their hold.
    assert!(
        total.followup_offered > 0,
        "the steps brought follow-ups on offer"
    );
    assert!(total.intake_closed > 0, "the steps closed the intake");
    assert!(total.studied > 0, "the steps counted study");
    assert!(total.assigned > 0, "the steps recorded assignments");
}

/// The same with enough cards past their first day for the indicator's reference rate, which every review and correction changes and which the live state keeps without working it out at a decision.
#[test]
fn live_state_with_a_reference_rate_always_equals_a_fresh_build_from_the_log() {
    let (mut known, mut changed) = (0, 0);
    for seed in 1..=8 {
        let reached = run(seed, 120, AnkiFixture::review_deck_wide(40), None);
        known += reached.reference_known;
        changed += reached.reference_changed;
    }
    eprintln!(
        "reached: {known} decisions with the reference rate known, {changed} steps changing it"
    );
    assert!(known > 0, "the reference rate was known");
    assert!(changed > 0, "the steps changed the reference rate");
}

/// The same with the efficiency table built at the start, which the live state reads from the index, and whose reference minute every review and correction changes.
#[test]
fn live_state_with_the_efficiency_table_built_always_equals_a_fresh_build_from_the_log() {
    let recipe = EfficiencyRecipe {
        deck_cards: 30,
        deck_days: 20,
        deck_new_per_day: 10,
        deck_new_days: 3,
        deck_seed: 777,
        sample_days: vec![1, 7, 19],
        cell_states_max: 2,
        cell_draw_seed: 6,
        cell_draw_share: 0.5,
        replicates: 1,
        replicate_seed: 11,
        horizon_days: 30,
    };
    let (mut ready, mut cards) = (0, 0);
    for seed in 1..=8 {
        let reached = run(
            seed,
            120,
            AnkiFixture::review_deck_wide(40),
            Some(recipe.clone()),
        );
        ready += reached.efficiency_ready;
        cards += reached.efficiency_cards;
    }
    eprintln!(
        "reached: {ready} decisions with efficiency estimated, {cards} cards estimated in them"
    );
    assert!(ready > 0, "efficiency was estimated");
    assert!(cards > 0, "cards were estimated");
}
