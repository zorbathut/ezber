# Shuhari design: the ideal memory-learning program

The project was called Ezber until 2026-12-01 (section 23); names from before then survive in history, in the frozen test stores and where old data is still read.

Compiled 2026-11-10 from design discussion and revised after a hostile review the same day. This is a statement of what we would ideally build and why, not a build plan. Nothing here is implemented.

Each claim carries an evidence label:

- **[solid]** — source code or a paper read directly while writing this.
- **[secondhand]** — known from a summary in `corpus/papers/*/README.md`, or from the reviewer's reading of the paper or notebook. Read the source before relying on it.
- **[guess]** — plausible reasoning with no direct evidence yet.
- **[measured]** — a result of our own backtest, summarised in section 10.

Papers are cited by author and year; the indexes in `corpus/papers/*/README.md` give the files. Apart from the index files under `corpus/` in this repository, paths beginning `corpus/` or `personal/` are in the reference tree, `../shuhari-reference/`, which is outside it (see `CLAUDE.md`).

## 1. What the user should experience

1. The program says how useful it would be to study right now.
2. When you study, it hands you the best next thing, mixing reviews and new cards, until you decide to stop. There is no daily quota.
3. It has the fewest settings that can express your goals, and those settings do not overlap. Everything else is fitted from history or observed from behaviour.

**Where the real gains probably are.** Continuous time, the absence of a quota, and a much richer record of each review. The efficiency gain from elaborate value-based ranking over a simple rule is probably small and is unproven: Khajah, Lindsey & Mozer 2014 found that reviewing the material whose predicted strength is closest to a threshold comes reasonably close to the best schedule, with the caveat that it needs an accurate model (**[solid]**, passages only), and the FSRS-based stochastic-shortest-path scheduler "struggles to outperform high fixed desired retention" (`corpus/src/open-spaced-repetition/SSP-MMC-FSRS/README.md:187`, **[solid]**). The scoring design in section 4 must beat a threshold rule in simulation before it is built.

## 2. Time is continuous

**What Anki does. [solid]**

- A review card's due date is a whole day number (`corpus/src/anki/rslib/src/scheduler/answering/review.rs:20`).
- For fitting, the gap between two reviews is the difference of their day numbers, counted back from the day rollover (`corpus/src/anki/rslib/src/scheduler/fsrs/params.rs:488-491`, `543-544`). This is not a floor of elapsed time: two minutes across the rollover count as one day, and 23 hours inside one Anki day count as zero. For someone whose sessions straddle the rollover, as a non-24-hour sleeper's will, this is the concrete harm.
- FSRS-6 rounds the gap to whole days whatever it is given (`corpus/src/open-spaced-repetition/fsrs-rs/src/model_v6.rs:97`) and uses a same-day formula that ignores the size of the gap (`:70`).

**What we want.**

- **Real timestamps and real-valued intervals.** The model must distinguish 2.1 days from 2.8 days.
- **"Due" is a query, not a stored date.** Each card has a predicted recall probability at any moment; what to show is decided from that. Ebisu (`corpus/src/ebisu`) works this way, ranking by predicted recall with no schedule. **[solid]** It is a weak predictor on the srs-benchmark, so it is a precedent for the interface, not the model. **[secondhand]**
- **No day boundary in the core.** Anything day-shaped is optional policy on top.

**Consequences.**

- **The starting model is FSRS-7** (owner, 2026-11-10). It does not round (`fsrs-rs/src/model_v7.rs:186`) and is the first version designed for fractional intervals (`corpus/src/open-spaced-repetition/srs-benchmark/README.md:46`). **[solid]** On exact time it predicts better than FSRS-6 on Anki's day counts, for the owner and for most sampled users. **[measured]** The population defaults that ship with FSRS-6 were fitted on day-bucketed gaps and cannot be reused.
- **Exact time helps, modestly.** With the model and training data held fixed, feeding exact elapsed time instead of Anki's day count improves prediction for the owner and for about half of sampled users by a meaningful amount; for the typical user the gain is small. The gain is sub-day resolution, not the rollover: rounding exact time to whole days does no better than Anki's count. For the owner it was large in the SM-2 era and absent in the most recent fifth of the history. **[measured]**
- **Prediction is not the main reason for it.** Exact time is what lets a review happen at any moment, with no rollover and no daily batch. That is worth having for the experience alone, even where predictions come out no better (owner, 2026-11-10).
- **Within-session repetition still has to exist.** New and just-failed cards need to come back within the session; successive relearning is one of the best-supported techniques in the corpus. **[secondhand]** Anki's configured learning steps go away, but something must replace them: either the model covers minutes to hours, or a separate short-term rule does. Rapid within-session repetitions are reported to bias decay estimates, so they should be modelled separately (Liu 2026, **[secondhand]**). A fallback of "never schedule below about a day" can therefore apply only to established cards.

**Scheduling below a day.** Open until there is a working implementation to test it with. The owner expects sub-day behaviour to matter more once reviewing is continuous instead of once-a-day, and existing data cannot show that, because Anki chose every gap in it. What the data does show is that the fitted model is poorly calibrated between ten minutes and a day (off by 7 to 9 points for the owner). **[measured]** So the design keeps sub-day scheduling possible, and whether to turn it on for established cards is decided on evidence from real use.

**Elapsed time or number of sleeps?** Open, and there is some evidence. Bell et al. 2014 compared massed, 12-hour same-day, 12-hour overnight and 24-hour gaps between study sessions for Swahili–English pairs: a 12-hour gap that included sleep gave long-term retention similar to the 24-hour gap. **[solid]** (abstract only.) Murre & Dros 2015 found retention jumping upward at 24 hours, attributed to sleep, which a monotone forgetting curve cannot represent. **[secondhand]** For a non-24-hour sleeper the two clocks separate, which makes the owner's own data unusually informative (section 10).

## 3. Objective and preferences

The whole design rests on what is being maximised. The owner has chosen total knowledge under a study-time target (below); the horizon is still open.

**The working definition** is recall probability, summed over cards and over time. Two problems are known:

- With an indefinite horizon the sum diverges. It needs a horizon or a discount rate, and that number is a preference.
- A pure efficiency ratio runs to a corner. In the SSP-MMC-FSRS simulations, knowledge per hour peaks at the lowest retention simulated and total knowledge at the highest. **[secondhand]** Which is wanted depends on how much time will be spent.

**The preference dimensions**, stated so they can be argued about:

1. **Priority** — relative weight between subjects or cards.
2. **When it matters** — a deadline, a horizon or a discount rate. The best spacing depends on it: for tests 7, 35, 70 and 350 days out, Cepeda 2008 found the best single-review gaps, among those tested, were 1, 11, 21 and 21 days; the fitted optimum at 350 days is 23. **[solid]**
3. **Breadth versus reliability** — how much worse a half-known card is than a well-known one. This is what Anki's desired-retention knob stands in for.
4. **Intended study time** — how much you mean to spend in future.

The earlier hope was three settings with (4) observed from behaviour. That does not hold. Time spent in a session can be observed, but the future time that a new card commits you to is an intention. Inferring it from behaviour feeds back on itself: a user who keeps up gets ramped up, and one bad week cuts new cards. Reddy 2016 shows that overshooting a sustainable new-item rate collapses throughput instead of degrading gently. **[secondhand]**

**Decided (owner, 2026-11-10).**

- **Breadth over reliability.** When time is short, cover more cards and accept that each is shakier. So the objective is total knowledge, (3) is not a setting, and the retention level falls out of the model.
- **Intended study time is a setting: one rough target.** Any single session can still be any length. The program notifies the user when actual behaviour has drifted away from the target, in either direction, instead of silently re-pacing.

Total knowledge under a time target is a well-posed problem and avoids the corner described above.

**Still open:** the default for (2), and the granularity of (1).

**Not settings:**

| Anki concept | Here |
| --- | --- |
| Memory parameters, intervals, ease | Fitted from the log |
| Fatigue, lapse cost, seconds per review | Fitted from the log |
| Time spent in a session | Observed |
| New cards per day, review caps, rollover hour | Do not exist |
| Learning steps | Not configured; replaced as described in section 2 |

**Cold start.** With no history the program runs on population defaults, which must come from a continuous-time model. It should carry uncertainty about its estimates, not point values, so that early scheduling can favour reviews that teach it about the user. **[guess]**

## 4. Scoring

### The currency

Each candidate action has a score: **expected gain in the objective, minus λ times the seconds it costs.** λ is the price of a second of study time. Actions are offered in descending score.

- **The threshold between reviewing and learning something new is λ itself.** It is not a separate rule.
- **A new card's future commitment** is its expected future reviews priced at λ. It is not a separate correction.
- **The cost in seconds needs its own model.** `corpus/src/open-spaced-repetition/anki-time-benchmark` and `Anki-button-usage` are starting points.

This is established ground. Pavlik & Anderson 2008 schedule each item at the spacing where long-term gain per unit of practice time is greatest, and report large benefits over other conditions in an experiment (**[solid]**, abstract only). Eglington & Pavlik 2020 find moderate recall levels most efficient; Zhang & Frazier 2021 give index policies for choosing K of N items; SuperMemo has long run a priority queue with automatic postponement (`corpus/src/supermemo-algorithms-re`). **[secondhand]** Hunziker 2019 gives greedy selection a guarantee, but for a fixed item set, a per-step objective and one regime of a simpler model, and shows the general problem is NP-hard. **[secondhand]**

Not everything is scored. Offering a hint, prompting for a mnemonic, flagging a cluster and choosing typed or flip mode are triggered by rules (section 5).

### What a review's value looks like

- **Zero at certain recall.** In FSRS the stability gain from a success carries the factor `exp(w10 · (1 − R)) − 1`, which is zero at R = 1 (`corpus/src/open-spaced-repetition/rs-fsrs/src/parameters.rs:82`). **[solid]**
- **Not simply "more overdue is more urgent".** A deeply overdue card has probably already been lost, so reviewing it now rather than later gains little. In a simulation of working through a backlog, most-overdue-first gave the lowest average retention of the orders compared (0.70 against about 0.80; `corpus/src/open-spaced-repetition/review-sort-order-comparison`). **[secondhand]**
- **A fixed retention target is a simplification, but so is its replacement.** SSP-MMC reviews at lower recall early and near 100% close to its goal, but that behaviour comes from its own knob, a target half-life of 360 days treated as "memorised for good" (`corpus/papers/fsrs/ye2022-stochastic-shortest-path-spaced-repetition-kdd.txt`). **[solid]**

### What the scoring depends on, and where it is weak

- **A model of when the next session will be.** The value of reviewing now is relative to reviewing at the next opportunity. Nothing here predicts session arrival yet, and for a non-24-hour sleeper it is the hard, personal part.
- **A causal reading of a predictive model.** FSRS is fitted on logs produced by a different scheduler; accuracy there does not guarantee correct behaviour under a new policy (Schill 2026, **[secondhand]**). MaiMemo's live experiment found the variant with better offline metrics did worse on user retention and learning outcomes (`corpus/papers/fsrs/web/maimemo-2025-experiment-docs.md`). **[solid]**
- **What a lapse means.** FSRS drops stability sharply after a failure. That mixes "the failure did harm" with "the failure revealed a weak memory". Kornell, Klein & Rawson 2015 found that after a retrieval attempt, whether it succeeded did not matter for learning. **[solid]** (title and abstract only.)

### The usefulness indicator

Goal 1 asks how much is lost by postponing the session, not how good the next card is. With a large backlog the top score is high whether you start now or in three hours. The right quantity needs the session model above. The top-of-list score is a cheap proxy and should be labelled as one. No prior art for this was found: Yancey & Settles 2020, Duolingo's notification work, optimises which reminder is sent, not when. **[secondhand]**

### Adjustments

- **Fatigue. [guess]** Late in a session, success may fall below prediction and answers may slow. Estimating this is harder than it looks: people stop when tired; our own ranking puts different kinds of card late in a session; and Anki caps recorded answer time at 60 seconds by default (`corpus/src/anki/rslib/src/deckconfig/mod.rs:65`, **[solid]**). It needs some randomised ordering to identify.
- **Many new cards at once. [guess]** If first reviews go worse after more new cards, each further new card in a sitting scores lower.
- **Similar cards.** Keeping similar new cards apart has prior art (AnnA, `disperse-siblings-simulator`). Whether to contrast similar cards later is unclear: interleaving is reported to reverse for word materials (Brunmair & Richter 2019), and Nakata & Suzuki 2019 found no difference in final scores but more confusion errors. **[secondhand]** Reviewing part of a related set can also suppress the rest (retrieval-induced forgetting; Murayama 2014). **[secondhand]**

### Irregular time

"Rolls with whatever time it is given" has harder cases than choosing the next card. All of this subsection is **[guess]**.

- **Absence.** After days or weeks away there is a backlog larger than any session. The program needs a triage policy for the return: which cards are still worth reviewing, which are probably lost and should be relearned later as if new, and in what order. It should say what the gap cost. Most-overdue-first is the wrong order (above).
- **Overload.** If intake outran the time that later turned out to be available, something has to be let go on purpose. Decided (owner, 2026-11-10): the program pauses the lowest-priority material entirely so the rest stays solid, without being asked, and tells the user what it paused.
- **Unknown session length.** A new card needs a follow-up within the session, so it is a poor choice two minutes before the user stops. The program needs an estimate of how long the session will last, from history or from an optional "I have five minutes".
- **Overrides.** The user must be able to overrule the ranking ("only this deck before Friday") without corrupting the model. Overridden reviews are logged as such and still count as evidence about memory.

## 5. The review interaction

The principle for this whole section: **record what was observed, and derive labels from it later.** Labels such as "confusion" are interpretations and will change.

### Reveal with two buttons

- **Show answer** — the user attempted it unaided. This does not mean confident; people also press it to check.
- **I'm stuck** — the user gave up or wants help. It shows the hint if one exists, otherwise the answer. Present on every card.

What this yields:

- A stuck press suggests a blank. An unaided attempt that turns out wrong is a candidate confusion, confirmed only by other evidence (a typed answer matching another card, or a note).
- A stuck press with no hint records a failure with no grading step.
- Making the choice is itself an intervention: judgments of learning are reported to change later recall (Double 2018, **[secondhand]**).

**Giving up is probably cheap, provided an attempt was made.** Kornell 2015 implies that failing after a real attempt, with feedback, costs little. The risk is skipping the attempt, so log the time before the press.

**One grading interface for everyone: Again, Hard, Good, Easy.** Decided (owner, 2026-11-10), replacing an earlier choice of right or wrong only. There is no reduced mode and no setting. Discarding Hard and Easy makes prediction measurably worse for the typical user (about 0.004 in log loss, worse for 77% of sampled users), and although it costs nothing detectable on the owner's history, one interface is simpler than two. **[measured]** The grade is given after the answer is shown, so it sits alongside the reveal choice above, not in place of it.

**High-confidence errors are not a trigger for help.** Butterfield & Metcalfe 2001 found they are the errors most readily fixed by plain feedback, on trivia retested after five minutes. **[secondhand]** The trigger is repetition of the same error.

### Typed answers (optional, where the content allows)

- No memory benefit from typing itself (Smith, Roediger & Karpicke 2013; Putnam & Roediger 2013). **[secondhand]**
- Typing does not by itself make grading objective; a machine match does. Dunlosky & Rawson 2012 had learners judge their own recalled definitions, with and without the correct answer broken into idea units, and overconfident judgments led to worse retention. **[secondhand]** Machine matching works for short answers and fails for long ones, where self-grading is also worst. Long answers need something else, such as a checklist of idea units (Dunlosky et al. 2011, **[secondhand]**).
- It records the exact wrong answer. If that answer belongs to another card, a confusion pair is found automatically.
- Costs: slower per card, and exact matching punishes typos and synonyms, so tolerant matching and a manual override are needed.

### Notes on failures

After a wrong unaided attempt, an optional short note ("mixed it up with X"). Works on any card type.

### Hints

A hint is a cue shown before the answer.

- **Only on request**, through the stuck button.
- **Two different values are in play.** An unaided attempt is the most informative observation about the memory. Its learning value is a separate matter and, per Kornell 2015, may not depend on success.
- **Hints change what is learned.** In Carpenter 2009 the initial advantage of strong cues was eliminated or reversed by the final test, though weak cues were significantly better in only one of two experiments. **[secondhand]** In the original vanishing-cues study, with memory-impaired patients, learning stayed strongly dependent on first-letter cues (Glisky, Schacter & Tulving 1986, **[solid]**, passages only). The test that counts is always unhinted recall.
- **Where they may pay.** Where initial learning was poor and ordinary retrieval practice did not help, diminishing-cue practice improved memory substantially (Fiechter & Benjamin 2017, **[solid]**, abstract only). That points at new and badly learned cards, with cues faded as the card stabilises.
- **The relevant variable is predicted recall, not lateness.**

### Mnemonics

A mnemonic is something the user internalises, shown as feedback after a failure.

- **Prompt for one when** the same wrong answer or confusion pair recurs, or a card keeps failing well below prediction. **[guess]**
- **The user authors; an agent may propose.** Self-generated material is generally remembered better; not checked for mnemonics specifically. **[guess]**
- **Judge by recall, not taste.** Balepur 2024 found stated preferences diverged from what helped recall. **[secondhand]**
- **Adding one changes the card.** Keyword-mnemonic memories give large early gains but can be forgotten faster; in Wang & Thomas 1995 forgetting rates became comparable once items were studied more than once. That repeated testing fixes it is the authors' suggestion, not something they tested. **[secondhand]** The model must treat the addition as an event that may change the card's behaviour.

### Mistake clusters

"You are having trouble with six people whose names all start with Justin."

1. **Similarity proposes.** Shared prefixes or small edit distance between answers; text embeddings for looser relatedness.
2. **Mistakes confirm.** Flag a group only if its members are actually confused with each other, or it fails more than predicted.

Confusions form a weighted graph. Clusters need thresholded community detection, because plain connected groups merge into one as noisy edges accumulate. A language model can label a cluster in plain words.

## 6. The review log

The log is the primary artefact: irreplaceable research data, never discarded or lossily transformed. Old logs must always load, so fields are named and additions are optional.

A cautionary example: the published Anki research set is built by a script that drops manual entries, filtered-deck reviews without rescheduling, everything before a card's last learning start, cards whose history does not begin with a learning entry, and the scheduler's interval and ease fields (`corpus/src/open-spaced-repetition/anki-revlogs-dataset-builder/build_parquet.py:69-73`, `:189`). **[solid]**

**Rules.**

- **Store observations, not interpretations.** Outcome categories are derived views.
- **Append only.** A grade correction or a typed-match override is a new event that refers to the old one.
- **Imports are stored verbatim.** An imported Anki review keeps its button, interval, previous interval, ease, review kind and recorded time exactly as found. Mapping into our terms is a derived view.

**Per event.**

- Event id, device id, format version.
- Card id and the version of the card's content at the time, including its hints and mnemonics.
- Time shown and time answered, to the millisecond, with the UTC offset.
- Interruptions: whether the app lost focus while the card was up.
- Response mode.
- Which reveal button was pressed and after how long.
- Whether a hint or mnemonic was shown, which one, and when relative to the answer.
- Typed text verbatim, and the matcher's verdict.
- Any self-grade and any note.
- What the scheduler did: the model version, its prediction, the action's score and rank, what else was on offer, any randomisation and its probability, and whether the user overrode the choice.

The last item is what makes it possible to compare scheduling policies after the fact, and to analyse any randomised test (section 10).

## 7. The memory model

- **Starting point:** FSRS-7 fitted on exact elapsed time. Fitting to the user matters: the owner's fitted model beats default parameters by 0.012 in log loss on next-day reviews and 0.044 with same-day reviews included. **[measured]**
- **It is overconfident at the top.** Where the owner's fitted model predicts 88% recall, 84% was observed; at 92%, 89%. **[measured]** A scheduler that reviews near a high target retention is working exactly where the model is least honest.
- **An online recalibration layer is a candidate.** A plain moving average of recent outcomes, which adapts after every review, beats the frozen fitted model on next-day reviews for a third of sampled users, though not for the owner. A rolling mean of recent days' residuals also improves the owner's predictions slightly. **[measured]**
- **Response modes need calibration.** Anki data is self-graded and does not record typing; machine-matched recall is stricter.
- **Cards are not independent.** Cards from one note interfere, and edits change what a card is. Treating each card as independent is the assumption most likely to be wrong.
- **A per-session term is optional, and not for the owner.** Beyond slow drift, terms for the current and previous sitting improve prediction for about 40% of sampled users (typical gain 0.007 in log loss) but barely for the owner (0.0015). The worry that a bad sitting makes the model punish its cards too harshly has no support: cards reviewed in a bad sitting are not under-predicted at their next review, for the owner or across the sample. **[measured]**
- **Machine-graded data exists** in the Duolingo set (`corpus/data/duolingo-hlr`), as per-word session fractions over two weeks. **[solid]**

## 8. Boundaries

- The core stores events and scores actions. It does not call a language model.
- Similarity between cards is data handed to the core from outside. Embeddings, mnemonic proposals, cluster labels and judging near-miss answers live outside it.
- **Flag for the wider self-directed-learning project.** The objective "recall probability summed over independent cards" cannot express prerequisites, skill transfer, or one exercise practising several things. Several projects surveyed in `corpus/projects.md` are built around exactly those. **[secondhand]** Keep the objective and the item model replaceable.

## 9. Engagement and trust

A program with almost no settings has to explain itself, or the user will fight it. At minimum it should be able to say why this card is next, what stopping now would cost, and what the coming days look like. **[guess]**

**Stopping.** Decided (owner, 2026-11-10): the cue to stop is the usefulness indicator falling from "worth doing" to "polishing". Nothing says "finished".

Removing "done for today" removes a completion signal. MaiMemo treats task completion as a key metric, and their experiment shows a better predictor can still lose users. Zhai 2026 puts dropout inside the scheduling objective. **[secondhand]** Whether a falling indicator is enough to keep the habit going is unknown, and worth watching once the program is in use.

## 10. Evidence we can gather

| Question | Data | Notes |
| --- | --- | --- |
| Fractional-day forgetting | `corpus/data/anki-revlogs-10k-raw` | Exact answer timestamps. |
| Fatigue | Same, plus owner's log | Confounded as described in section 4; answer times capped at 60 s. |
| Sleep versus elapsed time | Owner's Anki log plus Firefox visit times as a wake proxy (`personal/`) | Overlap from 2026-04-18. Reconstruction not yet attempted. In the 10k set, `next_day_at` roughly locates each user's local day. |
| Does value ranking beat a threshold rule? | Simulation | A gate on building section 4. |
| Is it better than Anki was? | Probe reviews, against the owner's Anki history | See below. |
| New-card interference | Owner's log, 10k set | Confounded by adding more on good days. |
| Do hints help? | None exists | Randomised: offer the hint on a random half of low-recall reviews, compare the next unaided review. Slow with one user. |
| Typed versus self-graded calibration | None exists | Needs our own log. |

**Backtest of 2026-11-10. [measured]** Code in `research/`; outputs in `../shuhari-reference/work/backtest/` (`owner/` and `sample300/`, each with a readable report). Models were refitted on five expanding time-series folds and scored on later reviews; the owner's history gave 41,769 scored predictions, and 297 users were drawn from the 10,000-user raw dataset. Differences are in log loss, negative favouring the first-named option, and counted as real only if the 95% interval excludes zero and the size is at least 0.003.

| Question | Owner | Sample mean | Sample median | Sampled users where it is real |
| --- | --- | --- | --- | --- |
| Exact time vs Anki day counts (FSRS-7, same training data) | −0.0115 | −0.0069 | −0.0025 | 47% better, 4% worse |
| FSRS-7 on exact time vs FSRS-6 on day counts | −0.0080 | −0.0088 | −0.0046 | 59% better, 10% worse |
| FSRS-7 on exact time vs a moving average, next-day reviews | −0.0321 | +0.0040 | −0.0067 | 49% better, 34% worse |
| Right/wrong only vs four grades | +0.0013 | +0.0043 | +0.0033 | 7% better, 52% worse |
| Gain from per-session terms beyond drift | 0.0015 | — | 0.007 | 38% real and beyond placebo sittings |

- The owner's recall is low by the dataset's standards (76% on next-day reviews, Again on 35% of answers), so the owner's log loss is high (about 0.50) while ranking ability is ordinary (AUC 0.70).
- The harness was checked against srs-benchmark's published per-user figures before any result was read: its moving average exactly, and default-parameter FSRS-7 through the production path to within 0.0002, for 20 users.
- Limits: every gap in the data was chosen by Anki, so nothing here says how the model behaves under a different scheduler; intervals for model comparisons respect dependence within a card but not within a sitting.
- A lead, not a finding: the owner's recall falls from 74% in the first five minutes of a sitting to 58% at 45 to 60 minutes, with the model over-predicting by 3 to 5 points late on. This is confounded by what Anki shows when.

**Probe reviews.** With one user, the scheduler's log is biased by the scheduler's own choices: it only ever tests cards when it chose to. A small share of reviews should be timed at random, independent of the ranking, so that true retention can be measured and policies compared. They are marked as such in the log. **[guess]**

Data on hand: `personal/README.md` and `corpus/data/README.md`.

## 11. Open decisions

1. The default horizon or discount for the objective.
2. Whether priority is per deck, per tag or per card.
3. Clock, sleeps, or both.
4. How within-session repetition is handled.
5. Whether the scoring of section 4 earns its place over a threshold rule.
6. ~~The implementation language of the core.~~ Decided (owner, 2026-11-10): the core is Rust; the desktop shell is Tauri with a TypeScript front end.
7. Whether to schedule established cards below a day, and how to handle repetition within a sitting. The first version follows the model and logs enough to judge (section 14).
8. Whether to add an online recalibration layer, and a per-session term for users it helps.

**The forward check: a monitor, not a gate.** The owner first set this as the bar before the program schedules real reviews (2026-11-10), then lifted the gate the same day. A dry run showed why: at the owner's pace of about 370 reviews a week, three weeks of new reviews cannot separate the models (the fitted model led FSRS-6 by 0.005 in log loss, interval −0.013 to +0.003 **[measured]**), so the check would take months, and continuous-time reviewing is wanted for convenience whatever it shows. The parameters and scoring rules are still frozen in `research/frozen/owner-2026-11-10.json`, and the check is run whenever a later snapshot is taken. Once a deck is handed over its reviews stop being Anki's, so the check then draws only on decks still in Anki. Judged on reviews made after the 2026-11-10 snapshot, which no choice in the backtest has seen:

1. The fitted model beats both FSRS-6 on Anki day counts and a moving average on next-day reviews, with an interval excluding zero.
2. Observed recall is within 3 points of predicted in every well-populated band of predicted recall.

On the history up to the snapshot it would pass the first and fail the second.

**One edit to the frozen files (2026-11-21).** A rewrite of the repository's history replaced `source.path` in both frozen files, an absolute path into the owner's home directory, with the same file's path relative to the repository root (`../ezber-reference/personal/anki/collection-2026-11-10.anki2`). Nothing else in them changed: the parameters, scoring rules, cutoff and the snapshot's SHA-256 are as frozen. The pre-registered file's SHA-256 was `3797ff8e890ef875a95f7ba3dac88caf239bf12c28c17d13064244e2d0aa7413` before the edit. The rewrite gave every commit a new id, keeping its date; the files' `code_version` values name the old ids, which are now `ea45b6a83c915fd38388ac0bb764023d2119d4e3` → `b2af8faaf923f7e564130094e298a9bf105b4063` and `6595d24fa6b5f7e56eecad01af7b73a7b6fa0fa3` → `3042f59078867fc00bbce7c3328a0ecb80174e2c`.

**A second edit to the frozen files (2026-12-01).** When the project was renamed from Ezber to Shuhari (section 23) and the reference tree moved from `../ezber-reference/` to `../shuhari-reference/`, `source.path` in both frozen files, and in the test copy of the format-2 file (`research/tests/data/frozen-format-2-sample.json`), became `../shuhari-reference/personal/anki/collection-2026-11-10.anki2`. That line is the only change in each; the snapshot file itself is unchanged, so its recorded SHA-256 still holds. The SHA-256s before this edit: `owner-2026-11-10.json` `a21a1388982d99488915b1e1ee2b8fdf256de2301204da5624bc83fe647be215` (now `57677f9f22f28201fa29af6c25e278a9ed7f5a409b5ee7fecab2dcb5d77c8f9a`, pinned in `research/tests/test_forward.py`), `owner-2026-11-10-best40.json` `1cf1c9eab8f97038376b606eab34906cca97a33a36b391da3ae06960a4118c3c`, and the test copy `9df5dcab4dfff89c7c96797b9d1a91e698ba56f447735b92b1f33c0b635a3dc1`. The rename also renamed the research package (`ezber-research` to `shuhari-research`), which changes `research/uv.lock` in its own name only, no dependency with it: its SHA-256 goes from `08eb2001a8fcc2ac65083c5e860ce521d72532652e8141a9aae5749d4c684cac`, the `uv_lock_sha256` both frozen files record, to `770bfece01ecad13a705ee4172104b3cc4de37e298cbb21a662d5988dab6d6b8`, so a forward check now notes the locked Python dependencies as differing from when the parameters were frozen, though they are the same.

## 12. Content, import and switchover

- **Cards come from Anki for now.** The program imports Anki decks: notes, card templates, media and scheduling state. Authoring, generating and curating cards is deferred, and is a large area in its own right. Until it is designed, Anki remains the authoring tool. **Revised 2026-11-22 (section 19):** Shuhari now keeps its own collection. An Anki collection is one way to fill it and a deck file is another; Anki is still where cards are written, but no longer the owner of what Shuhari holds.
- **History import is lossless.** The owner's 51,492 reviews are the training data for everything "fitted from the log", so import comes first. Imported reviews are stored verbatim (section 6).
- **Switchover.** Reviewing the same card in both programs breaks both models, so a card is scheduled by one program at a time. The owner first decided (2026-11-10) that the program would not schedule real reviews until its predictions had been checked against Anki history, and later that day dropped the forward part of that check as a gate (section 11); the backtest is done. Most of that check is an ordinary backtest: fit on the earlier part of the history and score predictions on the later part. Continuing to import while reviewing stays in Anki adds two things only: reviews that did not exist when the model was tuned, which guards against fitting the history by repeated adjustment, and regular exercise of the importer. Neither a backtest nor shadowing tests our own scheduling, the new log fields or the review interaction; those need real use, so this stage should be short. After that, cards move across deck by deck (owner, 2026-11-10), so that only part of the material is exposed if the new scheduler misbehaves. What still limits handing over real decks is export: until the program can write its reviews back in a form Anki imports, a handover is one-way.
- **Export.** The log and cards must be exportable in a form Anki can import, so that trying this is not a one-way door.
- **Still undesigned:** how an edit relates to a card's history (one survey entry calls this the hardest problem, **[secondhand]**); sync across devices; platforms; anything beyond flashcards.

## 13. A first version

A proposal, to be argued about when planning. **[guess]** It runs as a desktop app on the owner's Linux machine, beside the Anki data, with no sync (owner, 2026-11-10).

1. Lossless import of an Anki collection and its review history, repeatable so that it can follow a collection still in use.
2. A backtest of the memory model on that history (done; section 10), with predictions scored against the frozen rules of section 11 whenever a later snapshot is taken; this does not hold up real use.
3. Continuous-time scheduling with a simple threshold rule, and no daily quota.
4. The full review log of section 6, including probe reviews.

This tests the claims with the best support (continuous time, no quota) and starts collecting the data that every other part of the design needs. The scoring of section 4, hints, mnemonics, typed answers and clusters come later, each gated on evidence from that log.

## 14. What exists (2026-11-11)

The first version of section 13 is built, apart from probe reviews. It lives in `core/` (Rust library), `cli/` (command-line tool) and `app/` (desktop app). It has been run against the owner's collection on scratch copies of the data; it has not yet been used for real reviews.

**What it does.**

- **Import.** Reads a closed Anki collection without modifying it and keeps the whole file as a snapshot, so nothing Anki stores is lost. All media files are copied. A repeat import stores only what changed, and classifies review-log rows as new, changed or vanished.
- **Log.** An append-only event log with the fields of section 6 that apply so far: both the front end's and the core's timestamps, focus losses, the reveal button, the grade, the content shown, and the scheduler's full record (settings, model, prediction, every candidate). Corrections and abandoned cards are separate events. Each event names the program and version that wrote it.
- **Model.** FSRS-7 on exact elapsed time. On the owner's history the core reproduces the research pipeline exactly: the same learning runs and gaps for all 49,825 predicted reviews, bit-identical predictions, and a bit-identical fit. **[measured]**
- **Scheduler.** A threshold rule behind a replaceable interface: cards whose predicted recall is below the threshold (default 0.85) are offered nearest-the-threshold first; a card is not shown again within the re-show gap (default 60 seconds); new cards are offered when nothing is due or on request. Both defaults are **[guess]**.
- **Review.** The two reveal buttons and four grades of section 5, undo, and sounds played by the app.
- **Handover.** Per deck, one-way for now. Anki reviews of a handed-over card are kept as history and reported; Anki's own rescheduling of such cards is ignored.

**Card rendering is a deliberately small subset.** Plain fields, conditionals, the front side on the back, the `text:` filter, images, sounds, and an allowlist of harmless HTML. Everything else (cloze, typed answers, LaTeX, scripts, remote images) makes a card unsupported: it is listed at import and never shown approximately. All 775 of the owner's cards render.

**What the fitted model implies below a day. [measured]** With the owner's parameters and the 0.85 threshold:

- A new card failed on first sight falls below the threshold within a second, and after each of the next three passes within a minute; after the fourth pass it stays above for about seven hours. So the re-show gap acts as the learning step, and a failed new card returns about once a minute for four passes.
- A new card passed on first sight (Good) stays above for four days.
- A failed mature card typically does not return the same day: the median wait is 3.3 days, and one in ten returns within an hour.
- In a simulated half-hour sitting on the owner's collection (71 cards due, 85% passed), the backlog cleared in about ten minutes in every run and no card was starved.

Whether these are right is what real use of this version is meant to show (open decision 7).

**The forgetting curve has a very long tail.** With default parameters, a card passed twice three days apart is still predicted at 51% recall after a century. **[measured]** The model therefore never regards a neglected card as lost, which the triage idea of section 4 ("probably lost, relearn as new") would need.

**Not built yet.**

- **Export back to Anki.** Until it exists a handover is one-way, so only material the owner can afford to strand should be handed over.
- Probe reviews, the usefulness indicator, the study-time target, hints, mnemonics, typed answers, mistake clusters, the recalibration layer, sync.
- Importing while Anki is open.

**Not yet verified.** Real key presses and focus tracking (checked only by a scripted run and unit tests), audible sound, behaviour across sleep, and a release build.

## 15. What the simulations and the history showed (2026-11-10 and 11)

Before building the usefulness indicator, its candidate quantities were measured on the owner's collection: by simulating months of use under the fitted model, and by checking the model against the review history. The simulated answers come from the same model that schedules, so simulation shows what the model implies, not whether it is right. Working files are in the reference tree's scratch area and are not kept.

### The model is less settled than it looked

- **The fit is not unique.** Fitting the same history with 40 random seeds gives two kinds of solution. They agree on recall in the minutes after a failure and disagree completely about the long run: after two passes three days apart, one predicts 27% recall at ten years and the other 78%. They also disagree on when a passed card next comes due: a card passed on first sight falls below the threshold after two to four days under one kind and within hours under the other. The parameters frozen on 2026-11-10 are a middling member of the first kind, and not the best fit found. **[measured]**
- **The history cannot choose between them.** On held-out reviews the two kinds differ by 0.0003 in log loss, and which one a seed lands in changes with the training data. Only 43 reviews of non-guessable cards follow a gap of more than 60 days. **[measured]**
- **Selection rule:** fit at least 40 seeds and keep the lowest training loss. This beat picking on a recent slice and beat averaging the fits. **[measured]**
- **What it would take to know:** about 200 to 300 non-guessable mature cards deliberately left for four months, then reviewed. Ordinary scheduling never produces such gaps. This is a use for the probe reviews of section 6.
- **Some answers are guesses.** On the Pokemon deck about 60% of first-sight passes were guesses of the usual answer, and cards whose answer is the usual one are almost never failed after long gaps. The model cannot tell a known card from a guessable one, and the guessable ones supply most of the long-gap evidence. **[measured]** The program should record the answer set where a card has one, and let a grade be marked as a guess.
- **The first showing of a new card is an exposure, not a failed recall** (owner, 2026-11-11). On a deck started from nothing, 98% of first showings were Again. Nothing downstream should treat that as a failure.

### What survived refitting, and what did not

Each headline result was rerun under three parameter sets: the frozen one, the best of the steep kind, and the best of the flat kind.

**Holds under all three. [measured]**

- A mature collection barely cares about a few skipped days: one day costs between 0.007% and 0.014% of a month's knowledge, and a week under half a percent. The cost per skipped day grows with the length of the gap.
- Young and fragile cards cost far more per skipped day, by a factor of 20 to 60 for a card introduced that day. The cause is how often they are due: each due card costs about the same to skip.
- Trouble is concentrated: in the owner's last 120 days the worst 5% of cards produced a third of all lapses, and in simulation the cards with stability under a week take about 70% of review time.
- Studying past the end of the queue buys well under a normal minute, between a tenth and a half.
- Over a year a new card is worth more than a normal minute of review, and costs about five to seven minutes in that year.
- Under a time budget smaller than the collection needs, setting cards aside entirely loses knowledge compared with working through them in order, but it stops the backlog and the indicator from being stuck. After a bad patch, taking the most-forgotten cards first loses least.

**Depends on which fit is used, so it must not be shown as fact.**

- The daily workload at a 0.85 threshold: 40 reviews a day under the frozen fit, 76 under the flat kind. Anki gave the owner 53.
- Whether sturdy, easy cards are worth reviewing before they are due. Under the frozen fit a mature collection holds about 15 minutes of such work; under the flat kind almost none. Between a quarter and four fifths of that pool, depending on how it is counted, is guessable cards, for which an early review teaches nothing.
- How much a neglected card still holds a year later: about half under one kind, four fifths under the other.

### The indicator

**Decided (owner, 2026-11-11).** Two quantities, both per minute, with five levels read off the best work available and how much of it there is.

- **Memory not lost:** card-days saved per minute by reviewing a due card now instead of a day later. Zero for a card that is not due. A card-day is one card recallable for one day: recall probability summed over cards and over time.
- **Work efficiency:** what a minute buys in long-run knowledge, relative to a review at the threshold.

| Level | Condition |
| --- | --- |
| You should absolutely work right now | At least a minute of work saving 1.5 or more card-days per minute, or more memory-saving work than the maximum |
| This is a good time to work | At least the minimum of memory-saving work, or of other work at 90% efficiency or better |
| Take it or leave it | The same test at 70% |
| If you have time to burn | The same test at 40% |
| Seriously, stop | None of these |

- The minimum and maximum are settings; the owner's are 2 and 30 minutes. Only memory-saving work counts toward the maximum.
- "Good time" is the level to work down to. The three below it are increasingly firm advice to stop.
- New cards that the intake rule would admit now count as good-time work, so a new deck does not read "stop".
- The numbers behind the level are shown beside it.
- The 1.5 puts a mature collection kept up daily at the top level only after about four days away, and a deck being learned after about a day and a half. **[measured]** on the frozen fit.

**Efficiency is an estimate, and is used anyway** (owner, 2026-11-11). The figure for work that is not due comes from the part of the model the data cannot pin down. The decision is to derive the best estimate available, use it for the levels and for early reviews, and say wherever it appears that it is the model's estimate.

**Target daily work** is a setting, in minutes per rolling 24 hours (the owner's is 20). It is the study-time target of section 3, and it bounds how many new cards are offered automatically.

### Scheduling changes the measurements point to

- **Order.** With a backlog, the current order (nearest the threshold first) never reaches the most-forgotten cards; in simulation some waited a year. Take the most-forgotten first when behind. **[measured]**
- **A lapsed review card comes back once in the session.** Ten minutes after a lapse the owner passed 57% where the model predicted 65 to 71%; the cards the model would have held back were recalled 81% of the time. No benefit to later recall was detectable, so this rests on the threshold rule, not on proven gain. **[measured]** for the recall, **[guess]** for the spacing.
- **First day of a new card.** Show it; bring it back at about a minute until the first successful recall; require one more after a real gap of ten minutes or more; then leave it until tomorrow. The model wants about four passes a minute apart, but on the owner's face deck a third same-day pass bought nothing measurable the next day (+1 point, interval −6 to +10), while a final pass at ten minutes instead of two went with +13 points. **[suggestive]**: the history has no experiment in it.
- **Intake.** A time-boxed session with new cards treated as work kept the daily load flattest and slowed intake by itself when a deck was too large. A rule that admitted cards against projected future load overshot badly on the first day. **[measured]**
- **Overload.** Cards set aside should come last, not be excluded, so unused time returns to them; no new cards are admitted while any are set aside; the owner is told how many and what keeping them would cost. **[guess]**, combining the triage results.

### More that was measured

- **The owner's history.** Reviews run from January 2023 to November 2026 in bursts, continuous since February 2026. The face deck (451 cards) was learned at 11 to 14 new cards a day and cost about 23 minutes a day for seven weeks; the Pokemon deck (324 cards) at 10 a day cost about 6. In the last 60 days Anki gave 53 graded rows a day on 43 distinct cards, about 5 minutes. **[measured]**
- **Efficiency and memory saved are two scales, not one.** A young deck's due work is urgent but inefficient; a mature collection holds work the model rates as efficient that is not urgent. Per card, efficiency changes smoothly through the threshold; there is no cliff. **[measured]**, on the frozen fit.
- **What waiting costs by maturity.** One more day of waiting costs a deck five days old about 10% of what it holds, a deck twenty days old about 5%, and a mature collection about 0.4%. **[measured]**, on the frozen fit.
- **Trouble lasts under the model.** After one lapse a card stays several times more expensive for about three months, and the difficulty rating barely recovers (about 0.2 points in 90 days after rising by 2 to 3.5). This is the model's behaviour, not an observation of memory; if it is wrong, the model keeps penalising a card long after it has been learned. **[measured]** in simulation only.
- **The model within a day.** On the owner's face deck it is too pessimistic after one exposure (43% recalled within a minute against 30% predicted), too optimistic after a first successful recall (30% against 46% at ten minutes), and too optimistic about the next day (26% against 41%). After a lapsed review card it is too optimistic within the sitting and too pessimistic by the next day. A simple purpose-built model of the first day did not beat it. **[measured]**
- **Setting cards aside.** A card left alone for 90 days and then taken up again cost about the same minutes as one kept up, and recovered about four fifths of the lost knowledge. Under the model no card is better left alone for good when time exists. **[measured]** in simulation; depends on the long-run behaviour that is not pinned down.
- **Working ahead before an absence.** Getting one day ahead before a day off cost about three extra minutes and more than recovered the skip; beyond a day the cost rose steeply. **[measured]** on the frozen fit.

### Decisions for the build (plan approved 2026-11-11)

- **The numbers behind the level are shown beside it**, including what is the model's estimate.
- **Target daily work** counts study over a rolling 24 hours, not per sitting, so it does not depend on a day boundary and cannot be doubled by sitting down twice.
- **Guesses.** A grade can be marked as a guess. The log keeps the grade pressed and the mark; for the model, any guessed answer counts as not recalled, whatever grade was pressed, so a guess on a card's first showing is an exposure and a later one is a lapse. Two earlier choices were dropped. "Count as Hard" (the owner's first choice) treats a guess as a real pass, raises difficulty permanently, and would dominate a parameter the history barely informs. "Leave it out of the model" puts the card straight back on offer, and the honest answer seconds later is then credited as a recall after the full gap. Since 2026-11-30 the mark can be set on the question as well as the answer, so a recorded guess may have been declared before the answer was seen; the log does not say which (owner's choice: one fixed row of toggles over keeping the older meaning).
- **Lapses are counted as Anki counts them.** For Anki's rows, an Again on a review-phase card; on the owner's collection that reproduces Anki's own count on every card. For this program's reviews, an answer not recalled at least four hours after the previous review, on a card recalled before. A card's first exposure is never a lapse. **[measured]**
- **First day of a new card.** Back after about a minute until the first successful recall; then one confirmation; then held for 12 hours whatever the model predicts. With a ten-minute confirmation this is Anki's learning steps with the gap enforced.
- **The confirmation delay is randomised**, one minute or ten, half each, per card, with the assignment and its probability in the log. This is the first use of the randomisation fields of section 6, and the only way to learn whether the spaced final recall is worth its waiting.
- **Every scheduling choice records why** the card was picked: due, a lapse returning, learning, a learning confirmation, new, or ahead of time.
- **The indicator counts only what the scheduler would offer.** A card being held counts for nothing until it is released.
- **Refits are damped.** The fit in use is always a candidate, and is replaced only if a new one is better by a margin, because a refit can otherwise flip between the two kinds of solution and double the workload overnight. The app says in words what the fit in use predicts.
- **Efficient cards that are not yet due are offered** after due cards and new cards, down to the 90% cut-off; going further is the owner's choice at the time.

**Not built, by decision or for lack of evidence:** setting cards aside under overload (to be measured in its "last in line" form first); answer sets and a guessing floor in the model; the withheld-cards experiment (owner: not now); export to Anki.

A page of charts of these measurements exists as a private artifact; it is not part of the repository.

## 16. The indicator build: what exists, what changed on the way, what is left (2026-11-12)

The plan is `~/.claude/plans/delightful-snacking-parnas.md` on the owner's machine. Its stages 0 to 4b are built, reviewed and committed. This section records what differs from section 15 and from the plan, so that nothing rests on memory.

### Built

- **Model footing.** Fitting tries 40 seeds and keeps the lowest training loss (seed 30, loss 0.5243, on the 2026-11-10 data). A fit is labelled by kind: long-range recall keeps falling, or levels off, by whether recall a year after two passes is below 0.67 **[guess]**. A new fit replaces the one in use only if better by 0.001 for the same kind or 0.003 for the other kind **[guess]**; otherwise the attempt is logged as kept. Status and Home show the fit's fingerprint and flag a change of kind, of projected workload by more than a quarter, or of a first-sight pass's due time by more than twofold. A second frozen file, `research/frozen/owner-2026-11-10-best40.json`, is marked as added after analysis; the pre-registered file is untouched.
- **Recording.** Guess marks; why each card was picked; a per-card experiment assignment; the indicator's reading with each review. The candidate list is bounded (every returning card, the first 100 due, the first 10 new and 10 early) with counts of everything on offer; the full list can be rebuilt from the log, and a test does so.
- **Scheduler ("paced").** One survey answers for every card whether it is on offer and why, or when it next will be; the pick, the log and the indicator all read it.
- **Efficiency table.** A per-card table built from the model alone by simulating, for about 130 to 200 card states, the policy "review whenever recall falls below r" over a year at 16 values of r (64 repetitions). A card's efficiency is the local slope of knowledge against minutes at its present recall, looked up from its 8 nearest table states, divided by the reference minute: the same slope at the recall threshold pooled over the collection. It is kept in the rebuildable index under a key naming everything it depends on, builds in about 4 seconds on the owner's machine, and is rebuilt automatically after a fit or a settings change. It is refused outside thresholds 0.30 to 0.97. It reproduces the research table within 1 to 4% on pooled slopes. **[measured]**
- **Indicator, all five levels**, on Home, in the review screen and in the command-line tool.

### Rules as built, where they differ from section 15

- **Due order is lowest predicted recall first, always.** A rule that switched order under a backlog was measured and lost.
- **A lapsed card keeps its spacing until recalled.** Ten minutes or thirty other showings after each failure, not only the first; otherwise a failed return fell back to a one-minute drill and, with lowest-first order, jumped the queue each minute.
- **Nothing waits.** A learning re-show, confirmation or lapse return not taken before the owner stops is on offer whenever a later moment finds its time has come. There are no sittings in the code; study time is counted over a rolling 24 hours, each showing at its own time.
- **First day of a new card: show; back after a minute until first recalled; one confirmation after the card's delay; held 12 hours; then one follow-up review whatever the model predicts.** The follow-up was added in review: without it, cards passed on first sight had no next-day check at all (the model sent them out 6 to 28 days), and the two arms of the experiment were tested at different delays. It costs one extra review per new card and mirrors Anki's one-day graduation step. A successful recall four hours or more after the previous review ends the first day outright, with no hold or follow-up.
- **The experiment.** A card's arm (confirmation after 1 minute or 10) is drawn from the device and card ids, taken from its first recorded assignment when one exists, and recorded on every learning pick and on the follow-up. Analysis should be by assigned arm, split by first-showing outcome, using the actual confirmation gap from the timestamps, and excluding cards whose first day saw a settings change. A setting fixes the delay and turns the experiment off.
- **Lapses.** For Anki's rows, an Again on a review-phase card. For this program's reviews, an answer not recalled at least four hours after the previous review, on a card that has passed its first-day confirmation. A failure before that is learning, never a lapse.
- **Intake.** Automatic new cards stop when study in the last 24 hours, plus what cards already in their first day still need (0.50, 0.15 or 0.10 minutes by phase, **[guess]**), leaves less than 0.65 minutes (**[measured]** in simulation) under the target daily work. Since 2026-11-24 (section 21) a new card is charged its own deck's first-day figure instead of 0.65, and the rests are scaled by their deck's figure. The target is 0 (no automatic new cards) or at least 0.65. The "New card" button overrides. Since 2026-11-12 (owner's decision) reviews of cards picked as not yet due do not count toward the target: what a showing counts as is decided by the reason it was picked for, as recorded: an early showing does not count, and what follows it (a lapse return, a due review) counts by its own reason. The command-line tool shows both the whole study of the last 24 hours and the part counted toward the target; the app shows neither. Each record states the rule (`intake_study`: `except-early`, or `all` for every showing); a record without it was decided counting every showing, and is worked out again that way.
- **A sitting offers every card that may be shown, in one order, and never asks whether to go on** (owner, 2026-11-12: let the indicator change quietly). Returning learners and lapse returns whose time has come; due cards, lowest recall first; new cards while intake allows; cards not yet due by efficiency, highest first, with no cut-off; cards flagged as guessable, soonest due first; cards with no estimate, soonest due first. A card not yet due is never offered within the re-show gap, at 0.97 predicted recall or above **[guess]**, or while held. Without a usable table every card not yet due is in the last group. Working ahead on request no longer exists.
- **Guessable cards.** A card is flagged when it was passed on first sight, has never failed on a later day, and its answer is common in its deck: on at least a third **[guess]** of the deck's cards that have an answer, the deck having at least 10 such cards **[guess]**. Its efficiency is not trusted, it counts toward no level, and it is offered only after every unflagged card.
  - A card's answer is the fields its answer side shows that its question side does not (a typed-answer box on the question shows nothing), with markup removed, block tags read as spaces, case folded. A card with no such field, cloze cards among them, has no answer and is never flagged. The share is kept per deck in the rebuildable index.
  - Until 2026-11-15 the rule was the history alone. On the owner's collection that flagged 157 cards: 142 with the answer that 63% of the Pokemon deck shares (the next answer is on 19%), and 15 others (6 faces, whose answers are all unique, and 9 minority answers), each with at least three later-day passes. The answer condition releases those 15 and keeps the 142; 110 of the cards not yet due carry the flag (117 before). **[measured]**
  - Each scheduler record names the rule in force (`guessable`: `first-sight` or `first-sight-common-answer`; absent means the first), so records are worked out again under the rule they were decided by. The answer definition is part of the second word's meaning and is pinned by a frozen table of answers; changing it needs a new word.
  - Known limits: cards of one note with the same answer count toward each other's share; case folding is not language-aware (a dotted capital İ does not match i); a field shown on the question only as a hint counts as shown.
- **Urgency is relative.** A due card's memory saved per minute is the one-day cost of waiting, corrected for stability with the correction capped below one day, divided by its expected minutes. It is urgent at 1.5 times the reference, which is the median of that figure over the collection's cards at the moment each comes due. An absolute cut-off could not serve more than one kind of fit. On the owner's data the top level first appears 4.2 days after a cleared queue. **[measured]**
- **Levels as built.** 5: a minute or more of urgent due work, or more memory-saving work than the maximum. 4: memory-saving minutes plus unflagged early minutes at 90% efficiency or better reach the minimum, or new cards that fit are worth the minimum. 3: the same sum at 70%. 2: at 40%. 1: otherwise. While there is no efficiency estimate, levels 3 to 1 are not claimed and the display says why. The level is display only.
- **The level comes with its reason (2026-11-14).** The core works out which rule gave the level and what kept it from the next one up (`IndicatorReason`), and the level is derived from that reason, so the two cannot disagree. Home shows it in a few short sentences under the headline and `status` on a `why:` line: the due work against the minimum, what early reviews bring it to at the cut-off that carried the level and at the one above, the guessable early reviews left out (and the level they would have given, if higher), and why no new cards come. It is worked out on reading and is not written to the review record. The two front ends' wording is held to one shared file of cases. The owner asked for it because the figures under the headline did not say why "If you have time to burn" had been chosen; those figures are unchanged so far.
- **The headline is always a level.** Cards left unfinished (failed earlier and due back, or in their first day) are shown on their own line beside it, under the headline on Home and after it on the review screen, whatever the level. Until 2026-11-14 a "Finishing N cards" display stood in for a level below a good time; it was removed after the owner's Home showed no level for hours while three failed cards waited.
- **Two readings of the level** (owner, 2026-11-12: while reviewing there is no cost to starting, so no minimum). Home and `status` read against the minimum setting, to answer whether to start. The review screen, and the reading recorded with each review, use no minimum: a level holds while any work of its quality is on offer. Level 5 is the same in both. On the owner's collection each level then holds 30 to 40 reviews longer in a sitting. **[measured]** A new card that fits keeps the review screen at "good time". The cards left unfinished are the same in both readings.
- **Records.** Each review record names the table by a digest of its key and carries the reference minute, its kind and the card's efficiency, so a verifier rebuilds the same table and must reach the same decision. Recorded candidates are capped at 10 per group, with counts of everything on offer. Each also states the intake rule (`intake_study`), the minimum its level was read against (`amount_min`) and the cards left unfinished (`unfinished_cards`, `unfinished_minutes`); a record without them was written before the rule existed and is re-derived under the old one (for the cards left unfinished, `finishing` in place of a level below a good time).
- **Small collections.** Below 50 contributing cards **[guess]** the urgency reference and the reference minute come from the table's grid instead of the collection, and the display says so.
- **Answer times** are the owner's medians on review-phase answers: 3.2 seconds recalled, 6.2 not recalled.

### Known weaknesses

- **The caveat about long-range predictions** was on almost always while a sitting stopped under the minimum and left about 1.9 minutes of due work to age. With no minimum while reviewing, a sitting worked to the end of "good time" leaves no due card behind; whether the caveat still shows too often has not been re-measured.
- **Raising the recall threshold moves the level sharply.** At 0.85 the owner's collection read "good time" with 6.8 minutes waiting; at 0.90, "work right now" with 17.8.
- **Under the flat kind of fit a deck being learned reads urgent within half a day.** That is the model's belief, not a tuning error; the damping exists to keep the app from landing there by chance.
- **A marked guess is as harsh as a lapse.** A half-known card marked as a guess takes the model's full penalty.
- **Status takes about 0.6 seconds** on the owner's collection, and Home re-reads it whenever it regains focus.
- **Not seen in real use:** real key presses, audible sound, behaviour across sleep, a release build. The 12-hour hold and the follow-up were shown by a test's timeline, not in real time.
- Running the test suite leaves the app binary without its front end; `CLAUDE.md` says how to build it for a run.
- **Efficiency depends on the kind of fit**, and is an estimate wherever it appears. On the owner's collection under the fit in use: 3.6 minutes of unflagged early work at 90% or better, 5.0 at 70%, 13.8 at 40%. Earlier text quoting 16 to 19 minutes came from an older recipe on a simulated collection and is wrong.
- **Most of the best early cards score above 100%**, up to 280%: efficiency is measured against an average minute at the threshold, and young cards beat that average before they are due. One threshold for every card is not the model's optimum.
- **The reference minute drifts** about 0.1% per review, since it is pooled over the whole collection; a card's efficiency moves slightly with unrelated reviews.
- **The event log is copied whole as a backup on each open after it has grown, and old copies are never removed.** Six hundred command-line runs left 1.5 GB. No pruning rule exists; the owner has said not to worry about it for now (2026-11-12).
- **Status reads the whole log once per call**: 0.19 s after 400 reviews, 0.68 s at 1,500.

### One ordering by value per minute: measured, not adopted (2026-11-12)

The owner asked whether ordering every card by value per minute, instead of by group, would learn better. Simulated: 15,000 histories of 120 days, 20 seeds, three fits, daily budgets of 5 to 40 minutes, a mature collection, a new deck, both, and a week's absence; also with the scheduler believing one kind of fit while the truth was the other. **[simulated]**

- On a mature collection every merged ordering is within 0.4% of the grouped one.
- On a new deck with little time a merged ordering holds 1 to 57% more knowledge, but only because it lets new cards in before the day's due work. A control that does that alone, without efficiency, gains the same; a merged ordering that keeps new cards waiting gains nothing.
- The gain is breadth for depth: at 5 minutes a day, 80 deck cards solidly known at day 120 against 181, twice as many cards below 50% recall, and due cards waiting 34 days against 3.
- Under the wrong kind of fit the merged orderings lose 3 to 10%. Efficiency answers "what is it worth to keep this card at this recall from now on", not "what is it worth to rescue this overdue card today".
- Within the cards not yet due, efficiency order beats lowest-recall order by up to 1.8%. That is where it is used.
- Returning cards stay on their timers: the model is unreliable within a day, and deferring confirmations would spoil the experiment.
- **Intake mattered more than order.** With early reviews counted toward the daily target, a learner who fills the target every day admits 110 new cards in 120 days where 195 would otherwise enter.

### New cards and the model's confidence (2026-11-12)

The owner suspected the model trusts new cards too much. Checked on the history: each card's first review on a later day (1,632 cards), predicted against actual, with fits that had not seen the card or the period as well as the fit in use. **[measured]**

- Overall 42% predicted against 38% recalled.
- **Cards that struggled on day one are over-rated.** Seven or more showings on the first day: 28% predicted, 17% recalled (782 cards); faces failed on first sight: 34% against 25% (444). Cards failed first but settled in two or three showings are under-rated: 42% against 58% (163). The model does not penalise first-day failures enough. Per-deck starting values do not fix this; a rough correction by first-day showings and failures does (faces with 7 or more showings: a gap of 15 points down to 2).
- **A first-sight pass is a compromise between two kinds of card.** Its starting stability is 3.6 days in the fit in use; refitted separately, about 9 days for guessable cards and under 1 day for the rest. Non-guessable first-sight passes: 89% predicted, 77% recalled (102 cards, thin). Guessable ones: 89% against 97%, under-rated because the model has no guessing floor.
- **The first interval after a first-sight pass has no support.** It is about 6 days under the fit in use (the "6 to 28 days" elsewhere in this section spans different fits). No first-sight pass in the history was first re-tested at 6 days or more; the only evidence near that interval is guessable cards.
- **The error does not outlast one later-day review.** At a card's second later-day review the effect of first-day showings is gone (coefficient −0.82 at the first, −0.06 at the second); what remains is an over-reaction to a failure at the first: such cards are recalled 46% against 37% predicted (1,003 cards). So no first-day correction is needed; the follow-up review at the end of the hold is the first later-day review, and it stays. **[measured, 2026-11-13]**
- **One common starting value, the owner's suggestion, was tested and fails.** Fitted, it falls to a minute or two because 82% of first showings are failures, and first-sight passes are then under-rated by 12 to 52 points; the model's ordinary updates cannot make up the difference even when refitted for it (three parameters go to their bounds). FSRS-7 has no separate same-day rule: one update runs on exact elapsed time. **[measured]**
- **Fitting the first-sight-pass start without guessable cards helps.** It gives about 1.4 days (0.9 to 1.5 across folds) in place of 3.6, removes the gap for non-guessable first-sight passes (−12 to +1) and puts their next review at about 17 hours in place of 6 days, without harming later reviews. Thin: 102 cards. **[measured]**
- **The library's fit is not a converged optimum, and converging it was tried and not adopted (2026-11-13).** The trainer's nine passes stop at an objective of about 3472; the true optimum under the library's own constraints is 3436.7, and running the trainer longer never reaches it (it stalls 22 to 60 above, at a point set by its step size). An earlier note here that the pass starts run to their 100-day bound at the optimum was an artefact of that study's fitter and is withdrawn: at the optimum the first-sight-pass start is 3.8 days. **[measured]**
  - A converged fit taken as the best of about 40 starts no longer depends on the seed, and its projected workload holds within about 15%.
  - The long range is still not identified: recall a year after two passes can sit anywhere from 0.25 to 0.60 at almost no cost, and resampling the cards moves it from 0.35 to 0.71. No way of fitting settles what this history does not contain.
  - The kind that levels off is rejected once fits are converged: it is worse on held-out reviews by 0.004, more than ten times the 0.0003 of section 15, which compared unconverged fits. The fit in use is of the other kind, so nothing changes; a refit that lands on the levelling-off kind should be treated as a worse fit, not an equal one.
  - Held out by time, every converged recipe predicts the latest period's long-gap reviews worse than the library's fit. In that period non-guessable cards after gaps over 30 days were recalled 77% against 88% predicted by the fit in use: it is over-confident at long range for real cards. Thin: one period, about 600 cards.
  - Giving an owner-marked guessable deck its own first-sight-pass start lowers the other cards' start to 0.9 days and helps held out by card, but fails the same by-time test. Leaving guessable cards out of the fit, a guessing floor, and a pull toward default starts gave nothing. Selecting cards by their own outcomes to exclude them biases the fit, as expected.
  - Decision: the app keeps the library's trainer and best-of-40 selection. What would identify the long range is unchanged: non-guessable mature cards deliberately left about four months.
- This program's own log will not repeat the inflation from guessing where a guess is marked, since a marked guess counts as not recalled.

### Fitting from the app, and the card frame (2026-11-14)

- **The model is fitted from Home or by the app itself.** A 40-seed fit takes about 1.4 seconds on the owner's history **[measured]**, runs on background threads at low priority, and never blocks reviewing. A fit asked for by button is applied when it finishes. An automatic fit is checked for at start-up, after an import and whenever Home refreshes, and its result is applied only while Home is showing, never during a sitting; the efficiency table for an adopted fit is started in the same step.
- **When an automatic fit is due.** With no fitted model in use (none, or the library's defaults): as soon as the history can train one. Otherwise when reviews, or Anki rows changed by an import, have grown by the setting's number since the last attempt (500 **[guess]**; 0 turns automatic refits off, not the first fit). An attempt that kept the fit in use counts. After a failure, automatic fits hold back until the history has moved on.
- **Kind.** A first automatic fit takes the lowest loss among fits of the kind whose recall keeps falling when any seed trained to it; an automatic refit never replaces such a fit with one that levels off. Both rest on the 2026-11-13 study. A fit asked for by button or command line still takes the lowest loss, with the larger margin for a change of kind. There is no rule for leaving a levels-off fit automatically.
- **With no model, nothing is scheduled**; Home says the first fit is running.
- **The card frame is built once per document and swapped only when the next is painted**; header and footer have fixed heights. The owner saw a flicker on every key in real use: the frame was being rebuilt on every state update, each rebuild began blank, and grading removed the frame while loading. A side's keys and buttons are accepted only once that side has been reported on screen, so a key cannot act on a card not yet visible (found in review: a quick second key after leaving the undo view graded the card underneath).
- **Media in a card is addressed by its content hash**, so a file a later import changes is never shown stale.
- **Not verified on a real display:** that large pictures decode before the swap, and focus with real keys. The release build is made with `npx tauri build --no-bundle` in `app/` and keeps its data in `~/.local/share/shuhari`.

### Left to build

- **The chart page** still shows measurements from before the build.
- Setting cards aside under overload, export to Anki, answer sets and a guessing floor, and the withheld-cards experiment remain as in section 15.

### Questions waiting for the owner

1. Whether a marked guess should stay as harsh as a lapse.

## 17. Android: a debug build for trying it out (2026-11-15)

The owner asked for an Android port reusing the UI and the logic, as a brief trial before a sync server is designed. What exists is a debuggable build installed over USB, with a copy of a desktop store pushed onto the phone. `CLAUDE.md` has the commands.

- **What carried over unchanged:** the core (its tests pass on an x86_64 emulator; the arm64 build was tested only under the emulator's translation) and the whole front end. The shell has an Android entry point; the store lives in `shuhari/` under the app's private directory.
- **What Android needed:** a store lock by `flock` (the standard library's lock call is unsupported there; it is the same system call on Linux); event times rounded to whole milliseconds (Chromium's WebView reports fractions); the media address in the form Android serves it (`http://shuharimedia.localhost/`), with the card's and the page's content-security rules naming that one origin; standard output sent to the system log; the Back key leaving the review screen; a touch layout by media queries; a clean process exit.
- **Same meaning as the desktop:** a card stays up while the app is in the background and the time away is a focus lapse. If Android ends the process the card that was up is abandoned at close, or not recorded if the process is killed outright; graded reviews are written at once and survive.
- **Background work:** the efficiency build runs at low priority on both platforms, and on Android leaves two processors free. On a four-core emulator the app took about 6 minutes to build the table for a test store; a pushed store brings its table with it. **[measured, emulator only]** On the owner's Pixel 9a a 40-seed fit asked for from Home took about five seconds (owner's report, 2026-11-16); the table build is not timed there.
- **The copy is throwaway.** It keeps the desktop's device id, so its events must never be merged into the desktop's log; each carries an Android build id in `client.build`. The debug app is to be uninstalled before the sync project starts. Cloud backup and device-to-device transfer of the app's data are turned off.
- **Not built, by decision:** importing through a file picker, export from the phone, a signed release. Sync came later (section 18) and replaced the pushed copy with a fresh install that joins.
- **On the owner's phone (2026-11-16):** installed, a pushed copy of the real store opened, and it "seems to work in general". Not checked: sound actually heard, dark mode.

## 18. Sync between devices: the design (2026-11-17)

Decided with the owner, and built in four stages (below).

**What the owner wants.** Both devices (desktop, phone; later perhaps more) work offline and merge later. The server is a relay and backup on a machine of the owner's, reachable from anywhere; it may read the data. One user for now, without foreclosing accounts. Good research capabilities later.

**The design, in the owner's terms:** the log is a set of timestamped records; merge them and recalculate.

- **Merge is a union by event id.** Events from other devices go into the same `event` table as local ones, verbatim, with their own device ids. Event ids are random, so a restored backup or a copied store only contributes more events; there are no forks to detect.
- **State is recomputed in timestamp order**, ties by device id and event id, where today it is folded in the order events were appended. On the owner's log the two orders are the same (382 events on 2026-11-14: the clock never steps back and no two events share a timestamp). **[measured]**
- **References are by id, not position.** A correction applies to its review wherever each sorts. Settings and the model in use are the latest by time.
- **The server is a mailbox.** It numbers events as they arrive; a device asks for everything after the last number it saw and sends what it has written since. It stores files by hash: Anki snapshots, media lists, media. A device does not merge an import until it holds that import's snapshot and media list (files first). Efficiency tables do not travel: each device builds its own.
- **One marker per sync:** an event saying "I now hold everything on the server up to number N". It is what lets anyone reconstruct later exactly what a device knew at each of its decisions, which timestamps alone cannot tell (a review made offline at 10:00 and synced at 18:00 was unknown to another device's 14:00 decision). It is recorded from the first sync because it cannot be recovered afterwards; the tools that use it (replaying another scheduler against the history) are not built now.
- **Refits:** a device holds off on an automatic refit until it has checked the server, or tried and failed. If two fits land anyway, the later wins.
- **Media:** only media that a card references leaves the desktop (222 MB in 455 files of the owner's store; 412 MB in 1,250 files are leftovers that Anki keeps from deleted notes until its media check is run, and stay on the desktop). **[measured]**
- **Clocks:** timestamps are trusted. A device whose clock was wrong puts its events from that spell where its clock said. Cards reviewed under a clock that ran ahead look just reviewed until real time passes the stamp; a setting or model written under it stays in force over later ones until then, on every device, and a change that loses to it is written and reported as not in force. A device warns when its clock disagrees with the server's.
- **Versions:** a device ignores events it does not understand, as now, and says an update is available.

**Given up, knowingly.** Checking one device's decision records on another device now (the marker keeps it possible later). A defined outcome under badly wrong clocks. Merging two offline settings changes field by field: the later change wins whole.

**Considered and dropped (2026-11-16 to 17).** A first design kept a separate chain per device, hash-linked, with merge markers naming chain positions, a causal ordering and fork detection, so that every decision record could be re-derived exactly on any device. A hostile review found it sound in its ordering but fragile around restored backups and missing files, and the owner judged it overcomplicated for what the data is. Measured on the way: a model fit is not bit-identical between x86_64 and arm64 (the fitting library uses a different kernel on ARM; same seed chosen), which does not matter since a fit's parameters travel in its event; predictions, scheduling and the efficiency table were byte-identical between the desktop and an arm64 build run under translation; Android on x86_64 differs from the desktop by one unit in the last place in one maths function. **[measured]**

**Build order.** The core change first (merge by id, fold by timestamp, the marker), tested between local stores with no network; then files, the server and its client; then the app and the phone's join, which retires the push script.

### Stage 1 as built (2026-11-17): merging in the core

No network yet. What exists:

- **Order.** The fold takes events by `(time, device id, the writer's number, event id)`. On one device that is the order written unless its clock stepped back, in which case events from that spell sort by their times. The per-card rule inside a history (a review never counts as earlier than the one before it) is unchanged.
- **Format 2** adds one nullable column, `origin_seq`: the writer's number for an event received from elsewhere, empty for one written here. A store moves to format 2 at its first merge, after a backup; a store that never syncs stays format 1 and older builds still open it. No event is rewritten.
- **Merging** (`Session::events_merge`) is one transaction: events not held are inserted verbatim; one held with different content refuses the whole batch; a marker `sync-merged {mailbox id, through}` is appended when anything but markers arrived. Refused while a card is up. Two cursors per mailbox (received, sent) are kept in the store.
- **A local event is not always last.** While a store holds an event stamped later than its own clock, a new local event sorts before it and the state in memory is rebuilt; a setting, model, handover or import written then is reported as not in force, naming what stays in force. The decision is made by the same code that decides what is in force.
- **Refits** count what the last fit attempt never saw by arrival: reviews stamped after its cutoff or received after it, and imports received after it. A device counts its own attempt, so it does not refit in a loop while another device's later-stamped model is held.
- **Corrections** apply to their review wherever each sorts.
- **Checks.** Stores exchanging through a test mailbox (two and three stores, random interleavings, clocks apart, partial and repeated batches, a copied store, a restored backup) end with the same events in the same order and the same state, each equal to a fresh rebuild, and every decision record re-derives on the store that wrote it. On the 15 format-1 fixtures and on generated single-device stores whose clock only went forward, everything a decision depends on is identical to the code before, byte for byte in the exported log. **[measured]**

Known consequences, accepted:

- On a store whose clock stepped back, decision records written by earlier code may no longer re-derive: the old code took the setting or model written last, and time order now takes another. The records are kept as written. The owner's log has no step back (382 events on 2026-11-14).
- Reading the log costs about 50 microseconds an event, nearly all of it parsing: 4.6 s at 100,000 events, the same before this change. While a later-stamped event is held, each answer pays for a rebuild (about 5 s at that size, 80 ms at 1,000). At about 100 reviews a day that size is years away. **[measured]**
- A first design for the order kept each device's written order with a running maximum of its clock and a one-week limit on stepping back. Review showed it kept a wrong-clock spell in force on a single device and reordered a restored store's older reviews; it was replaced by plain timestamps.

### Stages 2 and 3 as built (2026-11-18): files, the server, the client

What follows in this subsection is how the round and the files work; how the server stores things and how a device signs in was replaced the same week by "Encrypted on the device", below.

- **A new mailbox id at every server start.** Devices keep their cursors per mailbox id, so after a restart or a restore each device sends everything it holds and takes everything once. Nothing has to be remembered after restoring a server from a backup.
- **One round** (`shuhari-cli sync`): upload any required file or referenced media the server lacks; send events (everything held, on first contact with a mailbox id; afterwards what was written here); take events page by page, fetching each page's snapshots and media lists first; then fetch referenced media, one file at a time. Sending needs no session state and may run with a card up; merging stops quietly if a card goes up and resumes later. A file that cannot be sent or fetched is reported and does not stop events, except that receiving stays stopped at an import whose snapshot no device can supply.
- **The index** applies the imports it lacks when its list is a start of the log's, and otherwise rebuilds, keeping the efficiency table.
- **Checks.** Real process kills of client and server during 20,000-event exchanges and 100 MB transfers, concurrent devices, three stores with clocks apart, server restarts and a restore: no event lost or doubled, stores identical. **[measured]**

### Encrypted on the device (2026-11-18)

The owner asked for the server's data to be encrypted and files de-duplicated across users, then chose the way other sync services do it (Bitwarden, Firefox Sync, Standard Notes): the device encrypts, and the server never sees a password or plaintext. Nothing had been deployed, so the earlier server format and `sync.json` are refused, not migrated. Three earlier shapes were built or designed and dropped on the way: per-device tokens, a server holding password hashes with a lockout, and encryption done by the server.

- **Keys.** The device stretches the password with argon2id (64 MiB, 3 passes; constants in the app, so a server cannot weaken them) over a salt made of the user name and a random salt kept with the account. Two values come of it: one presented to the server as the sign-in, one that unwraps the account's master key. The master key is random, made by the first device, and kept on the server only wrapped. A device keeps the sign-in value and the master key in `sync.json`, not the password.
- **Accounts.** The operator's `user add` prints a one-time setup code. The first device uses it with a password the user chooses there; other devices need the user name and password. A password change is made from a device and re-wraps the master key under a new salt. A forgotten password is the operator's `user reset`: the data is deleted, a new code is printed, and devices send everything again. After a reset or a change, old sign-in values stop working even if the same password is chosen. The operator never knows a password or a key.
- **Events** are each sealed on the device (XChaCha20-Poly1305, a random nonce, the event's id bound in), padded to a multiple of 256 bytes. The server keeps the id and the ciphertext and passes over an id it holds. It checks nothing about content.
- **Files.** A picture or sound is sealed under a key derived from its own bytes, so the same file from two users is one stored copy; snapshots and media lists use a per-user key. A stored copy's id is the hash (SHA-3) of its ciphertext, which the server verifies on upload, so nothing else can be put under an id. Each user's own sealed records say which names map to which stored copy and key; the server keeps no list of who has what. There is no linking by hash: fetching by id returns ciphertext, and the id and key can only be computed by someone who holds the file.
- **Records a device cannot use** (damaged, written under another key, or by a newer version) are skipped and counted on Home, and the round goes on. A gap the server leaves in its numbering is still refused.
- **Every write names the mailbox it was meant for**, so a reset during a round cannot land old-key records in the new account.
- **Expiry.** Each round tells the server which stored files the device still uses. At server start, files unused for 365 days (owner's choice), counted from the newest use, are deleted; devices upload them again if needed.
- **What the server and its operator can still see or do** (stated in `server/README.md`): user names; per user the number of records, their sizes in 256-byte steps and when they arrive; the number of files, their exact sizes and last-used days, enough with few users to tell whose are whose; that some user holds a given exact picture, to anyone who has that picture; deletion, withholding, reordering or rolling back of records, which devices do not detect. The sign-in value is only as strong as the password and the server does not limit attempts; it alone can change the password and lock the others out, for which a reset is the remedy.
- **Checks.** Every pinned value recomputed with two other libraries; 118 captured requests and the server's whole disk searched for the password, every key, event text and media names in plain, hex and base64, with no hit; 60,000 hostile server answers without a panic; three devices under real kills and a restore, identical stores. A full mutation pass on the first version left seven gaps, each then given a test; of the later pass 16 mutants were killed, one survived (the test of the cap on JSON answers is weak) and three were not run. **[measured]**
- **Cost.** A first exchange of 20,000 events 2.5 s (1.6 s before); 200 MB of media up 3.7 s, down 0.2 s; stretching a password 80 ms on the desktop, 185 ms on the Android emulator. **[measured]**
- **Known gaps.** Records skipped as written by a newer version are offered again only after a server restart, even once the device is updated, and the skipped counts are kept in memory. Files are held whole in memory on both ends. The self-drive sync script was changed after its last run. Not tried on a real phone or behind a real proxy.

### Stage 4 as built (2026-11-19): sync in the app and on the phone

- **Home has a Sync block** (since 2026-11-29 a page of its own, section 22): server, user name, password and (first device only) the setup code to set up; a state asking for the password again after it was changed elsewhere; a control to change it; then the last result, "Sync now", "Forget this server", and warnings as plain lines (connection not encrypted; this device's clock differs from the server's; a newer version wrote part of the history; files skipped, damaged or absent; media not all here; receiving stopped at an import no device can supply). Its state comes from its own command, so it shows even when the store's status cannot be read.
- **When it runs.** A whole round at start, whenever Home is shown again, and on the button. A send only, after an answer (at most every 30 seconds **[guess]**) and when the app goes to the background, so reviews made on the phone leave it without a return to Home; since 2026-11-29 also at once after every other write (section 22). No timer. One round at a time; what is asked for meanwhile runs once after.
- **Reviewing is never held by the network.** The session lock is taken for each local step and never across a call to the server. A merge is refused while a card is up; the round stops quietly and resumes at the next trigger. Forgetting the server or setting up another abandons a round under way at its next step.
- **Automatic refits wait** until one round has exchanged events or failed since start, when sync is set up. A fit asked for is not held.
- **The phone joins from a fresh install** with its own device id: enter the three fields and the first round brings everything. Cards are usable as soon as events are in; pictures that arrive later appear without a restart. The script that pushed a copy of the desktop's store is removed, and the debug app installed before sync existed must be uninstalled first (it shares the desktop's device id).
- **A development build on the desktop does not sync** unless a run allows it (`SHUHARI_SYNC_ALLOW=1`): a copy of a synced store carries its password and device id, and a development build pointed at one would push whatever the copy holds, scripted reviews included, as the original. The release build is unaffected; the phone's debug build syncs, as its store is never a copy. `shuhari-cli sync` on a copy would push as the original, and runs only when asked.
- **Checks.** 720 reviews on one device beside looping rounds and a second device feeding events: no error, stores identical. Kills mid-merge and mid-download on the emulator: store intact, sync resumes. With sync not set up the app opens no network connection. The device's keys are in `sync.json` (mode 600) and nowhere else: not in the app's state, logs, the phone's log or snapshots. **[measured]**
- **Known limits.** A stalled file transfer can hold a round for up to 30 minutes (the HTTP client has no stall timeout); Home shows it and Forget gets past it. Android does not block plain HTTP from this app, so the warning on Home is the only guard. Closing the desktop window does not send; answers from the last 30 seconds go at the next start. A round re-reads what the whole log needs under the lock: about 75 ms at 20,000 events. Not tried on a real phone.

Left to build: nothing of this design. Not designed: checking one device's decision records on another; field-by-field settings merges; a signed release for the phone.

## 19. Deck import: Shuhari keeps its own collection (2026-11-22)

The owner asked for a way to import a deck file, with the option of removing cards a newer version of a deck has dropped, built to last. Until then the cards in force were whatever the latest import of the whole Anki collection held.

**The design.** A deck import merges an Anki deck package (`.apkg`) into the collection in force and stores the result as a new, whole collection snapshot, recorded as an ordinary import event with an optional part saying what was merged. Nothing downstream changed: the index, rendering, sync, the server and the phone see one more import. An older build reads it as an import and gets the right cards (checked by reading the code, not by running one). The alternative, an index over several content sources, was not built: it would have touched everything that reads cards, for no gain the owner needs.

**The rules of a merge** (owner's decisions marked):

- Notes are matched by Anki's stable note identifier, cards by note and template, decks by name. A matched card keeps its row, so its identity and history; a matched note becomes what the file says, whatever its age (owner: a deck import makes its notes equal to the file's). Anki itself updates only when the file is newer.
- A deck the file brings that does not exist is created and handed over at once, since nothing else could schedule it.
- **Removal is an option, off by default** (owner): cards of the decks the file contains that the file lacks are listed in the preview either way, and removed only when asked. A removed card behaves as one deleted in Anki: it is no longer shown; its reviews stay in the log and in what the model is fitted from.
- A note type of the same id and shape is replaced by the file's; one whose name is taken is renamed as Anki does; one of the same id and a different shape is refused.
- Refused, naming what clashed: a media name already used by a different file, an id already used by a different note, a note type of a different shape. Renaming on a media clash is left for later.
- Review history in a package is not imported. Anki's review log is carried over row for row, and an import that would show any row as new, changed or vanished is refused as an internal error.
- A deck file can be the first thing imported into an empty store: the merge then starts from an empty collection of Shuhari's own.

**An Anki collection import after a deck import** would drop what deck files brought, since the latest import is the whole truth. The owner: replace entirely, with gigantic warnings; more if people ask. So it is refused unless forced; the refusal counts the cards that would go, and the app's replace button works only for the count and the collection it was shown for.

**A package is a stranger's file.** It is copied once and only the copy is read; every size, count, id and number in it is bounded; tables must be plain tables; templates are bounded in length, nesting and total work; note-type styling is capped and is now processed once per note type instead of once per card (a megabyte of styling cost 33 ms per card per rebuild before, **[measured]** in a debug build). The renderer itself refuses templates nested deeper than 64, whatever their source. A merged snapshot too large to sync is refused before it is recorded.

**What was checked. [measured]** On a scratch store built from the owner's downloads, importing version 6 of the face deck over version 10 with removal on gave 2 added, 12 changed, 2 removed, the difference computed by hand beforehand; the deck then equalled version 6 and the 449 kept cards were unchanged row for row; the same file again changed nothing. On a copy of the owner's store a 36-card package created its deck, left all 51,582 rows of Anki history in place and left the model's state identical for the eight reviewed cards compared. Two independent reviews (core, app) found no loss of history; what they did find (overflow from package values, unbounded styling work, duplicate ids reaching an empty store, a replace button that could go stale) is fixed.

**Not verified.** The fixes made after each review had no second review. No older build was run against a deck import. The Browse button was not pressed in the real app (the scripted run types the path); the Android build compiled before the app's last fixes and was not installed.

**Known limits.**

- Two devices importing at once: the later import in the log's order is in force whole, as before. A deck import records which import it was merged into, and status warns when that was not the one just before it.
- The merged snapshot is not guaranteed to be a file Anki would accept back (sort fields of other notes after a note type changes, the tags table, deck settings), which matters when export is built.
- Older package formats (Anki's legacy export, and most third-party generators) are refused as older; so are packages that were re-zipped with compression.
- No import on the phone: there is no way to hand it a file yet. The desktop imports and the phone receives it by sync.
- Adding cards to a deck changes the guessable shares of the cards already in it (section 16).

## 20. Browsing cards (2026-11-23)

The owner asked for a list of cards like Anki's Browse, with a text search to find a card. Built read-only: Home's "Browse cards" (desktop and phone) and `shuhari-cli browse`.

- **The list** is every card of the collection in force, ordered by deck, question and id (lowercased code points, not a language's collation: Turkish ç, ğ, ı, ö, ş, ü sort after z). Each row: question and answer as one line of text, deck, a state (can't be shown, suspended, in Anki, new, reset, learning, relearning, due and when, or reviewed but not scheduled) and the review count. The answer drops the question only when its template begins with `{{FrontSide}}` and a space follows the question's text, so text is never cut, only sometimes not shortened.
- **Search**: case-insensitive (the whole string lowercased, the dot of a lowercased İ dropped; not accent-insensitive), every word of the query must occur in one of the question, answer, a field, the tags or the deck name. At most 1,000 characters.
- **A card's detail**: question and answer in the review screen's card frame, its fields, tags, state and recall now, and its history of Anki rows and Shuhari reviews.
- **Cost [measured]** on 20,000 generated cards in a release build: a search 0.3 to 2.5 ms; the text built once per import in force, about 0.3 to 0.4 s, off the session lock in the app, one build at a time; a card's detail 25 to 38 ms (the higher figures on a loaded machine).
- **Browsing writes nothing**, the index included (tested from a cold session).

**Not verified**: not run on the owner's collection or on the phone. Sounds are listed by name in the detail, not playable. Editing, suspending, sorting by column and Anki's search syntax are not built.

## 21. What a new card costs depends on its deck (2026-11-24)

The owner found the new Pokemon Type Summaries deck brutal and asked whether the model accounts for decks being harder. Nothing did: one parameter set, the same start for every new card, and intake charging every new card 0.65 first-day minutes.

**The study [measured]** (on a copy of the owner's store; scripts kept with the session, not in the repository):

- First-day study minutes per new card by deck: Pokemon Types 0.19, Faces 0.63, deleted cards of 2023, 2024 and 2025 0.39, 1.03 and 0.71; Pokemon Type Summaries 3.08 over its first 6 cards (all six above 0.65). The deck explains about a quarter of the card-to-card variance in first-day and 30-day cost (shuffle test p < 0.001); the 30-day cost is 2.8 to 4.3 times the first day's in every deck. Few decks, from different years, so era is mixed in with deck.
- The Summaries deck is dear because of time per showing (26 s against 2.4 to 5.9 elsewhere), not more showings. The old Pokemon Types deck began nothing like it, so it is no prior.
- **Starting a new card at its deck's difficulty in the model: not built.** Out of sample it improves log loss by 0.0002 to 0.0006, a tenth of what fitting to the owner bought; the first grades already separate the decks.

**Built: intake charges each deck's own figure.** A deck's figure is the mean first-day study minutes of its cards' first days (from the first review through the one that ends the first day; Anki runs end at graduation, Shuhari's include the next-day follow-up), with a card still in its first day counted as its minutes so far plus its phase's rest, never below the finished cards' figure; shrunk toward 0.65 as (n x mean + 3 x 0.65)/(n + 3) **[estimated]**, and called rough under 10 first days **[guess]**. Part of the live state, from eligible cards only (suspended cards, leeches among them, are left out, so a hard deck may read low). A new card is offered while its own deck's figure fits what the target leaves; the rests of cards in their first day are scaled by their deck's figure over 0.65 (**[guess]**). Each record states the rule (`intake_cost`: `deck-first-day` or `fixed`) and the figures that decided; a record without it is worked out again under the fixed 0.65. Home and `shuhari-cli status` show each deck's figure, and say when a deck's new cards are held by their cost.

**On the owner's store at merge [measured]:** Faces 0.63, Pokemon Types 0.19, Summaries 2.31 (rough, 6 first days). About 8 Summaries cards fit an empty 20-minute day, where the fixed charge admitted about 30.

**Known limits.** A deck whose figure exceeds the whole daily target is never taken automatically (Home says to use New card). The rests and their scaling are guesses. Not run in the app or by self-drive; the wording is checked by unit tests.

## 22. Home in pages, and every write sent at once (2026-11-29)

The owner changed the target daily work on one device and found it never reached the other. The log showed no settings event on either: the edit had never been saved. Save sat at the bottom of a Home that had grown to eight sections in one scroll (Review, Sync, Last import, Import from Anki, Import a deck file, Decks, Model, Settings), and leaving without it dropped the edit silently. Looking into it also showed that a write made on Home started no sync: only answers sent at once, so a saved change waited on its device until something else started a round.

- **Home is what to do now.** Main holds the indicator, Start, New card and Browse cards, with one line for each page where something waits (sync not set up, off, waiting for the password, its last round or sending failed, or warnings; nothing imported on the desktop, an import running, or the replace-everything question; no model and too little history to fit), each with a button to that page. Settings (the form, then the model, then the version and data directory), Sync, and Collection (the last import, both imports and the decks) are pages opened from main, with Back, Escape (not from inside a field) and Android's back key returning to it. They are pages of the one Home screen, so Home's refreshes and sync polling run on all of them; returning to main is not Home shown again and starts no round.
- **Settings keep an explicit Save, and warn** (owner's choice over saving each field as it is left). Only the fields edited are held, each untouched field showing the setting in force, so settings a sync brings in show through. Back with unsaved edits stays on the page and offers Save and go back, Discard changes or Keep editing; Save stays in view at the foot of the page, says "Saved." once a save has landed, and Back is ignored while a save runs. A save the core refuses as the user's is shown in the form. An edit that only restates the setting in force follows it when a sync changes it.
- **Every write is sent at once.** Settings, deck handovers, both imports and a stored fit (asked for or automatic) now ask for a sending as soon as they are written; answers keep their pace of one sending per 30 seconds **[guess]**, and corrections and a card taken down go with the next sending or round. The same step counts each write toward the next backup, which fits had skipped. After a write Home reads where sync stands, so the sending shows.
- **Checks.** Each kind of write reaches a test server with no round asked for, a save within the answers' pace still sends, and fits count toward backups (app tests). The self-drive scripts `home` (the unsaved warning, Keep editing and Discard among its steps), `browse`, `deck`, `sync`, `indicator`, `stage4` and `fit` pass through the new pages. **[measured]**

**Known limits.** Closing the window, or Android ending the app, with unsaved settings loses them without a warning. A setting changed by a sync under a field being edited is not pointed out: the edit wins at Save. The Sync page's forms are not guarded, as no password or code may enter the app's state. A failed sending is not retried until the next trigger, and a sending's file warnings show only at the next round. A device sitting on Home still takes in another's changes only at start, when Home is shown again, when the window comes back, or on Sync now.

## 23. The rename from Ezber to Shuhari (2026-12-01)

The name Ezber was taken by someone else; the project became Shuhari (守破離, the stages of mastery), with shuhari.org in view. The owner, the only user, wanted the old name gone everywhere, the sync encryption included. Done before the release workflow and the signing key, so that those are born with the new name.

- **The store's files take the new name** (`shuhari.db`, backups `shuhari-…`, scratch files `shuhari-tmp-…`, the server's `shuhari-server-tmp-…`). A store whose log is still `ezber.db` has it renamed to `shuhari.db` under the store's lock at open, before anything reads it, with any rollback journal beside it, in every open mode, read-only too (a rename changes no byte); a directory holding both is refused. Backups and scratch files under the old prefixes are still the store's own. The frozen test stores keep `ezber.db` and their `ezber-test` client, and so test exactly that path. An old build can no longer open a store a new build has opened (it finds no `ezber.db`): the stale old binaries are deleted at the switch.
- **The sync encryption's labels became `shuhari-…`** (`sync/src/crypt.rs`), with the known-answer vectors computed again apart from the code (Python's `hashlib` and `hmac`, OpenSSL's argon2id, HChaCha20 by hand around the `cryptography` package, which reproduce the old vectors under the old labels exactly). Every account, wrapped key, record, link and blob made under the old labels is unreadable by new builds, and a server must run a new build before devices upload to it (it checks each blob against its id, whose hash is labelled too). `sync.json` went to format 3; one of format 2 is refused, saying the account is reset once on the server and each device then sets sync up again.
- **The desktop's default store is `~/.local/share/shuhari`** (on Windows `shuhari-store`, logs in `shuhari-logs`). The owner's store moves once, by hand, as a step of the switch (`CLAUDE.md`, "Switching from Ezber"), leaving a file at the old path so that a stale old build finds a file, not a folder, rather than starting an empty unsynced store. A release build refuses to start, with the reason on screen, while the old folder holds a store and the new one does not, or while both do; the file left in its place counts as moved. A development build refuses both folders. There is no move in the app: it would be code for one store on one machine, and could still not stop an old binary making the old folder again.
- **Environment variables are `SHUHARI_…`.** While any variable named `EZBER_…` is set, the app and the command-line tool refuse to start, naming its replacement: an ignored `EZBER_DATA_DIR` would otherwise open the real store, which a release build syncs.
- **Application ids are `org.shuhari.app` (debug `org.shuhari.app.debug`, labelled "Shuhari (debug)") and `org.shuhari.desktop`.** The Android project was moved by hand, not generated again, keeping what section 17 and `CLAUDE.md` list as our changes to it; a test checks that the manifest still refuses backup and device transfer, that the id agrees everywhere it is written, and the debug label.
- **The switch** of the owner's phone, desktop and server is a checklist in `CLAUDE.md` ("Switching from Ezber"), whose order keeps every event: the phone's reach the desktop before the account is reset, and the server runs the new build before any new device uploads.
- **Events record the new client names** (`shuhari-app`, `shuhari-cli`, `shuhari-core`) from now on; events already written keep `ezber-…`, being history. Nothing reads `client.name` back.
- Everything else is a plain rename: crates and binaries, the media scheme (`shuharimedia`), log prefixes and the logcat tag, the HTTP realm, the research package, type and function names, the front end's package and strings.
