# corpus/data — spaced-repetition review-log datasets

Collected 2026-11-10. This directory holds every review-log dataset relevant to Shuhari's scheduler work. Large or gated ones are recorded here with instructions instead of being downloaded.

**Handling rules.** All of this is third-party, untrusted data. Each dataset sits in its own directory. Don't execute anything inside them. Read them with `python3 -I` from a script that lives outside `corpus/data`. Archives are kept compressed, exactly as distributed, alongside the checksums the publisher gave (`*.md5`, `MD5SUMS`) or ones computed at download time (`*.sha256`, `SHA256SUMS`). Unpack into a scratch location, not into these directories.

**Licensing.** Nearly every dataset here is non-commercial (CC BY-NC 4.0) or carries a custom license. That is fine for research and model fitting. It needs a decision before any of it, or anything derived from it such as fitted default parameters, ships in a product. Note that FSRS's default parameters are themselves fitted on the Anki datasets below.

Downloaded total: about **11.5 GB** (anki-revlogs-10k-raw 8.5 GB, MaiMemo 2.4 GB, Duolingo HLR 362 MB, Mnemosyne/Leitner 132 MB, MaiMemo A/B 98 MB, srs-benchmark tiny 2.5 MB).

## Summary table

| Dataset | Source | Scale | License | Size | Status |
| --- | --- | --- | --- | --- | --- |
| [MaiMemo SSP-MMC (Dataverse VAGUL0)](#maimemo-ssp-mmc) | MaiMemo vocabulary app, Dec 2021 | 226,363,471 rows · 828,858 users · 46,633 words | CC BY-NC 4.0 | 2.4 GB 7z (≈15.5 GB unpacked) | **downloaded** `maimemo-ssp-mmc/` |
| [MaiMemo 2025 A/B experiment 01](#maimemo-algorithm-experiment-01) | MaiMemo Flashcards (墨墨记忆卡), Sep–Nov 2025 | 3,945 users · 712,056 card-day rows + 122,295 user-day rows | CC BY-NC 4.0 | 98 MB | **downloaded** `maimemo-algorithm-experiment-01/` |
| [Duolingo HLR (Dataverse N8XJME)](#duolingo-hlr) | Duolingo, 2013-02-28 → 2013-03-12 | 12,854,226 rows · 115,222 users · 6 languages | CC BY-NC 4.0 | 362 MB gz | **downloaded** `duolingo-hlr/` |
| [Mnemosyne + Leitner MTurk (Reddy et al.)](#mnemosyne-dropbox) | Mnemosyne app logs; MTurk Leitner experiment | Mnemosyne: unknown until unpickled · Leitner: 77,063 events · 335 workers | none stated | 132 MB zip | **downloaded** `mnemosyne-dropbox/` (contains a **pickle**, see warning) |
| [srs-benchmark tiny dataset](#srs-benchmark-tiny-dataset) | Anki, 10 users | 512,607 reviews | not stated (same origin as the FSRS Anki data) | 2.5 MB | **downloaded** `srs-benchmark-tiny-dataset/` |
| [anki-revlogs-10k](#anki-revlogs-10k-family) | Anki, 10,000 collections | ~727M reviews | custom "anki-revlogs-10k License" | 15.7 GB parquet | **not kept**: downloaded 2026-11-10, then deleted the same day in favour of the raw variant, from which it can be rebuilt |
| [anki-revlogs-10k-raw](#anki-revlogs-10k-family) | same, raw protobuf | same | same | 8.5 GB 7z (33 GB unpacked) | **downloaded** `anki-revlogs-10k-raw/` (2026-11-10) |
| [anki-revlogs-10k-id](#anki-revlogs-10k-family) | same, original 64-bit IDs + `review_time` | same | same | 21.4 GB | **lead**: gated, terms not accepted; derivable from the raw variant |
| [FSRS-Anki-20k](#fsrs-anki-20k) | Anki, 20,000 collections (superseded) | ~1.5–1.7B reviews | custom "FSRS-Anki-20k License" | 99 GB | **lead**: gated |
| [fsrs-dataset (2023)](#fsrs-dataset-2023) | early FSRS benchmark data | 10M–100M rows | MIT (per tag) | 1.85 GB | **lead**: gated |
| [srs-benchmark-raw](#srs-benchmark-raw) | per-review predictions of 18 models | 100K–1M rows/file category | not stated | 138 GB | **lead**: ungated but over 5 GB |
| [Maimemo/student-memory-logs (HF)](#maimemo-ssp-mmc) | HF mirror of VAGUL0 | same as VAGUL0 | CC BY-NC 4.0 | 15.5 GB unpacked | duplicate of downloaded data; gated |
| [Duolingo SLAM 2018](#duolingo-slam-2018) | Duolingo exercise answers, first 30 days | >2M tokens · >6,000 students · 3 courses | CC BY-NC 4.0 | ~98 MB | **lead**: Dataverse guestbook form required; metadata only in `duolingo-slam-2018/` |
| [SuperMemo users' histories (fsrs-vs-sm15 / sm17)](#supermemo-repetition-histories) | SuperMemo 15/17/18 users | SM-15: 16 users · 257,077 reps; SM-17: 19 users · 687,662 reps | not stated | 94 MB / 405 MB | already cloned under `corpus/src/open-spaced-repetition/` |
| [Small Anki samples inside OSR repos](#small-anki-derived-files-inside-cloned-repos) | Anki | 1 sample collection; 10k per-user summaries | not stated | 22 MB / 9 MB | already cloned |
| [Mnemosyne full dataset](#mnemosyne-full-dataset) | Mnemosyne project | large (2014 version distributed; newer on request) | n/a | n/a | **lead**: author not sharing as of 2023 |
| [AnkiHub 4.76B-review dataset](#ankihub-review-dataset) | AnkiHub / Anki users | 53,586 users · 4.76B reviews | private | n/a | **not public**: recorded for awareness |
| [MaiMemo AI-Tutor data (Zhai et al. 2026)](#other-non-public-datasets-mentioned-in-the-literature) | MaiMemo | 23M records · 33,700 learners | private | n/a | not public |
| [SuperMemo.com data (Pokrywka et al. 2023)](#other-non-public-datasets-mentioned-in-the-literature) | SuperMemo.com | "massive" | private | n/a | not public |

---

## maimemo-ssp-mmc

- **What:** the dataset behind the FSRS lineage's two academic papers: Ye, Su & Cao, KDD 2022, and Su, Ye, Nie, Cao & Chen, IEEE TKDE 2023. It contains review logs from MaiMemo (墨墨背单词), a Chinese English-vocabulary app. Per MaiMemo's dataset page (`corpus/papers/fsrs/web/maimemo-docs-dataset.md`), the data covers online learners from 2021-12-01 to 2021-12-31. Those docs say the following rows were excluded: rows whose first response was "认识" (know) or "不确定" (unsure), sequences containing "熟知" (very familiar) or "模糊" (vague), reviews not done at the scheduled time, and words containing special characters. Timestamps were removed and intervals kept. User IDs are anonymized and word IDs are replaced by spellings. Unlike Anki, this is "same material, different learners" data.
- **Source:** Harvard Dataverse, doi:[10.7910/DVN/VAGUL0](https://doi.org/10.7910/DVN/VAGUL0), version 2 (2025-09-03; v2 added the `offset` file). Also mirrored at `huggingface.co/datasets/Maimemo/student-memory-logs`, which is gated; we don't need it. Code: `github.com/maimemo/SSP-MMC` and `SSP-MMC-Plus`, cloned at `corpus/src/maimemo/`.
- **License:** CC BY-NC 4.0. Cite the KDD 2022 paper.
- **Access:** open download, with no guestbook or account.
- **Files** (`corpus/data/maimemo-ssp-mmc/`; md5s from Dataverse, all verified OK):
  - `opensource_dataset_raw.tsv.7z`: 1.71 GB, unpacks to the 11.0 GB file `opensource_dataset.tsv`. Columns: `u` (user, anonymized hex), `w` (word spelling), `i` (number of times this user has reviewed this word), `t_history` (comma-separated intervals of past reviews, in days), `r_history` (comma-separated past recall results, 0/1), `delta_t` (days since the last review), `r` (result of this review, 0/1). 226,363,471 rows, 828,858 users, 46,633 distinct words (counted 2026-11-10).
  - `opensource_dataset_offset.tsv.7z`: 836 MB, unpacks to 4.5 GB. Columns: `u, w, i, offset`. The rows line up with the raw file (same 226,363,471 rows and 828,858 users). MaiMemo's docs define `offset` as the number of days between this review and the user's first review of any word in Dec 2021. Rows with the same `(u, offset)` give the set of words reviewed that day, which lets you study within-day and between-word effects. Observed: in the first 20M rows, 99.8% of values are 0–39 days. Across the full file the maximum is 7,196. The tail is unexplained, so check it before relying on it.
  - `opensource_dataset_difficulty.tsv.7z` (479 KB unpacked; columns `w, d, t_history, r_history, delta_t, p_recall, total_cnt`) and `opensource_dataset_forgetting_curve.tsv.7z` (4.5 MB; `d, i, t_history, r_history, delta_t, p_recall, total_cnt`). Both are aggregates derived from the raw file, as described in the KDD paper: `d` is word difficulty (1–10), `p_recall` is the empirical recall rate over `total_cnt` users who share the same history.
  - `dataverse-metadata.json`: the Dataverse API metadata.
- **Grain:** one row per (user, word, review). It has binary recall only, with no 4-button grades and no review durations. Each row carries its full interval/recall history, so the data is already "unrolled".

## maimemo-algorithm-experiment-01

- **What:** raw data from MaiMemo's 2025 **live A/B test** between MMX-5 (group A, MaiMemo's internal variant of FSRS-3) and MMX-6 (group B, a variant of FSRS-6). Both ran on default parameters, with newly registered users of MaiMemo Flashcards (墨墨记忆卡). This is the only public online A/B test of FSRS versions we know of. The preliminary report (saved at `corpus/papers/fsrs/web/maimemo-2025-experiment-docs.md`) found that MMX-6 had better offline metrics but worse user retention and learning outcomes. Mid-term and final reports were scheduled for 2026-05 and 2026-11; no newer data release had appeared on HF as of 2026-11-10.
- **Source:** <https://huggingface.co/datasets/Maimemo/maimemo-algorithm-experiment-01> (ungated). Docs: <https://memodocs.maimemo.com/docs/2025_experiment>.
- **License:** CC BY-NC 4.0. "Commercial use is prohibited without prior approval from the Maimemo research team."
- **Files** (`corpus/data/maimemo-algorithm-experiment-01/`; `SHA256SUMS` computed at download):
  - `2025-09/maimemo_flashcard_abtest_fsr_anonymized.tsv` (74 MB, 712,056 rows, 3,945 users; A 347,302 / B 364,754 rows). Grain: (user, card, study day). Columns: `user_id, card_id, ab_group, reg_date, study_date, reg_day, repeat_long, first_response_inday, first_response_time_inday, recall_duration_total_inday, study_duration_total_inday`.
  - `2025-09/maimemo_flashcard_abtest_anonymized.tsv` (28 MB, 122,295 rows, 3,945 users; A 61,566 / B 60,729). Grain: (user, day) engagement and learning statistics, with 48 columns: counts, repeats and times for learning vs review, accumulated totals, and per-response-button rates, times and counts.
  - `README.md` (the HF card) and `hf-api-metadata.json`.
- **Caveat:** the HF card mentions a `..._stats.tsv`, but the files actually published are the two above.

## duolingo-hlr

- **What:** the 13 million Duolingo learning traces from Settles & Meeder (ACL 2016, "A Trainable Spaced Repetition Model for Language Learning"), the paper that introduced Half-Life Regression. HLR is one of the baselines in srs-benchmark. The HLR paper itself and its code are in the computational agent's area (`corpus/src/paper-code/halflife-regression`, `corpus/papers/computational/`).
- **Source:** Harvard Dataverse, doi:[10.7910/DVN/N8XJME](https://doi.org/10.7910/DVN/N8XJME).
- **License:** CC BY-NC 4.0. **Access:** open download.
- **Files:** `corpus/data/duolingo-hlr/settles.acl16.learning_traces.13m.csv.gz` (379 MB, md5 verified) and `dataverse-metadata.json`.
- **Scale:** 12,854,226 rows, 115,222 users, 6 learning languages. Timestamps run 2013-02-28 to 2013-03-12, about two weeks.
- **Fields:** `p_recall` (fraction correct in this session), `timestamp` (Unix), `delta` (seconds since this lexeme was last seen), `user_id`, `learning_language`, `ui_language`, `lexeme_id`, `lexeme_string` (surface/lemma plus morphology tags), `history_seen`, `history_correct`, `session_seen`, `session_correct`. Grain: one row per (user, lexeme, session). Outcomes are proportions, not single binary reviews.

## mnemosyne-dropbox

- **What:** the data folder for Reddy, Labutov, Banerjee & Joachims, "Unbounded Human Learning: Optimal Scheduling for Spaced Repetition" (KDD 2016), from the `rddy/leitnerq` repo. The same Dropbox link appears in the FSRS "Research resources" wiki page as the "Mnemosyne" dataset. It contains two files:
  - `mnemosyne_history.pkl` (100 MB): a **Python 2 pickle** of a `lentil.datatools.InteractionHistory` that wraps a pandas DataFrame of Mnemosyne review interactions. **Warning: unpickling runs arbitrary code.** Don't `pickle.load` it on the host. Only a restricted unpickler or a sandbox is safe. It also needs the `lentil` package and old pandas class paths. `pickletools` disassembly shows only `pandas`, `numpy`, `__builtin__.slice` and `lentil.datatools.InteractionHistory` globals, but treat it as hostile anyway. We haven't counted its rows; the Reddy et al. paper describes the Mnemosyne subset they used.
  - `dataset_leitner.dump` (37.5 MB): JSON lines from Reddy's Mechanical Turk Leitner-queue experiment, with ASL and Japanese vocabulary lists. 77,063 events, 335 workers, 6 vocab lists. Fields: `vocab, card_time, deck, start_time, decks_state, foreign, item, score, worker_id, english, probs`.
- **Source:** `https://www.dropbox.com/sh/epx7hzezh1ok6qe/AAAh6rUIVvyt7TRmlyxuaOUMa/data?dl=1`, which redirects to a `scl/fo/...` link, downloaded as `data.zip` (137,751,434 bytes, sha256 in `data.zip.sha256`). The zip is stored uncompressed and has not been extracted.
- **License:** none stated. It's academic research data from a personal Dropbox, so treat it as research-use only.

## srs-benchmark-tiny-dataset

- **What:** 10 Anki users' preprocessed review histories that Jarrett Ye posted for people testing models against srs-benchmark (fsrs-benchmark issue #28, [comment](https://github.com/open-spaced-repetition/srs-benchmark/issues/28#issuecomment-1876196288)). It's useful as a no-login smoke-test set in the same format as the old FSRS-Anki-20k `dataset/` CSVs.
- **File:** `corpus/data/srs-benchmark-tiny-dataset/tiny_dataset.zip` (2.5 MB; contains `1.csv`–`10.csv`; sha256 in `tiny_dataset.zip.sha256`). Columns: `card_id, review_th, delta_t, rating`. 512,607 reviews in total.

## anki-revlogs-10k family

The dataset behind the current srs-benchmark and FSRS-6/7 default parameters. It holds 10,000 Anki collections sampled at random from collections with at least 5,000 revlog entries, and was released by open-spaced-repetition (Jarrett Ye) with Anki's developer. About 727M reviews in total; srs-benchmark evaluates 349,923,850 of them (without same-day reviews) or 519,296,315 (with same-day reviews). This is "same learner, different material" data: users make their own cards. DOI: 10.57967/hf/3435.

- **Access: gated on Hugging Face** (`gated: auto`). You must be logged in to HF and click "agree to share your HF information / accept conditions". Approval is automatic, but it's a click-through we didn't accept on the user's behalf. The README, LICENSE and files all return 401 without that.
- **License:** custom "anki-revlogs-10k License" (LICENSE file in the repo, 326 bytes, readable only after accepting).
- **Variants:**
  - `open-spaced-repetition/anki-revlogs-10k`: 15.7 GB parquet, partitioned by user. Tables:
    - `revlogs`: `card_id, day_offset, rating (1–4), state (0 new / 1 learning / 2 review / 3 relearning), duration (ms, 0–60000), elapsed_days (-1 for new), elapsed_seconds (-1 for new)`, pre-sorted chronologically.
    - `cards`: `card_id, note_id, deck_id`.
    - `decks`: `deck_id, parent_id, preset_id`.
  - `open-spaced-repetition/anki-revlogs-10k-raw`: `revlogs.7z`, 8.46 GB of protobuf `.revlog` files (schema `stats.proto`). Build tool: `corpus/src/open-spaced-repetition/anki-revlogs-dataset-builder` (AGPL-3.0).
  - `open-spaced-repetition/anki-revlogs-10k-id`: 21.4 GB. Same data with original signed 64-bit Anki IDs and an extra `review_time` column (epoch ms, estimated as `revlog.id − taken_millis`), built with `--raw-ids --show-time --emit-review-time`.
- **Local copy:** `corpus/data/anki-revlogs-10k-raw/revlogs.7z`, downloaded 2026-11-10. SHA-256 `f33a88a9e325bea90e879a24186ae948612c06cc6a0c2a099781c8bbd314b65a`, matching the value published in the `-id` variant's README. It holds 10,000 files `revlogs/<user>.revlog`, 33,068,882,828 bytes unpacked. Each file is one `anki.stats.Dataset` protobuf message (`stats.proto` in the builder): `revlogs` (`id` = answer time in epoch ms, `cid`, `usn`, `button_chosen`, `interval`, `last_interval`, `ease_factor`, `taken_millis`, `review_kind`), `cards`, `decks`, and `next_day_at` (the user's next day rollover, epoch seconds). Two files were spot-checked by decoding with `protoc --decode=anki.stats.Dataset`. The license (`LICENSE` there) allows research use by the FSRS project, students, and individuals, forbids public redistribution, and directs other uses to request permission at anki.tenderapp.com.
- **Why raw and not the processed parquet:** the builder (`build_parquet.py`) drops manual entries, filtered-deck reviews without rescheduling, everything before a card's last learning start, and cards whose history doesn't begin with a learning entry. It also drops `interval`, `last_interval`, `ease_factor`, `usn` and `next_day_at`, and remaps `review_kind`. The processed parquet copy (15 GB) was downloaded on 2026-11-10 and deleted the same day once the raw archive was verified. The published parquet had 10,000 `revlogs` and `decks` partitions and 9,934 `cards` partitions.
- **Re-fetch tooling:** project-local HF CLI in `../shuhari-reference/.venv-hf`, with token and cache confined to `../shuhari-reference/.hf-home` (contains the auth token — never commit it). Run as `HF_HOME=../shuhari-reference/.hf-home ../shuhari-reference/.venv-hf/bin/hf download ...`.
- **To fetch, after the user accepts the terms on the HF website while logged in:**
  ```bash
  pip install -U huggingface_hub          # in a venv
  hf auth login                           # paste a read token
  hf download open-spaced-repetition/anki-revlogs-10k-raw --repo-type dataset \
      --local-dir corpus/data/anki-revlogs-10k-raw
  # the processed parquet: same command with anki-revlogs-10k in both places
  # optional subsets: --include "revlogs/user_id=1/*" etc. (see anki-revlogs-dataset-builder/download_subset.py)
  ```
  srs-benchmark expects the processed parquet at `../anki-revlogs-10k` relative to its checkout (`--data` flag), so running it needs that layout rebuilt from the raw archive or re-downloaded.
- **No-login samples of the same format** are already in the corpus. `corpus/src/open-spaced-repetition/short-term-memory-research/data/{revlogs,cards,decks}/data.parquet` (22 MB) is a sample in the anki-revlogs-10k schema. See also the tiny dataset above.

## FSRS-Anki-20k

- 20,000 Anki collections (≥5,000 revlog entries each), about 1.5B usable reviews according to Jarrett Ye's release note (`corpus/papers/fsrs/web/zhihu/zhihu-686756603.md`). The srs-benchmark README said "~1.7 billion". Released 2024-03, DOI 10.57967/hf/3079. It's **superseded** by anki-revlogs-10k; the card carries an update notice.
- Contents: `./revlogs` (raw protobuf, about 50 GB) and `./dataset` (preprocessed CSV, about 20 GB, made by `revlogs2dataset.py`). Columns: `card_id, review_th, elapsed_days, elapsed_seconds, rating, state (0–4, 4 = filtered), duration`. Preprocessing drops filtered-deck reviews where rescheduling was off and manual reschedules (Forget / Set Due Date), and keeps each card's latest learning sequence.
- 99 GB total. **Gated** (auto, needs HF login plus acceptance). Custom "FSRS-Anki-20k License". Fetch as above with `open-spaced-repetition/FSRS-Anki-20k`. Use `--include "dataset/*"` to skip the 50 GB of raw files.

## fsrs-dataset (2023)

- `open-spaced-repetition/fsrs-dataset`: the 2023 benchmark data from the FSRS v4 era. Directories `v4/`, `short-term/`, `float-delta-t/`. 1.85 GB, MIT license tag, **gated** (auto). It's historical, so only fetch it if reproducing old FSRS v4 results.

## srs-benchmark-raw

- `open-spaced-repetition/srs-benchmark-raw`: **ungated**, but 138 GB. It holds the per-review raw predictions of 18 models (ACT-R, AVG, DASH variants, FSRS-4.5/5/rs/v3/v4, GRU, GRU-P, HLR, NN-17, SM2, Transformer…), each a JSONL of about 7.7 GB, dated 2024-07 (FSRS-5 era). Each file is over the 5 GB limit, so we didn't download it. One model's predictions, if wanted:
  ```bash
  curl -L -o FSRS-5.jsonl https://huggingface.co/datasets/open-spaced-repetition/srs-benchmark-raw/resolve/main/FSRS-5.jsonl
  ```
  Per-user aggregate results (small) are already in `corpus/src/open-spaced-repetition/srs-benchmark/result/*.jsonl`.

## duolingo-slam-2018

- Data for the 2018 Duolingo Shared Task on Second Language Acquisition Modeling (Settles et al., BEA workshop 2018). It covers more than 2M answer tokens from more than 6,000 students in their first 30 days, for three courses (en_es 47 MB, es_en 35 MB, fr_en 16 MB, plus starter code). It's knowledge-tracing data rather than flashcard review logs, but it has per-exercise timing and `days` since the user started, so forgetting can be studied.
- Dataverse doi:[10.7910/DVN/8SWHNO](https://doi.org/10.7910/DVN/8SWHNO), CC BY-NC 4.0. **Access requires filling the Dataverse guestbook form (guestbook 205)**, so we didn't download it. The API returns "You may not download this file without the required Guestbook response". To fetch: open the DOI page in a browser, click Access Dataset, fill the guestbook and download. Only `dataverse-metadata.json` is stored here. HF has unofficial re-uploads (`bihungba1101/slam-en-es-knowledge-tracing` etc.) of unknown fidelity; we didn't use them.

## SuperMemo repetition histories

- Volunteered SuperMemo users' data, used to compare FSRS against SuperMemo's own algorithms. These are the only public SuperMemo-algorithm prediction datasets.
  - `corpus/src/open-spaced-repetition/fsrs-vs-sm15/`: 16 users, 257,077 repetitions. Repetition-history exports in `dataset/` and `result/*.json`. SM-15's prediction is `1 − expFI/100`.
  - `corpus/src/open-spaced-repetition/fsrs-vs-sm17/`: 19 users, 687,662 repetitions. `raw/SM16-v-SM17_<user>.csv` and `dataset/` give, per repetition, `y` and the predicted R from SM-16, SM-17, FSRS v3–6 and baselines. Also `10 models.csv`. The README defines and implements SuperMemo's "universal metric".
- Already cloned (94 MB and 405 MB), so not duplicated here. No license is stated.

## Small Anki-derived files inside cloned repos

- `corpus/src/open-spaced-repetition/short-term-memory-research/data/`: one sample collection in the anki-revlogs-10k parquet schema (revlogs 22 MB). `short_term_stability.tsv` holds per-user same-day stability estimates.
- `corpus/src/open-spaced-repetition/Anki-button-usage/button_usage.jsonl`: 10,000 lines, one per anki-revlogs-10k user. Per-user summary statistics: review/card counts, first-rating and review/learning/relearning rating probabilities, per-button time costs, and so on. These are the inputs to FSRS's simulator defaults.
- `corpus/src/open-spaced-repetition/anki-time-benchmark/` and `4-button-benchmark/` are benchmarks run on anki-revlogs-10k. They include result files but not raw data.

## Mnemosyne full dataset

- The Mnemosyne project (Peter Bienstman) has collected opt-in review logs since about 2006. An August 2009 version was distributed over BitTorrent and a January 2014 version used to be downloadable. In the mnemosyne-proj-users Google Group thread "[Memory research] Does anyone have the research data?", users reported in Dec 2020 that the archive.org copy of the 2014 logs was unreachable. In June 2023 Bienstman said he could not currently share the data or take on collaborations. **Lead only:** ask the author via the Google Group or <https://mnemosyne-proj.org>. Reddy et al.'s processed subset is the `mnemosyne_history.pkl` above.

## AnkiHub review dataset

- AnkiHub's research team (Giacomo Randazzo and Aidan Campbell; the research is "funded by Anki") reports a cleaned dataset of **53,586 users and 4.76 billion reviews** (82.2% success rate; Good 65%, Again 18%, Hard 12%, Easy 5%), with a temporal train/validation/test split at 2026-01-18. See `corpus/papers/fsrs/web/ankihub-comparing-memory-models-on-a-4b-reviews-dataset.md`. **It isn't public.** No release has been announced. Recorded because it's six times larger than anki-revlogs-10k and is being used to evaluate content-aware models.

## Other non-public datasets mentioned in the literature

- MaiMemo AI-Tutor RL study (Zhai, Song, Bapna & Ye, arXiv 2608.11245): 23M learning records from 33,700 learners from MaiMemo's randomized word-recommendation system. No release.
- SuperMemo.com repetition data (Pokrywka, Biedalak, Graliński & Biedalak, CSEDU 2023, LSTM model): not released.
- MaiMemo's internal "Full Study Record (FSR)" data used in its 2021 study: `corpus/papers/fsrs/maimemo2021-study-of-memory-algorithms-1.0.pdf`.
- Upadhyay et al. 2021 (npj Science of Learning, Swift driving-theory app, randomized trial): data availability not checked here. That paper belongs to the computational area.
