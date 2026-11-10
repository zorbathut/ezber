# corpus/papers/fsrs — Anki's scheduling lineage: SuperMemo SM-2 → Anki SM-2 → FSRS

Collected 2026-11-10. Scope: the papers, documentation and writeups behind Anki's scheduling algorithms, and the SuperMemo work they descend from. Datasets are indexed separately in [`corpus/data/README.md`](../../data/README.md). General memory science is in `corpus/papers/cognitive/`. Other computational models (HLR, ACT-R, DASH/MCM, Ebisu, MEMORIZE, knowledge tracing, RL schedulers) are in `corpus/papers/computational/`.

## Direct answers

**"Is there an Anki research paper describing how they arrived at their current memory/forgetting algorithm?"** Partly. Anki's current algorithm is **FSRS** (Free Spaced Repetition Scheduler), built by Jarrett Ye (叶峻峣, Junyao Ye) of MaiMemo. FSRS has been built into Anki since 23.10 (2023) as an opt-in alternative to Anki's SM-2 variant. Per the current manual, you enable it globally in deck options. **There is no peer-reviewed paper on FSRS itself.** The academic papers are its direct predecessors from Ye's MaiMemo work, and both are here in full:

1. Ye, Su & Cao, **"A Stochastic Shortest Path Algorithm for Optimizing Spaced Repetition Scheduling"**, KDD 2022. It sets up the DHP memory model (a Markov memory model with half-life/stability, difficulty and recall-probability states, fit to 220M MaiMemo reviews) and the SSP-MMC scheduler, which is optimal-control scheduling that minimizes review cost. → `ye2022-stochastic-shortest-path-spaced-repetition-kdd.pdf`
2. Su, Ye, Nie, Cao & Chen, **"Optimizing Spaced Repetition Schedule by Capturing the Dynamics of Memory"**, IEEE TKDE 35(10), 2023. The journal extension: it adds a GRU-based memory model and closes the predict → optimize loop. → `su2023-optimizing-spaced-repetition-dynamics-of-memory-tkde.pdf`

FSRS v1–v3 (2022) took the DHP model's three-variable "DSR" idea (Difficulty, Stability, Retrievability) and made it trainable per user from Anki review logs. Each later version (v4, 4.5, 5, 6, now 7) was developed in the open on GitHub and evaluated on the srs-benchmark rather than written up as a paper. The "how they arrived at it" record is:

- the FSRS wiki (formulas for every version),
- Ye's own histories: "The History of FSRS for Anki" (LessWrong 2025) and his Zhihu posts,
- Expertium's technical and benchmark articles,
- the srs-benchmark repo,
- the 2026 SBD paper (Schill, arXiv 2610.10548), the first academic paper that analyses FSRS-7 and proposes a smaller alternative model.

All of these are below. The conceptual ancestor is Woźniak's two-component (stability/retrievability) model of memory (1995), also included.

**"Is the raw data available?"** Yes, mostly:

- **MaiMemo** data from the two papers (Harvard Dataverse 10.7910/DVN/VAGUL0): 226M reviews, 829k users, CC BY-NC. Freely downloadable; **downloaded** to `corpus/data/maimemo-ssp-mmc/`.
- **Anki** data used to develop and benchmark FSRS (`anki-revlogs-10k`, 10k users, ~727M reviews; and the older `FSRS-Anki-20k`, ~1.5B reviews): public on Hugging Face but **gated**. You need an HF login and must click to accept the dataset's custom license, so the user has to do this. It's 15.7 GB (or 99 GB for 20k). The exact fetch commands are in `corpus/data/README.md`. A 10-user sample and a one-collection sample are already local.
- **Also downloaded:** Duolingo's HLR data (13M rows), Reddy et al.'s Mnemosyne/Leitner data, the srs-benchmark tiny set, and MaiMemo's 2025 live A/B test of FSRS-3 vs FSRS-6 variants (raw logs).
- **Not available:** AnkiHub's 4.76B-review dataset (private) and the full Mnemosyne logs (author not sharing).

## Lineage at a glance (for orientation only; details in the sources)

| Year | Step | Where to read |
| --- | --- | --- |
| 1985 | SM-0: paper-and-pencil SuperMemo, fixed interval table | `web/supermemo-sm0-beginning-1985-thesis-ch3-1.md`, `web/supermemo-guru-birthday-of-spaced-repetition-sm0-1985.md` |
| 1987 | **SM-2**: per-item E-Factor, intervals 1, 6, then I·EF | `web/supermemo-sm2-original-1990.md` (Woźniak's own text) |
| 1989–2002 | SM-4/5/6/8/11: optimal-factor matrices, forgetting curves, A-Factors | `web/supermemo-sm4-*`, `sm5-*`, `sm6-*`, `algorithm-sm8`, `algorithm-sm11`, `guru-algorithm-sm-5/6/8` |
| 1995 | Two-component model (stability S, retrievability R) | `web/supermemo-two-components-of-long-term-memory-2vm.md` (full paper text) |
| 2005 | Stability-increase function (SInc) | `web/supermemo-stability-article.md` |
| 2006→ | **Anki** adopts and modifies SM-2: 4 buttons, learning steps, late-review bonus; v1 → v2 (2018) → v3 (2021) schedulers | Anki docs in `corpus/src/anki/docs-site/faqs/` (see below) |
| 2011–2026 | SM-15, **SM-17** (DSR model, 2015), SM-18, SM-19 (2024), SM-20 (2026, ML-fitted, ~40 params; SuperMemo 20 also ships FSRS) | `web/supermemo-guru-algorithm-sm-15/17/18/19/20*` |
| 2022 | MaiMemo DHP model + SSP-MMC (KDD'22); TKDE'23 extension | the two PDFs above |
| 2022 | FSRS v1/v2 (private), **v3** (first public, Anki custom-scheduling JS) | `corpus/src/open-spaced-repetition/awesome-fsrs.wiki/The-Algorithm.md` |
| 2023 | **FSRS v4** built into Anki 23.10 | same |
| 2023–2025 | FSRS-4.5 (curve shape), FSRS-5 (same-day reviews), FSRS-6 (trainable curve flatness, 21 params) | same; `web/expertium-algorithm.md` |
| 2026 | **FSRS-7**: fractional intervals, short-term stability, 34 params, 8-parameter forgetting curve | srs-benchmark README; `corpus/src/open-spaced-repetition/srs-benchmark/models/fsrs_v7.py`; `fsrs-rs/src/*_v7.rs`; Schill 2026 §2 |
| 2026 | Content-aware memory models (AnkiHub research funded by Anki), SBD | `web/ankihub-*`, `web/giacomoran-*`, Schill 2026 |

---

## 1. Papers (PDF + `pdftotext` extraction alongside)

Each entry was verified with `file` as a real PDF.

### ye2022 — the KDD paper (FSRS's academic origin)
- **Citation:** Junyao Ye, Jingyong Su, Yilong Cao. "A Stochastic Shortest Path Algorithm for Optimizing Spaced Repetition Scheduling." *Proc. 28th ACM SIGKDD (KDD '22)*, 4381–4390, 2022. doi:[10.1145/3534678.3539081](https://doi.org/10.1145/3534678.3539081)
- **Local:** `ye2022-stochastic-shortest-path-spaced-repetition-kdd.pdf` / `.txt` (10 pp, ACM camera-ready).
- **Copy source:** MaiMemo's own docs page <https://memodocs.maimemo.com/docs/2022_KDD> ("下载原文" link; file on MaiMemo's docs CDN). MaiMemo's <https://www.maimemo.com/paper/> also redirects to a free ACM Author-Izer link.
- **What / why:** builds a time-series dataset of 220M MaiMemo reviews and fits a Markov memory model, DHP (Difficulty–Half-life–P(recall)), whose state is recall half-life, recall probability and difficulty. It then frames scheduling as a stochastic shortest path problem and solves it with value iteration (SSP-MMC), minimizing expected review cost to reach a target memory half-life. This is where FSRS's DSR state and its "optimal retention / minimize workload" thinking come from. Code: `corpus/src/maimemo/SSP-MMC`.
- **Status:** downloaded.

### su2023 — the TKDE extension
- **Citation:** Jingyong Su, Junyao Ye, Liqiang Nie, Yilong Cao, Yongyong Chen. "Optimizing Spaced Repetition Schedule by Capturing the Dynamics of Memory." *IEEE Transactions on Knowledge and Data Engineering* 35(10):10085–10097, 2023. doi:[10.1109/TKDE.2023.3251721](https://doi.org/10.1109/TKDE.2023.3251721)
- **Local:** `su2023-optimizing-spaced-repetition-dynamics-of-memory-tkde.pdf` / `.txt` (13 pp, publisher version).
- **Copy source:** hosted by the authors' company at <https://memodocs.maimemo.com/docs/2023_TKDE>. This is an institutional copy; IEEE Xplore itself is paywalled.
- **What / why:** extends KDD'22 with GRU-HLR, a GRU-based memory model, alongside DHP-HLR inside an alternating "predict memory → optimize schedule" framework, plus deployment notes from MaiMemo. Ye's undergraduate thesis (`web/zhihu/zhihu-626308184.md`, Chinese) is the long version of this paper. Code: `corpus/src/maimemo/SSP-MMC-Plus`.
- **Status:** downloaded.

### schill2026 — SBD, and the first academic description of FSRS-7
- **Citation:** Anders Schill. "Interpretable Memory Models for Spaced Repetition." arXiv:[2610.10548](https://arxiv.org/abs/2610.10548) [q-bio.NC], Sep 2026. Also on Zenodo, doi:[10.5281/zenodo.22727105](https://doi.org/10.5281/zenodo.22727105) (CC BY 4.0).
- **Local:** `schill2026-interpretable-memory-models-sbd.pdf` / `.txt`.
- **What / why:** proposes SBD (Stability, Brittleness, Difficulty), a 7-parameter model fit with L-BFGS. On srs-benchmark (anki-revlogs-10k) it comes within about 1% of FSRS-7's log loss while being 80% smaller and more interpretable. The paper argues that test-set accuracy on logs produced by existing schedulers isn't enough evidence, because a new scheduler must extrapolate beyond them. It also describes FSRS-7 (34 weights, short-term stability state). SBD is in the srs-benchmark tables. Its references are a good map of the field.
- **Status:** downloaded.

### zhai2026 — Ye co-authored RL tutor on MaiMemo data
- **Citation:** Chaofan Zhai, Yicheng Song, Ravi Bapna, Junyao Ye. "Towards Sustainable Learning in Online Education: A Reinforcement Learning Approach." arXiv:[2608.11245](https://arxiv.org/abs/2608.11245), Aug 2026.
- **Local:** `zhai2026-sustainable-learning-rl-ai-tutor.pdf` / `.txt` (53 pp).
- **What / why:** "AI-Tutor" is an RL policy that balances new learning vs review and also models engagement and dropout. It is evaluated on 23M MaiMemo records from 33.7k learners against FSRS-based and DHP-HLR baselines. Relevant because it optimizes for retention of the *learner* (motivation), not only of items. That matches what MaiMemo's 2025 A/B test (`web/maimemo-2025-experiment-docs.md`) found missing. Its data is not public.
- **Status:** downloaded. Borderline lane: RL scheduling generally belongs to `computational/`; included here because Ye co-authored it and it builds on the FSRS/MaiMemo line.

### pokrywka2023 — SuperMemo World's LSTM model
- **Citation:** Jakub Pokrywka, Marcin Biedalak, Filip Graliński, Krzysztof Biedalak. "Modeling Spaced Repetition with LSTMs." *Proc. 15th CSEDU*, vol. 2, 88–95, SCITEPRESS, 2023. doi:[10.5220/0011724000003470](https://doi.org/10.5220/0011724000003470) (CC BY-NC-ND 4.0).
- **Local:** `pokrywka2023-modeling-spaced-repetition-lstms.pdf` / `.txt`. Source: <https://www.scitepress.org/Papers/2023/117240/117240.pdf>.
- **What / why:** SuperMemo World's own ML paper. An LSTM is trained on SuperMemo.com repetition data and compared with Leitner, XGBoost, HLR and the SuperMemo expert algorithm. Forcing the output through an exponential forgetting curve helped. It also has a substantive discussion of which evaluation metric to use (they pick macro-average MAE and likelihood). It's the SuperMemo side's only peer-reviewed ML evaluation.
- **Status:** downloaded.

### maimemo2021 — MaiMemo internal report "A Study of Memory Algorithms 1.0"
- **Citation:** MaiMemo. "A Study of Memory Algorithms 1.0." Internal report dated 2021-07-06, published 2025 at <https://github.com/maimemo/maimemo-memory-research> (repo cloned at `corpus/src/maimemo/maimemo-memory-research`, which also has the Chinese original).
- **Local:** `maimemo2021-study-of-memory-algorithms-1.0.pdf` / `.txt` (English machine translation, 40 pp).
- **What / why:** a pre-FSRS industrial survey and validation. It reviews the Ebbinghaus, SuperMemo/Anki and Duolingo algorithms, then reproduces forgetting curves and stability-growth on MaiMemo's full study records. It reports findings that disagree with SuperMemo's, such as a non-zero long-term recall asymptote. Also covers same-day review scheduling.
- **Status:** downloaded.

### Leads (not downloaded)
- **Woźniak & Gorzelańczyk (1994)**, "Optimization of repetition spacing in the practice of learning," *Acta Neurobiologiae Experimentalis* 54(1):59–62. [PubMed 8023714](https://pubmed.ncbi.nlm.nih.gov/8023714/). No free PDF found. A summary is in `web/supermemo-guru-ane1994-optimization-of-repetition-spacing.md`.
- **Woźniak, Gorzelańczyk & Murakowski (1995)**, "Two components of long-term memory," *Acta Neurobiol. Exp.* 55(4):301–305. [PubMed 8713361](https://pubmed.ncbi.nlm.nih.gov/8713361/). No journal PDF found, but **the full text is on SuperMemo's site** and saved as `web/supermemo-two-components-of-long-term-memory-2vm.md`. Treat that as the paper.
- **Woźniak, Gorzelańczyk & Murakowski (2005)**, "The two-component model of long-term memory. Symbolic formula describing the increase in memory stability for varying levels of recall," presented at *Cybernetic Modelling of Biological Systems*, Kraków 2005. The popularized rewrite "Building memory stability through rehearsal" is saved as `web/supermemo-stability-article.md`.
- **Woźniak (1990)**, *Optimization of Learning*, master's thesis, Poznań University of Technology. The relevant chapters are saved from super-memory.com (`web/supermemo-optimization-of-learning-1990-thesis-index.md` plus the chapter files below).
- **Randazzo (2022)**, *Memory Models for Spaced Repetition Systems*, MSc thesis, Politecnico di Milano (source of srs-benchmark's DASH[MCM]/DASH[ACT-R]). Free at <https://www.politesi.polimi.it/retrieve/b39227dd-0963-40f2-a44b-624f205cb224/2022_4_Randazzo_01.pdf>. Left to `computational/` (DASH family); the author now leads AnkiHub's memory-model research (`web/ankihub-*`).
- **LECTOR** (Zhao, arXiv 2508.03275, 2025) and **ROKAN** (Shen et al., CIKM 2025, doi:10.1145/3746252.3761087): newer models that benchmark against FSRS / MaiMemo data. They belong to `computational/`; listed for cross-reference.
- **Other papers using the MaiMemo dataset**, as listed by MaiMemo (`web/maimemo-docs-dataset.md`): DRL-SRS (Applied Sciences 14(13):5591, 2024, MDPI, open access); "Combining Denoised Neural Network and Genetic Symbolic Regression for Memory Behavior Modeling…" (KDD 2025, doi:10.1145/3711896.3736886); "Evolvable psychology informed neural network for memory behavior modeling" (IP&M 2025); LSTM-autoencoder + CF learner memory (Springer 2024); "Optimizing learning return on investment…" (Educ. Inf. Technol. 2023). These are computational-lane leads, not fetched.

---

## 2. Primary documentation (cloned repositories, read-only, in `corpus/src/`)

| What | Local path | Notes |
| --- | --- | --- |
| **FSRS wiki (current)** | `corpus/src/open-spaced-repetition/awesome-fsrs.wiki/` (HEAD 2026-07-28) | The canonical wiki. `The-Algorithm.md` has formulas and default parameters for FSRS v0–v6. Also: `ABC-of-FSRS.md`, `The-Metric.md` (RMSE(bins) definition), `The-mechanism-of-optimization.md`, `Research-resources.md` (papers/datasets list), and **`Spaced-Repetition-Algorithm:-A-Three‐Day-Journey-from-Novice-to-Expert.md`**, Jarrett Ye's tutorial (the Chinese original is `web/zhihu/zhihu-556020884.md`). |
| FSRS wiki (old) | `corpus/src/open-spaced-repetition/fsrs4anki.wiki/` (HEAD 2026-03-18) | Most pages are now stubs saying "Page moved" to awesome-fsrs. Still unique here: `The-Optimal-Retention.md`, `Advanced-methods-of-optimization.md`, `How-does-the-scheduler-work?.md`, `Compare-Anki's-built-in-scheduler-and-FSRS.md`, `Set-different-parameters-for-specific-decks.md`, `FAQ.md`. |
| fsrs-rs wiki | `corpus/src/open-spaced-repetition/fsrs-rs.wiki/` | Monte-Carlo simulator description and simulator config extraction. |
| fsrs4anki-helper wiki | `corpus/src/open-spaced-repetition/fsrs4anki-helper.wiki/` | Postpone/Advance, Load Balance & Easy Days, Disperse Siblings, Flatten, Reschedule: the scheduling features layered on top of the memory model. |
| **Anki docs (current)** | `corpus/src/anki/docs-site/` | The Anki manual and FAQs **have moved into the main Anki repo** (both `ankitects/anki-manual` and `ankitects/faqs` now say "Docs are being migrated to the main Anki repo"). Scheduler-relevant pages: `faqs/what-spaced-repetition-algorithm.mdx` (how Anki's SM-2 differs from SuperMemo's SM-2, the FSRS overview, and the actual learning/review interval rules), `faqs/the-anki-2.1-scheduler.mdx` (**v1 vs v2** scheduler differences), `faqs/the-2021-scheduler.mdx` (**v3** scheduler), `faqs/frequently-asked-questions-about-fsrs.mdx`, `manual/deck-options.mdx` (learning steps, desired retention, FSRS parameters and optimizer options), `releases/changes/changes/23.10.mdx` (FSRS integration). |
| Anki manual (legacy repo) | `corpus/src/anki-manual/` (HEAD 2026-10-06) | Cloned as requested. Superseded by `docs-site` above but still has `src/deck-options.md`, `src/background.md` (spaced-repetition background), `src/filtered-decks.md`. |
| Anki scheduler code | `corpus/src/anki/rslib/src/scheduler/states/` (state machine: learning, review, relearning, fuzz, load balancer), `rslib/src/scheduler/fsrs/` (FSRS integration, simulator, rescheduler), `pylib/anki/scheduler/v3.py` | The clone has full history, so old schedulers can be read with `git show`: Anki 2.0 `git show 2.0.52:anki/sched.py`; 2.1 v1/v2 `git show 2.1.0:anki/sched.py`, `git show 2.1.0:anki/schedv2.py`, `git show 2.1.50:pylib/anki/scheduler/v1.py` / `v2.py`. |
| FSRS reference implementations | `corpus/src/open-spaced-repetition/{fsrs-rs, py-fsrs, ts-fsrs, fsrs-optimizer, fsrs4anki}` | `fsrs-rs/src/model_v7.rs`, `inference_v7.rs`, `training_v7.rs` and `parameter_initialization_fsrs7.rs` are the FSRS-7 source of truth; `*_v6.rs` covers FSRS-6. `fsrs4anki/fsrs4anki_scheduler.js` is the original v3/v4 custom-scheduling script. |
| MaiMemo code | `corpus/src/maimemo/{SSP-MMC, SSP-MMC-Plus, maimemo-memory-research, MaiMemoSimulator}` | Replication code for the KDD/TKDE papers (MIT), the 2021 study, and a simulator. |
| SuperMemo 20 reverse-engineering (cloned by another agent) | `corpus/src/sm20-re/` (SM-20 repetition algorithm reconstructed from `sm20.exe`, with `REVERSE_ENGINEERING_REPORT.md`), `corpus/src/supermemo-algorithms-re/` (SM-20 incremental-reading priority/topic/auto-postpone algorithms) | Third-party, unofficial. The only code-level view of SuperMemo's current algorithm; compare with `web/supermemo-guru-algorithm-sm-20.md`. Licensing/provenance not reviewed here. |
| Mnemosyne source (cloned by another agent) | `corpus/src/mnemosyne/` | SM-2-derived scheduler plus the opt-in research-log uploader behind the Mnemosyne dataset. |
| Jarrett Ye's Zhihu archive | `corpus/src/L-M-Sherlock/ZhiHuArchive/` (CC0, 185 MB) | 4,769 Zhihu articles/answers/pins (JSON + HTML). Index of the 195 algorithm-related items: `web/zhihu/INDEX.md`. |

### srs-benchmark: what is compared and where each model is described

Source: `corpus/src/open-spaced-repetition/srs-benchmark/README.md` (read 2026-11-10). Dataset: anki-revlogs-10k, with 9,999 collections and 349,923,850 evaluated reviews without same-day reviews, or 10,000 collections and 519,296,315 with them. Evaluation uses `TimeSeriesSplit` (5 folds, chronological), per-user optimization, means with 99% CIs across users, and three metrics: Log Loss, RMSE(bins) and AUC. Also see `web/expertium-benchmark.md`, a long explainer of the benchmark's methodology and caveats, including why SM-2 needs an interval→probability converter.

Headline (without same-day reviews), from the README table:

| Model | Params | Log Loss | RMSE(bins) | AUC |
| --- | --- | --- | --- | --- |
| RWKV-Instant | 2.76M | 0.2773 | 0.0250 | 0.833 |
| GRU | 503 | 0.3328 | 0.0549 | 0.732 |
| FSRS-7 recency | 34 | 0.3370 | 0.0593 | 0.722 |
| SBD | 7 | 0.3410 | 0.0602 | 0.715 |
| FSRS-6 | 21 | 0.3460 | 0.0653 | 0.703 |
| FSRS-4.5 | 17 | 0.3625 | 0.0764 | 0.689 |
| AVG (constant baseline) | 0 | 0.3945 | 0.1034 | 0.500 |
| HLR | 3 | 0.4694 | 0.1275 | 0.637 |
| Ebisu v2 | 0 | 0.4989 | 0.1627 | 0.605 |

The full tables, including the with-same-day results, are in the README.

Models compared, and where each is described:

| Model | Family | Description / paper | Code |
| --- | --- | --- | --- |
| FSRS v1, v2, v3, v4, 4.5, 5, 6 | DSR (three-component) | `awesome-fsrs.wiki/The-Algorithm.md`; `web/expertium-algorithm.md` | `srs-benchmark/models/fsrs_v1.py` … `fsrs_v6.py`, `fsrs_v6_one_step.py` |
| FSRS-7 (+ recency, sched. penalties, preset, deck, default-param, 100-epoch variants) | DSR + short-term stability | srs-benchmark README; Schill 2026 §2; no wiki page yet | `models/fsrs_v7.py`, `fsrs_v7_interval_penalty.py`; `fsrs-rs/src/*_v7.rs` |
| FSRS-rs | Rust port of FSRS-6 with recency weighting | `fsrs-rs/README.md` | `models/fsrs_rs.py` |
| SBD | Stability-Brittleness-Difficulty | `schill2026-interpretable-memory-models-sbd.pdf`; `srs-benchmark/SBD-benchmark.md` | `models/sbd.py`, `benchmark_sbd.py` |
| HLR, HLR-short | half-life regression | Settles & Meeder 2016, in `computational/` and `corpus/src/paper-code/halflife-regression` | `models/hlr.py` |
| Ebisu v2 | Bayesian | <https://fasiha.github.io/ebisu/>, `corpus/src/paper-code/ebisu` (computational lane) | `models/ebisu.py` |
| ACT-R | activation-based | Pavlik & Anderson; `computational/pavlik2003-actr-model-spacing-effect.pdf` | `models/act_r.py` |
| DASH, DASH-short, DASH[MCM], DASH[ACT-R] | difficulty-ability-study history | Lindsey 2014 (`computational/lindsey2014-personalized-review-dash.pdf`); Randazzo 2022 thesis (lead above); MCM: `computational/mozer2009-multiscale-context-model.pdf` | `models/dash.py`, `dash_act_r.py` |
| GRU, LSTM (Reptile-pretrained on 100 users) | neural | srs-benchmark README; Reptile: <https://openai.com/index/reptile/> | `models/gru.py`, `lstm.py`, `reptile/` |
| RWKV-Curve, RWKV-Instant | neural, cross-user, many features (duration, siblings, deck hierarchy, calendar) | `srs-benchmark/rwkv/README.md` | `rwkv/` |
| Logistic Regression (34 features) | baseline | README | `models/logistic_regression.py` |
| AVG, MOVING-AVG | trivial baselines | README | in `models/` |
| RMSE-BINS-EXPLOIT | adversarial, shows RMSE(bins) can be gamed | README; `awesome-fsrs.wiki/The-Metric.md` | `models/rmse_bins_exploit.py` |
| In the code/results but not in the README tables: SM-2, SM-2-trainable, Anki (Anki's SM-2 variant), NN-17 (a neural re-creation of SuperMemo SM-17), Transformer, RNN, GRU-P | | Expertium's benchmark article covers Anki SM-2 (FSRS-6 beats it on log loss for 99.6% of users) | `models/sm2.py`, `sm2_trainable.py`, `anki.py`, `nn_17.py`, `transformer.py`, `rnn.py`; results in `srs-benchmark/result/{SM2,Anki,NN-17,Transformer}*.jsonl` |
| SuperMemo SM-15 / SM-16 / SM-17 (real SuperMemo predictions) | | separate repos: `fsrs-vs-sm15`, `fsrs-vs-sm17` (16 and 19 users) | `corpus/src/open-spaced-repetition/fsrs-vs-sm1{5,7}/` |

---

## 3. Web writeups (`web/`, readable markdown copies with source URL and fetch date at the top)

Unless noted, each was converted from HTML with a local bs4 script (images are linked, not embedded). Expertium and AnkiHub posts are the authors' own markdown, verbatim. Zhihu posts were converted from Jarrett Ye's CC0 archive JSON.

### FSRS development and evaluation (English)
| File | Source | What / why |
| --- | --- | --- |
| `web/lesswrong-history-of-fsrs-for-anki.md` | Jarrett Ye, LessWrong, 2025-07-14 | **The** first-person development history: dated entries from the 2022 Reddit post that started FSRS, through Anki integration and later versions, with technical-detail asides. |
| `web/expertium-algorithm.md` | expertium.github.io/Algorithm.html | "A technical explanation of FSRS": formulas and rationale (formula images are linked). Expertium is Ye's main collaborator. |
| `web/expertium-benchmark.md` | expertium.github.io/Benchmark.html | Benchmark methodology, metrics, caveats, model descriptions, SM-2 comparison, superiority matrices. |
| `web/expertium-retention.md`, `expertium-learning-steps.md`, `expertium-max-interval.md`, `expertium-buttons.md` | Expertium | What "retention" means in FSRS; learning steps; max interval; review time vs answer button. |
| `web/expertium-history.md` | Expertium | Abridged history of spaced repetition, 1885 → FSRS. |
| `web/expertium-20reasons.md`, `expertium-perfect-ui.md`, `expertium-avoid-pattern-matching.md`, `expertium-addons.md`, `expertium-resources-dump.md` | Expertium | Product-level opinions: why Anki isn't popular, UI for mass adoption, card design against pattern-matching, add-ons, reading list. Directly relevant to "a better Anki". |
| `web/domenic-spaced-repetition-systems-have-gotten-way-better.md` | Domenic Denicola, domenic.me/fsrs | Accessible essay on why FSRS is a step change over SM-2 (Ye translated it into Chinese: `zhihu-1907760881749718522.md`). |

### Memory-model research after FSRS (AnkiHub / Anki-funded, 2025–2026)
| File | Source | What / why |
| --- | --- | --- |
| `web/giacomoran-content-aware-spaced-repetition.md` | Giacomo Randazzo, 2025-08-04 | Argues for content-aware memory models (card semantics, cross-card transfer); separates the memory model from the scheduler. |
| `web/ankihub-formalizing-memory-models.md` | Randazzo & Campbell, AnkiHub Community, 2026-03-23 | Formal definition of a memory model as (student, full review history, card) → forgetting curve. Drops the per-card independence assumption; stability becomes derived and difficulty optional. |
| `web/ankihub-evaluating-memory-models.md` | same, 2026-04-29 ("funded by Anki") | Which metrics to use: normalized log loss, Brier skill score, SmoothECE, AUC, confusion stats at R thresholds, temporal discrimination check. |
| `web/ankihub-comparing-memory-models-on-a-4b-reviews-dataset.md` | same, 2026-08-10 | Preview results comparing FSRS-6 variants and new sequence models on 4.76B AnkiHub reviews. Provisional numbers. |
| `web/giacomoran-dont-build-a-spaced-repetition-startup.md` | Randazzo, 2025-09-17 | Post-mortem of Rember (an AI SRS startup): market lessons. |

### MaiMemo (company behind the KDD/TKDE papers)
| File | Source | What / why |
| --- | --- | --- |
| `web/maimemo-2025-experiment-docs.md` | memodocs.maimemo.com/docs/2025_experiment | **Live A/B test**: MMX-5 (an FSRS-3 variant) vs MMX-6 (an FSRS-6 variant), with full formulas and default parameters for both. MMX-6 wins offline metrics but loses on user retention and learning outcomes. The raw data is in `corpus/data/maimemo-algorithm-experiment-01/`. |
| `web/maimemo-docs-2022-kdd.md`, `web/maimemo-docs-2023-tkde.md` | memodocs.maimemo.com | Chinese full-text translations of the two papers, with the PDF download links. |
| `web/maimemo-docs-dataset.md` | memodocs.maimemo.com/docs/dataset | Dataset provenance, exclusion rules, `offset` field definition, list of papers using it. |
| `web/maimemo-docs-2021-study.md` | memodocs.maimemo.com/docs/2021_study | Web version of the 2021 internal report (Chinese). |
| `web/maimemo-docs-papers-page.md` | memodocs.maimemo.com/docs/paper | Index page. |

### Jarrett Ye's Zhihu posts (Chinese) — `web/zhihu/`
`web/zhihu/INDEX.md` indexes 195 algorithm-related posts from his archive. These 19 are converted to markdown:

- **Papers and origin:**
  - `zhihu-543325359.md`: how he published the KDD paper as an undergrad.
  - `zhihu-577383961.md`: long KDD'22 explainer.
  - `zhihu-656714407.md`: long TKDE'23 explainer.
  - `zhihu-626308184.md`: full undergraduate thesis, LSTM + spaced-repetition models.
- **Tutorials:**
  - `zhihu-556020884.md`: "间隔重复记忆算法：e 天内，从入门到入土", the Chinese original of the three-day-journey tutorial.
  - `zhihu-561539418.md`: research resources.
  - `zhihu-454932406.md`: the first FSRS announcement, 2022-01.
  - `zhihu-672908338.md`: FSRS introduction.
  - `zhihu-649655080.md`, `zhihu-649701172.md`: "Explaining FSRS" parts 1–2 (algorithm; accuracy).
- **Development log:**
  - `zhihu-591833332.md`: FSRS in Anki, 2022-12.
  - `zhihu-636114722.md`: v3.7–v3.23 changelog.
  - `zhihu-671340049.md`, `zhihu-692314506.md`: benchmark updates.
  - `zhihu-1907786810685395276.md`: Chinese "FSRS for Anki 发展史", the counterpart of the LessWrong history.
- **Data:** `zhihu-686756603.md`, the FSRS-Anki-20k release note.
- **Translations of English posts:** `zhihu-1907760881749718522.md` (Domenic), `zhihu-1941069300833190267.md` (Randazzo, content-aware SR), `zhihu-2020082520478201804.md` (AnkiHub, formalizing memory models).

### SuperMemo side (Woźniak; super-memory.com, supermemo.guru, help.supermemo.org)
- **SM-0 to SM-2, as originally written (1990 thesis):**
  - `supermemo-optimization-of-learning-1990-thesis-index.md` (thesis TOC)
  - `supermemo-sm0-beginning-1985-thesis-ch3-1.md` (SM-0 experiments, 1982–85)
  - **`supermemo-sm2-original-1990.md` (canonical SM-2 description; the one Anki's docs link to)**
  - `supermemo-sm4-1989-thesis.md`, `supermemo-sm5-original-1990.md`
  - `supermemo-memory-model-1990-thesis.md`, `supermemo-ol-memory-theory-1990-thesis.md` (1990 memory model and physiology chapters)
  - `supermemo-guru-masters-thesis-1990.md`
- **Later algorithms:**
  - `supermemo-sm6-1991-article.md`, `supermemo-algorithm-sm8.md` (SM-8, 1995), `supermemo-algorithm-sm11.md` (2002–2011 algorithm)
  - `supermemo-guru-algorithm-sm-5-first-fast-converging.md`, `-sm-6.md`, `-sm-8.md`, `-sm-15.md`
  - **`supermemo-guru-algorithm-sm-17-wayback-2024.md`** (the full SM-17 description; the live URL now redirects to the SM-19 page, so this is the Wayback 2024-01-16 copy)
  - `-sm-18.md`, `supermemo-guru-item-difficulty-in-algorithm-sm-18.md`, **`-sm-19.md`** (2024, the current live long-form algorithm page), **`-sm-20.md`** (2026: ~40 ML-fitted parameters, replacing ~40k matrix parameters)
- **Histories:**
  - `supermemo-history-of-algorithms-super-memory-com.md` ("History of SuperMemo", long)
  - `supermemo-guru-history-of-spaced-repetition.md` (index of Woźniak's 2018 book-length history)
  - `supermemo-guru-history-of-supermemo-algorithm.md`, `supermemo-guru-supermemo-algorithm.md`
  - `supermemo-help-supermemo-algorithm.md` (SuperMemo Help: the 1985→2026 timeline; notes that SuperMemo 20 ships SM-2, SM-15, **FSRS**, SM-19 and SM-20)
  - `supermemo-guru-algorithm-sm-2.md`, `supermemo-guru-supermemo-1-for-dos-1987-sm2-details.md`, `supermemo-guru-birthday-of-spaced-repetition-sm0-1985.md`
- **Two- and three-component model:**
  - `supermemo-two-components-of-long-term-memory-2vm.md` (**full text of Woźniak, Gorzelańczyk & Murakowski 1995**)
  - `supermemo-guru-ane1995-two-components-of-long-term-memory.md`, `supermemo-guru-ane1994-optimization-of-repetition-spacing.md` (reference pages with abstracts)
  - `supermemo-guru-two-components-of-memory.md` (origin story, Bjork's parallel storage/retrieval strength)
  - `supermemo-guru-two-component-model-of-memory.md`, `supermemo-guru-three-component-model-of-memory.md` (adds difficulty, i.e. the "DSR" FSRS uses)
  - `supermemo-stability-article.md` (2005 stability-increase/SInc work)
  - glossary pages `supermemo-guru-{stability,retrievability,stability-increase,item-difficulty,optimum-interval,forgetting-curve,exponential-nature-of-forgetting}.md`
- **Evaluation:** `supermemo-guru-universal-metric.md`, SuperMemo's "universal metric" for cross-comparing algorithms. It's the ancestor of srs-benchmark's RMSE(bins); `fsrs-vs-sm17` implements it.
- **On Anki:** `supermemo-guru-anki.md` (Woźniak's glossary entry on Anki).

### Anki's own pre-FSRS scheduler documentation
Not duplicated under `web/`, because the current source files are in `corpus/src/anki/docs-site/faqs/` (see section 2): `what-spaced-repetition-algorithm.mdx` (Anki's modifications to SM-2), `the-anki-2.1-scheduler.mdx` (v1 vs v2), `the-2021-scheduler.mdx` (v3). The legacy URLs `faqs.ankiweb.net/*.html` now redirect to `docs.ankiweb.net/faqs/*`.

---

## 4. Not collected / blocked
- **ACM DL direct PDF** returned a Cloudflare 403 to scripted download. Moot: the identical paper was obtained from MaiMemo's docs.
- **supermemopedia.com** (403 to scripted fetch). It holds "Algorithm SM-17 FAQs", "Spaced repetition algorithm metric", "Open letter to spaced repetition developers" and "Confusion among R(SM16), R(SM17)…". View them in a browser if needed.
- **super-memory.com/help/faq/algorithm.htm** (403).
- **Reddit r/Anki posts** (Expertium's and Ye's FSRS announcements and explainers) and **GitHub issue threads** where FSRS-5/6/7 were designed (in `open-spaced-repetition/fsrs4anki`, `fsrs-rs`, `srs-benchmark` issues): not scraped. The LessWrong history links the key ones.
- **Zhihu live site:** not fetched. The author's own archive was used instead.
