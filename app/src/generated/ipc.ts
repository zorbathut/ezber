// Generated from the Rust DTOs in app/src-tauri (src/generate.rs); do not edit. Regenerate with `SHUHARI_GENERATE=1 cargo test -p shuhari-app generated`.

/**
 * Where the expected answer seconds come from: the owner's medians, or a default with too few answers.
 */
export type AnswerSecondsSource = "measured" | "default";

/**
 * Facts about the running app that the front end needs at start.
 */
export type AppInfo = { version: string, 
/**
 * The data directory in use.
 */
data_dir: string, 
/**
 * The Anki collection to suggest when nothing has been imported yet: the Flatpak install's first profile.
 */
collection_path_default?: string, 
/**
 * Whether this is a development build.
 */
debug: boolean, 
/**
 * The self-drive script to run (development builds only).
 */
selfdrive?: string, 
/**
 * Problems found at start that did not stop it.
 */
warnings: Array<string>, };

/**
 * What the history makes of an Anki row.
 */
export type BrowseAnkiRole = "review" | "cram" | "reset" | "ungraded";

/**
 * One card in full.
 */
export type BrowseCard = { card_id: string, deck: string, 
/**
 * Absent when the note type is not in the collection.
 */
notetype?: string, tags: Array<string>, fields: Array<BrowseField>, 
/**
 * Absent when Shuhari cannot show the card; `unsupported` says why.
 */
sides?: BrowseSides, unsupported?: string, reviews: number, state: BrowseState, 
/**
 * The history the model is given, by time.
 */
history: Array<BrowseReview>, 
/**
 * Anki rows after the card's handover that are not reviews, left out of the history.
 */
anki_rows_dropped: number, 
/**
 * Why the card's history cannot be used, if it cannot.
 */
problem?: string, 
/**
 * Absent with no model in use, or for a card Shuhari does not schedule or has no history.
 */
prediction?: BrowsePrediction, };

export type BrowseCardRequest = { 
/**
 * As `anki:<id>`.
 */
card_id: string, };

/**
 * A note field, its markup removed.
 */
export type BrowseField = { 
/**
 * Absent when the note type is not in the collection.
 */
name?: string, text: string, };

/**
 * The cards listed, and how many match, those beyond the limit included.
 */
export type BrowseFound = { rows: Array<BrowseRow>, total: number, };

/**
 * What the model says of a card now.
 */
export type BrowsePrediction = { recall_now: number, 
/**
 * When recall falls below the threshold; absent when not within the model's horizon.
 */
due_at_ms?: number, };

/**
 * One entry of a card's history.
 */
export type BrowseReview = { "source": "anki", time_ms: number, grade?: 1 | 2 | 3 | 4, kind: number, role: BrowseAnkiRole, } | { "source": "shuhari", time_ms: number, grade?: 1 | 2 | 3 | 4, stuck: boolean, guessed: boolean, corrected: boolean, };

/**
 * One listed card. The question and answer are plain text, cut to 200 characters.
 */
export type BrowseRow = { card_id: string, deck: string, question: string, answer: string, 
/**
 * Its Anki reviews and Shuhari reviews.
 */
reviews: number, state: BrowseState, };

/**
 * The cards to list: those matching every word of `query` (case aside) in their question, answer, fields, tags or deck name; every card for an empty query.
 */
export type BrowseSearchRequest = { 
/**
 * At most `BROWSE_QUERY_CHARS_MAX` characters.
 */
query: string, 
/**
 * At most this many, 1 to `BROWSE_LIMIT_MAX`.
 */
limit: number, };

/**
 * A card's two sides as the review screen shows them.
 */
export type BrowseSides = { 
/**
 * Complete documents for the sandboxed card frame.
 */
question_document: string, answer_document: string, question_sounds: Array<MediaSound>, 
/**
 * Leaving out the question's.
 */
answer_sounds: Array<MediaSound>, };

/**
 * A card's state in the listing (`card_browse::CardBrowseState`).
 */
export type BrowseState = { "kind": "unsupported" } | { "kind": "suspended" } | { "kind": "anki" } | { "kind": "new" } | { "kind": "reset" } | { "kind": "learning" } | { "kind": "relearning" } | { "kind": "scheduled", due_at_ms?: number, } | { "kind": "unscheduled" };

/**
 * A review event left out of the histories.
 */
export type CardNotice = { card_id?: string, event_id: string, reason: string, };

export type CardProblem = { card_id: string, reason: string, };

export type DeckHandoverRequest = { deck_id: number, };

/**
 * A card of a merged deck that the package does not hold.
 */
export type DeckImportCardMissing = { card_id: string, 
/**
 * Its question as short plain text.
 */
question: string, };

/**
 * Where a package deck goes.
 */
export type DeckImportDeckState = "created" | "handed-over" | "not-handed-over" | "not-created";

/**
 * What a deck import does or would do, as the core planned it.
 */
export type DeckImportPlan = { 
/**
 * The package's path, as the request gave it.
 */
package_path: string, package_file_name: string, package_sha256: string, 
/**
 * The import merged into; absent when the store has none.
 */
base_import_event_id?: string, remove_missing: boolean, decks: Array<DeckImportPlanDeck>, notetypes_added: Array<DeckImportPlanNotetype>, notetypes_changed: Array<DeckImportPlanNotetype>, notes_added: number, notes_changed: number, notes_removed: number, cards_added: number, cards_removed: number, 
/**
 * The first of the cards missing from the package, by id; removed with `remove_missing`, kept otherwise.
 */
cards_missing: Array<DeckImportCardMissing>, 
/**
 * How many more are missing than listed.
 */
cards_missing_more: number, 
/**
 * Cards outside the package that change between shown and not shown, because a note type was replaced.
 */
cards_support_changed: number, media_added: number, 
/**
 * The package's own review log rows, which a deck import does not import.
 */
revlog_not_imported: number, };

export type DeckImportPlanDeck = { package_deck_id: number, 
/**
 * The collection's deck it maps to; absent for one not created.
 */
deck_id?: number, name: string, state: DeckImportDeckState, };

export type DeckImportPlanNotetype = { id: number, 
/**
 * Its name in the merged collection.
 */
name: string, 
/**
 * The package's name for it, when another note type has that name and so it is not used.
 */
package_name_unused?: string, 
/**
 * Cards of the collection outside the package that use it.
 */
cards_other: number, };

/**
 * A preview of a deck import: nothing was written.
 */
export type DeckImportPreview = { "kind": "changes", plan: DeckImportPlan, } | { "kind": "nothing", plan: DeckImportPlan, };

export type DeckImportPreviewRequest = { 
/**
 * The deck package, an `.apkg` file.
 */
package_path: string, 
/**
 * Remove the cards of the merged decks that the package does not hold.
 */
remove_missing: boolean, };

export type DeckImportRun = { "kind": "imported", summary: ImportSummary, plan: DeckImportPlan, warnings: Array<string>, } | { "kind": "nothing", plan: DeckImportPlan, };

/**
 * A deck import to run, with what identifies the preview it was shown as: it is refused when the package or the import it merges into is no longer the one previewed.
 */
export type DeckImportRunRequest = { package_path: string, remove_missing: boolean, 
/**
 * The previewed package's SHA-256.
 */
package_sha256: string, 
/**
 * The import the preview merged into; absent when the store had none.
 */
base_import_event_id?: string, };

/**
 * The deck package the user picked in the system's file dialog.
 */
export type DeckPackageChosen = { "kind": "chosen", path: string, } | { "kind": "cancelled" };

/**
 * The app's building of the efficiency table for the model and settings in use, which it starts by itself whenever the table is missing, stale or unreadable (`efficiency_build`).
 */
export type EfficiencyBuild = { "kind": "idle" } | { "kind": "running" } | { "kind": "failed" };

/**
 * Why the efficiency table for the model and settings in use is not ready (`shuhari_core::efficiency::EfficiencyNotReady`).
 */
export type EfficiencyNotReadyWhy = "absent" | "stale" | "unreadable" | "unsupported";

/**
 * Whether an error is the user's to act on (`user`), a review step the session was not ready for (`transition`: the front end out of step with the core), or a bug (`internal`).
 */
export type ErrorKind = "user" | "transition" | "internal";

/**
 * A failed command, as the front end receives it. `code` is stable; `message` is for people.
 */
export type ErrorReport = { kind: ErrorKind, code: string, message: string, };

/**
 * An event of the log this version skips, and why.
 */
export type EventSkipped = { event_id: string, reason: string, };

export type EventUnreadable = { seq: number, event_id: string, kind: string, reason: string, };

/**
 * An event an action appended. `warnings` are problems after the write (the session's state not following it, a backup that failed): the event stands, but the user is told.
 */
export type EventWritten = { event_id: string, kind: string, time_ms: number, warnings: Array<string>, };

/**
 * A time the window lost focus (or was hidden) while a card was up, front-end clock; `regained_ms` absent when focus had not come back by the step that reports it.
 */
export type FocusLapse = { lost_ms: number, regained_ms?: number, };

/**
 * When a card's answer is common in its deck, one of the conditions of the guessable kind (`shuhari_core::guessable::GuessableShare::common`): on at least `share_cards` in every `share_of` of the deck's cards with an answer, in a deck of at least `deck_answered_min` of them.
 */
export type GuessableCommon = { share_cards: number, share_of: number, deck_answered_min: number, };

/**
 * What an `over-deck-import` answer showed.
 */
export type ImportReplaceShown = { import_event_id: string, cards_dropped: number, };

export type ImportRun = { summary: ImportSummary, snapshot: ImportSnapshot, warnings: Array<string>, };

/**
 * What importing an Anki collection did.
 */
export type ImportRunOutcome = { "kind": "imported", run: ImportRun, } | { "kind": "over-deck-import", import_event_id: string, cards_dropped: number, message: string, };

export type ImportRunRequest = { 
/**
 * The collection file, e.g. `…/Anki2/User 1/collection.anki2`.
 */
collection_path: string, 
/**
 * Replace everything as an `over-deck-import` answer showed it: the import is then refused (`anki-import-replace-changed`) unless the import in force and the cards it would drop are still those. Absent, an import over a deck import is answered `over-deck-import`.
 */
replace?: ImportReplaceShown, };

/**
 * What became of the collection's file: stored as a new snapshot, identical to one already stored, or replacing a damaged copy.
 */
export type ImportSnapshot = "new" | "existing" | "replaced";

/**
 * One import as its event recorded it. The media and later fields are absent from imports made by versions that did not record them.
 */
export type ImportSummary = { event_id: string, 
/**
 * Whether this device made the import; one made on another device names a collection path of that device.
 */
made_here: boolean, time_ms: number, source_path: string, snapshot_sha256: string, rows_cards: number, rows_notes: number, rows_revlog: number, revlog_new: number, revlog_changed: number, revlog_vanished: number, revlog_reappeared: number, media_dir?: string, media_dir_present?: boolean, media_files?: number, media_referenced?: number, media_missing?: number, media_skipped?: number, media_stored_new?: number, cards_unsupported?: number, conflicts_kept?: number, conflicts_dropped?: number, handover_cards_left?: number, handover_decks_missing?: number, 
/**
 * Present for a deck import: `source_path` is then the package's path, and the media are the earlier import's with the package's added.
 */
deck_import?: ImportSummaryDeck, };

/**
 * What a deck import recorded beside what every import does.
 */
export type ImportSummaryDeck = { package_file_name: string, remove_missing: boolean, 
/**
 * Decks it created (and so handed over).
 */
decks_created: number, notes_added: number, notes_changed: number, notes_removed: number, cards_added: number, cards_removed: number, notetypes_added: number, notetypes_changed: number, };

/**
 * What the usefulness indicator says for the scheduler's own choice now (`shuhari_core::indicator::Indicator`), with the numbers behind it. Minutes are of work at the expected minutes per card; rates are card-days per minute.
 */
export type Indicator = { now_ms: number, level: IndicatorLevel, 
/**
 * Why the level is what it is and not the one above.
 */
reason: IndicatorReason, 
/**
 * Shown beside the level, whatever it is.
 */
unfinished?: IndicatorUnfinished, 
/**
 * Shown beside whatever level applies.
 */
returning_soon?: IndicatorReturning, 
/**
 * The cards on offer for the scheduler's own choice that are due, returning or new.
 */
on_offer_cards: number, 
/**
 * The cards on offer for the scheduler's own choice that are not yet due, which it offers after all of those.
 */
not_due_cards: number, memory_saving_minutes: number, memory_saving_cards: number, 
/**
 * The setting's minimum, whatever `minimum` says the level was read against.
 */
amount_min_minutes: number, amount_max_minutes: number, minimum: IndicatorMinimum, urgent_minutes: number, urgent_cards: number, 
/**
 * At least this much urgent work makes it time to work now.
 */
urgent_minutes_min: number, reference: IndicatorReference, 
/**
 * New cards the day's target admits now, at a new card's first-day minutes each.
 */
new_fit_cards: number, new_fit_minutes: number, 
/**
 * The model's estimate of the efficiency of work not due, which tells the three lowest levels apart; or why there is none.
 */
efficiency: IndicatorEfficiency, 
/**
 * Card-days lost by waiting one more day, and what is held in cards' worth (recall now summed over every card with a memory); the share is absent when nothing is held.
 */
cost_day_card_days: number, holdings_cards: number, cost_day_share?: number, 
/**
 * The fewest cards carrying half of that cost, and the first of them.
 */
cost_half_cards: number, cost_half_card_ids: Array<string>, 
/**
 * When the next reviewed card not on offer now comes on offer, due or not; absent if none waits for a time.
 */
next_on_offer_ms?: number, 
/**
 * Handed-over decks with cards not yet seen, by deck id.
 */
decks: Array<IndicatorDeck>, answer: IndicatorAnswerSeconds, 
/**
 * A due card on offer has been due for more than a week: the cost of the backlog rests on long-range predictions the history cannot confirm.
 */
caveat_long_range: boolean, };

export type IndicatorAnswerSeconds = { recalled: number, not_recalled: number, source: AnswerSecondsSource, observations_recalled: number, observations_not_recalled: number, 
/**
 * Fewer observations than this, and the default is used.
 */
observations_min: number, };

/**
 * Cards not due of one kind at or above an efficiency cut-off, and their expected minutes (`shuhari_core::indicator::IndicatorBand`).
 */
export type IndicatorBand = { cutoff: number, cards: number, minutes: number, };

/**
 * A deck's cards not yet seen, how long they last at the last `rate_days` days' intake (absent when none were introduced then), and what its new card costs on its first day.
 */
export type IndicatorDeck = { deck_id: number, name: string, cards_left: number, introduced_recent: number, rate_days: number, days_left?: number, 
/**
 * What a new card of the deck costs on its first day, in minutes (`deck_cost::DeckCost`), the first days (learning runs) that rests on (none: the collection's figure), and whether they are few enough that it is a rough estimate.
 */
first_day_minutes: number, first_days: number, first_day_rough: boolean, 
/**
 * Why its new cards out of their re-show gap do not come by themselves, when that is their own first day's cost (`shuhari_core::indicator::IndicatorDeckHeld`).
 */
held?: IndicatorDeckHeld, };

/**
 * A deck's first day costing more than the room the target leaves now, or than the whole target.
 */
export type IndicatorDeckHeld = { "kind": "room", first_day_minutes: number, room_minutes: number, } | { "kind": "target", first_day_minutes: number, target_minutes: number, };

/**
 * The model's estimate of the efficiency of work not due (`shuhari_core::indicator::IndicatorEfficiency`).
 */
export type IndicatorEfficiency = { "kind": "not-ready", why: EfficiencyNotReadyWhy, detail: string, } | { "kind": "unreferenced", grid_states: number, over: ReferenceOver, detail: string, } | { "kind": "ready", reference: number, reference_states: number, over: ReferenceOver, grid_states: number, good: IndicatorBand, fair: IndicatorBand, low: IndicatorBand, guessable: IndicatorBand, guessable_common: GuessableCommon, };

/**
 * The usefulness indicator's level (`shuhari_core::indicator::IndicatorLevel`): the owner's five, and `below-good` while the three lowest cannot be told apart (the efficiency of work not due is not estimated). A closed set: the core computes it now.
 */
export type IndicatorLevel = "work-now" | "good-time" | "take-it-or-leave-it" | "time-to-burn" | "stop" | "below-good";

/**
 * The minimum amount of work a level below work now was read against (`shuhari_core::indicator::IndicatorMinimum`): the setting's (`Indicator::amount_min_minutes`), to decide whether to start, as Home reads it; or none, while reviewing, as each card and the nothing-due screen carry it. A closed set: the core computes it now.
 */
export type IndicatorMinimum = "setting" | "zero";

/**
 * Why the level is what it is and not the one above (`shuhari_core::indicator::IndicatorReason`), with the numbers the rule read; the core decides every case, and the front end only puts it in words. `minimum_minutes` is the minimum in force (0 while reviewing, as `minimum` says). `guessable` is the early work left out at `short`'s cut-off as it could be answered by guessing, when there is any.
 */
export type IndicatorReason = { "kind": "work-now", urgent: boolean, urgent_minutes: number, urgent_minutes_min: number, over_maximum: boolean, due_minutes: number, maximum_minutes: number, } | { "kind": "good-time", minimum: IndicatorMinimum, minimum_minutes: number, due?: IndicatorReasonSum, new_minutes?: number, urgent_judged: boolean, urgent_minutes: number, urgent_minutes_min: number, due_minutes: number, maximum_minutes: number, } | { "kind": "take-it-or-leave-it", minimum: IndicatorMinimum, minimum_minutes: number, reached: IndicatorReasonSum, short: IndicatorReasonSum, new: IndicatorReasonNew, guessable?: IndicatorReasonGuessable, } | { "kind": "time-to-burn", minimum: IndicatorMinimum, minimum_minutes: number, reached: IndicatorReasonSum, short: IndicatorReasonSum, new: IndicatorReasonNew, guessable?: IndicatorReasonGuessable, } | { "kind": "stop", minimum: IndicatorMinimum, minimum_minutes: number, short: IndicatorReasonSum, new: IndicatorReasonNew, guessable?: IndicatorReasonGuessable, } | { "kind": "below-good", minimum: IndicatorMinimum, minimum_minutes: number, short: IndicatorReasonSum, new: IndicatorReasonNew, };

/**
 * Early work of the guessable kind left out at the cut-off a reason below a good time says fell short (`minutes`), and the level counting the guessable kind would give, when higher (`shuhari_core::indicator::IndicatorReasonGuessable`).
 */
export type IndicatorReasonGuessable = { minutes: number, raise?: IndicatorReasonRaise, };

/**
 * Why new cards do not make a good time, below one (`shuhari_core::indicator::IndicatorReasonNew`): no unseen card on offer, a daily target of 0, the cheapest new card's first day more than the whole target, the target used (new cards again at `admits_at_ms` if no more study comes; absent when the target leaves no room for one even then), or the new cards that fit (perhaps none) falling short of the minimum.
 */
export type IndicatorReasonNew = { "kind": "none-unseen" } | { "kind": "target-zero" } | { "kind": "too-dear", first_day_minutes: number, target_minutes: number, } | { "kind": "target-used", admits_at_ms?: number, } | { "kind": "short", minutes: number, };

/**
 * The level counting the guessable kind would give, the cut-off it would be reached at, and the guessable minutes there (`shuhari_core::indicator::IndicatorReasonRaise`).
 */
export type IndicatorReasonRaise = { level: IndicatorLevel, cutoff: number, minutes: number, };

/**
 * Due work and early work at a cut-off, against the minimum in force (`shuhari_core::indicator::IndicatorReasonSum`): `total_minutes` is the sum the rule read, to be shown beside the minimum. With no efficiency estimate there is no early work.
 */
export type IndicatorReasonSum = { due_minutes: number, cutoff: number, early_minutes: number, total_minutes: number, };

/**
 * The reference rate the urgent cut-off is a multiple of: the median over `cards` cards (or grid states, as `over` says), with the cut-off it gives (the rate at or above which a due card is urgent), or unknown and why.
 */
export type IndicatorReference = { "kind": "known", u_ref: number, cards: number, urgent_cutoff: number, over: ReferenceOver, } | { "kind": "unknown", cards: number, cards_min: number, over: ReferenceOver, why: ReferenceUnknownWhy, };

/**
 * Returning cards waiting (lapse returns, re-shows, confirmations), and when the first comes back.
 */
export type IndicatorReturning = { cards: number, first_at_ms: number, };

/**
 * Cards left unfinished (`shuhari_core::indicator::IndicatorUnfinished`), shown beside the level: lapse returns on offer, failed earlier and due back, and cards in their first day, each with its minutes.
 */
export type IndicatorUnfinished = { returns_cards: number, returns_minutes: number, first_day_cards: number, first_day_minutes: number, };

/**
 * How a new card's confirmation delay is chosen (`shuhari_core::event::EventLearningConfirm`): randomised per card, or fixed at a minute or ten. A closed set: the settings in force hold only words this version knows.
 */
export type LearningConfirm = "randomised" | "1m" | "10m";

/**
 * Why a media folder entry was not stored. `unknown` is a kind a later version recorded; the manifest reader does not keep its word.
 */
export type MediaSkipKind = "symlink" | "directory" | "other" | "name-not-utf8" | "unknown";

export type MediaSkipped = { name: string, kind: MediaSkipKind, };

/**
 * A media file to play, by name, with the URL the media scheme serves it at.
 */
export type MediaSound = { name: string, url: string, };

/**
 * When a made-up card's recall falls below a threshold, as time after its last review.
 */
export type ModelDue = { "kind": "already-below" } | { "kind": "after", elapsed_ms: number, } | { "kind": "not-within", horizon_ms: number, };

/**
 * Whether the app fits the model by itself now, and why.
 */
export type ModelFitDue = { "kind": "first" } | { "kind": "reviews" } | { "kind": "imported" } | { "kind": "not-due" } | { "kind": "off" } | { "kind": "too-little", detail: string, };

/**
 * The model in use in place of an adopted fit: its event, and when its writer's clock stamped it.
 */
export type ModelFitInUseInstead = { event_id: string, time_ms: number, };

/**
 * What a recorded fit did: made a new fit the model in use, or kept it, because no fit was better by the margin, or because an automatic refit does not switch to the kind whose recall levels off.
 */
export type ModelFitOutcome = "adopted" | "kept-margin" | "kept-kind-guard";

/**
 * The app's fitting of the model (`model_fit_run`), since it started: in memory only, so after a restart it is idle whatever the last fit did (the log's own record of it is in `StatusModel`).
 */
export type ModelFitRun = { "kind": "idle" } | { "kind": "running", request: ModelFitRunRequest, seeds_done?: number, seeds_total?: number, } | { "kind": "failed", message: string, } | { "kind": "done", outcome: ModelFitOutcome, time_ms: number, in_use_instead?: ModelFitInUseInstead, };

/**
 * Who asked for a fit.
 */
export type ModelFitRunRequest = "asked" | "automatic";

export type ModelFitSince = { event_id: string, time_ms: number, 
/**
 * A fit attempt, not a frozen file or the defaults loaded.
 */
fit: boolean, };

/**
 * Which of the two kinds of fit a model is, named for what it predicts (see `shuhari_core::model_fingerprint::ModelFitKind`). `other` carries a word a later version wrote in the log; a kind this version works out is never `other`.
 */
export type ModelKind = "recall-keeps-falling" | "recall-levels-off" | { "other": string };

/**
 * Where the model's parameters came from. `other` carries a word a later version wrote, as the log keeps it.
 */
export type ModelSource = "fit" | "frozen-file" | "default" | { "other": string };

/**
 * The day's target and what holds new cards back (`shuhari_core::scheduler::SchedulerIntakeState`): study minutes in the last 24 hours (every showing, those of cards not yet due included, which the intake does not count: this is not the figure that holds new cards back), the minutes the cards in their first day still cost, whether new cards come by themselves, how many fit, and when they come again if not now.
 */
export type OutlookIntake = { study_minutes: number, target_minutes: number, learning_cards: number, learning_minutes: number, admitted: boolean, new_fit: number, admits_at_ms?: number, 
/**
 * What the cheapest first day among the new cards out of their re-show gap costs; absent with none.
 */
cheapest_minutes?: number, };

/**
 * Learners not yet reviewed (`shuhari_core::scheduler::SchedulerLearners`): re-shows, confirmations and follow-ups on offer, re-shows and confirmations waiting, and the earliest moment one is on offer.
 */
export type OutlookLearners = { on_offer: number, waiting: number, first_at_ms?: number, };

/**
 * What a reference (the reference rate of urgency, or the reference minute of efficiency) was taken over (`shuhari_core::indicator::IndicatorReferenceKind`): the collection's cards, or the efficiency table's grid states, the model's own, when the collection had only `collection_cards` (fewer than `collection_min`).
 */
export type ReferenceOver = { "kind": "collection" } | { "kind": "model-grid", collection_cards: number, collection_min: number, };

/**
 * Why there is no reference rate (`shuhari_core::indicator::IndicatorReferenceUnknown`).
 */
export type ReferenceUnknownWhy = { "kind": "too-few" } | { "kind": "not-positive", median: number, };

/**
 * "Show answer" (an unaided attempt) or "I'm stuck".
 */
export type RevealButton = "show" | "stuck";

export type ReviewAbandonRequest = { 
/**
 * When the answer frame had loaded, if the answer is up and had loaded.
 */
answer_shown_ms?: number, focus_lapses: Array<FocusLapse>, };

/**
 * What abandoning wrote: a `review-abandoned` (or, after a stuck press, the stuck review), or nothing when no card was up.
 */
export type ReviewAbandoned = { "kind": "written", written: EventWritten, } | { "kind": "nothing" };

export type ReviewAnswer = { answer_document: string, 
/**
 * The answer's sounds, leaving out the question's.
 */
answer_sounds: Array<MediaSound>, };

/**
 * A card put up: its question side, and what the decision was.
 */
export type ReviewCard = { card_id: string, 
/**
 * A complete document for the sandboxed card frame's `srcdoc`.
 */
question_document: string, question_sounds: Array<MediaSound>, pick: ReviewPick, reason: ReviewReason, 
/**
 * Absent for a new card; `rank` is absent too for every card not picked as due.
 */
predicted_recall?: number, rank?: number, 
/**
 * Its efficiency, the model's estimate, for a card not yet due that has one: relative to a review at the recall threshold.
 */
efficiency?: number, 
/**
 * Cards ready for review at the decision: lapse returns, learners and due cards on offer, as Home counts them.
 */
ready: number, 
/**
 * Whether the user's request chose the card: a new card asked for.
 */
user_override: boolean, 
/**
 * New cards other than this one that could be shown now.
 */
new_available_other: number, 
/**
 * What the usefulness indicator said for the scheduler's own choice at the decision.
 */
indicator: Indicator, };

export type ReviewContinueRequest = { answer_shown_ms: number, 
/**
 * When the user moved on, Unix ms.
 */
continued_ms: number, focus_lapses: Array<FocusLapse>, };

/**
 * A new grade, a new guess mark, or both, for a review; what is left out stays as it was.
 */
export type ReviewCorrectRequest = { review_event_id: string, grade?: 1 | 2 | 3 | 4, guessed?: boolean, };

export type ReviewGradeRequest = { 
/**
 * 1 (Again) to 4 (Easy).
 */
grade: 1 | 2 | 3 | 4, 
/**
 * When the answer frame had loaded, Unix ms.
 */
answer_shown_ms: number, 
/**
 * When the grade was given, Unix ms.
 */
answered_ms: number, 
/**
 * Whether the user marked the grade as a guess.
 */
guessed: boolean, focus_lapses: Array<FocusLapse>, };

export type ReviewNext = { "kind": "presented", card: ReviewCard, } | { "kind": "nothing", next_at_ms?: number, new_available: number, lapse_returns_pending: number, lapse_return_first_at_ms?: number, learners: OutlookLearners, intake: OutlookIntake, indicator: Indicator, };

/**
 * Whether the scheduler picked a card to review or a new one.
 */
export type ReviewPick = "review" | "new";

/**
 * The previous card, or nothing before the session's first review (in particular after a restart).
 */
export type ReviewPrevious = { "kind": "previous", previous: ReviewPreviousCard, } | { "kind": "nothing" };

/**
 * The last card this session reviewed, to show again for an undo.
 */
export type ReviewPreviousCard = { card_id: string, question_document: string, question_sounds: Array<MediaSound>, answer_document: string, answer_sounds: Array<MediaSound>, 
/**
 * The review event a correction refers to.
 */
review_event_id: string, 
/**
 * What was pressed to reveal it.
 */
reveal_button: RevealButton, 
/**
 * The grade in force for it (a correction's, if it has been corrected this session); absent for a stuck press not corrected. Grading a stuck press replaces it for scheduling.
 */
grade?: 1 | 2 | 3 | 4, 
/**
 * The guess mark in force for it, likewise; a stuck press is never one.
 */
guessed: boolean, };

/**
 * Why the card was picked. A closed set: the scheduler computes it now, so no word from the log reaches it.
 */
export type ReviewReason = "lapse-return" | "learning" | "learning-confirm" | "learning-followup" | "due" | "new" | "early" | "early-guessable" | "early-unestimated";

export type ReviewRevealRequest = { button: RevealButton, 
/**
 * When the button was pressed, Unix ms.
 */
reveal_ms: number, 
/**
 * Focus lapses since the previous step.
 */
focus_lapses: Array<FocusLapse>, };

export type ReviewShownRequest = { 
/**
 * When the question frame's load event fired (one animation frame later, so it is on screen), Unix ms. The load event comes after the frame's images, so on an image card the time to think starts when the card is complete; the front end ignores a reveal pressed before it, by design.
 */
shown_ms: number, };

/**
 * A card time after the moment of a decision: a clock that stepped back, or a device with a wrong clock.
 */
export type SchedulerAnomaly = { card_id: string, kind: SchedulerAnomalyKind, time_ms: number, now_ms: number, };

/**
 * Which card time was after the decision. A closed set: the scheduler computes it now, so no word from the log reaches it.
 */
export type SchedulerAnomalyKind = "review-after-now" | "shown-after-now";

export type SelfdriveCloseRequest = { 
/**
 * Whether the script failed; the app then exits with status 1.
 */
failed: boolean, };

export type SelfdriveSnapshotRequest = { 
/**
 * The PNG's file name stem: letters, digits, `-` and `_`.
 */
name: string, };

/**
 * The window's inner size, in logical pixels, for a script to see the page as on a phone.
 */
export type SelfdriveWindowSizeRequest = { width: number, height: number, };

/**
 * New settings; a value left out keeps its current one.
 */
export type SettingsSetRequest = { recall_threshold?: number, reshow_gap_ms?: number, learning_confirm?: LearningConfirm, amount_min_minutes?: number, amount_max_minutes?: number, urgent_reference_multiple?: number, daily_target_minutes?: number, efficiency_good?: number, efficiency_fair?: number, efficiency_low?: number, refit_after_reviews?: number, };

/**
 * Everything the home screen shows.
 */
export type Status = { 
/**
 * The import in force, of either kind.
 */
import_latest?: ImportSummary, 
/**
 * The collection file of the latest import of an Anki collection (not a deck package) this device made.
 */
anki_import_path_here?: string, 
/**
 * Deck imports merged into another collection than the one in force just before them, each as the core words it.
 */
deck_imports_stale: Array<string>, media?: StatusMedia, 
/**
 * Cards of the latest import Shuhari cannot render, counted by reason, sorted by reason.
 */
unsupported: Array<StatusUnsupported>, conflicts_kept: number, conflicts_dropped: number, decks: Array<StatusDeck>, cards_left: Array<StatusCardLeft>, decks_missing: Array<number>, model?: StatusModel, models_unusable: Array<EventSkipped>, settings: StatusSettings, settings_unusable: Array<EventSkipped>, reviews: number, reviews_scripted: number, cards_excluded: Array<CardProblem>, 
/**
 * Cards scheduled but left out of the indicator's reference rate: their value when they next come due cannot be worked out.
 */
cards_unreferenced: Array<CardProblem>, notices: Array<CardNotice>, events_unknown: number, events_unreadable: Array<EventUnreadable>, outlook: StatusOutlook, 
/**
 * Where the app's building of the efficiency table stands.
 */
efficiency_build: EfficiencyBuild, 
/**
 * Where fitting the model stands: the app's fit under way or last ended, and the rule for fitting by itself.
 */
model_fit: StatusModelFit, };

export type StatusCardLeft = { card_id: string, deck_id: number, 
/**
 * The deck it is in now; absent when it is no longer in the collection.
 */
to_deck_id?: number, };

export type StatusDeck = { deck_id: number, 
/**
 * As Anki shows it, components joined by `::`.
 */
name: string, filtered: boolean, cards: number, 
/**
 * Suspended in Anki now.
 */
suspended: number, unsupported: number, 
/**
 * Cards Shuhari schedules; 0 unless handed over.
 */
eligible: number, 
/**
 * When the deck was first handed over.
 */
handed_over_ms?: number, 
/**
 * When its suspensions were last refreshed, if they have been since the handover.
 */
refreshed_ms?: number, };

/**
 * The latest import's media, from its manifest.
 */
export type StatusMedia = { files: number, bytes: number, 
/**
 * Absent when the manifest does not say (format 1).
 */
referenced?: number, missing: Array<string>, skipped: Array<MediaSkipped>, };

export type StatusModel = { event_id: string, time_ms: number, source: ModelSource, frozen_path?: string, frozen_condition?: string, data_cutoff_ms?: number, 
/**
 * Reviews answered after its data cutoff, stuck presses and guesses included.
 */
reviews_after_cutoff: number, 
/**
 * The training seed; of several tried, the one chosen. Absent for the defaults.
 */
seed?: number, 
/**
 * How many seeds were tried, and the chosen fit's mean log loss over the reviews it was trained on; absent where the source does not say (and for the defaults, which were not trained).
 */
seed_count?: number, loss?: number, training_targets?: number, 
/**
 * For a frozen file made after its snapshot had been analysed: the file's reason, so that it is not taken for a pre-registered check.
 */
added_after_analysis?: string, 
/**
 * For a fit: whether the app started it by itself, and whether, as an automatic first fit, it was chosen as the lowest loss of the kind whose recall keeps falling rather than the lowest of all (`shuhari_core::model_source::model_fit_choose`).
 */
automatic: boolean, chosen_by_kind: boolean, 
/**
 * What the model says about fixed histories and the eligible cards; absent, with `fingerprint_problem` saying why, if it gives a fixed history no memory state.
 */
fingerprint?: StatusModelFingerprint, fingerprint_problem?: string, 
/**
 * The latest refit that kept this model, if one has since it was adopted.
 */
kept?: StatusModelKept, 
/**
 * The model this one replaced, if a usable one was in use before it.
 */
replaced?: StatusModelReplaced, };

/**
 * Another model's fingerprint over the same cards, and what is large enough to point out in the change between it and the model in use.
 */
export type StatusModelComparison = { fingerprint: StatusModelFingerprint, kind_changed: boolean, workload_change_large: boolean, first_good_due_change_large: boolean, 
/**
 * Any of the three.
 */
flagged: boolean, };

/**
 * A model's fingerprint (see `shuhari_core::model_fingerprint`).
 */
export type StatusModelFingerprint = { 
/**
 * Predicted recall `recall_after_ms` after the second of two passes `two_passes_gap_ms` apart, and the kind of fit read off it.
 */
recall_after_two_passes: number, recall_after_ms: number, two_passes_gap_ms: number, kind: ModelKind, 
/**
 * When a card passed on first sight falls below the settings' recall threshold.
 */
first_good_due: ModelDue, 
/**
 * When a made-up mature card that lapses falls below `lapse_threshold` after the lapse.
 */
lapse_due: ModelDue, lapse_threshold: number, 
/**
 * Reviews a day projected over the next `workload_days` days for the `workload_cards` eligible cards with a history, assuming every review is passed: for comparing models, not a forecast. `workload_cards_unusable` are cards the model gives no memory state; `workload_cards_capped` are counted only up to the cap.
 */
reviews_per_day: number, workload_days: number, workload_cards: number, workload_cards_unusable: number, workload_cards_capped: number, };

/**
 * Fitting the model: what the app's fitting is doing, and where the model stands against the rule for fitting it automatically (`shuhari_core::model_source::model_refit_due`).
 */
export type StatusModelFit = { run: ModelFitRun, 
/**
 * The last fit attempt, an attempt that kept the model in use included, or the model's load if there was none since; absent when the log has neither.
 */
since?: ModelFitSince, 
/**
 * Reviews it has not seen, and rows of Anki's history imports changed since.
 */
reviews_since: number, rows_changed_since: number, refit_after_reviews: number, due: ModelFitDue, };

/**
 * A refit that kept the model in use: no fit beat it, on the same reviews, by the margin for their kinds.
 */
export type StatusModelKept = { event_id: string, time_ms: number, seed_count: number, best_seed: number, best_loss: number, best_kind: ModelKind, incumbent_loss: number, incumbent_kind: ModelKind, margin_same_kind: number, margin_other_kind: number, training_targets: number, 
/**
 * Whether the app started the refit by itself, and whether it kept the model in use only because an automatic refit never switches from the kind whose recall keeps falling to the one that levels off (`shuhari_core::model_source::model_fit_choose`).
 */
automatic: boolean, kind_guard: boolean, 
/**
 * The best fit compared with the model in use (from the model in use to it); absent, with `comparison_problem` saying why, if it cannot be.
 */
comparison?: StatusModelComparison, comparison_problem?: string, };

/**
 * The model the model in use replaced.
 */
export type StatusModelReplaced = { event_id: string, time_ms: number, source: ModelSource, 
/**
 * It compared with the model in use (from it to the model in use); absent, with `comparison_problem` saying why, if it cannot be.
 */
comparison?: StatusModelComparison, comparison_problem?: string, };

/**
 * What the scheduler would do now.
 */
export type StatusOutlook = { "kind": "unavailable", error: ErrorReport, } | { "kind": "ready", now_ms: number, eligible: number, ready: number, new_available: number, learners: OutlookLearners, intake: OutlookIntake, 
/**
 * When the next returning card not yet on offer comes (a learner, a confirmation, a follow-up, a lapse return): Home reads the status again then.
 */
returning_next_at_ms?: number, anomalies: Array<SchedulerAnomaly>, cards_excluded: number, indicator: Indicator, } | { "kind": "nothing", now_ms: number, eligible: number, new_available: number, next_at_ms?: number, lapse_returns_pending: number, lapse_return_first_at_ms?: number, learners: OutlookLearners, intake: OutlookIntake, anomalies: Array<SchedulerAnomaly>, cards_excluded: number, indicator: Indicator, };

export type StatusSettings = { recall_threshold: number, reshow_gap_ms: number, learning_confirm: LearningConfirm, 
/**
 * The usefulness indicator's settings (see `shuhari_core::settings::Settings`).
 */
amount_min_minutes: number, amount_max_minutes: number, 
/**
 * A multiple of the indicator's reference rate, not a rate.
 */
urgent_reference_multiple: number, daily_target_minutes: number, efficiency_good: number, efficiency_fair: number, efficiency_low: number, 
/**
 * How many reviews the last fit attempt has not seen make the app refit the model by itself; 0 for no refits, though a first fit is still made while no fitted model is in use.
 */
refit_after_reviews: number, 
/**
 * The settings events the scheduler's and the indicator's values come from; absent for the defaults.
 */
scheduler_event_id?: string, indicator_event_id?: string, };

export type StatusUnsupported = { reason: string, cards: number, };

/**
 * A step on the account: joining it, or changing its password. `bug`: the failure is a bug, not something the user can act on.
 */
export type SyncAccount = { "kind": "joining" } | { "kind": "joined", joined: SyncJoined, } | { "kind": "join-failed", message: string, bug: boolean, } | { "kind": "password-changing" } | { "kind": "password-changed" } | { "kind": "password-change-failed", message: string, bug: boolean, };

/**
 * The device's sync settings (`sync.json` beside the store).
 */
export type SyncConfigState = { "kind": "none" } | { "kind": "set-up", server_url: string, user: string, unencrypted: boolean, } | { "kind": "unusable", message: string, };

/**
 * What a round moved.
 */
export type SyncCounts = { sent: number, 
/**
 * Events new to this store.
 */
received: number, files_up: number, files_down: number, };

export type SyncFailed = { time_ms: number, message: string, };

export type SyncFileKind = "snapshot" | "manifest" | "media";

export type SyncImportStopped = { event_id: string, file_kind: SyncFileKind, name: string, };

/**
 * How the device joined the account (`shuhari_sync::account::AccountJoined`).
 */
export type SyncJoined = "set-up" | "signed-in" | "signed-in-code-refused";

/**
 * How the last round ended. `finished`: the store holds every event the server held (its media may still be coming: `SyncState::round`); `interrupted`: a card went up while it took events in, which is normal, and the next round resumes; `failed`.
 */
export type SyncLast = { "kind": "finished", time_ms: number, counts: SyncCounts, } | { "kind": "interrupted", time_ms: number, counts: SyncCounts, } | { "kind": "failed", time_ms: number, message: string, 
/**
 * Receiving stopped at an import whose snapshot or media list neither this device nor the server holds.
 */
import_stopped?: SyncImportStopped, };

export type SyncMediaHere = { here: number, wanted: number, };

/**
 * Why an app does not sync. `development-build`: a development build syncs only when `SHUHARI_SYNC_ALLOW=1` allows it for the run, as its data directory is often a copy of a store set up to sync, with that store's settings and device id; `selfdrive-script`: a self-drive script other than `sync`; `selfdrive-store-set-up`: the `sync` script on a store already set up to sync, where it sets sync up itself.
 */
export type SyncOff = "development-build" | "selfdrive-script" | "selfdrive-store-set-up";

/**
 * A new password for the account, as the user typed it (twice, compared on Home); checked as `shuhari-cli sync-password` checks it (`shuhari_sync::account::account_password_change`).
 */
export type SyncPasswordChangeRequest = { new_password: string, };

/**
 * How far the round under way is: exchanging events, or fetching the media the cards reference once the events are in.
 */
export type SyncRoundPhase = "exchanging" | "media";

/**
 * The settings to sync with a server, as the user typed them; checked and used as `shuhari-cli sync-setup` uses them (`shuhari_sync::account::account_join`).
 */
export type SyncSetupRequest = { server_url: string, user: string, password: string, 
/**
 * The account's setup code, which only its first device gives.
 */
setup_code?: string, };

/**
 * Where this device's sync stands: its settings (never the password, the setup code, `auth` or the account's key), what is under way, and what the last round did. Not part of `Status`, which can fail on a broken store while sync is the way to repair it.
 */
export type SyncState = { config: SyncConfigState, 
/**
 * Why this app does not sync, set up or not; absent when it does.
 */
off?: SyncOff, 
/**
 * The round under way, and how far it is; absent when none is.
 */
round?: SyncRoundPhase, 
/**
 * When the round under way started, so that one stuck on a connection that went quiet shows as such.
 */
round_since_ms?: number, 
/**
 * Whether this store's events are being sent on their own (after an answer or another write, or as the app went to the background), not as part of a round.
 */
pushing: boolean, 
/**
 * The last round since the app started.
 */
last?: SyncLast, 
/**
 * When a round last took in everything the server held, since the app started: kept when a later round fails.
 */
finished_ms?: number, 
/**
 * The last sending on its own, if it failed and no round or sending has finished since.
 */
push_failed?: SyncFailed, 
/**
 * The media the latest import's cards reference, as the last round that fetched them left them.
 */
media?: SyncMediaHere, 
/**
 * What the last round that exchanged events noticed, and the records the rounds under these settings passed over.
 */
warnings: Array<SyncWarning>, 
/**
 * Events of kinds this version does not know, as the last round that exchanged events counted them: a later version wrote them on another device.
 */
events_unknown: number, 
/**
 * Goes up each time a round has taken events in or ended, so that Home reads the status again when it changes.
 */
generation: number, 
/**
 * Joining the account (setting sync up, or the password entered again) or changing its password: under way, or how the last one ended, since the app started.
 */
account?: SyncAccount, 
/**
 * The server refused this device's credentials, or its key is no longer the account's (the password was changed or the account set up again elsewhere): no round or sending starts until the password is entered again.
 */
password_needed: boolean, };

/**
 * Something a round noticed that did not stop it. A file is named by its kind and its name (its SHA-256).
 */
export type SyncWarning = { "kind": "clock-skew", local_ms: number, server_ms: number, } | { "kind": "file-too-large", file_kind: SyncFileKind, name: string, bytes: number, } | { "kind": "file-damaged", file_kind: SyncFileKind, name: string, detail: string, } | { "kind": "file-refused", file_kind: SyncFileKind, name: string, detail: string, } | { "kind": "file-lacking", file_kind: SyncFileKind, name: string, } | { "kind": "media-absent", count: number, } | { "kind": "media-damaged", count: number, } | { "kind": "media-failed", message: string, } | { "kind": "media-unserved", message: string, } | { "kind": "records-unreadable", count: number, } | { "kind": "records-newer", count: number, } | { "kind": "deck-import-stale", message: string, };

/** Every command, with the type of its `request` argument (null for one that takes none) and of its response. */
export type Commands = {
  app_info: { request: null; response: AppInfo };
  status: { request: null; response: Status };
  review_next: { request: null; response: ReviewNext };
  review_new: { request: null; response: ReviewNext };
  review_previous: { request: null; response: ReviewPrevious };
  model_fit_start: { request: null; response: ModelFitRun };
  sync_state: { request: null; response: SyncState };
  sync_forget: { request: null; response: SyncState };
  sync_now: { request: null; response: SyncState };
  sync_push: { request: null; response: SyncState };
  import_run: { request: ImportRunRequest; response: ImportRunOutcome };
  deck_import_preview: { request: DeckImportPreviewRequest; response: DeckImportPreview };
  deck_import_run: { request: DeckImportRunRequest; response: DeckImportRun };
  deck_handover: { request: DeckHandoverRequest; response: EventWritten };
  settings_set: { request: SettingsSetRequest; response: EventWritten };
  review_shown: { request: ReviewShownRequest; response: null };
  review_reveal: { request: ReviewRevealRequest; response: ReviewAnswer };
  review_grade: { request: ReviewGradeRequest; response: EventWritten };
  review_continue: { request: ReviewContinueRequest; response: EventWritten };
  review_abandon: { request: ReviewAbandonRequest; response: ReviewAbandoned };
  review_correct: { request: ReviewCorrectRequest; response: EventWritten };
  sync_setup: { request: SyncSetupRequest; response: SyncState };
  sync_password_change: { request: SyncPasswordChangeRequest; response: SyncState };
  browse_search: { request: BrowseSearchRequest; response: BrowseFound };
  browse_card: { request: BrowseCardRequest; response: BrowseCard };
  deck_package_choose: { request: null; response: DeckPackageChosen };
  selfdrive_snapshot: { request: SelfdriveSnapshotRequest; response: null };
  selfdrive_close: { request: SelfdriveCloseRequest; response: null };
  selfdrive_window_size: { request: SelfdriveWindowSizeRequest; response: null };
};

export type CommandName = keyof Commands;

export const COMMAND_NAMES: readonly CommandName[] = [
  "app_info",
  "status",
  "review_next",
  "review_new",
  "review_previous",
  "model_fit_start",
  "sync_state",
  "sync_forget",
  "sync_now",
  "sync_push",
  "import_run",
  "deck_import_preview",
  "deck_import_run",
  "deck_handover",
  "settings_set",
  "review_shown",
  "review_reveal",
  "review_grade",
  "review_continue",
  "review_abandon",
  "review_correct",
  "sync_setup",
  "sync_password_change",
  "browse_search",
  "browse_card",
  "deck_package_choose",
  "selfdrive_snapshot",
  "selfdrive_close",
  "selfdrive_window_size",
];
