//! The commands, as plain functions of the app state: each locks the session, calls the core and maps its outcome to the DTOs. The Tauri wrappers in `ipc` only add the runtime around these, so everything here is testable without one.

use shuhari_core::store::AnkiImportReplace;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::MutexGuard;

use shuhari_core::anki_package::PackageLimits;
use shuhari_core::anki_read::AnkiDeckKind;
use shuhari_core::anki_snapshot::SnapshotStored;
use shuhari_core::answer_time::{
    ANSWER_TIME_OBSERVATIONS_MIN, AnswerSecondsSource as CoreAnswerSource,
};
use shuhari_core::card_browse::{CardBrowseSource, CardBrowseState};
use shuhari_core::deck_handover::{CardLeftTo, ConflictKind};
use shuhari_core::deck_import::{
    DeckImportOptions, DeckImportPlan as CoreDeckImportPlan,
    DeckImportPlanNotetype as CoreDeckImportPlanNotetype, deck_import_prepare, deck_import_store,
};
use shuhari_core::efficiency::{
    EFFICIENCY_RECALL_THRESHOLD_RANGE, EfficiencyKeyPart, EfficiencyNotReady,
    EfficiencyReferenceNone, EfficiencyUnsupported,
};
use shuhari_core::event::{
    EventFocusLapse, EventImport, EventLearningConfirm, EventModelFitChosen,
    EventModelFitKeptReason, EventModelFitRequest, EventModelKind, EventModelSource, EventPayload,
    EventRevealButton, EventReview, EventSchedulerReason, card_id_anki, card_id_anki_parse,
};
use shuhari_core::guessable::{GUESSABLE_ANSWER_SHARE_MIN, GUESSABLE_DECK_CARDS_MIN};
use shuhari_core::history::{Grade, HistoryRowRole};
use shuhari_core::indicator::{
    INDICATOR_DECK_RATE_DAYS, INDICATOR_REFERENCE_CARDS_MIN, INDICATOR_REFERENCE_COLLECTION_MIN,
    INDICATOR_URGENT_MINUTES_MIN, Indicator as CoreIndicator, IndicatorBand as CoreBand,
    IndicatorDeckHeld as CoreDeckHeld, IndicatorEfficiency, IndicatorLevel as CoreLevel,
    IndicatorMinimum as CoreMinimum, IndicatorReason as CoreReason,
    IndicatorReasonGuessable as CoreReasonGuessable, IndicatorReasonNew as CoreReasonNew,
    IndicatorReasonSum as CoreReasonSum, IndicatorReference as CoreReference,
    IndicatorReferenceKind, IndicatorReferenceUnknown as CoreReferenceUnknown,
    indicator_urgent_cutoff,
};
use shuhari_core::media::MediaSkipKind as CoreSkipKind;
use shuhari_core::model::ModelCrossing;
use shuhari_core::model_fingerprint::{
    MODEL_FINGERPRINT_LAPSE_THRESHOLD, MODEL_FINGERPRINT_RECALL_AFTER_MS,
    MODEL_FINGERPRINT_TWO_PASSES_GAP_MS, MODEL_WORKLOAD_DAYS, ModelFingerprint, ModelFitKind,
};
use shuhari_core::model_source::ModelRefitDue;
use shuhari_core::scheduler::{
    SchedulerAnomalyKind, SchedulerAsk, SchedulerChoice, SchedulerIntakeState, SchedulerLearners,
    SchedulerReason,
};
use shuhari_core::session::{
    Session, SessionBrowseJob, SessionModelComparison, SessionModelRefit, SessionModelStatus,
    SessionNext, SessionOutlook, SessionStatus, SessionWritten,
};
use shuhari_core::settings::SettingsChange;
use shuhari_core::store::anki_import_prepare;
use shuhari_core::{Error, ErrorUser};

use shuhari_sync::SyncError;
use shuhari_sync::account::account_password_check;
use shuhari_sync::config::{sync_config_read, sync_server_url_check, sync_user_check};
use zeroize::Zeroizing;

use crate::app_state::{AppSession, AppState, WriteSend};
use crate::dto::ImportRunOutcome;
use crate::dto::{
    AnswerSecondsSource, AppInfo, BROWSE_LIMIT_MAX, BROWSE_QUERY_CHARS_MAX, BrowseAnkiRole,
    BrowseCard, BrowseCardRequest, BrowseField, BrowseFound, BrowsePrediction, BrowseReview,
    BrowseRow, BrowseSearchRequest, BrowseSides, BrowseState, CardNotice, CardProblem,
    DeckHandoverRequest, DeckImportCardMissing, DeckImportDeckState, DeckImportPlan,
    DeckImportPlanDeck, DeckImportPlanNotetype, DeckImportPreview, DeckImportPreviewRequest,
    DeckImportRun, DeckImportRunRequest, EfficiencyBuild, EfficiencyNotReadyWhy, ErrorKind,
    ErrorReport, EventSkipped, EventUnreadable, EventWritten, FocusLapse, GuessableCommon,
    ImportRun, ImportRunRequest, ImportSnapshot, ImportSummary, ImportSummaryDeck, Indicator,
    IndicatorAnswerSeconds, IndicatorBand, IndicatorDeck, IndicatorDeckHeld,
    IndicatorEfficiency as DtoEfficiency, IndicatorLevel, IndicatorMinimum, IndicatorReason,
    IndicatorReasonGuessable, IndicatorReasonNew, IndicatorReasonRaise, IndicatorReasonSum,
    IndicatorReference, IndicatorReturning, IndicatorUnfinished, LearningConfirm, MediaSkipKind,
    MediaSkipped, MediaSound, ModelDue, ModelFitDue, ModelFitRun, ModelFitSince, ModelKind,
    ModelSource, OutlookIntake, OutlookLearners, ReferenceOver, ReferenceUnknownWhy, RevealButton,
    ReviewAbandonRequest, ReviewAbandoned, ReviewAnswer, ReviewCard, ReviewContinueRequest,
    ReviewCorrectRequest, ReviewGradeRequest, ReviewNext, ReviewPick, ReviewPrevious,
    ReviewPreviousCard, ReviewReason, ReviewRevealRequest, ReviewShownRequest, SchedulerAnomaly,
    SchedulerAnomalyKind as AnomalyKind, SettingsSetRequest, Status, StatusCardLeft, StatusDeck,
    StatusMedia, StatusModel, StatusModelComparison, StatusModelFingerprint, StatusModelFit,
    StatusModelKept, StatusModelReplaced, StatusOutlook, StatusSettings, StatusUnsupported,
    SyncPasswordChangeRequest, SyncSetupRequest, SyncState,
};

pub fn app_info(state: &AppState) -> Result<AppInfo, ErrorReport> {
    Ok(state.info().clone())
}

/// The sounds' URLs, naming the content the media handler serves now (its resolver's), as the documents' media URLs do.
fn sounds(state: &AppState, names: &[String]) -> Vec<MediaSound> {
    let base = state
        .media_base()
        .with_versions(state.media_resolver().versions());
    names
        .iter()
        .map(|name| MediaSound {
            name: name.clone(),
            url: base.url(name),
        })
        .collect()
}

fn lapses(focus_lapses: Vec<FocusLapse>) -> Vec<EventFocusLapse> {
    focus_lapses
        .into_iter()
        .map(|lapse| EventFocusLapse {
            lost_ms: lapse.lost_ms,
            regained_ms: lapse.regained_ms,
            extra: Default::default(),
        })
        .collect()
}

fn grade(rating: u8) -> Result<Grade, ErrorReport> {
    Grade::from_rating(i64::from(rating))
        .ok_or_else(|| ErrorReport::internal(format!("grade {rating} is not 1 to 4")))
}

/// An appended event as the front end sees it, once it has gone through `AppState::written` with `send`, which lets go of the session.
fn written(
    state: &AppState,
    locked: MutexGuard<'_, AppSession>,
    written: SessionWritten,
    send: WriteSend,
) -> EventWritten {
    let mut warnings: Vec<String> = written.refresh_problem.into_iter().collect();
    warnings.extend(written.not_in_force.iter().map(|part| part.to_string()));
    warnings.extend(state.written(locked, send));
    EventWritten {
        event_id: written.event.event_id,
        kind: written.event.kind,
        time_ms: written.event.time_ms,
        warnings,
    }
}

fn import_summary(
    event_id: &str,
    time_ms: i64,
    import: &EventImport,
    made_here: bool,
) -> ImportSummary {
    ImportSummary {
        event_id: event_id.to_string(),
        made_here,
        time_ms,
        source_path: import.source_path.clone(),
        snapshot_sha256: import.snapshot_sha256.clone(),
        rows_cards: import.rows_cards,
        rows_notes: import.rows_notes,
        rows_revlog: import.rows_revlog,
        revlog_new: import.revlog_new,
        revlog_changed: import.revlog_changed,
        revlog_vanished: import.revlog_vanished,
        revlog_reappeared: import.revlog_reappeared,
        media_dir: import.media_dir.clone(),
        media_dir_present: import.media_dir_present,
        media_files: import.media_files,
        media_referenced: import.media_referenced,
        media_missing: import.media_missing,
        media_skipped: import.media_skipped,
        media_stored_new: import.media_stored_new,
        cards_unsupported: import.cards_unsupported,
        conflicts_kept: import.conflicts_kept,
        conflicts_dropped: import.conflicts_dropped,
        handover_cards_left: import.handover_cards_left,
        handover_decks_missing: import.handover_decks_missing,
        deck_import: import.deck_import.as_ref().map(|deck| ImportSummaryDeck {
            package_file_name: deck.package_file_name.clone(),
            remove_missing: deck.remove_missing,
            decks_created: deck.decks.iter().filter(|deck| deck.created).count() as u64,
            notes_added: deck.notes_added,
            notes_changed: deck.notes_changed,
            notes_removed: deck.notes_removed,
            cards_added: deck.cards_added,
            cards_removed: deck.cards_removed,
            notetypes_added: deck.notetypes_added,
            notetypes_changed: deck.notetypes_changed,
        }),
    }
}

fn media_skip_kind(kind: CoreSkipKind) -> MediaSkipKind {
    match kind {
        CoreSkipKind::Symlink => MediaSkipKind::Symlink,
        CoreSkipKind::Directory => MediaSkipKind::Directory,
        CoreSkipKind::Other => MediaSkipKind::Other,
        CoreSkipKind::NameNotUtf8 => MediaSkipKind::NameNotUtf8,
        CoreSkipKind::Unknown => MediaSkipKind::Unknown,
    }
}

fn model_source(source: &EventModelSource) -> ModelSource {
    match source {
        EventModelSource::Fit => ModelSource::Fit,
        EventModelSource::FrozenFile => ModelSource::FrozenFile,
        EventModelSource::Default => ModelSource::Default,
        EventModelSource::Other(word) => ModelSource::Other(word.clone()),
    }
}

fn anomalies(outlook: &SessionOutlook) -> Vec<SchedulerAnomaly> {
    outlook
        .decision
        .survey
        .anomalies
        .iter()
        .map(|anomaly| SchedulerAnomaly {
            card_id: anomaly.card_id.clone(),
            kind: match anomaly.kind {
                SchedulerAnomalyKind::ReviewAfterNow => AnomalyKind::ReviewAfterNow,
                SchedulerAnomalyKind::ShownAfterNow => AnomalyKind::ShownAfterNow,
            },
            time_ms: anomaly.time_ms,
            now_ms: anomaly.now_ms,
        })
        .collect()
}

/// How many new cards can be shown now when one is asked for, the day's target or not.
fn new_available(session: &mut Session) -> Result<u64, Error> {
    Ok(session
        .peek(SchedulerAsk::New, CoreMinimum::Setting)?
        .decision
        .survey
        .offered_count(SchedulerReason::New) as u64)
}

fn outlook_learners(learners: SchedulerLearners) -> OutlookLearners {
    OutlookLearners {
        on_offer: learners.on_offer as u64,
        waiting: learners.waiting as u64,
        first_at_ms: learners.first_at_ms,
    }
}

fn outlook_intake(intake: SchedulerIntakeState) -> OutlookIntake {
    OutlookIntake {
        study_minutes: intake.study_minutes,
        target_minutes: intake.target_minutes,
        learning_cards: intake.learning_cards as u64,
        learning_minutes: intake.learning_minutes,
        admitted: intake.admitted,
        new_fit: intake.new_fit as u64,
        admits_at_ms: intake.admits_at_ms,
        cheapest_minutes: intake.cheapest_ms.map(|ms| ms as f64 / 60_000.0),
    }
}

fn indicator_level(level: CoreLevel) -> IndicatorLevel {
    match level {
        CoreLevel::WorkNow => IndicatorLevel::WorkNow,
        CoreLevel::GoodTime => IndicatorLevel::GoodTime,
        CoreLevel::TakeItOrLeaveIt => IndicatorLevel::TakeItOrLeaveIt,
        CoreLevel::TimeToBurn => IndicatorLevel::TimeToBurn,
        CoreLevel::Stop => IndicatorLevel::Stop,
        CoreLevel::BelowGood => IndicatorLevel::BelowGood,
    }
}

fn indicator_minimum(minimum: CoreMinimum) -> IndicatorMinimum {
    match minimum {
        CoreMinimum::Setting => IndicatorMinimum::Setting,
        CoreMinimum::Zero => IndicatorMinimum::Zero,
    }
}

fn indicator_reason(reason: &CoreReason) -> IndicatorReason {
    let sum = |sum: CoreReasonSum| IndicatorReasonSum {
        due_minutes: sum.due_minutes,
        cutoff: sum.cutoff,
        early_minutes: sum.early_minutes,
        total_minutes: sum.total_minutes,
    };
    let guessable = |guessable: Option<CoreReasonGuessable>| {
        guessable.map(|guessable| IndicatorReasonGuessable {
            minutes: guessable.minutes,
            raise: guessable.raise.map(|raise| IndicatorReasonRaise {
                level: indicator_level(raise.level),
                cutoff: raise.cutoff,
                minutes: raise.minutes,
            }),
        })
    };
    let new = |new: CoreReasonNew| match new {
        CoreReasonNew::NoneUnseen => IndicatorReasonNew::NoneUnseen,
        CoreReasonNew::TargetZero => IndicatorReasonNew::TargetZero,
        CoreReasonNew::TooDear {
            first_day_minutes,
            target_minutes,
        } => IndicatorReasonNew::TooDear {
            first_day_minutes,
            target_minutes,
        },
        CoreReasonNew::TargetUsed { admits_at_ms } => {
            IndicatorReasonNew::TargetUsed { admits_at_ms }
        }
        CoreReasonNew::Short { minutes } => IndicatorReasonNew::Short { minutes },
    };
    match *reason {
        CoreReason::WorkNow {
            urgent,
            urgent_minutes,
            urgent_minutes_min,
            over_maximum,
            due_minutes,
            maximum_minutes,
        } => IndicatorReason::WorkNow {
            urgent,
            urgent_minutes,
            urgent_minutes_min,
            over_maximum,
            due_minutes,
            maximum_minutes,
        },
        CoreReason::GoodTime {
            minimum,
            minimum_minutes,
            due,
            new_minutes,
            urgent_judged,
            urgent_minutes,
            urgent_minutes_min,
            due_minutes,
            maximum_minutes,
        } => IndicatorReason::GoodTime {
            minimum: indicator_minimum(minimum),
            minimum_minutes,
            due: due.map(sum),
            new_minutes,
            urgent_judged,
            urgent_minutes,
            urgent_minutes_min,
            due_minutes,
            maximum_minutes,
        },
        CoreReason::TakeItOrLeaveIt {
            minimum,
            minimum_minutes,
            reached,
            short,
            new: reason_new,
            guessable: reason_guessable,
        } => IndicatorReason::TakeItOrLeaveIt {
            minimum: indicator_minimum(minimum),
            minimum_minutes,
            reached: sum(reached),
            short: sum(short),
            new: new(reason_new),
            guessable: guessable(reason_guessable),
        },
        CoreReason::TimeToBurn {
            minimum,
            minimum_minutes,
            reached,
            short,
            new: reason_new,
            guessable: reason_guessable,
        } => IndicatorReason::TimeToBurn {
            minimum: indicator_minimum(minimum),
            minimum_minutes,
            reached: sum(reached),
            short: sum(short),
            new: new(reason_new),
            guessable: guessable(reason_guessable),
        },
        CoreReason::Stop {
            minimum,
            minimum_minutes,
            short,
            new: reason_new,
            guessable: reason_guessable,
        } => IndicatorReason::Stop {
            minimum: indicator_minimum(minimum),
            minimum_minutes,
            short: sum(short),
            new: new(reason_new),
            guessable: guessable(reason_guessable),
        },
        CoreReason::BelowGood {
            minimum,
            minimum_minutes,
            short,
            new: reason_new,
        } => IndicatorReason::BelowGood {
            minimum: indicator_minimum(minimum),
            minimum_minutes,
            short: sum(short),
            new: new(reason_new),
        },
    }
}

fn indicator_dto(indicator: &CoreIndicator) -> Result<Indicator, Error> {
    let amounts = &indicator.amounts;
    Ok(Indicator {
        now_ms: indicator.now_ms,
        level: indicator_level(indicator.level),
        reason: indicator_reason(&indicator.reason),
        unfinished: indicator.unfinished.map(|unfinished| IndicatorUnfinished {
            returns_cards: unfinished.returns_cards as u64,
            returns_minutes: unfinished.returns_minutes,
            first_day_cards: unfinished.first_day_cards as u64,
            first_day_minutes: unfinished.first_day_minutes,
        }),
        returning_soon: indicator
            .returning_soon
            .map(|returning| IndicatorReturning {
                cards: returning.cards as u64,
                first_at_ms: returning.first_at_ms,
            }),
        on_offer_cards: indicator.on_offer_cards as u64,
        not_due_cards: indicator.not_due_cards as u64,
        memory_saving_minutes: amounts.memory_saving_minutes,
        memory_saving_cards: indicator.memory_saving_cards as u64,
        amount_min_minutes: indicator.amount_min_minutes,
        amount_max_minutes: indicator.amount_max_minutes,
        minimum: indicator_minimum(indicator.minimum),
        urgent_minutes: amounts.urgent_minutes,
        urgent_cards: indicator.urgent_cards as u64,
        urgent_minutes_min: INDICATOR_URGENT_MINUTES_MIN,
        reference: match indicator.reference {
            CoreReference::Known { u_ref, cards, kind } => IndicatorReference::Known {
                u_ref,
                cards: cards as u64,
                urgent_cutoff: indicator_urgent_cutoff(u_ref, indicator.urgent_reference_multiple),
                over: reference_over(kind),
            },
            CoreReference::Unknown { cards, kind, why } => IndicatorReference::Unknown {
                cards: cards as u64,
                cards_min: INDICATOR_REFERENCE_CARDS_MIN as u64,
                over: reference_over(kind),
                why: match why {
                    CoreReferenceUnknown::TooFew => ReferenceUnknownWhy::TooFew,
                    CoreReferenceUnknown::NotPositive { median } => {
                        ReferenceUnknownWhy::NotPositive { median }
                    }
                },
            },
        },
        new_fit_cards: indicator.new_fit_cards as u64,
        new_fit_minutes: amounts.new_fit_minutes,
        efficiency: indicator_efficiency(indicator)?,
        cost_day_card_days: indicator.cost_day_card_days,
        holdings_cards: indicator.holdings_cards,
        cost_day_share: indicator.cost_day_share(),
        cost_half_cards: indicator.cost_half.cards as u64,
        cost_half_card_ids: indicator.cost_half.card_ids.clone(),
        next_on_offer_ms: indicator.next_on_offer_ms,
        decks: indicator
            .decks
            .iter()
            .map(|deck| IndicatorDeck {
                deck_id: deck.deck_id,
                name: deck.name.clone(),
                cards_left: deck.cards_left as u64,
                introduced_recent: deck.introduced_recent as u64,
                rate_days: INDICATOR_DECK_RATE_DAYS as u64,
                days_left: deck.days_left,
                first_day_minutes: deck.first_day.minutes(),
                first_days: deck.first_day.runs,
                first_day_rough: deck.first_day.rough(),
                held: deck.held.map(|held| match held {
                    CoreDeckHeld::Room {
                        first_day_minutes,
                        room_minutes,
                    } => IndicatorDeckHeld::Room {
                        first_day_minutes,
                        room_minutes,
                    },
                    CoreDeckHeld::Target {
                        first_day_minutes,
                        target_minutes,
                    } => IndicatorDeckHeld::Target {
                        first_day_minutes,
                        target_minutes,
                    },
                }),
            })
            .collect(),
        answer: IndicatorAnswerSeconds {
            recalled: indicator.answer.recalled,
            not_recalled: indicator.answer.not_recalled,
            source: match indicator.answer.source {
                CoreAnswerSource::Measured => AnswerSecondsSource::Measured,
                CoreAnswerSource::Default => AnswerSecondsSource::Default,
            },
            observations_recalled: indicator.answer.observations_recalled as u64,
            observations_not_recalled: indicator.answer.observations_not_recalled as u64,
            observations_min: ANSWER_TIME_OBSERVATIONS_MIN as u64,
        },
        caveat_long_range: indicator.caveat_long_range,
    })
}

fn reference_over(kind: IndicatorReferenceKind) -> ReferenceOver {
    match kind {
        IndicatorReferenceKind::Collection => ReferenceOver::Collection,
        IndicatorReferenceKind::ModelGrid { collection_cards } => ReferenceOver::ModelGrid {
            collection_cards: collection_cards as u64,
            collection_min: INDICATOR_REFERENCE_COLLECTION_MIN as u64,
        },
    }
}

fn band(band: CoreBand) -> IndicatorBand {
    IndicatorBand {
        cutoff: band.cutoff,
        cards: band.cards as u64,
        minutes: band.minutes,
    }
}

/// What changed since the table there was built, in words for Home: the parts of its key that differ, each named once, the parts that only a new version of the app changes named as that.
fn efficiency_stale_text(changes: &[EfficiencyKeyPart]) -> String {
    let mut named: Vec<&str> = Vec::new();
    for change in changes {
        let name = match change {
            EfficiencyKeyPart::ModelFit => "the model",
            EfficiencyKeyPart::RecallThreshold => "the recall threshold",
            EfficiencyKeyPart::ReshowGap => "the re-show gap",
            EfficiencyKeyPart::FsrsRevision
            | EfficiencyKeyPart::Seconds
            | EfficiencyKeyPart::Version
            | EfficiencyKeyPart::Recipe
            | EfficiencyKeyPart::Unknown(_) => "the app's version",
        };
        if !named.contains(&name) {
            named.push(name);
        }
    }
    format!("{} changed since the last estimate", named.join(" and "))
}

/// The model's estimate of the efficiency of work not due, or why there is none, in words where the front end shows a reason; the core's own words for it go to the log when a build starts (`efficiency_build::efficiency_kick_plan`).
fn indicator_efficiency(indicator: &CoreIndicator) -> Result<DtoEfficiency, Error> {
    Ok(match (&indicator.efficiency, indicator.amounts.early) {
        (IndicatorEfficiency::NotReady(not_ready), _) => {
            let (why, detail) = match not_ready {
                EfficiencyNotReady::Absent => (
                    EfficiencyNotReadyWhy::Absent,
                    "none has been made for the model in use".to_string(),
                ),
                EfficiencyNotReady::Stale { changes } => {
                    (EfficiencyNotReadyWhy::Stale, efficiency_stale_text(changes))
                }
                EfficiencyNotReady::Unreadable { .. } => (
                    EfficiencyNotReadyWhy::Unreadable,
                    "the saved estimate cannot be read".to_string(),
                ),
                EfficiencyNotReady::Unsupported {
                    reason: EfficiencyUnsupported::RecallThreshold { threshold },
                } => (
                    EfficiencyNotReadyWhy::Unsupported,
                    format!(
                        "it can be made only at a recall threshold from {:.2} to {:.2}, and yours is {threshold}",
                        EFFICIENCY_RECALL_THRESHOLD_RANGE[0], EFFICIENCY_RECALL_THRESHOLD_RANGE[1]
                    ),
                ),
            };
            DtoEfficiency::NotReady { why, detail }
        }
        (
            IndicatorEfficiency::Unreferenced {
                grid_states,
                kind,
                reason,
            },
            _,
        ) => DtoEfficiency::Unreferenced {
            grid_states: *grid_states as u64,
            over: reference_over(*kind),
            detail: match reason {
                EfficiencyReferenceNone::Empty => {
                    "there are no cards to measure a review at the recall threshold by"
                }
                EfficiencyReferenceNone::MinutesTooFew { .. } => {
                    "a review at the recall threshold changes the time spent too little to measure by"
                }
                EfficiencyReferenceNone::NotPositive { .. } => {
                    "a review at the recall threshold gains no memory, so there is nothing to measure by"
                }
            }
            .to_string(),
        },
        (IndicatorEfficiency::Ready(efficient), Some(early)) => DtoEfficiency::Ready {
            reference: efficient.reference.card_days_per_minute,
            reference_states: efficient.reference.states as u64,
            over: reference_over(efficient.reference_kind),
            grid_states: efficient.grid_states as u64,
            good: band(early.good),
            fair: band(early.fair),
            low: band(early.low),
            guessable: band(early.guessable),
            guessable_common: GuessableCommon {
                share_cards: GUESSABLE_ANSWER_SHARE_MIN.cards,
                share_of: GUESSABLE_ANSWER_SHARE_MIN.of,
                deck_answered_min: GUESSABLE_DECK_CARDS_MIN,
            },
        },
        // The indicator works out the early work exactly when it estimates efficiency.
        (IndicatorEfficiency::Ready(_), None) => {
            return Err(Error::Internal(
                "the indicator estimated efficiency but worked out no early work".to_string(),
            ));
        }
    })
}

/// The indicator of a decision for the scheduler's own choice, which always has one.
fn outlook_indicator(outlook: &SessionOutlook) -> Result<Indicator, Error> {
    outlook
        .indicator
        .as_ref()
        .map(indicator_dto)
        .ok_or_else(|| {
            Error::Internal("the scheduler's own choice came with no indicator".to_string())
        })?
}

fn outlook(outlook: Result<(SessionOutlook, u64), Error>) -> StatusOutlook {
    let outlook = outlook.and_then(|(outlook, new_available)| {
        let indicator = outlook_indicator(&outlook)?;
        Ok((outlook, new_available, indicator))
    });
    let (outlook, new_available, indicator) = match outlook {
        Ok(outlook) => outlook,
        Err(error) => {
            return StatusOutlook::Unavailable {
                error: error.into(),
            };
        }
    };
    let anomalies = anomalies(&outlook);
    let eligible = outlook.eligible as u64;
    let survey = &outlook.decision.survey;
    let cards_excluded = outlook.cards_excluded.len() as u64;
    match outlook.decision.choice {
        SchedulerChoice::Card(_) => StatusOutlook::Ready {
            now_ms: outlook.now_ms,
            eligible,
            ready: survey.ready_count() as u64,
            new_available,
            learners: outlook_learners(survey.learners()),
            intake: outlook_intake(survey.intake),
            returning_next_at_ms: survey.returning_next_at_ms(),
            anomalies,
            cards_excluded,
            indicator,
        },
        SchedulerChoice::Nothing(nothing) => StatusOutlook::Nothing {
            now_ms: outlook.now_ms,
            eligible,
            new_available,
            next_at_ms: nothing.any_at_ms(),
            lapse_returns_pending: nothing.lapse_returns.pending as u64,
            lapse_return_first_at_ms: nothing.lapse_returns.first_at_ms,
            learners: outlook_learners(nothing.learners),
            intake: outlook_intake(nothing.intake),
            anomalies,
            cards_excluded,
            indicator,
        },
    }
}

fn model_due(crossing: ModelCrossing) -> ModelDue {
    match crossing {
        ModelCrossing::AlreadyBelow => ModelDue::AlreadyBelow,
        ModelCrossing::At { elapsed_ms } => ModelDue::After { elapsed_ms },
        ModelCrossing::NotWithin { horizon_ms } => ModelDue::NotWithin { horizon_ms },
    }
}

fn model_kind(kind: ModelFitKind) -> ModelKind {
    match kind {
        ModelFitKind::RecallKeepsFalling => ModelKind::RecallKeepsFalling,
        ModelFitKind::RecallLevelsOff => ModelKind::RecallLevelsOff,
    }
}

/// A kind as the log records it, a word a later version wrote kept as it is.
fn model_kind_event(kind: &EventModelKind) -> ModelKind {
    match kind {
        EventModelKind::RecallKeepsFalling => ModelKind::RecallKeepsFalling,
        EventModelKind::RecallLevelsOff => ModelKind::RecallLevelsOff,
        EventModelKind::Other(word) => ModelKind::Other(word.clone()),
    }
}

fn status_fingerprint(fingerprint: &ModelFingerprint) -> StatusModelFingerprint {
    StatusModelFingerprint {
        recall_after_two_passes: fingerprint.recall_after_two_passes,
        recall_after_ms: MODEL_FINGERPRINT_RECALL_AFTER_MS,
        two_passes_gap_ms: MODEL_FINGERPRINT_TWO_PASSES_GAP_MS,
        kind: model_kind(fingerprint.kind),
        first_good_due: model_due(fingerprint.first_good_due),
        lapse_due: model_due(fingerprint.lapse_due),
        lapse_threshold: MODEL_FINGERPRINT_LAPSE_THRESHOLD,
        reviews_per_day: fingerprint.workload.reviews_per_day,
        workload_days: MODEL_WORKLOAD_DAYS as u64,
        workload_cards: fingerprint.workload.cards as u64,
        workload_cards_unusable: fingerprint.workload.cards_unusable as u64,
        workload_cards_capped: fingerprint.workload.cards_capped as u64,
    }
}

fn status_comparison(
    comparison: Result<SessionModelComparison, String>,
) -> (Option<StatusModelComparison>, Option<String>) {
    match comparison {
        Ok(comparison) => (
            Some(StatusModelComparison {
                fingerprint: status_fingerprint(&comparison.fingerprint),
                kind_changed: comparison.change.kind_changed,
                workload_change_large: comparison.change.workload_change_large,
                first_good_due_change_large: comparison.change.first_good_due_change_large,
                flagged: comparison.change.flagged(),
            }),
            None,
        ),
        Err(problem) => (None, Some(problem)),
    }
}

fn status_model(model: SessionModelStatus) -> StatusModel {
    let payload = model.entry.payload;
    let (fingerprint, fingerprint_problem) = match model.fingerprint {
        Ok(fingerprint) => (Some(status_fingerprint(&fingerprint)), None),
        Err(problem) => (None, Some(problem)),
    };
    StatusModel {
        event_id: model.entry.event_id,
        time_ms: model.entry.time_ms,
        source: model_source(&payload.source),
        frozen_path: payload.frozen_path,
        frozen_condition: payload.frozen_condition,
        data_cutoff_ms: payload.data_cutoff_ms,
        reviews_after_cutoff: model.reviews_after_cutoff,
        seed: payload.seed,
        seed_count: payload.seeds_tried.map(|seeds| seeds.len() as u64),
        loss: payload.loss,
        training_targets: payload.training_targets,
        added_after_analysis: payload.frozen_added_after_analysis,
        automatic: fit_automatic(payload.request.as_ref()),
        chosen_by_kind: payload.chosen == Some(EventModelFitChosen::FirstKind),
        fingerprint,
        fingerprint_problem,
        kept: model.kept.map(|kept| {
            let (comparison, comparison_problem) = status_comparison(kept.comparison);
            let payload = kept.entry.payload;
            StatusModelKept {
                event_id: kept.entry.event_id,
                time_ms: kept.entry.time_ms,
                seed_count: payload.seeds_tried.len() as u64,
                best_seed: payload.best_seed,
                best_loss: payload.best_loss,
                best_kind: model_kind_event(&payload.best_kind),
                incumbent_loss: payload.incumbent_loss,
                incumbent_kind: model_kind_event(&payload.incumbent_kind),
                margin_same_kind: payload.margin_same_kind,
                margin_other_kind: payload.margin_other_kind,
                training_targets: payload.training_targets,
                automatic: fit_automatic(payload.request.as_ref()),
                kind_guard: payload.kept_reason
                    == Some(EventModelFitKeptReason::AutomaticKindGuard),
                comparison,
                comparison_problem,
            }
        }),
        replaced: model.replaced.map(|replaced| {
            let (comparison, comparison_problem) = status_comparison(replaced.comparison);
            StatusModelReplaced {
                event_id: replaced.entry.event_id,
                time_ms: replaced.entry.time_ms,
                source: model_source(&replaced.entry.payload.source),
                comparison,
                comparison_problem,
            }
        }),
    }
}

/// Whether the app started a fit by itself: absent, the event was written before the field existed, when every fit was asked for.
fn fit_automatic(request: Option<&EventModelFitRequest>) -> bool {
    request == Some(&EventModelFitRequest::Automatic)
}

/// Where fitting stands: the app's fit, and the refit rule as the status read it.
fn status_model_fit(refit: SessionModelRefit, run: ModelFitRun) -> StatusModelFit {
    StatusModelFit {
        run,
        since: refit.since.map(|since| ModelFitSince {
            event_id: since.event_id,
            time_ms: since.time_ms,
            fit: since.fit,
        }),
        reviews_since: refit.reviews_since,
        rows_changed_since: refit.rows_changed_since,
        refit_after_reviews: refit.refit_after_reviews,
        due: match refit.due {
            ModelRefitDue::First => ModelFitDue::First,
            ModelRefitDue::Reviews => ModelFitDue::Reviews,
            ModelRefitDue::Imported => ModelFitDue::Imported,
            ModelRefitDue::NotDue => ModelFitDue::NotDue,
            ModelRefitDue::Off => ModelFitDue::Off,
            ModelRefitDue::TooLittle(why) => ModelFitDue::TooLittle {
                detail: why.to_string(),
            },
        },
    }
}

fn status_of(
    status: SessionStatus,
    outlook_now: Result<(SessionOutlook, u64), Error>,
    efficiency_build: EfficiencyBuild,
    model_fit_run: ModelFitRun,
    device_id: &str,
) -> Result<Status, ErrorReport> {
    let mut unsupported: BTreeMap<String, u64> = BTreeMap::new();
    for (_, reason) in &status.unsupported {
        *unsupported.entry(reason.clone()).or_default() += 1;
    }
    let conflicts_kept = status
        .conflicts
        .iter()
        .filter(|conflict| conflict.kind == ConflictKind::Kept)
        .count() as u64;
    Ok(Status {
        anki_import_path_here: status
            .anki_import_here
            .as_ref()
            .map(|entry| entry.payload.source_path.clone()),
        deck_imports_stale: status
            .deck_imports_stale
            .iter()
            .map(|stale| stale.to_string())
            .collect(),
        import_latest: status.import_latest.as_ref().map(|entry| {
            import_summary(
                &entry.event_id,
                entry.time_ms,
                &entry.payload,
                entry.device_id == device_id,
            )
        }),
        media: status.media.map(|media| StatusMedia {
            files: media.present,
            bytes: media.present_bytes,
            referenced: media.referenced,
            missing: media.missing,
            skipped: media
                .skipped
                .into_iter()
                .map(|skipped| MediaSkipped {
                    name: skipped.name,
                    kind: media_skip_kind(skipped.kind),
                })
                .collect(),
        }),
        unsupported: unsupported
            .into_iter()
            .map(|(reason, cards)| StatusUnsupported { reason, cards })
            .collect(),
        conflicts_kept,
        conflicts_dropped: status.conflicts.len() as u64 - conflicts_kept,
        decks: status
            .decks
            .iter()
            .map(|deck| StatusDeck {
                deck_id: deck.deck.id,
                name: deck.deck.name_human(),
                filtered: deck.deck.kind == AnkiDeckKind::Filtered,
                cards: deck.cards,
                suspended: deck.suspended,
                unsupported: deck.unsupported,
                eligible: deck.eligible,
                handed_over_ms: deck.handovers.first().map(|handover| handover.time_ms),
                refreshed_ms: deck
                    .handovers
                    .get(1..)
                    .and_then(|later| later.last())
                    .map(|handover| handover.time_ms),
            })
            .collect(),
        cards_left: status
            .cards_left
            .iter()
            .map(|left| StatusCardLeft {
                card_id: card_id_anki(left.card_id),
                deck_id: left.deck_id,
                to_deck_id: match left.to {
                    CardLeftTo::Deck(deck_id) => Some(deck_id),
                    CardLeftTo::Deleted => None,
                },
            })
            .collect(),
        decks_missing: status.decks_missing,
        model: status.model.map(status_model),
        models_unusable: status
            .models_unusable
            .into_iter()
            .map(|skipped| EventSkipped {
                event_id: skipped.event_id,
                reason: skipped.reason,
            })
            .collect(),
        settings: StatusSettings {
            recall_threshold: status.settings.recall_threshold,
            reshow_gap_ms: status.settings.reshow_gap_ms,
            learning_confirm: learning_confirm_dto(&status.settings.learning_confirm)?,
            amount_min_minutes: status.settings.amount_min_minutes,
            amount_max_minutes: status.settings.amount_max_minutes,
            urgent_reference_multiple: status.settings.urgent_reference_multiple,
            daily_target_minutes: status.settings.daily_target_minutes,
            efficiency_good: status.settings.efficiency_good,
            efficiency_fair: status.settings.efficiency_fair,
            efficiency_low: status.settings.efficiency_low,
            refit_after_reviews: status.settings.refit_after_reviews,
            scheduler_event_id: status.settings.scheduler_event_id,
            indicator_event_id: status.settings.indicator_event_id,
        },
        settings_unusable: status
            .settings_unusable
            .into_iter()
            .map(|skipped| EventSkipped {
                event_id: skipped.event_id,
                reason: skipped.reason,
            })
            .collect(),
        reviews: status.reviews,
        reviews_scripted: status.reviews_scripted,
        cards_excluded: status
            .cards_excluded
            .into_iter()
            .map(|problem| CardProblem {
                card_id: card_id_anki(problem.card_id),
                reason: problem.reason,
            })
            .collect(),
        cards_unreferenced: status
            .cards_unreferenced
            .into_iter()
            .map(|problem| CardProblem {
                card_id: card_id_anki(problem.card_id),
                reason: problem.reason,
            })
            .collect(),
        notices: status
            .notices
            .into_iter()
            .map(|notice| CardNotice {
                card_id: notice.card_id.map(card_id_anki),
                event_id: notice.event_id,
                reason: notice.reason,
            })
            .collect(),
        events_unknown: status.events_unknown,
        events_unreadable: status
            .events_unreadable
            .into_iter()
            .map(|unreadable| EventUnreadable {
                seq: unreadable.seq,
                event_id: unreadable.event_id,
                kind: unreadable.kind,
                reason: unreadable.reason,
            })
            .collect(),
        outlook: outlook(outlook_now),
        efficiency_build,
        model_fit: status_model_fit(status.refit, model_fit_run),
    })
}

/// What a caught panic said.
pub fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|text| text.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".to_string())
}

/// Runs a command's body, turning a panic (a bug) into an internal error the front end shows, so one bug does not take the window's commands down with it.
pub fn guarded<T>(
    state: &AppState,
    work: impl FnOnce(&AppState) -> Result<T, ErrorReport>,
) -> Result<T, ErrorReport> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(state))).unwrap_or_else(|panic| {
        Err(ErrorReport::internal(format!(
            "a bug stopped the command: {}",
            panic_text(&*panic)
        )))
    })
}

/// Reads the status even after a panic poisoned the session's lock: reading changes nothing, and the home screen is where the user learns to restart. The indicator is Home's: read to decide whether to start, against the setting's minimum.
pub fn status(state: &AppState) -> Result<Status, ErrorReport> {
    // An automatic fit that ended lands here, at Home's reading, never in the middle of a sitting; then the reading checks the refit rule, which may start one.
    state.model_fit_finished_store();
    let mut locked = state.lock_recovered();
    let status = locked.session.status()?;
    let device_id = locked.session.store().device_id().to_string();
    let outlook = locked
        .session
        .peek(SchedulerAsk::Next, CoreMinimum::Setting)
        .and_then(|outlook| Ok((outlook, new_available(&mut locked.session)?)));
    drop(locked);
    state.model_fit_kick(&status.refit);
    let efficiency_build = state.efficiency_kick();
    let model_fit_run = state.model_fit_run_dto(
        status
            .model
            .as_ref()
            .map(|model| (model.entry.event_id.as_str(), model.entry.time_ms)),
    );
    status_of(status, outlook, efficiency_build, model_fit_run, &device_id)
}

/// Starts fitting the model on a worker thread, as asked for (`AppState::model_fit_start`); returns where the fitting stands. Home follows it by reading the status.
pub fn model_fit_start(state: &AppState) -> Result<ModelFitRun, ErrorReport> {
    state.model_fit_start()
}

/// Imports the collection at the path given: the slow preparation without the session lock (so reviewing can go on meanwhile), then a short commit under it, then a fresh media snapshot for the scheme. While the import in force is a deck import it is not imported but answered `over-deck-import`, naming that import and how many cards would be dropped, unless the request replaces exactly what such an answer showed. One import of either kind at a time.
pub fn import_run(
    state: &AppState,
    request: ImportRunRequest,
) -> Result<ImportRunOutcome, ErrorReport> {
    let _claim = state.import_claim()?;
    let prepared = anki_import_prepare(state.paths(), Path::new(&request.collection_path))?;
    let mut locked = state.lock()?;
    let replace = match request.replace {
        None => AnkiImportReplace::IfNoDeckImport,
        Some(shown) => AnkiImportReplace::AsShown {
            import_event_id: shown.import_event_id,
            cards_dropped: shown.cards_dropped,
        },
    };
    let imported = match locked.session.anki_import_commit(prepared, replace) {
        Ok(imported) => imported,
        Err(error) => {
            // Not a failure but a question for the user, which Home asks with what it needs to replace exactly this.
            if let Error::User(ErrorUser::AnkiImportOverDeckImport {
                cards_dropped,
                import_event_id,
            }) = &error
            {
                return Ok(ImportRunOutcome::OverDeckImport {
                    import_event_id: import_event_id.clone(),
                    cards_dropped: *cards_dropped,
                    message: error.to_string(),
                });
            }
            return Err(error.into());
        }
    };
    let mut warnings: Vec<String> = imported
        .not_in_force
        .iter()
        .map(|later| later.to_string())
        .collect();
    match locked.session.media_resolver() {
        Ok(resolver) => state.media_resolver_set(resolver),
        Err(error) => warnings.push(format!("the import was recorded, but its media cannot be served until the app restarts: {error}")),
    }
    warnings.extend(state.written(locked, WriteSend::Now));
    // An import can make a fit due (a first one, or Anki's history changed enough); it lands at Home's next reading.
    state.model_fit_kick_automatic();
    Ok(ImportRunOutcome::Imported {
        run: Box::new(ImportRun {
            summary: import_summary(
                &imported.event.event_id,
                imported.event.time_ms,
                &imported.summary,
                true,
            ),
            snapshot: match imported.snapshot {
                SnapshotStored::New => ImportSnapshot::New,
                SnapshotStored::Existing => ImportSnapshot::Existing,
                SnapshotStored::Replaced => ImportSnapshot::Replaced,
            },
            warnings,
        }),
    })
}

fn deck_import_options(remove_missing: bool) -> DeckImportOptions {
    DeckImportOptions {
        remove_missing,
        limits: PackageLimits::DEFAULT,
    }
}

/// The plan for the front end: each deck's fate, and the cards missing from the package as a listing caps them.
fn deck_import_plan(package_path: &str, plan: &CoreDeckImportPlan) -> DeckImportPlan {
    let notetype = |notetype: &CoreDeckImportPlanNotetype| DeckImportPlanNotetype {
        id: notetype.id,
        name: notetype.name.clone(),
        package_name_unused: notetype.package_name_unused.clone(),
        cards_other: notetype.cards_other,
    };
    let (missing, more) = plan.cards_missing_listed();
    DeckImportPlan {
        package_path: package_path.to_string(),
        package_file_name: plan.package_file_name.clone(),
        package_sha256: plan.package_sha256.clone(),
        base_import_event_id: plan.base_import_event_id.clone(),
        remove_missing: plan.remove_missing,
        decks: plan
            .decks
            .iter()
            .map(|deck| DeckImportPlanDeck {
                package_deck_id: deck.package_deck_id,
                deck_id: deck.deck_id,
                name: deck.name.clone(),
                state: match (deck.deck_id, deck.created, deck.handed_over) {
                    (None, _, _) => DeckImportDeckState::NotCreated,
                    (Some(_), true, _) => DeckImportDeckState::Created,
                    (Some(_), false, true) => DeckImportDeckState::HandedOver,
                    (Some(_), false, false) => DeckImportDeckState::NotHandedOver,
                },
            })
            .collect(),
        notetypes_added: plan.notetypes_added.iter().map(notetype).collect(),
        notetypes_changed: plan.notetypes_changed.iter().map(notetype).collect(),
        notes_added: plan.notes_added,
        notes_changed: plan.notes_changed,
        notes_removed: plan.notes_removed,
        cards_added: plan.cards_added,
        cards_removed: plan.cards_removed,
        cards_missing: missing
            .iter()
            .map(|card| DeckImportCardMissing {
                card_id: card_id_anki(card.card_id),
                question: card.question_short(),
            })
            .collect(),
        cards_missing_more: more as u64,
        cards_support_changed: plan.cards_support_changed,
        media_added: plan.media_added,
        revlog_not_imported: plan.revlog_not_imported,
    }
}

/// Plans a deck import of the package at the path given and says what it would do, writing nothing: the import in force is read under the session's lock, the package read and merged into a scratch copy without it.
pub fn deck_import_preview(
    state: &AppState,
    request: DeckImportPreviewRequest,
) -> Result<DeckImportPreview, ErrorReport> {
    let base = state.lock()?.session.store().deck_import_base()?;
    let prepared = deck_import_prepare(
        state.paths(),
        base,
        Path::new(&request.package_path),
        &deck_import_options(request.remove_missing),
    )?;
    let plan = deck_import_plan(&request.package_path, &prepared.plan);
    Ok(if prepared.plan.changes_nothing() {
        DeckImportPreview::Nothing { plan }
    } else {
        DeckImportPreview::Changes { plan }
    })
}

/// Imports the deck package a preview showed, refused unless the package and the import it merges into are still the ones previewed, so that what is imported is what the user saw. The slow part without the session lock, the commit under it (which refuses in turn if another import landed meanwhile), then a fresh media snapshot for the scheme. One import of either kind at a time.
pub fn deck_import_run(
    state: &AppState,
    request: DeckImportRunRequest,
) -> Result<DeckImportRun, ErrorReport> {
    let _claim = state.import_claim()?;
    let changed = || {
        ErrorReport::app(
            ErrorKind::User,
            "deck-import-preview-changed",
            "the collection or the file changed since the preview; look again",
        )
    };
    let base = state.lock()?.session.store().deck_import_base()?;
    if base.import_event_id() != request.base_import_event_id.as_deref() {
        return Err(changed());
    }
    let prepared = deck_import_prepare(
        state.paths(),
        base,
        Path::new(&request.package_path),
        &deck_import_options(request.remove_missing),
    )?;
    if prepared.plan.package_sha256 != request.package_sha256 {
        return Err(changed());
    }
    let plan = deck_import_plan(&request.package_path, &prepared.plan);
    if prepared.plan.changes_nothing() {
        return Ok(DeckImportRun::Nothing { plan });
    }
    let stored = deck_import_store(state.paths(), prepared)?;
    let mut locked = state.lock()?;
    let done = locked.session.deck_import_commit(stored)?;
    let mut warnings: Vec<String> = done
        .imported
        .not_in_force
        .iter()
        .map(|later| later.to_string())
        .collect();
    match locked.session.media_resolver() {
        Ok(resolver) => state.media_resolver_set(resolver),
        Err(error) => warnings.push(format!("the import was recorded, but its media cannot be served until the app restarts: {error}")),
    }
    warnings.extend(state.written(locked, WriteSend::Now));
    // As after an Anki import: a fit may be due now.
    state.model_fit_kick_automatic();
    Ok(DeckImportRun::Imported {
        summary: Box::new(import_summary(
            &done.imported.event.event_id,
            done.imported.event.time_ms,
            &done.imported.summary,
            true,
        )),
        plan,
        warnings,
    })
}

/// Hands a deck over, or refreshes the suspensions of one already handed over.
pub fn deck_handover(
    state: &AppState,
    request: DeckHandoverRequest,
) -> Result<EventWritten, ErrorReport> {
    let mut locked = state.lock()?;
    let outcome = locked.session.deck_handover(request.deck_id)?;
    Ok(written(state, locked, outcome, WriteSend::Now))
}

pub fn settings_set(
    state: &AppState,
    request: SettingsSetRequest,
) -> Result<EventWritten, ErrorReport> {
    let mut locked = state.lock()?;
    let outcome = locked.session.settings_set(&SettingsChange {
        recall_threshold: request.recall_threshold,
        reshow_gap_ms: request.reshow_gap_ms,
        learning_confirm: request.learning_confirm.map(learning_confirm_core),
        amount_min_minutes: request.amount_min_minutes,
        amount_max_minutes: request.amount_max_minutes,
        urgent_reference_multiple: request.urgent_reference_multiple,
        daily_target_minutes: request.daily_target_minutes,
        efficiency_good: request.efficiency_good,
        efficiency_fair: request.efficiency_fair,
        efficiency_low: request.efficiency_low,
        refit_after_reviews: request.refit_after_reviews,
    })?;
    Ok(written(state, locked, outcome, WriteSend::Now))
}

/// The setting in force, for the front end. Settings in force hold only words this version knows (`shuhari_core::settings::Settings::scheduler_check`), so another is a bug.
fn learning_confirm_dto(setting: &EventLearningConfirm) -> Result<LearningConfirm, ErrorReport> {
    match setting {
        EventLearningConfirm::Randomised => Ok(LearningConfirm::Randomised),
        EventLearningConfirm::Fixed1m => Ok(LearningConfirm::Fixed1m),
        EventLearningConfirm::Fixed10m => Ok(LearningConfirm::Fixed10m),
        EventLearningConfirm::Other(word) => Err(ErrorReport::internal(format!(
            "the confirmation setting in force is {word:?}, which this version does not know"
        ))),
    }
}

fn learning_confirm_core(setting: LearningConfirm) -> EventLearningConfirm {
    match setting {
        LearningConfirm::Randomised => EventLearningConfirm::Randomised,
        LearningConfirm::Fixed1m => EventLearningConfirm::Fixed1m,
        LearningConfirm::Fixed10m => EventLearningConfirm::Fixed10m,
    }
}

/// Puts up the card the scheduler picks for `ask`, with how many other new cards can be asked for, so the front end offers "New card" only when one exists.
fn review_present(state: &AppState, ask: SchedulerAsk) -> Result<ReviewNext, ErrorReport> {
    let mut locked = state.lock()?;
    let new_available = new_available(&mut locked.session)?;
    let next = match ask {
        SchedulerAsk::Next => locked.session.review_next()?,
        SchedulerAsk::New => locked.session.review_new()?,
    };
    Ok(match next {
        SessionNext::Nothing(nothing) => ReviewNext::Nothing {
            next_at_ms: nothing.nothing.any_at_ms(),
            new_available,
            lapse_returns_pending: nothing.nothing.lapse_returns.pending as u64,
            lapse_return_first_at_ms: nothing.nothing.lapse_returns.first_at_ms,
            learners: outlook_learners(nothing.nothing.learners),
            intake: outlook_intake(nothing.nothing.intake),
            indicator: indicator_dto(&nothing.indicator)?,
        },
        SessionNext::Presented(presented) => {
            let scheduler = &presented.scheduler;
            let pick = match scheduler.pick.as_str() {
                "review" => ReviewPick::Review,
                "new" => ReviewPick::New,
                other => {
                    return Err(ErrorReport::internal(format!(
                        "the core picked a card of kind {other:?}"
                    )));
                }
            };
            // The cards ready for review as the record counts them, which is how the survey counts them for Home.
            let counts = scheduler.offered_counts.as_ref().ok_or_else(|| {
                ErrorReport::internal("the core recorded no counts of the cards on offer")
            })?;
            let ready = SchedulerReason::ALL
                .into_iter()
                .filter(|reason| reason.ready())
                .map(|reason| counts.count(&reason.into()))
                .sum::<Result<u64, String>>()
                .map_err(ErrorReport::internal)?;
            let reason = match &scheduler.pick_reason {
                Some(EventSchedulerReason::LapseReturn) => ReviewReason::LapseReturn,
                Some(EventSchedulerReason::Learning) => ReviewReason::Learning,
                Some(EventSchedulerReason::LearningConfirm) => ReviewReason::LearningConfirm,
                Some(EventSchedulerReason::LearningFollowup) => ReviewReason::LearningFollowup,
                Some(EventSchedulerReason::Due) => ReviewReason::Due,
                Some(EventSchedulerReason::New) => ReviewReason::New,
                Some(EventSchedulerReason::Early) => ReviewReason::Early,
                Some(EventSchedulerReason::EarlyGuessable) => ReviewReason::EarlyGuessable,
                Some(EventSchedulerReason::EarlyUnestimated) => ReviewReason::EarlyUnestimated,
                other => {
                    return Err(ErrorReport::internal(format!(
                        "the core picked a card for the reason {other:?}"
                    )));
                }
            };
            ReviewNext::Presented {
                card: ReviewCard {
                    card_id: presented.card_id.clone(),
                    question_document: presented.question_document.clone(),
                    question_sounds: sounds(state, &presented.question_sounds),
                    pick,
                    reason,
                    predicted_recall: scheduler.predicted_recall,
                    rank: scheduler.rank,
                    efficiency: scheduler
                        .efficiency
                        .as_ref()
                        .and_then(|efficiency| efficiency.card),
                    ready,
                    user_override: scheduler.user_override,
                    // The new card put up was among those counted.
                    new_available_other: if pick == ReviewPick::New {
                        new_available.saturating_sub(1)
                    } else {
                        new_available
                    },
                    indicator: indicator_dto(&presented.indicator)?,
                },
            }
        }
    })
}

/// The scheduler's own pick: every card that may be shown is on offer, those not yet due after the rest, whatever the indicator reads.
pub fn review_next(state: &AppState) -> Result<ReviewNext, ErrorReport> {
    review_present(state, SchedulerAsk::Next)
}

/// A new card on the user's request, whatever is due.
pub fn review_new(state: &AppState) -> Result<ReviewNext, ErrorReport> {
    review_present(state, SchedulerAsk::New)
}

pub fn review_shown(state: &AppState, request: ReviewShownRequest) -> Result<(), ErrorReport> {
    Ok(state.lock()?.session.review_shown(request.shown_ms)?)
}

pub fn review_reveal(
    state: &AppState,
    request: ReviewRevealRequest,
) -> Result<ReviewAnswer, ErrorReport> {
    let button = match request.button {
        RevealButton::Show => EventRevealButton::Show,
        RevealButton::Stuck => EventRevealButton::Stuck,
    };
    let answer = state.lock()?.session.review_reveal(
        button,
        request.reveal_ms,
        lapses(request.focus_lapses),
    )?;
    Ok(ReviewAnswer {
        answer_document: answer.answer_document,
        answer_sounds: sounds(state, &answer.answer_sounds),
    })
}

pub fn review_grade(
    state: &AppState,
    request: ReviewGradeRequest,
) -> Result<EventWritten, ErrorReport> {
    let grade = grade(request.grade)?;
    let mut locked = state.lock()?;
    let outcome = locked.session.review_grade(
        grade,
        request.guessed,
        request.answer_shown_ms,
        request.answered_ms,
        lapses(request.focus_lapses),
    )?;
    let send = WriteSend::Answer(outcome.event.time_ms);
    Ok(written(state, locked, outcome, send))
}

pub fn review_continue(
    state: &AppState,
    request: ReviewContinueRequest,
) -> Result<EventWritten, ErrorReport> {
    let mut locked = state.lock()?;
    let outcome = locked.session.review_continue(
        request.answer_shown_ms,
        request.continued_ms,
        lapses(request.focus_lapses),
    )?;
    let send = WriteSend::Answer(outcome.event.time_ms);
    Ok(written(state, locked, outcome, send))
}

pub fn review_abandon(
    state: &AppState,
    request: ReviewAbandonRequest,
) -> Result<ReviewAbandoned, ErrorReport> {
    let mut locked = state.lock()?;
    let abandoned = locked
        .session
        .review_abandon(request.answer_shown_ms, lapses(request.focus_lapses))?;
    Ok(match abandoned {
        Some(outcome) => {
            // After a stuck press the abandon writes that press's review, an answer like any other.
            let send = if outcome.event.kind == EventReview::KIND {
                WriteSend::Answer(outcome.event.time_ms)
            } else {
                WriteSend::Sitting
            };
            ReviewAbandoned::Written {
                written: written(state, locked, outcome, send),
            }
        }
        None => ReviewAbandoned::Nothing,
    })
}

pub fn review_previous(state: &AppState) -> Result<ReviewPrevious, ErrorReport> {
    let locked = state.lock()?;
    Ok(match locked.session.review_previous() {
        None => ReviewPrevious::Nothing,
        Some(previous) => ReviewPrevious::Previous {
            previous: ReviewPreviousCard {
                card_id: previous.card_id.clone(),
                question_document: previous.question_document.clone(),
                question_sounds: sounds(state, &previous.question_sounds),
                answer_document: previous.answer_document.clone(),
                answer_sounds: sounds(state, &previous.answer_sounds),
                review_event_id: previous.review_event_id.clone(),
                reveal_button: match &previous.reveal_button {
                    EventRevealButton::Show => RevealButton::Show,
                    EventRevealButton::Stuck => RevealButton::Stuck,
                    EventRevealButton::Other(word) => {
                        return Err(ErrorReport::internal(format!(
                            "the session wrote a review with reveal button {word:?}"
                        )));
                    }
                },
                grade: previous.grade.map(|grade| grade.rating() as u8),
                guessed: previous.guessed,
            },
        },
    })
}

pub fn review_correct(
    state: &AppState,
    request: ReviewCorrectRequest,
) -> Result<EventWritten, ErrorReport> {
    let grade = request.grade.map(grade).transpose()?;
    let mut locked = state.lock()?;
    let outcome =
        locked
            .session
            .review_correct(&request.review_event_id, grade, request.guessed)?;
    Ok(written(state, locked, outcome, WriteSend::Sitting))
}

fn browse_state(state: CardBrowseState) -> BrowseState {
    match state {
        CardBrowseState::Unsupported => BrowseState::Unsupported,
        CardBrowseState::Suspended => BrowseState::Suspended,
        CardBrowseState::Anki => BrowseState::Anki,
        CardBrowseState::New => BrowseState::New,
        CardBrowseState::Reset => BrowseState::Reset,
        CardBrowseState::Learning => BrowseState::Learning,
        CardBrowseState::Relearning => BrowseState::Relearning,
        CardBrowseState::Scheduled { due_at_ms } => BrowseState::Scheduled { due_at_ms },
        CardBrowseState::Unscheduled => BrowseState::Unscheduled,
    }
}

/// How long a search waits before asking again whether another search has finished building the text index.
const BROWSE_CLAIM_WAIT: std::time::Duration = std::time::Duration::from_millis(20);

/// A claim on building the text index (`Session::browse_job`), given back if the build fails or panics, so that searches waiting for it do not wait for ever.
struct BrowseClaim<'a> {
    state: &'a AppState,
    import_event_id: String,
}

impl Drop for BrowseClaim<'_> {
    fn drop(&mut self) {
        // Recovered: the claim is given back even after a panic poisoned the lock.
        self.state
            .lock_recovered()
            .session
            .browse_job_release(&self.import_event_id);
    }
}

/// The cards a search finds. The first search after an import builds the text index off the session's lock (`Session::browse_job`), so that it holds up no other command; the cards' states are worked out under it.
pub fn browse_search(
    state: &AppState,
    request: BrowseSearchRequest,
) -> Result<BrowseFound, ErrorReport> {
    if !(1..=BROWSE_LIMIT_MAX).contains(&request.limit) {
        return Err(ErrorReport::internal(format!(
            "a listing of {} cards is not 1 to {BROWSE_LIMIT_MAX}",
            request.limit
        )));
    }
    let query_chars = request.query.chars().count();
    if query_chars > BROWSE_QUERY_CHARS_MAX as usize {
        return Err(ErrorReport::internal(format!(
            "a query of {query_chars} characters is longer than {BROWSE_QUERY_CHARS_MAX}"
        )));
    }
    loop {
        let job = state.lock()?.session.browse_job()?;
        match job {
            SessionBrowseJob::Ready => break,
            // Another search is building the index: it is waited for, not built twice.
            SessionBrowseJob::Claimed => std::thread::sleep(BROWSE_CLAIM_WAIT),
            SessionBrowseJob::Build(job) => {
                let claim = BrowseClaim {
                    state,
                    import_event_id: job.import_event_id.clone(),
                };
                let built = job.run()?;
                // Not kept when another import came into force meanwhile: the loop goes on to build the index for that one.
                state.lock()?.session.browse_store(built)?;
                // Stored: `browse_store` gave the claim back.
                std::mem::forget(claim);
            }
        }
    }
    let found = state
        .lock()?
        .session
        .browse_search(&request.query, request.limit as usize)?;
    Ok(BrowseFound {
        rows: found
            .rows
            .into_iter()
            .map(|row| BrowseRow {
                card_id: card_id_anki(row.card_id),
                deck: row.deck,
                question: row.question,
                answer: row.answer,
                reviews: row.status.reviews,
                state: browse_state(row.status.state),
            })
            .collect(),
        total: found.total as u64,
    })
}

/// One card in full.
pub fn browse_card(
    state: &AppState,
    request: BrowseCardRequest,
) -> Result<BrowseCard, ErrorReport> {
    let card_id = card_id_anki_parse(&request.card_id).map_err(|reason| {
        ErrorReport::internal(format!("card id {:?}: {reason}", request.card_id))
    })?;
    let detail = state.lock()?.session.browse_card(card_id)?;
    let (sides, unsupported) = match detail.rendered {
        Ok(rendered) => (
            Some(BrowseSides {
                question_document: rendered.question_document,
                answer_document: rendered.answer_document,
                question_sounds: sounds(state, &rendered.question_sounds),
                answer_sounds: sounds(state, &rendered.answer_sounds),
            }),
            None,
        ),
        Err(reason) => (None, Some(reason)),
    };
    let rating = |grade: Option<Grade>| grade.map(|grade| grade.rating() as u8);
    Ok(BrowseCard {
        card_id: card_id_anki(detail.card_id),
        deck: detail.deck,
        notetype: detail.notetype,
        tags: detail.tags,
        fields: detail
            .fields
            .into_iter()
            .map(|field| BrowseField {
                name: field.name,
                text: field.text,
            })
            .collect(),
        sides,
        unsupported,
        reviews: detail.status.reviews,
        state: browse_state(detail.status.state),
        history: detail
            .history
            .into_iter()
            .map(|review| match review.source {
                CardBrowseSource::Anki { kind, role } => BrowseReview::Anki {
                    time_ms: review.time_ms,
                    grade: rating(review.grade),
                    kind,
                    role: match role {
                        HistoryRowRole::Review => BrowseAnkiRole::Review,
                        HistoryRowRole::Cram => BrowseAnkiRole::Cram,
                        HistoryRowRole::Reset => BrowseAnkiRole::Reset,
                        HistoryRowRole::Ungraded => BrowseAnkiRole::Ungraded,
                    },
                },
                CardBrowseSource::Shuhari {
                    stuck,
                    guessed,
                    corrected,
                } => BrowseReview::Shuhari {
                    time_ms: review.time_ms,
                    grade: rating(review.grade),
                    stuck,
                    guessed,
                    corrected,
                },
            })
            .collect(),
        anki_rows_dropped: detail.anki_rows_dropped as u64,
        problem: detail.problem,
        prediction: detail.prediction.map(|prediction| BrowsePrediction {
            recall_now: prediction.recall_now,
            due_at_ms: prediction.due_at_ms,
        }),
    })
}

/// Where syncing stands (`sync_run`), without the session's lock.
pub fn sync_state(state: &AppState) -> Result<SyncState, ErrorReport> {
    Ok(state.sync().state())
}

/// What setting sync up refuses: as the user's to fix when it is a setting (`sync-setup-invalid`, with `account_join`'s words), otherwise the failure it is.
fn sync_setup_failed(error: SyncError) -> ErrorReport {
    match error {
        SyncError::Config { detail } => {
            ErrorReport::app(ErrorKind::User, "sync-setup-invalid", detail)
        }
        error if error.is_bug() => ErrorReport::internal(error.to_string()),
        other => ErrorReport::app(ErrorKind::User, "sync-setup-failed", other.to_string()),
    }
}

/// Sets sync up with a server as `shuhari-cli sync-setup` does (joining the account, `shuhari_sync::account::account_join`), in place of any settings there were, and starts a round. Settings no server could take are refused at once, with `account_join`'s words; the join itself runs on a thread of its own (`sync_run::SyncStarter::account_join_start`), which Home follows in `SyncState::account`.
pub fn sync_setup(state: &AppState, request: SyncSetupRequest) -> Result<SyncState, ErrorReport> {
    sync_withheld_refuse(state)?;
    let password = Zeroizing::new(request.password);
    let setup_code = request
        .setup_code
        .map(Zeroizing::new)
        .filter(|code| !code.trim().is_empty());
    // In `account_join`'s order, so that the first thing wrong is the one said.
    let server_url = sync_server_url_check(&request.server_url).map_err(sync_setup_failed)?;
    sync_user_check(&request.user).map_err(sync_setup_failed)?;
    if password.is_empty() {
        return Err(sync_setup_failed(SyncError::Config {
            detail: SYNC_PASSWORD_EMPTY.to_string(),
        }));
    }
    if setup_code.is_some() {
        account_password_check(&password).map_err(sync_setup_failed)?;
    }
    state
        .sync()
        .account_join_start(server_url, request.user, password, setup_code);
    Ok(state.sync().state())
}

/// Refuses a step on the account in an app that does not sync: its store is often a copy of one set up to sync, whose settings would reach the real account (`SyncOff`).
fn sync_withheld_refuse(state: &AppState) -> Result<(), ErrorReport> {
    match state.sync().off() {
        None => Ok(()),
        Some(off) => Err(ErrorReport::app(
            ErrorKind::User,
            "sync-off",
            format!("this app does not sync ({off:?}), so it does not reach the account either"),
        )),
    }
}

/// `account_join`'s words for an empty password, which it does not export; a test holds them to its.
const SYNC_PASSWORD_EMPTY: &str = "the password is empty";

/// Gives the account a new password, as `shuhari-cli sync-password` does (`shuhari_sync::account::account_password_change`), on a thread of its own (`sync_run::SyncStarter::password_change_start`). A password too short, sync not set up or withheld, or the server no longer taking this device, is refused at once.
pub fn sync_password_change(
    state: &AppState,
    request: SyncPasswordChangeRequest,
) -> Result<SyncState, ErrorReport> {
    sync_withheld_refuse(state)?;
    let password = Zeroizing::new(request.new_password);
    account_password_check(&password).map_err(|error| {
        ErrorReport::app(ErrorKind::User, "sync-password-invalid", error.to_string())
    })?;
    sync_config_read(state.paths())
        .map_err(|error| ErrorReport::app(ErrorKind::User, "sync-not-set-up", error.to_string()))?;
    // A device the server no longer takes may hold a key that is no longer the account's, which a password change would put back over the account's.
    if state.sync().state().password_needed {
        return Err(ErrorReport::app(
            ErrorKind::User,
            "sync-password-needed",
            "the server no longer takes this device: enter the password again before changing it"
                .to_string(),
        ));
    }
    state.sync().password_change_start(password);
    Ok(state.sync().state())
}

/// Removes the sync settings; the store and every event in it stay, and so does what the server holds.
pub fn sync_forget(state: &AppState) -> Result<SyncState, ErrorReport> {
    state
        .sync()
        .settings_forget()
        .map_err(|error| ErrorReport::internal(error.to_string()))?;
    Ok(state.sync().state())
}

/// Asks for a round when sync is set up (`sync_run::SyncStarter::round_start`): Home asks for one each time it is shown, and so does the Sync now button.
pub fn sync_now(state: &AppState) -> Result<SyncState, ErrorReport> {
    state.sync().round_start();
    Ok(state.sync().state())
}

/// Asks for this store's events to be sent when sync is set up: the page asks for it as it goes to the background. The app asks for one itself after each write it makes (`app_state::written_after`).
pub fn sync_push(state: &AppState) -> Result<SyncState, ErrorReport> {
    state.sync().push_start();
    Ok(state.sync().state())
}

/// What the app does as it exits: takes down a card left up (the front end abandons it first, with its focus lapses; this catches one it could not) and backs the log up. Returns a line for each thing done or failed, for the log.
pub fn close(state: &AppState) -> Vec<String> {
    let mut lines = Vec::new();
    // Even after a panic poisoned the lock: taking the card down and backing up is still the best that can be done, and each is one whole append or copy.
    let mut locked = state.lock_recovered();
    match locked.session.review_abandon(None, Vec::new()) {
        Ok(Some(outcome)) => lines.push(format!(
            "at close: the card left up was taken down ({} event {})",
            outcome.event.kind, outcome.event.event_id
        )),
        Ok(None) => {}
        Err(error) => lines.push(format!(
            "at close: taking down the card left up failed: {error}"
        )),
    }
    match locked.session.store().backup_if_grown() {
        Ok(Some(path)) => lines.push(format!(
            "at close: backed up the event log to {}",
            path.display()
        )),
        Ok(None) => {}
        Err(error) => lines.push(format!(
            "at close: backing up the event log failed: {error}"
        )),
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fit_with_no_request_on_record_reads_as_asked_for() {
        assert!(!fit_automatic(None));
        assert!(!fit_automatic(Some(&EventModelFitRequest::Asked)));
        assert!(fit_automatic(Some(&EventModelFitRequest::Automatic)));
    }

    #[test]
    fn every_reason_goes_to_the_front_end_field_for_field() {
        use shuhari_core::indicator::IndicatorReasonRaise as CoreReasonRaise;
        // Every figure distinct, so a field read into another shows.
        let core_sum = |base: f64| CoreReasonSum {
            due_minutes: base + 0.1,
            cutoff: base + 0.2,
            early_minutes: base + 0.3,
            total_minutes: base + 0.4,
        };
        let sum = |base: f64| IndicatorReasonSum {
            due_minutes: base + 0.1,
            cutoff: base + 0.2,
            early_minutes: base + 0.3,
            total_minutes: base + 0.4,
        };
        let core_guessable = |base: f64| {
            Some(CoreReasonGuessable {
                minutes: base + 0.5,
                raise: Some(CoreReasonRaise {
                    level: CoreLevel::GoodTime,
                    cutoff: base + 0.6,
                    minutes: base + 0.7,
                }),
            })
        };
        let guessable = |base: f64| {
            Some(IndicatorReasonGuessable {
                minutes: base + 0.5,
                raise: Some(IndicatorReasonRaise {
                    level: IndicatorLevel::GoodTime,
                    cutoff: base + 0.6,
                    minutes: base + 0.7,
                }),
            })
        };
        let cases = [
            (
                CoreReason::WorkNow {
                    urgent: true,
                    urgent_minutes: 1.0,
                    urgent_minutes_min: 2.0,
                    over_maximum: false,
                    due_minutes: 3.0,
                    maximum_minutes: 4.0,
                },
                IndicatorReason::WorkNow {
                    urgent: true,
                    urgent_minutes: 1.0,
                    urgent_minutes_min: 2.0,
                    over_maximum: false,
                    due_minutes: 3.0,
                    maximum_minutes: 4.0,
                },
            ),
            (
                CoreReason::GoodTime {
                    minimum: CoreMinimum::Zero,
                    minimum_minutes: 1.0,
                    due: Some(core_sum(10.0)),
                    new_minutes: Some(2.0),
                    urgent_judged: false,
                    urgent_minutes: 3.0,
                    urgent_minutes_min: 4.0,
                    due_minutes: 5.0,
                    maximum_minutes: 6.0,
                },
                IndicatorReason::GoodTime {
                    minimum: IndicatorMinimum::Zero,
                    minimum_minutes: 1.0,
                    due: Some(sum(10.0)),
                    new_minutes: Some(2.0),
                    urgent_judged: false,
                    urgent_minutes: 3.0,
                    urgent_minutes_min: 4.0,
                    due_minutes: 5.0,
                    maximum_minutes: 6.0,
                },
            ),
            (
                CoreReason::TakeItOrLeaveIt {
                    minimum: CoreMinimum::Setting,
                    minimum_minutes: 1.0,
                    reached: core_sum(10.0),
                    short: core_sum(20.0),
                    new: CoreReasonNew::TargetUsed {
                        admits_at_ms: Some(7),
                    },
                    guessable: core_guessable(30.0),
                },
                IndicatorReason::TakeItOrLeaveIt {
                    minimum: IndicatorMinimum::Setting,
                    minimum_minutes: 1.0,
                    reached: sum(10.0),
                    short: sum(20.0),
                    new: IndicatorReasonNew::TargetUsed {
                        admits_at_ms: Some(7),
                    },
                    guessable: guessable(30.0),
                },
            ),
            (
                CoreReason::TimeToBurn {
                    minimum: CoreMinimum::Setting,
                    minimum_minutes: 2.0,
                    reached: core_sum(40.0),
                    short: core_sum(50.0),
                    new: CoreReasonNew::Short { minutes: 8.0 },
                    guessable: core_guessable(60.0),
                },
                IndicatorReason::TimeToBurn {
                    minimum: IndicatorMinimum::Setting,
                    minimum_minutes: 2.0,
                    reached: sum(40.0),
                    short: sum(50.0),
                    new: IndicatorReasonNew::Short { minutes: 8.0 },
                    guessable: guessable(60.0),
                },
            ),
            (
                CoreReason::Stop {
                    minimum: CoreMinimum::Zero,
                    minimum_minutes: 3.0,
                    short: core_sum(70.0),
                    new: CoreReasonNew::TargetZero,
                    guessable: core_guessable(80.0),
                },
                IndicatorReason::Stop {
                    minimum: IndicatorMinimum::Zero,
                    minimum_minutes: 3.0,
                    short: sum(70.0),
                    new: IndicatorReasonNew::TargetZero,
                    guessable: guessable(80.0),
                },
            ),
            (
                CoreReason::BelowGood {
                    minimum: CoreMinimum::Setting,
                    minimum_minutes: 4.0,
                    short: core_sum(90.0),
                    new: CoreReasonNew::NoneUnseen,
                },
                IndicatorReason::BelowGood {
                    minimum: IndicatorMinimum::Setting,
                    minimum_minutes: 4.0,
                    short: sum(90.0),
                    new: IndicatorReasonNew::NoneUnseen,
                },
            ),
        ];
        for (core, dto) in cases {
            assert_eq!(indicator_reason(&core), dto, "{core:?}");
        }
    }
}
