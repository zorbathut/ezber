//! The session's live state is a cache of what the log says: after any sequence of steps (grades marked as guesses or not, stuck presses, abandonments at every phase, corrections of the grade, the mark or both, lapses and their returns, first days with their re-shows, confirmations and holds, the confirmation delay randomised or fixed, study time against a target that holds new cards back, each deck's first-day figure as its cards' first days go, scripted reviews, cards not yet due in each of their tiers, clock jumps forward and back by days or minutes, imports, settings and handover refreshes, and the efficiency table built, made stale by settings and built again), it equals the state a fresh session builds from the log (and the index's efficiency table), and a fresh session can always schedule.

mod support;

use shuhari_core::store::AnkiImportReplace;
use std::num::NonZeroUsize;

use shuhari_core::efficiency::EfficiencyRecipe;
use shuhari_core::event::{
    EventBody, EventFocusLapse, EventLearningConfirm, EventRevealButton, EventSchedulerReason,
};
use shuhari_core::history::Grade;
use shuhari_core::indicator::IndicatorMinimum;
use shuhari_core::scheduler::{SchedulerAsk, SchedulerWait};
use shuhari_core::session::{Session, SessionNext};
use shuhari_core::settings::SettingsChange;
use shuhari_core::{Error, ErrorUser};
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
    /// Reviews of cards picked as lapse returns, and as cards not yet due with no estimate.
    lapse_returns: u64,
    unestimated: u64,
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
    /// Decisions with a deck's first-day figure its own rather than the prior's.
    deck_cost_own: u64,
    /// Decisions made with study counted against the target, and with study of cards picked as not yet due left out of it.
    studied: u64,
    early_left_out: u64,
    /// Decisions with the indicator's reference rate known, and steps that changed it.
    reference_known: u64,
    reference_changed: u64,
    /// Decisions with efficiency estimated, and the cards estimated in them; reviews of early and guessable cards; decisions with the table stale; tables built again.
    efficiency_ready: u64,
    efficiency_cards: u64,
    early: u64,
    guessable: u64,
    efficiency_stale: u64,
    /// Decisions with cards of the guessable kind on offer, and imports that changed which answers are alike.
    guessable_offered: u64,
    answers_changed: u64,
    rebuilt: u64,
    /// Fits stored, of them adopted and landing while a card was up, and fits found out of date.
    fits: u64,
    fits_adopted: u64,
    fits_card_up: u64,
    fits_out_of_date: u64,
    /// Runs whose clock stepped back below a time it gave before.
    clock_back: u64,
}

fn lapse_returns_pending(session: &mut Session) -> usize {
    session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .unwrap()
        .decision
        .survey
        .lapse_returns()
        .pending
}

/// Builds the efficiency table for the model and settings in use, or takes it from `tables` when one of its key was built before; refused at a threshold the table does not support.
fn table_build(session: &mut Session, tables: &mut support::RecordTables, label: &str) -> bool {
    let job = match session.efficiency_job() {
        Ok(job) => job,
        Err(Error::User(ErrorUser::EfficiencyUnsupported { .. })) => return false,
        Err(other) => panic!("{label}: {other:?}"),
    };
    let digest = session.efficiency_status().unwrap().key.digest().unwrap();
    let table = tables
        .entry(digest)
        .or_insert_with(|| job.run(NonZeroUsize::new(2).unwrap(), &|| {}).unwrap())
        .clone();
    assert_eq!(
        session.efficiency_store(&table).unwrap(),
        shuhari_core::session::SessionEfficiencyStored::Kept,
        "{label}"
    );
    true
}

/// `steps` random steps from `seed` on a scene of `fixture`; with `efficiency`, the session looks for tables of that recipe, one is built before the first step, and one stale at the start of a step is mostly built again (taken from `tables` when built before). With `rebuilt_check`, every record is worked out again from the log at the end.
fn run(
    seed: u64,
    steps: usize,
    mut fixture: AnkiFixture,
    efficiency: Option<EfficiencyRecipe>,
    tables: &mut support::RecordTables,
    rebuilt_check: bool,
) -> Reached {
    let scene = SessionScene::with_fixture(&fixture);
    let mut session = scene.session();
    let recipe = efficiency.clone();
    let tabled = efficiency.is_some();
    if let Some(recipe) = efficiency {
        session.efficiency_recipe_set(recipe);
        table_build(&mut session, tables, "the start");
        // Every card failed, its return passed a little later, and a day on: cards not due of the kind not guessable, which the steps' reviews meet.
        let review = |session: &mut Session, grade: Grade| {
            session.review_shown(1).unwrap();
            session
                .review_reveal(EventRevealButton::Show, 2, Vec::new())
                .unwrap();
            session
                .review_grade(grade, false, 3, 4, Vec::new())
                .unwrap();
        };
        while let SessionNext::Presented(card) = session.review_next().unwrap() {
            if card.scheduler.pick_reason == Some(EventSchedulerReason::LapseReturn) {
                review(&mut session, Grade::Good);
                break;
            }
            review(&mut session, Grade::Again);
        }
        // Then everything on offer for memory's sake, and new cards, passed, until the next card would be one not due.
        let clear = |session: &mut Session| loop {
            let outlook = session
                .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
                .unwrap();
            let shuhari_core::scheduler::SchedulerChoice::Card(pick) = &outlook.decision.choice
            else {
                return;
            };
            if pick.offer.reason().not_due() {
                return;
            }
            session.review_next().unwrap();
            review(session, Grade::Good);
        };
        scene.clock.advance(11 * 60_000);
        clear(&mut session);
        scene.clock.advance(86_400_000);
        clear(&mut session);
    }
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    // Fits landing mid-sitting draw from a stream of their own, so the other steps are those every seed has always made.
    let mut fit_rng = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
    let mut fit_job: Option<shuhari_core::session::SessionFitJob> = None;
    // Answers edited in Anki before an import draw from a stream of their own too; whether every basic note now answers alike, and each one's answer before.
    let mut answer_rng = Rng(seed.wrapping_mul(0x5851_f42d_4c95_7f2d) | 1);
    let answers_own: Vec<(i64, String)> = fixture
        .notes
        .iter()
        .filter(|note| note.mid == support::FIXTURE_NOTETYPE_BASIC)
        .map(|note| (note.id, note.fields[1].clone()))
        .collect();
    let mut answers_alike = false;
    let mut reached = Reached::default();
    let mut reference_last = None;
    for step in 0..steps {
        let action = rng.below(24);
        let label = format!("seed {seed} step {step} action {action}");
        // A stale table is built again at the start of most steps, as the app does, so that most decisions read a table; now and then it is left stale for a while.
        if tabled
            && rng.below(5) != 0
            && matches!(
                session.efficiency_status().unwrap().status,
                shuhari_core::efficiency::EfficiencyStatus::NotReady(
                    shuhari_core::efficiency::EfficiencyNotReady::Stale { .. }
                        | shuhari_core::efficiency::EfficiencyNotReady::Absent
                )
            )
            && table_build(&mut session, tables, &label)
        {
            reached.rebuilt += 1;
        }
        match action {
            0 | 1 | 16 => acceptable(session.review_next(), &label),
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
            // Back by up to two days; with a table, two hours, as a card last reviewed after now waits out its gap from then, and a long step back would leave nothing on offer for most of the run.
            11 => scene.clock.advance(
                -1_000 * (1 + rng.below(if tabled { 2 * 3_600 } else { 2 * 86_400 }) as i64),
            ),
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
                // Now and then Anki's notes are edited too: every basic note's answer made the same, or each its own again, so that cards passed on first sight change kind where the deck is large enough.
                if answer_rng.below(2) == 0 {
                    answers_alike = !answers_alike;
                    for note in &mut fixture.notes {
                        if let Some((_, own)) = answers_own.iter().find(|(id, _)| *id == note.id) {
                            note.fields[1] = if answers_alike {
                                "evet".to_string()
                            } else {
                                own.clone()
                            };
                        }
                    }
                    reached.answers_changed += 1;
                }
                fixture.write(&scene.scene.collection);
                session
                    .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
                    .unwrap();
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
                // The owner's cut-offs, or ones low enough that the cards of a small table reach the levels they read.
                let [good, fair, low] = [[0.9, 0.7, 0.4], [0.2, 0.1, 0.05]][rng.below(2) as usize];
                session
                    .settings_set(&SettingsChange {
                        learning_confirm: Some(confirm),
                        daily_target_minutes: Some(target),
                        efficiency_good: Some(good),
                        efficiency_fair: Some(fair),
                        efficiency_low: Some(low),
                        ..support::settings_scheduler(Some(threshold), Some(gap))
                    })
                    .unwrap();
            }
            15 => {
                session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
            }
            // The table built again for the model and settings in use, when it is stale.
            18 if tabled
                && !matches!(
                    session.efficiency_status().unwrap().status,
                    shuhari_core::efficiency::EfficiencyStatus::Ready { .. }
                ) =>
            {
                reached.rebuilt += u64::from(table_build(&mut session, tables, &label));
            }
            // Minutes, around a lapse's return or a confirmation; hours, around a hold.
            17 | 21 => scene.clock.advance(60_000 * (1 + rng.below(15) as i64)),
            19 => scene.clock.advance(3_600_000 * (6 + rng.below(8) as i64)),
            20 => session.scripted_set(rng.below(4) == 0),
            // A whole review, from whichever ask, so that cards get learned, lapse and return; with a table, any card left up abandoned first, so that whole reviews are common enough to meet the cards not due.
            _ => {
                if tabled {
                    acceptable(session.review_abandon(None, Vec::new()), &label);
                }
                let next = match rng.below(3) {
                    0 | 1 => session.review_next(),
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
        // Now and then a fit's job is taken, whatever is up, and stored some steps later; with a table, the table for an adopted fit is built at a later step, as for any stale one.
        if fit_rng.below(12) == 0 {
            match fit_job.take() {
                None => {
                    let request = if fit_rng.below(2) == 0 {
                        shuhari_core::model_source::ModelFitRequest::Asked
                    } else {
                        shuhari_core::model_source::ModelFitRequest::Automatic
                    };
                    fit_job = Some(session.model_fit_job(&[1, 2], request).unwrap());
                }
                Some(job) => {
                    let scale = [1.0, 1.5, 0.7][fit_rng.below(3) as usize];
                    let run = job
                        .run_with(NonZeroUsize::new(2).unwrap(), |_, seed| {
                            let mut parameters =
                                shuhari_core::model::MODEL_DEFAULT_PARAMETERS.to_vec();
                            for start in &mut parameters[..4] {
                                *start *= scale * (1.0 + seed as f32 / 100.0);
                            }
                            Ok(shuhari_core::model::ModelFit {
                                parameters,
                                fallback: shuhari_core::model::ModelFallback::None,
                            })
                        })
                        .unwrap();
                    match session.model_fit_store(run).unwrap() {
                        shuhari_core::session::SessionFitStored::Written(fitted) => {
                            reached.fits += 1;
                            reached.fits_adopted += u64::from(fitted.adopted);
                            reached.fits_card_up += u64::from(
                                session.phase() != shuhari_core::session::SessionPhase::Idle,
                            );
                        }
                        shuhari_core::session::SessionFitStored::OutOfDate(_) => {
                            reached.fits_out_of_date += 1
                        }
                    }
                }
            }
        }
        assert_eq!(
            session.live_verify().unwrap(),
            Vec::<String>::new(),
            "{label}: the live state drifted from the log"
        );
        if let Ok(outlook) = session.peek(SchedulerAsk::Next, IndicatorMinimum::Setting) {
            let indicator = outlook.indicator.as_ref().unwrap();
            match &indicator.efficiency {
                shuhari_core::indicator::IndicatorEfficiency::Ready(efficient) => {
                    reached.efficiency_ready += 1;
                    reached.efficiency_cards += efficient.cards.len() as u64;
                }
                shuhari_core::indicator::IndicatorEfficiency::NotReady(
                    shuhari_core::efficiency::EfficiencyNotReady::Stale { .. },
                ) => reached.efficiency_stale += 1,
                _ => {}
            }
            let reference = indicator.reference;
            reached.reference_known += u64::from(reference.u_ref().is_some());
            reached.reference_changed +=
                u64::from(reference_last.is_some_and(|last| last != reference));
            reference_last = Some(reference);
            let survey = &outlook.decision.survey;
            reached.intake_closed += u64::from(!survey.intake.admitted);
            reached.deck_cost_own += u64::from(outlook.intake_cost.decks.iter().any(|deck| {
                deck.minutes != shuhari_core::scheduler::SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES
            }));
            reached.studied += u64::from(survey.intake.study_minutes > 0.0);
            reached.early_left_out +=
                u64::from(survey.intake.study_counted_minutes < survey.intake.study_minutes);
            reached.held += u64::from(
                survey
                    .waiting
                    .iter()
                    .any(|waiting| matches!(waiting.wait, SchedulerWait::LearningHold { .. })),
            );
            reached.followup_offered += survey
                .offered_count(shuhari_core::scheduler::SchedulerReason::LearningFollowup)
                as u64;
            reached.guessable_offered += u64::from(
                survey.offered_count(shuhari_core::scheduler::SchedulerReason::EarlyGuessable) > 0,
            );
        }
    }
    // Then, past any hold, a few of the scheduler's own picks, so that cards held after their confirmation come back for their follow-ups.
    acceptable(session.review_abandon(None, Vec::new()), "the end");
    // To the end of the last hold, however far the clock stepped back since it began.
    let hold_end_ms = session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .ok()
        .and_then(|outlook| {
            outlook
                .decision
                .survey
                .waiting
                .iter()
                .filter(|waiting| matches!(waiting.wait, SchedulerWait::LearningHold { .. }))
                .filter_map(|waiting| waiting.until_ms)
                .max()
        });
    match hold_end_ms {
        Some(at_ms) => scene.clock.set(at_ms),
        None => scene.clock.advance(13 * 3_600_000),
    }
    reached.followup_offered += session
        .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
        .map_or(0, |outlook| {
            outlook
                .decision
                .survey
                .offered_count(shuhari_core::scheduler::SchedulerReason::LearningFollowup)
        }) as u64;
    for step in 0..4 {
        if let Ok(SessionNext::Presented(_)) = session.review_next() {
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
                Some(EventSchedulerReason::EarlyUnestimated) => reached.unestimated += 1,
                Some(EventSchedulerReason::Early) => reached.early += 1,
                Some(EventSchedulerReason::EarlyGuessable) => reached.guessable += 1,
                Some(EventSchedulerReason::Learning) => reached.learning += 1,
                Some(EventSchedulerReason::LearningConfirm) => reached.learning_confirm += 1,
                Some(EventSchedulerReason::LearningFollowup) => reached.learning_followup += 1,
                _ => {}
            }
            reached.assigned += u64::from(review.scheduler.assignment.is_some());
        }
    }
    let events = session.store().events().unwrap();
    // One store's own log folds in `seq` order unless its clock stepped back below a time it gave before; the walk above steps back now and then, and then the fold takes those events where their time puts them, which the checks above and below hold for too.
    let (mut latest_ms, mut stepped_back) = (i64::MIN, false);
    for event in &events {
        stepped_back |= event.time_ms < latest_ms;
        latest_ms = latest_ms.max(event.time_ms);
    }
    let fold: Vec<i64> = shuhari_core::event_ledger::events_fold_order(&events)
        .iter()
        .map(|event| event.seq)
        .collect();
    assert_eq!(
        fold.is_sorted(),
        !stepped_back,
        "seed {seed}: the fold is in seq order exactly when the clock never stepped back"
    );
    reached.clock_back += u64::from(stepped_back);
    let mut fresh = Session::new(
        session.into_store(),
        shuhari_core::template::MediaBase::new(SESSION_MEDIA_BASE).unwrap(),
    );
    match fresh.review_next() {
        Ok(SessionNext::Presented(_) | SessionNext::Nothing(_)) => {}
        Err(error) => {
            panic!("seed {seed} (ended {phase:?}): a fresh session cannot schedule: {error:?}")
        }
    }
    if rebuilt_check {
        acceptable(fresh.review_abandon(None, Vec::new()), "the check");
        drop(fresh);
        support::records_rebuilt_check(&scene.scene.data, &events, recipe, tables);
    }
    reached
}

#[test]
fn live_state_always_equals_a_fresh_build_from_the_log() {
    let mut total = Reached::default();
    for seed in 1..=80 {
        let reached = run(
            seed,
            120,
            AnkiFixture::review_deck(),
            None,
            &mut Default::default(),
            true,
        );
        total.reviews_guessed += reached.reviews_guessed;
        total.lapse_returns += reached.lapse_returns;
        total.unestimated += reached.unestimated;
        total.corrections_lapse += reached.corrections_lapse;
        total.learning += reached.learning;
        total.learning_confirm += reached.learning_confirm;
        total.learning_followup += reached.learning_followup;
        total.followup_offered += reached.followup_offered;
        total.held += reached.held;
        total.intake_closed += reached.intake_closed;
        total.deck_cost_own += reached.deck_cost_own;
        total.assigned += reached.assigned;
        total.studied += reached.studied;
        total.early_left_out += reached.early_left_out;
        total.fits += reached.fits;
        total.fits_adopted += reached.fits_adopted;
        total.fits_card_up += reached.fits_card_up;
        total.fits_out_of_date += reached.fits_out_of_date;
        total.clock_back += reached.clock_back;
    }
    eprintln!(
        "{} of 80 runs stepped the clock back below a time it gave before",
        total.clock_back
    );
    eprintln!(
        "fits: {} stored ({} adopted, {} while a card was up), {} out of date",
        total.fits, total.fits_adopted, total.fits_card_up, total.fits_out_of_date
    );
    assert!(
        total.fits_adopted > 0 && total.fits > total.fits_adopted && total.fits_card_up > 0,
        "fits landed, adopted, kept and while a card was up"
    );
    eprintln!(
        "reached: {} guessed, {} lapse returns, {} cards not due with no estimate, {} corrections starting or ending a return, {} learning, {} confirmations, {} follow-ups ({} decisions with one on offer), {} decisions with a card held, {} with the intake closed, {} with study counted ({} leaving out study of cards not yet due), {} reviews with an assignment",
        total.reviews_guessed,
        total.lapse_returns,
        total.unestimated,
        total.corrections_lapse,
        total.learning,
        total.learning_confirm,
        total.learning_followup,
        total.followup_offered,
        total.held,
        total.intake_closed,
        total.studied,
        total.early_left_out,
        total.assigned
    );
    assert!(
        total.reviews_guessed > 0,
        "the steps ended with reviews marked as guesses"
    );
    assert!(total.lapse_returns > 0, "the steps reviewed lapse returns");
    assert!(
        total.unestimated > 0,
        "the steps reviewed cards not due with no estimate"
    );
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
    assert!(
        total.deck_cost_own > 0,
        "the steps gave a deck a first-day figure of its own"
    );
    assert!(total.studied > 0, "the steps counted study");
    assert!(
        total.early_left_out > 0,
        "the steps left study of cards not yet due out of the intake"
    );
    assert!(total.assigned > 0, "the steps recorded assignments");
}

/// The same with enough cards past their first day for the indicator's reference rate, which every review and correction changes and which the live state keeps without working it out at a decision.
#[test]
fn live_state_with_a_reference_rate_always_equals_a_fresh_build_from_the_log() {
    let (mut known, mut changed) = (0, 0);
    for seed in 1..=8 {
        let reached = run(
            seed,
            120,
            AnkiFixture::review_deck_wide(40),
            None,
            &mut Default::default(),
            true,
        );
        known += reached.reference_known;
        changed += reached.reference_changed;
    }
    eprintln!(
        "reached: {known} decisions with the reference rate known, {changed} steps changing it"
    );
    assert!(known > 0, "the reference rate was known");
    assert!(changed > 0, "the steps changed the reference rate");
}

const SEEDS_TABLED: u64 = 3;
const STEPS_TABLED: usize = 400;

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
    let mut total = Reached::default();
    let mut decisions = 0;
    // Tables built once per key across the seeds; the first two seeds' records are worked out again at the end.
    let mut tables = support::RecordTables::new();
    for seed in 1..=SEEDS_TABLED {
        let reached = run(
            seed,
            STEPS_TABLED,
            AnkiFixture::review_deck_wide(40),
            Some(recipe.clone()),
            &mut tables,
            seed <= 2,
        );
        total.efficiency_ready += reached.efficiency_ready;
        total.efficiency_cards += reached.efficiency_cards;
        total.early += reached.early;
        total.guessable += reached.guessable;
        total.guessable_offered += reached.guessable_offered;
        total.answers_changed += reached.answers_changed;
        total.efficiency_stale += reached.efficiency_stale;
        total.rebuilt += reached.rebuilt;
        total.early_left_out += reached.early_left_out;
        total.fits_adopted += reached.fits_adopted;
        total.fits_card_up += reached.fits_card_up;
        decisions += STEPS_TABLED as u64;
    }
    eprintln!(
        "reached: {} decisions with efficiency estimated of {decisions}, {} cards estimated in them, {} early reviews, {} guessable ({} decisions with one on offer, {} imports changing which answers are alike), {} decisions with the table stale, {} tables built again, {} kept",
        total.efficiency_ready,
        total.efficiency_cards,
        total.early,
        total.guessable,
        total.guessable_offered,
        total.answers_changed,
        total.efficiency_stale,
        total.rebuilt,
        tables.len()
    );
    assert!(
        total.efficiency_ready * 2 > decisions,
        "efficiency was estimated at most decisions"
    );
    assert!(total.efficiency_cards > 0, "cards were estimated");
    assert!(
        total.early >= 20,
        "early cards were reviewed: {}",
        total.early
    );
    assert!(total.efficiency_stale > 0, "the table went stale");
    assert!(
        total.answers_changed > 0 && total.guessable_offered > 0,
        "imports changed which answers are alike, and cards of the guessable kind came on offer"
    );
    assert!(
        total.early_left_out > 0,
        "the steps left study of cards not yet due out of the intake: {}",
        total.early_left_out
    );
    assert!(total.rebuilt > 0, "stale tables were built again");
    assert!(
        total.fits_adopted > 0 && total.fits_card_up > 0,
        "fits were adopted, and landed while a card was up: {} adopted, {} while a card was up",
        total.fits_adopted,
        total.fits_card_up
    );
}

/// Two decks of very different speed, the dear deck's cards answered in most of a minute and the Turkish ones in seconds: through random sittings, with corrections and abandonments, the live state equals a rebuild after every step, the dear deck's figure stays above the Turkish one, and each figure moves as its cards' first days end.
#[test]
fn two_decks_of_different_speed_keep_figures_apart_that_move_as_first_days_end() {
    use shuhari_core::deck_cost::DeckCost;
    use support::{
        DECK_COST_DEAR, DECK_COST_DEAR_LEARNED_FIRST, DECK_COST_DEAR_NEW_FIRST, deck_cost_fixture,
    };
    let (mut moved_dear, mut moved_turkish) = (0, 0);
    for seed in 1..=6 {
        let mut rng = Rng(seed * 0x9e37_79b9);
        let scene = SessionScene::with_fixture(&deck_cost_fixture());
        let mut session = scene.session();
        session.deck_handover(DECK_COST_DEAR).unwrap();
        session
            .settings_set(&SettingsChange {
                daily_target_minutes: Some(5.0),
                ..Default::default()
            })
            .unwrap();
        let dear_card = |card_id: &str| {
            let id = shuhari_core::event::card_id_anki_parse(card_id).unwrap();
            (DECK_COST_DEAR_NEW_FIRST..DECK_COST_DEAR_LEARNED_FIRST + 100).contains(&id)
        };
        let figures = |session: &mut Session| -> (DeckCost, DeckCost) {
            let indicator = session
                .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
                .unwrap()
                .indicator
                .unwrap();
            let of = |deck_id| {
                indicator
                    .decks_all
                    .iter()
                    .find(|deck| deck.deck_id == deck_id)
                    .unwrap()
                    .first_day
            };
            (of(DECK_COST_DEAR), of(FIXTURE_DECK_TURKISH))
        };
        let mut last = figures(&mut session);
        for step in 0..150 {
            let label = format!("seed {seed} step {step}");
            let next = if rng.below(4) == 0 {
                session.review_new()
            } else {
                session.review_next()
            };
            match next.unwrap() {
                SessionNext::Presented(card) => {
                    session.review_shown(1).unwrap();
                    let think_ms = if dear_card(&card.card_id) {
                        40_000 + rng.below(20_000) as i64
                    } else {
                        1_000 + rng.below(4_000) as i64
                    };
                    scene.clock.advance(think_ms);
                    if rng.below(10) == 0 {
                        session.review_abandon(None, Vec::new()).unwrap();
                    } else {
                        session
                            .review_reveal(EventRevealButton::Show, 2, Vec::new())
                            .unwrap();
                        let written = session
                            .review_grade(grade(&mut rng), false, 3, 4, Vec::new())
                            .unwrap();
                        if rng.below(12) == 0 {
                            session
                                .review_correct(
                                    &written.event.event_id,
                                    Some(grade(&mut rng)),
                                    None,
                                )
                                .unwrap();
                        }
                    }
                }
                SessionNext::Nothing(_) => {}
            }
            scene.clock.advance(match rng.below(6) {
                0 => 13 * 3_600_000,
                1 => 3_600_000,
                _ => 60_000 * (1 + rng.below(10) as i64),
            });
            assert_eq!(
                session.live_verify().unwrap(),
                Vec::<String>::new(),
                "{label}"
            );
            let now = figures(&mut session);
            // Each deck's figure moves when one of its first days ends, and only with its own cards.
            if now.0.runs_ended > last.0.runs_ended && now.0.cost_ms != last.0.cost_ms {
                moved_dear += 1;
            }
            if now.1.runs_ended > last.1.runs_ended && now.1.cost_ms != last.1.cost_ms {
                moved_turkish += 1;
            }
            assert!(
                now.0.cost_ms > now.1.cost_ms,
                "{label}: the dear deck {:?} against the Turkish {:?}",
                now.0,
                now.1
            );
            last = now;
        }
        let events = session.store().events().unwrap();
        support::records_rebuilt_check(&scene.scene.data, &events, None, &mut Default::default());
    }
    eprintln!("figures moved as first days ended: dear {moved_dear}, Turkish {moved_turkish}");
    assert!(
        moved_dear > 0 && moved_turkish > 0,
        "both decks' figures moved"
    );
}
