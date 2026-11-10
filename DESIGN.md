# Ezber design: the ideal memory-learning program

Compiled 2026-11-10 from design discussion and revised after a hostile review the same day. This is a statement of what we would ideally build and why, not a build plan. Nothing here is implemented.

Each claim carries an evidence label:

- **[solid]** — source code or a paper read directly while writing this.
- **[secondhand]** — known from a summary in `corpus/papers/*/README.md`, or from the reviewer's reading of the paper or notebook. Read the source before relying on it.
- **[guess]** — plausible reasoning with no direct evidence yet.

Papers are cited by author and year; the indexes in `corpus/papers/*/README.md` give the files. Apart from the index files under `corpus/` in this repository, paths beginning `corpus/` or `personal/` are in the reference tree, `../ezber-reference/`, which is outside it (see `CLAUDE.md`).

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

- **This commits us to FSRS-7 or a model of our own.** FSRS-7 does not round (`fsrs-rs/src/model_v7.rs:186`) and is described as the first version designed for fractional intervals (`corpus/src/open-spaced-repetition/srs-benchmark/README.md:46`). **[solid]** It has 34 parameters and has only been skimmed. The population defaults that ship with FSRS-6 were fitted on day-bucketed gaps and cannot be reused.
- **Within-session repetition still has to exist.** New and just-failed cards need to come back within the session; successive relearning is one of the best-supported techniques in the corpus. **[secondhand]** Anki's configured learning steps go away, but something must replace them: either the model covers minutes to hours, or a separate short-term rule does. Rapid within-session repetitions are reported to bias decay estimates, so they should be modelled separately (Liu 2026, **[secondhand]**). A fallback of "never schedule below about a day" can therefore apply only to established cards.

**Elapsed time or number of sleeps?** Open, and there is some evidence. Bell et al. 2014 compared massed, 12-hour same-day, 12-hour overnight and 24-hour gaps between study sessions for Swahili–English pairs: a 12-hour gap that included sleep gave long-term retention similar to the 24-hour gap. **[solid]** (abstract only.) Murre & Dros 2015 found retention jumping upward at 24 hours, attributed to sleep, which a monotone forgetting curve cannot represent. **[secondhand]** For a non-24-hour sleeper the two clocks separate, which makes the owner's own data unusually informative (section 10).

## 3. Objective and preferences

The whole design rests on what is being maximised. This is not yet decided.

**The working definition** is recall probability, summed over cards and over time. Two problems are known:

- With an indefinite horizon the sum diverges. It needs a horizon or a discount rate, and that number is a preference.
- A pure efficiency ratio runs to a corner. In the SSP-MMC-FSRS simulations, knowledge per hour peaks at the lowest retention simulated and total knowledge at the highest. **[secondhand]** Which is wanted depends on how much time will be spent.

**The preference dimensions**, stated so they can be argued about:

1. **Priority** — relative weight between subjects or cards.
2. **When it matters** — a deadline, a horizon or a discount rate. The best spacing depends on it: for tests 7, 35, 70 and 350 days out, Cepeda 2008 found the best single-review gaps, among those tested, were 1, 11, 21 and 21 days; the fitted optimum at 350 days is 23. **[solid]**
3. **Breadth versus reliability** — how much worse a half-known card is than a well-known one. This is what Anki's desired-retention knob stands in for.
4. **Intended study time** — how much you mean to spend in future.

The earlier hope was three settings with (4) observed from behaviour. That does not hold. Time spent in a session can be observed, but the future time that a new card commits you to is an intention. Inferring it from behaviour feeds back on itself: a user who keeps up gets ramped up, and one bad week cuts new cards. Reddy 2016 shows that overshooting a sustainable new-item rate collapses throughput instead of degrading gently. **[secondhand]**

**Proposal [guess]:** ask for (1) and (4); give (2) a default of "indefinitely, discounted at a rate we choose"; leave (3) at a default and expose it only if it proves necessary. At least one of (2), (3) and (4) must be explicit.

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

**Grading successes is undecided.** Anki's Hard and Easy feed the model's difficulty estimate, and dropping them loses information. Response time is the obvious substitute and is used by several systems, but one analysis found answer time orders the buttons as expected for only about 40% of users. **[secondhand]** An optional self-grade after the reveal remains possible.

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

- **Starting point:** FSRS-7, or a model of our own, fitted on exact elapsed time.
- **Response modes need calibration.** Anki data is self-graded and does not record typing; machine-matched recall is stricter.
- **Cards are not independent.** Cards from one note interfere, and edits change what a card is. Treating each card as independent is the assumption most likely to be wrong.
- **Machine-graded data exists** in the Duolingo set (`corpus/data/duolingo-hlr`), as per-word session fractions over two weeks. **[solid]**

## 8. Boundaries

- The core stores events and scores actions. It does not call a language model.
- Similarity between cards is data handed to the core from outside. Embeddings, mnemonic proposals, cluster labels and judging near-miss answers live outside it.
- **Flag for the wider self-directed-learning project.** The objective "recall probability summed over independent cards" cannot express prerequisites, skill transfer, or one exercise practising several things. Several projects surveyed in `corpus/projects.md` are built around exactly those. **[secondhand]** Keep the objective and the item model replaceable.

## 9. Engagement

Removing "done for today" removes a completion signal. MaiMemo treats task completion as a key metric, and their experiment shows a better predictor can still lose users. Zhai 2026 puts dropout inside the scheduling objective. **[secondhand]** A design whose only stopping rule is the user's choice needs a deliberate answer to this, and does not yet have one.

## 10. Evidence we can gather

| Question | Data | Notes |
| --- | --- | --- |
| Fractional-day forgetting | `corpus/data/anki-revlogs-10k-raw` | Exact answer timestamps. |
| Fatigue | Same, plus owner's log | Confounded as described in section 4; answer times capped at 60 s. |
| Sleep versus elapsed time | Owner's Anki log plus Firefox visit times as a wake proxy (`personal/`) | Overlap from 2026-04-18. Reconstruction not yet attempted. In the 10k set, `next_day_at` roughly locates each user's local day. |
| Does value ranking beat a threshold rule? | Simulation | A gate on building section 4. |
| New-card interference | Owner's log, 10k set | Confounded by adding more on good days. |
| Do hints help? | None exists | Randomised: offer the hint on a random half of low-recall reviews, compare the next unaided review. Slow with one user. |
| Typed versus self-graded calibration | None exists | Needs our own log. |

Data on hand: `personal/README.md` and `corpus/data/README.md`.

## 11. Open decisions

1. The objective, including the horizon or discount.
2. Which preference dimensions are explicit settings.
3. Clock, sleeps, or both.
4. How within-session repetition is handled.
5. How successes are graded: self-grade, response time, or neither.
6. Whether the scoring of section 4 earns its place over a threshold rule.
7. What replaces "done for today".
8. FSRS-7 or our own model.
9. The implementation language of the core (Rust is the leading candidate).

## 12. Prerequisites not yet designed

- **Anki import.** The owner's 51,492 reviews are the training data for everything "fitted from the log", so import comes first and must be lossless.
- Card and note content model, including how an edit relates to the card's history. One survey entry calls this the hardest problem. **[secondhand]**
- Sync across devices, platforms, and anything beyond flashcards.
