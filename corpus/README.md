# Shuhari research corpus

Reference material gathered for designing Shuhari. Everything here is third-party content (code, papers, data) collected for study; none of it is Shuhari's own code. Papers are copies of freely available versions (arXiv, author pages, open-access venues) — treat the directory as private research material, not something to redistribute.

## Map

- `projects.md` — survey of open-source Anki alternatives and related projects, with status and what's distinctive about each.
- `org-open-spaced-repetition.tsv` — listing of every repo in the open-spaced-repetition GitHub org (the FSRS ecosystem): stars, last push, archived flag, name, description.
- `src/` — cloned source.
  - `src/anki` — ankitects/anki, full history.
  - `src/anki-manual` — the Anki manual.
  - `src/open-spaced-repetition/` — the FSRS ecosystem: core implementations (fsrs-rs, py-fsrs, ts-fsrs, fsrs-browser, rs-fsrs…), the optimizer, srs-benchmark (and its Rust port), the wikis, and the org's many small research/simulation repos (siblings analysis, optimal retention, ridgeline, load balancing, leech detection, review-time prediction…). Shallow clones except the core repos.
  - `src/maimemo/` — MaiMemo's SSP-MMC / memory-research / simulator repos (the academic predecessors of FSRS).
  - `src/L-M-Sherlock/ZhiHuArchive` — Jarrett Ye's (FSRS author) Zhihu post archive, CC0, Chinese; indexed at `papers/fsrs/web/zhihu/INDEX.md`.
  - `src/paper-code/` — reference implementations accompanying research papers; indexed in `papers/computational/README.md`.
  - `src/<other>/` — other projects from the survey; see `projects.md` (clone index with commit hashes at its end).
- `papers/` — research papers, PDF plus `pdftotext` extraction, each subdirectory indexed by its own `README.md`:
  - `papers/fsrs/` — the SM-2 → SuperMemo → FSRS lineage, FSRS papers and writeups.
  - `papers/cognitive/` — psychology of memory: spacing, testing, forgetting, encoding, mnemonics, metamemory, sleep.
  - `papers/computational/` — computational memory models, learned forgetting curves, schedule optimization, knowledge tracing, evaluation methodology.
- `data/` — review-log and memory datasets, or fetch instructions for ones too large or gated to download. Indexed by `data/README.md`.

Cloned code is reference only: don't build or run it from inside `src/` without a specific reason. `data/mnemosyne-dropbox/data.zip` contains a Python 2 pickle — never unpickle it outside a sandbox.

Known duplicate: Schill 2026 (SBD memory model) is in both `papers/fsrs/` and `papers/computational/`.

## Needs a human

Things automated collection couldn't do, for the user to pick up by hand if wanted:

- **Gated Anki review-log datasets on Hugging Face**: anki-revlogs-10k-raw is downloaded (2026-11-10); the processed anki-revlogs-10k was downloaded and then deleted in favour of it. The -id variant and FSRS-Anki-20k (≈ 99 GB, superseded) each need their own acceptance on HF; fetch steps in `data/README.md`. srs-benchmark-raw (138 GB) is ungated but was skipped for size.
- **Duolingo SLAM 2018**: Harvard Dataverse guestbook form.
- **Browser-fetchable papers**: free copies exist but the hosts (PMC, ACM DL, Springer, OSF/PsyArXiv, eScholarship, Wiley, MDPI) refused scripted downloads. Starred as leads in `papers/computational/README.md`; lead-only entries in the other two READMEs likewise.
- **Under-sampled sources for the project survey**: Reddit and lobste.rs block scripted access; GitHub search rate-limited the final query batch (WaniKani clones, Mochi/RemNote alternatives, skill trees).

## Licensing notes

Almost every dataset is CC BY-NC or custom-licensed, and FSRS's default parameters are fitted on the gated Anki data — decide how to handle that before shipping anything derived. Several surveyed projects have no license file or a non-OSS license (spekispace, Petrarca, Yap's source-available license, Orbit's AGPL/BUSL); `projects.md` records each.
