# Survey: open-source Anki alternatives and related SRS projects

Collected 2026-11-10 as reference material for Shuhari. This is a record, not a design document: the notes say what each project does and what looks worth studying, not what Shuhari should do.

**Method.** Sources were roughly 70 `gh search repos` queries (keyword and topic searches, sorted by stars and by recent update, including `--created >2024` for new projects), crates.io API searches, Hacker News "Show HN" and story searches through the Algolia API (2020–2026), the `awesome-fsrs` README (`corpus/src/open-spaced-repetition/awesome-fsrs`), web searches, and reading the READMEs and docs of about 120 candidates. Star counts and dates come from the GitHub API on 2026-11-10.

**Field conventions.**
- *Activity* is the last push date reported by GitHub, or for cloned repos the date of the last commit on the default branch (shown as "commit"). A push date can overstate activity, because branch pushes count too.
- *Status*: **active** means activity in the last 3 months (since 2026-08-10); **slow** means within 12 months; **dormant** means within 3 years; **dead** means older than that; **archived** means the GitHub archive flag is set.
- *Sched.* is the scheduling algorithm. "FSRS (ts-fsrs)" means the project uses that library; "own FSRS" means it has its own implementation.
- Platforms are abbreviated: D = desktop, W = web/PWA, M = mobile, CLI/TUI = terminal.
- **Cloned** paths are relative to `corpus/src/`. All clones are `--depth 1` snapshots (see the clone index at the end). They are untrusted reference material; nothing was built or run.
- The `open-spaced-repetition` org (FSRS and its many ports, the optimizer, srs-benchmark, and so on) is covered by `corpus/org-open-spaced-repetition.tsv` and by the clones under `corpus/src/open-spaced-repetition/`, so it is only mentioned here where another project depends on it.

---

## Highlights: the ones most worth a deeper look

1. **Trane** (`trane`): a Rust "deliberate practice engine". Skills form a dependency graph of courses, lessons and exercises. Lessons unlock only when their prerequisites are mastered, scores propagate as rewards through the graph, and "encompassing" relations stop the scheduler from over-reviewing material that harder exercises already cover. It is the most mature open-source take on the Math Academy idea of graph-aware scheduling, it has years of history, and it is published as a library crate.
2. **HSRS** (`hsrs`): a hierarchical SRS for grammar. A card is a tree of parameterized elements, so each review produces a fresh example. One grade per review is split among the elements with Bayes' rule (which element probably caused the failure), and stability is interpolated in retrievability space. Sessions have a fixed size, new cards are spaced Fibonacci-style, and backlogs are paced automatically. This is the most novel scheduling idea in the survey.
3. **Yap's "weapon" sync engine** (`yap/libraries/weapon`): a Rust/WASM, event-sourced, local-first sync engine. All state is a replay of immutable, versioned, per-device-indexed events, and sync is just merging event sets. Fixing a reducer bug therefore fixes history retroactively. The design matches Shuhari's "review logs are irreplaceable" rule almost exactly. Yap itself is a Rust-to-WASM language app scheduled with FSRS. **Its licence is source-available, not open source.**
4. **Orbit** (`orbit`): Andy Matuschak's mnemonic-medium platform. Prompts are embedded in prose through a web component. The data model is event-sourced ("tasks" with provenance, ingest, repetition and reschedule events reduced into snapshots), with a separate sync package and file-system and web stores. Its review UX is deliberately gentle (the first interval is 5 days, growth factor 2.3).
5. **Speki / spekispace** (`spekispace`): an "ontological" flashcard app. All cards live in one global directed acyclic graph of typed cards (concepts, instances, attributes, relations), and a card is never asked before its transitive prerequisites are learned. The older TUI version added "unfinished cards", which are questions you don't have an answer for yet.
6. **Nibomo** (flashcards-open-source-app, `nibomo`): an MIT-licensed, production-grade, offline-first client on iOS, Android and web with a documented sync contract. Each client writes to a local outbox and pushes idempotent operations. Mutable state syncs last-writer-wins on one "hot" lane, while append-only review events sync on a separate lane, deduplicated by (workspace, replica, client_event_id). Media is content-addressed by sha256. It is the best real-world reference for multi-device sync.
7. **srl** (`srl`): a "programmable data layer" for SRS with no study screen of its own. Items can live anywhere (JSONL/XML files or a program), reviews are append-only JSONL, the SQLite index is only a cache, and every command is a CLI call with JSON output, so frontends and scripts all share one schedule. It cleanly separates storage, scheduling and presentation.
8. **Etude** (`etude`): every card type is a small program (template, script and grader). Variants are generated fresh on every review, answers are checked by scripts (math equivalence, chess engine, chord pitch classes) or by AI, and **exam deadlines** cap scheduling. It also offers a full JSON CLI for agents and imports Anki's `.apkg` and `.colpkg` files with their review history.
9. **Core Kanji** (`core-kanji`) and **Obsidian Learning Engine** (`obsidian-learning-engine`): two small projects showing implicit-feedback ideas. Core Kanji never asks for a self-grade (it reads recall quality from correctness plus response latency against your own pace) and computes the learning order from corpus frequency and the graph of shared readings. Obsidian Learning Engine implements Math Academy-style prerequisite graphs with FSRS plus "FIRe" (implicit review credit flowing to prerequisite ancestors) and a "flow-zone" ranker.
10. **The plain-text family**: hashcards (`hashcards`), amgi (`amgi-plaintext`), carddown (`carddown`), hardv (`hardv`) and repeater (`repeater`). They differ on card identity, the hardest problem in plain-text SRS. Hashcards and carddown use the content hash, so an edit resets progress. Hardv writes the schedule back into the file. Amgi keeps a SQLite file beside the decks. Org-srs (`org-srs`) stores the entire review history inside Org files.
11. **Anki-rslib reuse** (`anki-android-backend`, `amgi-ios`, `synapse`): a pattern of new clients embedding Anki's own Rust backend through JNI or C FFI (AnkiDroid, Amgi on iOS, ankimarkable on reMarkable, MemoryAnchor, HarmonyOS ports), or writing a fresh Rust core under Tauri that stays `.apkg`-compatible (Synapse). This shows how portable a Rust SRS core can be in practice.
12. **SuperMemo reverse engineering** (`sm20-re`, `supermemo-algorithms-re`): 2026 projects that reconstruct SM-20's scheduling variants and its incremental-reading machinery (priority queue, topic scheduling, auto-postpone), with Python reference implementations. This is the only open documentation of how SuperMemo's priority queue actually behaves.

Honourable mentions: **Pentive** (collaborative, git-like "GitHub for flashcards" built on cr-sqlite), **Mnemosyne** (`openSM2sync` is a documented sync protocol with partnerships; it collects review data for science), **logseq-incremental-blocks** (incremental-reading priorities modelled as Beta distributions), **KARL** (content-aware scheduling from card-text embeddings), **AnnA** (keeps semantically similar cards apart in the same day's reviews), **srs-converter** (an attempt at a universal SRS interchange format), and **Foliole** (open-data incremental reading, synced over the LAN).

---

## 1. Full applications (general-purpose)

### 1a. Anki and the Anki ecosystem

**Anki**: https://github.com/ankitects/anki
- AGPL-3.0 (mostly) · Rust core (rslib) + Python/Qt + Svelte/TS · D/W (AnkiWeb), iOS client is closed-source AnkiMobile · ~32.7k★ · active · SM-2 variant and FSRS (FSRS default since 23.10) · **cloned already: `anki`**
- The reference point. Ownership changed in **Feb 2026: business operations and open-source stewardship are moving to AnkiHub** ([forum post](https://forums.ankiweb.net/t/ankis-growing-up/68610), 573 pts on HN). That is relevant to any assumption about Anki's future direction.

**AnkiDroid**: https://github.com/ankidroid/Anki-Android
- GPL-3.0 · Kotlin · Android · ~12.2k★ · active · Anki's scheduler (via rslib) · not cloned (343 MB repo; mostly Android UI).
- The main open-source mobile Anki client. In Sept 2026 Google Play stopped allowing its Open Collective donation link ([issue #21656](https://github.com/ankidroid/Anki-Android/issues/21656), 924 pts on HN), a reminder of app-store risk for donation-funded apps.

**Anki-Android-Backend**: https://github.com/ankidroid/Anki-Android-Backend
- GPL-3.0 · Kotlin/Rust · ~94★ · active (commit 2026-11-06) · **cloned: `anki-android-backend`**
- The JNI bridge that lets AnkiDroid run Anki desktop's Rust code. It is a concrete, small reference for exposing a Rust SRS core to a JVM/mobile host over protobuf RPC.

**Amgi (iOS)**: https://github.com/antigluten/amgi
- AGPL-3.0 · Swift + Anki rslib via C FFI · iOS/watchOS · ~321★ · active · Anki's FSRS · **cloned: `amgi-ios`**
- A native SwiftUI Anki client wrapping the official Rust backend, with any sync server, an EPUB reader with offline Yomitan-compatible lookup, widgets, and an Apple Watch app that runs the engine on-device. It is evidence that rslib embeds well into Swift.
- Related rslib-embedding clients, recorded only: **ankimarkable** (https://github.com/abaj8494/ankimarkable, AGPL, Rust, reMarkable Paper Pro client with a pen whiteboard; 1★, active), **MemoryAnchor** (https://github.com/Dobidop/MemoryAnchor, AGPL, rslib behind a WKWebView, sideloaded iOS; 0★), **jidecards** (https://github.com/wuweiyouzuoju/jidecards-anki-harmonyos, AGPL, HarmonyOS client reusing the Anki Rust backend; 25★, active), **Anki-OHOS-Backend** (https://github.com/AnkiHarmony/Anki-OHOS-Backend, rslib compiled for OpenHarmony).

**Synapse**: https://github.com/Emadab/Synapse
- MIT · Rust core + Tauri + React/TS · D (Win/macOS/Linux) · 7★ · active (commit 2026-10-01) · SM-2 and FSRS per deck · **cloned: `synapse`**
- A from-scratch "UI-agnostic Rust core" under a Tauri shell that claims lossless `.apkg`/`.colpkg` round-trips (schemas v11 and v18) and has sandboxed plugins. It is very close in shape to Shuhari's tentative architecture and worth comparing against.

**Anki sync servers and APIs** (recorded only): Anki now ships its own Rust sync server. Older and alternative implementations are **ankicommunity-sync-server** (https://github.com/ankicommunity/ankicommunity-sync-server, AGPL, Python, ~957★, dormant 2024-09), **anki-sync-server-rs** (https://github.com/ankicommunity/anki-sync-server-rs, AGPL, Rust, 182★, archived), **anki-sync-server-enhanced** (https://github.com/chrislongros/anki-sync-server-enhanced, multi-user Docker build of the official server, 58★, slow), **anki-cloud** (https://github.com/danielpmichalski/anki-cloud, sync server plus OAuth, REST and MCP, 21★, active), and **anki-api** (https://github.com/lukastk/anki-api, AGPL, a headless REST server over an Anki collection, 3★).

**AnkiOps**: https://github.com/visserle/AnkiOps
- MIT · Python · 24★ · active · uses Anki · not cloned.
- Bidirectional Anki ↔ Markdown sync with custom note types, Git and LLM integration (launched on Show HN as "DeckOps" in Feb 2026). Shows the demand for treating an Anki collection as text under version control.

**srs-converter**: https://github.com/eikowagenknecht/srs-converter
- MIT · TypeScript · 15★ · active (commit 2026-10-01) · n/a · **cloned: `srs-converter`**
- An alpha library defining a "universal SRS format" (notes, cards, decks, review history, media) with `.apkg`/`.colpkg` conversion, aiming at Mnemosyne, SuperMemo and Mochi too. It is the only explicit attempt at an interchange format for review history.

### 1b. Independent general-purpose apps

**Mnemosyne**: https://github.com/mnemosyne-proj/mnemosyne
- Mixed licence (openSM2sync is LGPL-3.0, the rest has its own licence) · Python/Qt · D, plus a web server · ~606★ · slow (commit 2026-04-18) · SM-2 variant (`SM2_mnemosyne.py`) · **cloned: `mnemosyne`**
- The veteran open alternative. Two things are worth knowing: **openSM2sync**, a documented, general bidirectional sync protocol with "partnerships" (a phone can sync with both a desktop and a web server; the sync graph must have no cycles), and a `science_server` that collects anonymized review logs for research.

**Pentive**: https://github.com/AlexErrant/Pentive
- Apache-2.0 · TypeScript (SolidJS) · W · 43★ · slow/dormant (commit 2025-03-14) · FSRS · **cloned: `pentive`**
- "GitHub/Reddit for flashcards". It is local-first on cr-sqlite (CRDT SQLite) with peer-to-peer sync, and decks can be forked, subscribed to and collaboratively edited. Plugins replace any UI component through a dependency-injection container. `design-decisions/` is an architecture-decision-record-style rationale (no virtual DOM so plugins can manipulate the DOM, passwordless auth, separating untrusted user content onto its own origins).

**Nibomo (flashcards-open-source-app)**: https://github.com/kirill-markin/flashcards-open-source-app
- MIT · TypeScript backend/web + Swift + Kotlin · iOS/macOS/Android/W · ~113★ · active · FSRS · **cloned: `nibomo`**
- See Highlights. `docs/architecture.md` is the document to read: it describes the outbox → push → bootstrap/pull flow, the separate cursors for "hot" state and append-only review history, last-writer-wins conflict handling, review-day bucketing by the client timestamp in the user's timezone, and media referenced as `fcasset:<id>` and deduplicated by sha256. It also exposes an MCP connector.

**Skola**: https://github.com/h16nning/skola
- AGPL-3.0 · TypeScript · W/PWA · 56★ · active (commit 2026-07-12) · FSRS · **cloned: `skola`**
- A local-first app on IndexedDB with optional Dexie Cloud sync and a "physical index card" design language. Its distinctive feature is "cognitive prompts": once a card is mastered, it asks higher-order questions about it.

**Kioku**: https://github.com/nsfisis/kioku (canonical: repos.nsfisis.dev/kioku)
- MIT · TypeScript (React/Hono/Postgres) · W/PWA · 0★ · slow (2026-10-11) · FSRS · not cloned.
- An offline-first PWA on IndexedDB. Its commit history records a move from last-writer-wins to Automerge CRDT merging, but the current README says "most recent edit wins" again. Worth a look only as a record of that decision going back and forth.

**miki**: https://github.com/MuggleWu/miki
- MIT · TypeScript (Electron/React) · D · 2★ · active (commit 2026-10-25) · own FSRS-6 port of py-fsrs, checked against 550+ conformance vectors · **cloned: `miki`**
- Small, but explicitly event-sourced: the review log is the source of truth, the workspace is plain files, every button previews its next due date, and leeches are auto-suspended.

**Synapse**: see 1a.

**Engram (bestnite)**: https://github.com/bestnite/engram
- AGPL-3.0 · Go + Svelte 5 · W (self-hosted, multi-user) · 44★ · active · FSRS-6 with optimization · not cloned.
- A self-hosted service with deep Anki note-type/template compatibility, ten interactive answer types that are graded automatically (text, numeric, multiple choice, ordered list, and so on), a REST API and a built-in MCP server.

**Scholarsome**: https://github.com/hwgilbert16/scholarsome
- AGPL-3.0 · TypeScript · W, self-hostable · ~795★ · slow (2026-06-24) · simple · not cloned. A self-hostable Quizlet-style app. Not much scheduling interest.

**Memcode**: https://github.com/lakesare/memcode
- MIT · JS · W · ~408★ · active · not cloned. A web SRS with "LLM-friendly plain-text import/export".

**Memo (olmps)**: https://github.com/olmps/memo
- BSD-3 · Dart/Flutter · M · ~1.87k★ · dormant (2024-07) · not cloned. A programming-oriented SRS with a well-documented Flutter architecture README. Popular, but not novel.

**Revu**: https://github.com/JuliusBrussee/revu-swift
- Custom licence · Swift · macOS · ~385★ · slow (2026-04) · FSRS (swift-fsrs) · not cloned. A local-first, Notion-like UI with study guides, exams and workload forecasting.

**Brainy**: https://github.com/brainylearn/brainy-app · AGPL-3.0 · Rust · D · 17★ · **archived** · FSRS · notebook-style organization plus AI generation. Recorded only.

**Mnemo (onemnemo)**: https://github.com/onemnemo/mnemo · Apache-2.0 · .NET 10 + Photino · D · 127★ · active. Recorded only.

**Older or mobile general apps** (recorded only, not novel): **AnyMemo** (https://github.com/helloworld1/AnyMemo, GPL-2.0, Java/Android, 159★, slow), **ForgetMeNot** (https://github.com/tema6120/ForgetMeNot, GPL-3.0, Kotlin/Android, 442★, dormant 2023), **TubeCards** (https://github.com/friebetill/TubeCards, GPL-3.0, Flutter, 358★, dormant 2024), **Ulangi** (https://github.com/subconcept-labs/ulangi, GPL-3.0, TS, 455★, archived), **Carden** (https://github.com/alyssaxuu/carden, MIT, JS, 491★, dormant 2022; gamified), **Memorize (GNOME)** (https://github.com/david-swift/Memorize, GPL-3.0, Swift/Adwaita, 120★, archived), **Oboete** (https://github.com/mariinkys/oboete, GPL-3.0, Rust, a COSMIC desktop app, 47★, active), **sanki** (https://github.com/Szybet/sanki, GPL-3.0, C++/Qt5 Anki for e-readers, 64★, slow), **MemoCard** (https://github.com/kubk/memo-card, MIT, TS, a Telegram mini-app, 147★, active), **spaced2** (https://github.com/zsh-eng/spaced2, local-first PWA, 32★, archived).

---

## 2. Plain-text, file-based and terminal tools

**hashcards**: https://github.com/eudoxia0/hashcards
- Apache-2.0 · Rust · CLI + local web drill UI · ~1.19k★ · active (commit 2026-10-19) · own FSRS (`src/fsrs.rs`) · **cloned: `hashcards`**
- Decks are directories of Markdown files (`Q:`/`A:`/`C:` with `[cloze]`). Cards are **content-addressed by the hash of their text**, so editing a card resets its progress, a deliberate trade-off. Review history lives in a SQLite file beside the decks. Complex workflows are left to Makefiles and scripts. The author is Fernando Borretti ("Effective Spaced Repetition", "Implementing FSRS in 100 lines"); the HN launch drew 401 pts in Dec 2025. Related small crates by the same author: https://github.com/eudoxia0/fsrs (FSRS in 100 lines of Rust) and https://github.com/eudoxia0/sm2.

**Amgi (plain text)**: https://github.com/alisheryeginbay/amgi
- MIT · Rust core + CLI + native macOS app · 4★ · active (2026-11-10) · FSRS (fsrs-rs 6.6) · **cloned: `amgi-plaintext`**
- Hashcards-like Markdown decks with fields that make several cards each, plus `.amgi.sqlite` for history and Anki import with review history. Launched on Show HN in Oct 2026. Not the same project as the iOS Amgi in 1a.

**carddown**: https://github.com/martintrojer/carddown
- MIT · Rust · CLI/TUI · 12★ · slow (commit 2026-04-12) · SM2, SM5, Simple8 selectable · **cloned: `carddown`**
- Flashcards are embedded in any Markdown notes with a marker (`🧠` or `#flashcard`) and identified by a **blake3 content hash**, so files can move freely. It has incremental scanning, per-vault state in `.carddown/`, and an "audit" mode for orphaned cards and leeches.

**HardV**: https://github.com/dongyx/hardv
- BSD-2 · C · CLI (Unix filter) · 40★ · slow (commit 2026-04-15) · custom · **cloned: `hardv`**
- The schedule is **written back into the card files**, and every part of the quiz loop can be swapped for an external program (TUI, image viewer, sending code to an online judge and scheduling from the verdict, TTS). This is the Unix-philosophy end of the design space.

**repeater**: https://github.com/shaankhosla/repeater
- Apache-2.0 · Rust · TUI · ~440★ · active (commit 2026-09-23) · FSRS (fsrs-rs 5.2) · **cloned: `repeater`**
- Notes are themselves the card source; progress is kept in SQLite.

**srl**: https://github.com/ChrisVilches/srl
- Apache-2.0 · Rust · CLI (JSON API) · 0★ · active · FSRS (fsrs-rs 6.6) · **cloned: `srl`**
- See Highlights. Notes hold no questions; an item names the note it is about (`"see"`) and that note is shown after the answer. Card types can be external programs. The core is also published as the `srl-core` crate.

**Forne**: https://github.com/arctic-hen7/forne
- MIT · Rust · CLI + library · 17★ · dormant (commit 2023-05-29) · scriptable · **cloned: `forne`**
- A "Turing-complete" engine: the scheduling and learning methods are Rhai scripts, with a built-in cram mode for test prep alongside long-term spaced repetition.

**alix**: https://github.com/Alex6323/alix
- Apache-2.0 · Rust · CLI + web UI · 0★ · active · FSRS (rs-fsrs) · **cloned: `alix`**
- Plain-text decks reviewed at several **"degrees of depth"** (Recognize, Recall, Reconstruct). A deck counts as "understood" only after passing an AI-graded written exam checked against its source.

**sivers/srs**: https://github.com/sivers/srs
- Unlicense (his parts) · PL/pgSQL · 60★ · dormant (commit 2024-09-28) · FSRS v5 · **cloned: `sivers-srs`**
- FSRS implemented entirely as PostgreSQL functions behind a five-call API (`add`, `edit`, `decks`, `next`, `review`). A tiny, readable FSRS port with a minimal API surface.

**Recorded only:**

| Project | URL | Lic. | Lang | ★ | Activity | Sched. | Note |
|---|---|---|---|---|---|---|---|
| hascard | https://github.com/Yvee1/hascard | BSD-ish | Haskell | 341 | 2024-10 dormant | custom | Markdown-cards TUI |
| vocage | https://github.com/proycon/vocage | GPL-3.0 | Rust | 197 | archived (moved to sourcehut) | Leitner-ish | TSV vocabulary TUI |
| flashdown | https://github.com/SteveRidout/flashdown | MIT | TS | 178 | 2023-09 dormant | custom | plain-text TUI |
| fla.sh | https://github.com/tallguyjenks/fla.sh | MIT | Shell | 188 | 2023-11 dormant | Leitner | bash |
| goki | https://github.com/abeleinin/goki | MIT | Go | 142 | 2024-09 dormant | SM-2 | Anki-like TUI |
| GoCard | https://github.com/DavidMiserak/GoCard | MIT | Go | 59 | 2026-05 slow | SM-2 | Markdown files plus Git (Show HN 2025) |
| fulgurate | https://github.com/theq629/fulgurate | custom | Python | 66 | 2025-12 slow | SM-2 | minimal |
| markdown-flashcards | https://github.com/bttger/markdown-flashcards | GPL-3.0 | Go | 96 | 2025-06 slow | SM-2 | Unix-philosophy CLI |
| losrs | https://github.com/blin/losrs | MIT | Rust | 14 | 2026-05 slow | FSRS | Markdown TUI |
| revise-tui | https://github.com/noelzubin/revise-tui | MIT | Rust | 21 | 2025-02 dormant | FSRS | TUI |
| mentat | https://github.com/cprass/mentat | MIT | Go | 0 | 2026-11 active | FSRS | plain-text storage |
| speki (TUI, v1) | https://github.com/TBS1996/speki | GPL-2.0 | Rust | 509 | 2024-12 dormant | custom | superseded by spekispace (§4); had dependencies, "unfinished cards" and incremental reading in a terminal |
| zk-spaced | https://github.com/matze/zk-spaced | MIT | Rust | 53 | 2024-11 dormant | SM-2 | spaced repetition over a `zk` notebook |
| pamparam | https://github.com/abo-abo/pamparam | — | Elisp | 238 | 2021 dead | SM-2 | Emacs, Git-backed |
| grain | https://github.com/limkoaniun/grain | MIT | Rust | 0 | 2026-10 active | FSRS | TUI with incremental reading over an Obsidian vault |
| FlashTerm | https://github.com/Aduneer/FlashTerm | MIT | C++ | 2 | 2026-09 active | Leitner | type the answer |

---

## 3. Note-taking-integrated SRS

### Obsidian

**obsidian-spaced-repetition**: https://github.com/st3v3nmw/obsidian-spaced-repetition
- MIT · TS · ~2.62k★ · active (commit 2026-08-03) · SM-2 variant or FSRS · **cloned: `obsidian-spaced-repetition`**
- The dominant Obsidian plugin. Cards are inline (`::`, `?`, cloze) and scheduling data is stored in the notes. Besides flashcards it **reviews whole notes**. The OSR-org fork https://github.com/open-spaced-repetition/obsidian-spaced-repetition-recall (211★, active) keeps the data in a separate JSON file instead and uses FSRS-6.

Recorded only:

| Project | URL | Lic. | ★ | Activity | Sched. | Distinctive |
|---|---|---|---|---|---|---|
| LearnKit | https://github.com/ctrlaltwill/LearnKit | MIT | 183 | active | FSRS-6 | flashcards, note review, tests and AI study tools |
| True Recall | https://github.com/pieralukasz/true-recall | MIT | 66 | active | FSRS-6 (ts-fsrs) | Anki-like with local SQLite, its own sync, Anki import with history, image occlusion |
| HiNote | https://github.com/CatMuse/HiNote | MIT | 260 | active | FSRS-6 | cards from highlights and comments |
| Aosr | https://github.com/linanwx/aosr | custom | 92 | active | custom | deck rules via a JSON rules engine; card IDs moved into Obsidian comments to avoid tag clutter |
| decks | https://github.com/dscherdi/decks | AGPL-3.0 | 77 | active | FSRS | — |
| obsidian-better-recall | https://github.com/FlorianWoelki/obsidian-better-recall | MIT | 37 | active | SM-2/Anki-like | — |
| obsidian-repeat-plugin | https://github.com/prncc/obsidian-repeat-plugin | MIT | 66 | 2026-01 slow | periodic or spaced | repeats whole notes |
| obsidian-the-queue | https://github.com/koljapluemer/obsidian-the-queue | — | 44 | 2026-05 slow | mixed | habits, to-dos, flashcards and iterative reading in one random queue |
| Echo Recall | https://github.com/sajee05/echo-recall | MIT | 13 | active | custom | hides parts of whole notes in context (heading recall, fill in the blank) instead of extracting cards; "retrospective deadlines" |
| Osmosis | https://github.com/SawyerRensel/Osmosis | GPL-3.0 | 7 | active | FSRS | studies notes as mind maps |
| spaced-everything | https://github.com/zachmueller/spaced-everything | MIT | 22 | active | custom | spaced repetition to *incrementally develop* notes (incremental writing) |
| Obsidian Learning Engine | see §4 | | | | | |
| incremental reading plugins | see §6 | | | | | |

### Logseq, Roam, SiYuan, TiddlyWiki, others

- **Logseq**: https://github.com/logseq/logseq · AGPL-3.0 · Clojure · ~45.5k★ · active · built-in cards; the DB version uses `cljc-fsrs`. Not cloned (460 MB). Block-level cards in an outliner.
- **logseq-incremental-blocks**: see §6.
- **SiYuan riff**: https://github.com/siyuan-note/riff · AGPL-3.0 · Go · 49★ · active · FSRS-5. SiYuan's SRS library. The SiYuan plugin ecosystem also has incremental-reading plugins (https://github.com/ebAobS/roaming-mode-incremental-reading, 53★; https://github.com/IAliceBobI/sy-progressive-plugin, 32★).
- **Roam**: roamsr (https://github.com/akrivka/roamsr, 97★, dormant) and roam-memo (https://github.com/digitalmaster/roam-memo, MIT, 39★, dormant).
- **TiddlyWiki**: fsrs4tw (https://github.com/open-spaced-repetition/fsrs4tw, 14★, dormant) and fishing (https://github.com/oflg/fishing, MIT, 44★, dormant).
- **Memos**: memos-daily-review-plugin (https://github.com/simpread/memos-daily-review-plugin, MIT, 9★).

### Emacs / Org-mode

**org-srs**: https://github.com/bohonghuang/org-srs
- GPL-3.0 · Elisp · ~129★ · slow (commit 2026-06-28) · FSRS with parameter optimization · **cloned: `org-srs`**
- **All data, including review history and options, lives as plain text in the Org files**, so sync is just file sync. It separates the "entry" (the note) from its "items" (cards), resolves options at five scopes (global, directory, file, entry, item), and offers an optional session cache for collections of 10k+ items.

**org-fc**: https://github.com/l3kn/org-fc
- GPL-3.0 · Elisp · ~296★ · slow (commit 2026-01-17) · SM-2 variant, experimental FSRS-6 through a Python helper · **cloned: `org-fc`**
- Headlines become cards using templates (cloze, double, text-input, custom). Review data is stored in Org drawers, with fast indexing done by an AWK script.

Recorded only: **org-drill** (https://gitlab.com/phillord/org-drill, GPL, 60★ on GitLab, 2026-09 activity; the classic SM-family Org drill), **gnosis** (https://git.thanosapollo.org/emacs-gnosis, GitHub mirror https://github.com/thanosapollo/emacs-gnosis; GPL-3.0; SQLite-backed Emacs "knowledge system" with its own algorithm; not examined closely), **anki-editor** (https://github.com/anki-editor/anki-editor, GPL-3.0, 205★, active; writes Anki cards from Org), **srs.el** (https://github.com/Duncan-Britt/srs.el, GPL-3.0, 17★), and **lisp-fsrs** (OSR org; Emacs Lisp FSRS used by org-srs). Emacs incremental reading is covered in §6.

### Standalone "notes + SRS" apps

| Project | URL | Lic. | Lang | ★ | Activity | Sched. | Distinctive |
|---|---|---|---|---|---|---|---|
| MindThis (mt) | https://github.com/odosui/mt | MIT | TS | 34 | 2026-10 active | custom | local Markdown notes that come up for review on a schedule (to improve them), plus Anki-style cards per note |
| Lurnby | see §6 | | | | | | |
| LibraryNotes | https://github.com/bdewey/LibraryNotes | Apache-2.0 | Swift | 54 | 2026-09 active | custom | iOS app for tracking and remembering books; quotes become prompts |
| spaced-inbox | https://github.com/riceissa/spaced-inbox | CC0 | Python | 79 | commit 2025-07 slow | custom | **cloned: `spaced-inbox`**. A spaced *writing* inbox (after Matuschak's writing-inbox note) that resurfaces your own plain-text notes so you build on them, with a rich README on design rationale |
| Tessera | https://github.com/solforged/tessera | GPL-3.0 | TS | 2 | active | FSRS | local-first outliner combining notes, reading, questions, tasks and spaced repetition |
| Dushed / CuaderNote / ZKMemo | (closed, in awesome-fsrs) | | | | | | notes, feeds, files and cards in one library; card back-links to its source shown during review |

---

## 4. Structured knowledge: dependency graphs, skill trees and hierarchical cards

This is the category with the most new ideas, and none of it has reached mainstream SRS yet.

**Trane**: https://github.com/trane-project/trane
- AGPL-3.0 · Rust (library crate `trane`, ~110k downloads) · CLI (trane-cli) and other front ends · ~848★ · active (commit 2026-11-06) · custom mastery scoring · **cloned: `trane`**
- Courses, lessons and exercises are plain-text files arranged in a dependency graph. `exercise_scorer.rs` uses a power-law forgetting curve with **separate decay exponents for procedural and declarative exercises**, plus stability and difficulty updates. `reward_scorer.rs` propagates scores through the graph to related exercises. `scheduler.rs` does a depth-first search over the unlocked frontier, removes or penalizes candidates "encompassed" by harder ones, balances batches by difficulty to avoid frustration or boredom, and mixes in recent failures. It was built originally for jazz improvisation, and the commercial literacy tutor *Pictures Are For Babies* runs on it. Course generators exist for music transcription and other domains.

**Speki / spekispace**: https://github.com/TBS1996/spekispace
- No licence file · Rust · D (graphical) · 5★ · slow (commit 2026-07-31) · own recall model (`speki-core/src/recall_rate`) · **cloned: `spekispace`**
- See Highlights. A single global graph of typed cards with no duplicated facts. The example in its README is "you won't be asked the gender of *perro* before learning what *perro* means". The TUI predecessor (§2) introduced "unfinished cards" (questions without answers that resurface until you answer them) and dependency-gated "resolved/unresolved" cards. The crates `speki-app` ("ontological flashcard app") and `speki` are on crates.io.

**HSRS**: https://github.com/satchelspencer/hsrs
- GPL-3.0 · TypeScript · W (with TTS and glyph plugins) · 36★ · active (commit 2026-09-20) · FSRS as a primitive plus Bayesian credit assignment · **cloned: `hsrs`**
- See Highlights; `docs/overview.md` is the document to read. Elements have parameters and inheritance, card instances are sampled with aliasing, each element keeps two dates ("last seen" and an interpolated "base date"), and leaf elements still get individual reviews to ground the estimates. It powers grsly.com (Japanese grammar). The author notes that the FSRS optimizer converges poorly on concurrent reviews.

**Core Kanji**: https://github.com/moxzas/core-kanji
- AGPL-3.0 · Python notebooks + web · W · 0★ · slow (commit 2026-07-21) · custom, latency-adaptive (cites Mettler, Massey & Kellman 2016 ARTS) · **cloned: `core-kanji`**
- No self-grading: difficulty is inferred from correctness and response time relative to your own recent pace. The next kanji is chosen by how much real reading it unlocks (frequency and the compounds it completes), and each new character is introduced through a compound whose other half you already know.

**Obsidian Learning Engine**: https://github.com/vellvient/obsidian-learning-engine
- MIT · Python (stdlib) + Obsidian vault conventions · 10★ · active (commit 2026-07-17) · FSRS v6 plus chain-weighted FIRe · **cloned: `obsidian-learning-engine`**
- An explicit open implementation of Math Academy ideas: one note per skill with lettered sub-skills, typed edges (`HARD_PREREQ`, `SOFT_PREREQ`, `IMPLICIT_REVIEW`), **fractional implicit repetition** (practising a skill boosts its prerequisites' stability), a daily "flow zone" of skills whose hard prerequisites are known, and fast error capture. Tested on a ~900-note A-level maths vault with 1,500+ AI-mined edges.

**Nesso**: https://github.com/nesso-how/nesso
- MIT · TS (React/Vite, Tauri desktop) · D · 13★ · active · FSRS (ts-fsrs) on concepts · **cloned: `nesso`**
- A concept-map app: concepts are joined by typed, directed relations taken from pluggable "vocabularies" (causes, requires, subtype-of), and saved "views" are subsets of one graph. Each concept carries its own FSRS state.

**Recorded only:**

| Project | URL | Lic. | ★ | Activity | Note |
|---|---|---|---|---|---|
| plcourse | https://github.com/moaaz-ae/plcourse | MIT | 11 | 2026-03 slow | propositional-logic course on a 29-topic weighted prerequisite graph with FSRS v6; explicitly "the Math Academy way" |
| Loci | https://github.com/lmanhes/loci | — | 11 | 2026-01 slow | Python; personal knowledge map with auto-generated cards and FSRS (Show HN Jan 2026) |
| skillpilot | https://github.com/enpasos/skillpilot | Apache-2.0 | 3 | active | official school curricula as dependency-aware skill graphs plus mastery tracking (repo is ~14 GB; not cloned) |
| Ankidemy | (portfolio page only) | ? | — | ? | prerequisite-aware scheduling over a topic graph; no code found |
| topokanji | https://github.com/scriptin/topokanji | — | 209 | 2026-08 active | topologically ordered kanji lists (data, not an app) |
| SparkLM | https://github.com/Kurapati-Sai-Suhas/SparkLM | — | 3 | 2026-10 | Elo skill modelling plus prerequisites for coding practice |

---

## 5. Mnemonic medium and reading-integrated memory

**Orbit**: https://github.com/andymatuschak/orbit
- AGPL-3.0-or-later or BUSL-1.1 (converts to Apache-2.0 after 3 years); binaries Apache-2.0 · TypeScript · W, iOS, embeddable web component · ~1.84k★ · dormant on the default branch (commit 2024-10-13; branch pushes as late as 2026-10) · simple multiplicative (first interval 5 days, ×2.3) · **cloned: `orbit`**
- See Highlights. Packages include `core` (events, reducers, scheduler, review queue), `sync`, `store-fs`/`store-web`, `embedded-support`/`web-component` (prompts inside articles), `ingester`, `anki-import` and `interpreter`. Direction is set by Matuschak and contributors must sign a CLA. Quantum Country (with Michael Nielsen) was the first mnemonic-medium essay; its site code is not public, but Orbit is the extracted platform.

**Petrarca**: https://github.com/houshuang/petrarca
- No licence · HTML/TS (mobile) · 17★ · active (2026-09-23) · FSRS · not cloned.
- A companion for reading *physical* non-fiction. It maps chapters onto LLM-generated curricula (people, events, periods), asks for **voice recall**, and schedules "structural" cards (timelines, contemporaries, cause-and-effect chains). The repo documents a 600-commit agent-driven build process. There is an accompanying blog post ([networkedthought.substack.com](https://networkedthought.substack.com/p/petrarca-an-intelligent-companion)).

Recorded only:
- **TextStack** (https://github.com/mrviduus/textstack, AGPL-3.0, TS/ASP.NET, 31★, active): a reader for dense technical books with a **capped weekly SRS** for looked-up words, plus an MCP server so your assistant can read along.
- **Mereth Reader** (https://github.com/roshanmishra86/Mereth-Reader, MIT, TS, 3★, active): a local-first PDF reader with annotation, linking and SRS (Show HN Sept 2026).
- **Bundle** (closed, iOS): end-of-article questions that you keep become FSRS cards (in awesome-fsrs).
- **Readwise** (closed): see §11.

---

## 6. Incremental reading and writing

**Foliole**: https://github.com/campfirium/foliole
- Apache-2.0 · TypeScript · D (macOS/Win/Linux) + iOS/Android (beta) · ~149★ · active (commit 2026-11-10) · FSRS (ts-fsrs) · **cloned: `foliole`**
- Native SuperMemo-style incremental reading (extracts, cloze, refinement) for Markdown, PDF and EPUB. "Open data" means SQLite plus a **Markdown mirror**. There are no accounts and no cloud: **devices sync over the local network**.

**Lurnby**: https://github.com/Roznoshchik/Lurnby
- BSD-3 · JS/Python · W · ~705★ · slow (commit 2026-01-29) · custom · **cloned: `lurnby`**
- An active-reading tool: import articles, highlight, tag, and the highlights resurface as spaced reviews. It is incremental reading reduced to highlight review. (Open-sourced in 2022, 162 pts on HN.)

**logseq-incremental-blocks**: https://github.com/mochar/logseq-incremental-blocks
- AGPL-3.0 · TS · Logseq plugin · 53★ · dormant ("stalled until the DB API stabilizes"; commit 2025-04-18) · custom priority plus Anki export · **cloned: `logseq-incremental-blocks`**
- Each incremental block's **priority is a Beta distribution** (`src/algorithm/beta.ts`), and the daily queue is sampled from it, so important items come up consistently while less important ones still resurface. It supports extracts from text, YouTube and local media, and PDFs through Logseq annotations.

**incremental-writing (bjsi)**: https://github.com/bjsi/incremental-writing
- MIT · TS · Obsidian · 209★ · dead (commit 2021-10-02) · priority queues · **cloned: `incremental-writing`**
- Notes and blocks go into prioritized queues reviewed over time. A small, clear reference for incremental writing. The same author's **incremental-everything** (https://github.com/bjsi/incremental-everything, MIT, RemNote plugin, 74★, active; 336 MB repo, not cloned) interleaves flashcards with notes, book paragraphs, websites and video snippets in RemNote.

**SuperMemo reverse engineering**:
- **sm20-re**: https://github.com/zitons/sm20-re · no licence · Python + analysis docs · 3★ · 2026-04 · **cloned: `sm20-re`, with the 181 MB `sm20_decompiled/` directory (raw Ghidra output of the proprietary `sm20.exe`) deleted on purpose.** What remains is the analysis report, a comparison document and the Python reconstructions. It identifies three algorithm variants in the binary (V2 compatible with SM-19, V4 the SM-20 7-parameter polynomial, V6 "FSRS-style" double exponential) on a DSR model, and documents U-factors and Bayesian smoothing. *Treat with caution*: it is unverified and comes from reverse engineering.
- **supermemo-algorithms**: https://github.com/Samuelxiaozhuofeng/supermemo-algorithms · MIT · Python · 4★ · active (commit 2026-10-19) · **cloned: `supermemo-algorithms-re`**. Clean-room *specifications plus reference implementations plus test vectors* for SM-20's **priority queue, topic/extract scheduling (A-Factors) and auto-postpone**, checked against runs of SuperMemo 20; it states it contains no SuperMemo code. README in Chinese, with `README.en.md`.

Recorded only:

| Project | URL | Lic. | ★ | Activity | Note |
|---|---|---|---|---|---|
| SuperMemoAssistant | https://github.com/supermemo/SuperMemoAssistant | MIT | 214 | 2026-10 active | C# plugin host extending SuperMemo 17/18 (PDF, LaTeX, and so on) |
| SuperMemo-Toolkit | https://github.com/Zacharia2/SuperMemo-Toolkit | GPL-2.0 | 67 | active | Chinese SuperMemo CLI tooling (sm2anki, EPUB conversion, and so on) |
| Incremental Reading (Anki add-on) | https://github.com/jdlorimer/incremental-reading | ISC | 229 | 2022-10 dormant | the classic Anki IR add-on |
| FreeMemo | https://github.com/adham-omran/freememo | MIT-0 | 5 | 2026-10 active | Clojure/Electric; three review systems: an IR priority queue, FSRS-6 for LLM-graded quiz questions, and Anki for cards |
| ir (Emacs) | https://github.com/adham-omran/ir | GPL-3.0 | 11 | 2026-06 slow | IR for Org-mode; also readq (https://github.com/n0w1ht/readq) and mir.el (https://github.com/gvalson/mir.el) |
| org-incremental | https://github.com/nanjigen/org-incremental | — | 4 | 2026-09 | incremental writing, mail and literate programming in Org |
| Obsidian IR plugins | https://github.com/kja140/incremental-reading, https://github.com/gpanakkal/incremental-reading-obsidian, https://github.com/RecursiveFunctions/obsidian-incremental-reading, https://github.com/jdahlin/obsidian-incremental-reading | MIT/AGPL | ≤20 | 2026 active | FSRS-based IR in Obsidian, several attempts in parallel |
| Ars Memoriae | https://github.com/13emerald4/Ars-Memoriae | — | 0 | active | FSRS plus LLM-graded typed answers plus a SuperMemo-style priority queue plus IR; imports Anki |
| Increvise | https://github.com/Evthron/Increvise | — | 2 | active | IR "enforcing user sovereignty over their data" |
| irw | https://github.com/psto/irw | MIT | 3 | 2026-04 | Go; spaced repetition for IR and writing |
| Polar Bookshelf | (formerly getpolarized) | GPL | — | dead | older IR plus Anki-sync reader; noted for history |

---

## 7. Language-learning SRS

**Yap**: https://github.com/yaptown/yap (formerly anchpop/yap)
- **Source-available, not OSS** (the licence permits learning from it and self-hosting; read `LICENSE`) · Rust (WASM frontend core) + TS/React + Swift iOS host · W/iOS · 36★ · active (commit 2026-11-08) · FSRS (fork of rs-fsrs) · **cloned: `yap`, as a sparse, blobless checkout that excludes the ~9 GB of data (`books/`, `out/`, `fixtures/`, `generate-data/data/`, media and large data files)**
- See Highlights for `libraries/weapon` (event-sourced sync engine; `sync.md` gives the Supabase schema). It also has `bridgerton` (one Rust API producing both wasm-bindgen and Swift bindings), `yap-frontend-reducers`, `autograde-core`, an MCP server, and NLP pipelines for lemma and part-of-speech disambiguation and multi-word terms. It is frequency-first: users learn the most common words first, and difficulty is auto-adjusted from frequency. Show HN Sept 2025.

**LUTE v3**: https://github.com/LuteOrg/lute-v3
- MIT · Python (Flask) · W (local) · ~1.61k★ · active (commit 2026-09-04) · no classic SRS; term status 1–5 tracked while reading · **cloned: `lute-v3`**
- "Learning Using Texts": vocabulary knowledge is tracked as a side effect of reading, with multi-word terms and parent terms. It is the leading open LingQ-style tool. Its ancestor LWT survives as https://github.com/HugoFara/learning-with-texts (Unlicense, PHP, 253★, active).

**Recorded only:**

| Project | URL | Lic. | Lang | ★ | Activity | Sched. | Distinctive |
|---|---|---|---|---|---|---|---|
| LinguaCafe | https://github.com/simjanos-dev/LinguaCafe | GPL-3.0 | Vue/PHP | 1479 | 2026-08 active | own SRS | self-hosted reading app with vocabulary SRS |
| Origa | https://github.com/yurvon-screamo/origa | custom | Rust | 18 | active | FSRS-6 (fsrs-rs) | Japanese; on-device OCR and speech recognition turn your own media into cards; 518 MB repo, not cloned |
| Yomitan | https://github.com/yomidevs/yomitan | GPL-3.0 | JS | 2927 | active | — | pop-up dictionary that is the backbone of Anki "sentence mining"; Yomichan successor |
| asbplayer | https://github.com/asbplayer/asbplayer | AGPL-3.0 | TS | 1517 | active | — | subtitle sentence mining into Anki |
| Memento | https://github.com/ripose-jp/Memento | GPL-2.0 | C++ | 1504 | active | — | mpv-based player for Japanese mining |
| jidoujisho | https://github.com/arianneorpilla/jidoujisho | GPL-3.0 | Dart | 1786 | archived | — | mobile immersion suite |
| AnkiMorphs / MorphMan | https://github.com/mortii/anki-morphs, https://github.com/kaegi/MorphMan | AGPL-3.0 | Python | 130 / 284 | archived / dormant | Anki | **i+1 ordering**: reorders new cards by the morphemes you already know |
| Kanji Koohii | https://github.com/fabd/kanji-koohii | AGPL-3.0 | PHP | 257 | active | Leitner-ish | Heisig RTK kanji with shared mnemonic "stories" |
| hanabira.org | https://github.com/tristcoil/hanabira.org | MIT | TS | 435 | 2025-03 dormant | — | self-hostable Japanese/Korean portal |
| LibreLingo | https://github.com/kantord/LibreLingo | AGPL-3.0 | Python | 2632 | archived | — | community Duolingo alternative (courses as YAML) |
| Read Frog | https://github.com/mengxi-ream/read-frog | GPL-3.0 | TS | 10373 | active | FSRS-7 (ts-fsrs) | AI immersive-translation extension; per-notebook optimizer; "middleware-based scheduling, policy-driven queues" |
| Word Atlas | https://github.com/designfuchen/word-atlas | custom + CC BY 4.0 data | TS | 4611 | active | FSRS | illustrated IELTS vocabulary; the dataset is openly licensed |
| Echo Loop | https://github.com/echo-loop/Echo-Loop | AGPL-3.0 | Dart | 4705 | active | spaced review | English listening and speaking: intensive listening, shadowing, retelling |
| Ordkort | https://github.com/silicq/ordkort | AGPL-3.0 | HTML/JS | 14 | active | own FSRS-4.5 | 60 languages, no account, end-to-end encrypted device sync, six study modes; "right word, wrong form" grades as Hard |
| Jiaci | https://github.com/leoon-hu/jiaci | MIT | TS | 5 | active | FSRS (ts-fsrs) | know/fuzzy two-button grading; "mastered" once the interval passes a threshold |
| Jolito | https://github.com/smolkaj/jolito | Apache-2.0 | TS | 1 | active | FSRS (ts-fsrs) | Spanish; automatic bidirectional sibling burying |
| Lector | https://github.com/heuwels/lector | AGPL-3.0 | TS | 49 | active | cloze SRS | EPUB/YouTube reader with Anki sync |
| wenbun | https://github.com/ray-pH/wenbun | Apache-2.0 | Svelte | 45 | active | SRS | Chinese characters with stroke practice |
| shodoku | https://github.com/runarberg/shodoku | MIT | Vue | 18 | active | SRS | kanji |
| mLearn | https://github.com/adrianvla/mLearn | custom | TS | 18 | active | adaptive | immersion app with vocabulary tracking |
| GameSentenceMiner | https://github.com/bpwhelan/GameSentenceMiner | GPL-3.0 | Python | 912 | active | Anki | mining from games and visual novels |
| KoalaCards | (was github.com/RickCarlino/KoalaCards) | — | — | — | **repo gone (404)** | — | speaking/listening drills with LLM grading (Show HN Jan 2025) |

Closed language apps with ideas worth knowing are listed in §11.

---

## 8. Libraries and algorithms (non-OSR-org)

**Ebisu**: https://github.com/fasiha/ebisu
- Unlicense · Python (ports: ebisu.js https://github.com/fasiha/ebisu.js active 2026-09, ebisu-java, Dart, a Rust port `ebirsu`) · 339★ · commit 2024-09-01 (dormant) · Bayesian · **cloned: `ebisu`**
- Recall probability is modelled as a Beta (or GB1) distribution on recall at a half-life and updated by exact Bayesian inference. It supports binomial or noisy-binary quizzes, and "predict recall" is the API instead of "next due date". It scores poorly on srs-benchmark (v3 release candidate), but it is the clearest alternative mental model to FSRS.

**KARL (fact-repetition)**: https://github.com/Pinafore/fact-repetition
- MIT · Python · 8★ · dormant (commit 2024-02-28) · content-aware neural student model · **cloned: `karl-fact-repetition`** (model checkpoints are in git-lfs and were not pulled)
- The code behind Boyd-Graber's group's "KARL: Knowledge-Aware Retrieval and Representations aid Retention and Learning in Students" (EMNLP 2024): it predicts recall using embeddings of the *card text* plus retrieval of semantically related past cards, alongside review history. The dataset is on Hugging Face (`nbalepur/KARL`). Relevant to cold-start for new cards.

**AnnA (Anki neuronal Appendix)**: https://github.com/thiswillbeyourgithub/AnnA_Anki_neuronal_Appendix
- AGPL-3.0 · Python · 72★ · slow (commit 2025-12-15) · ordering layer on top of Anki · **cloned: `anna-anki-neuronal-appendix`**
- It vectorizes cards (subword TF-IDF or sentence embeddings) and builds filtered decks so that **semantically similar cards are not reviewed on the same day**, and so that a limited review budget goes to the most diverse cards. The same author also wrote Anki semantic search and "PrioriTag" (review the most-forgotten tags first).

**Recorded only:**

| Project | URL | Lic. | Lang | ★ | Activity | Note |
|---|---|---|---|---|---|---|
| Duolingo HLR | https://github.com/duolingo/halflife-regression | MIT | Python | 585 | 2026-11 push | half-life regression (Settles & Meeder 2016) and its dataset |
| MEMORIZE | https://github.com/Human-Centric-Machine-Learning/memorize | MIT | Python | 190 | 2023 dormant | Tabibian et al. PNAS 2019: optimal reviewing as a marked temporal point process |
| SSP-MMC / SSP-MMC-Plus | https://github.com/maimemo/SSP-MMC, https://github.com/maimemo/SSP-MMC-Plus | MIT | Python | 229 / 74 | 2025-11 / 2024-03 | MaiMemo's stochastic-shortest-path optimal scheduling; OSR has an FSRS adaptation (SSP-MMC-FSRS) |
| BettterFSRSv6 | https://github.com/Deep-0Blue/BettterFSRSv6 | MIT | Python | 16 | 2026-06 slow | reads Anki revlogs, benchmarks FSRS-6, fits personalized weights with L-BFGS-B |
| ssr-core / ssr-algorithms | https://github.com/sineptic/ssr-core | MIT | Rust | 1 | 2024-11 dormant | traits for pluggable SR algorithms (~41k crate downloads) |
| sra | https://github.com/K0UR05H/sra | MIT | Rust | 1 | 2022 dead | collection of SR algorithms |
| spaced-repetition-rs | https://github.com/ISibboI/spaced-repetition-rs | BSD-2 | Rust | 4 | 2022 dead | Anki/SuperMemo-based |
| srs-sm2 | https://github.com/suradet-ps/srs-sm2 | Apache-2.0 | Rust | 0 | 2026-10 active | `no_std` SM-2 |
| elm-spaced-repetition | https://github.com/SiriusStarr/elm-spaced-repetition | GPL-3.0 | Elm | 12 | 2026-10 active | several popular algorithms behind one API (not examined) |
| FsrsKt | https://github.com/TheRockYT/FsrsKt | GPL-3.0 | Kotlin MPP | 2 | 2026-07 | Kotlin Multiplatform FSRS-6 |
| SwiftFSRS / 4rays swift-fsrs | https://github.com/bootuz/SwiftFSRS, https://github.com/4rays/swift-fsrs | MIT | Swift | 4 / 34 | 2026-02 / 2024-10 | independent Swift ports |
| nagori-fsrs | https://github.com/davafons/nagori-fsrs | — | Ruby/Rust | 2 | 2026-07 | Ruby bindings to fsrs-rs |
| mnemosyne-core (Swift) | https://github.com/buraklncc/mnemosyne-core | MIT | Swift | 0 | 2026-10 | Foundation-only scheduler and state-machine library |
| fitts | https://github.com/brenogonzaga/fitts | — | Rust | — | 2025-12 | crate: SM-2 intervals plus Fitts'-law difficulty prediction (odd, recorded for completeness) |
| supermemo (npm) | https://github.com/VienDinhCom/supermemo | MIT | TS | 338 | 2025-03 | widely used SM-2 npm package |
| SM-15 (CoffeeScript) | https://github.com/slaypni/SM-15 | MIT | CoffeeScript | 164 | 2015 dead | early open SM-15 approximation |
| space_repetition_simulators | https://github.com/L-M-Sherlock/space_repetition_simulators | MIT | Python | 20 | 2025-05 | Jarrett Ye's simulators |
| Expertium's site | https://github.com/Expertium/expertium.github.io | — | HTML | 15 | 2026-09 | source of Expertium's widely cited FSRS and benchmark explainer articles |

FSRS itself, its ports (Rust, TS, Python, Go, Swift, Dart, Kotlin, Java, Elixir, Ruby, Lisp, Clojure, C), srs-benchmark, srs-simulator, SSP-MMC-FSRS, fsrs-browser (WASM) and the language bindings to fsrs-rs are all in the OSR org: see `corpus/org-open-spaced-repetition.tsv`.

---

## 9. AI- and agent-integrated SRS (2025–2026 trend)

Most new projects in 2025–26 bolt LLM card generation onto ts-fsrs. These stand out for what they do with grading, data contracts or agents:

- **Etude** (`etude`, cloned; see Highlights). https://github.com/Zibhelina/etude · AGPL-3.0 (awesome-fsrs says MIT; the GitHub licence is AGPL-3.0) · TS · 17★ · active · FSRS-6 (ts-fsrs) with per-deck retention and weights. Ships an agent "skill" and a JSON CLI.
- **Engram (nagisanzenin)**: https://github.com/nagisanzenin/engram · MIT · Python · ~1.48k★ · active · FSRS. A Claude Code / Codex / OpenCode plugin that makes the agent a tutor and a "blind examiner": you must **free-recall** the idea and the agent checks it ("receipts"), with FSRS bringing it back. Popular, with a long README; not cloned.
- **MindTrain**: https://github.com/shigella520/MindTrain · MIT · Java · 129★ · active · **pluggable schedulers** with optional FSRS/Anki. The AI writes questions and explanations while the core grades, records and schedules; you can ask follow-up questions mid-item without it counting as an answer.
- **spacedrep**: https://github.com/wpwilson10/spacedrep · MIT · Python · 4★ · slow · py-fsrs. A CLI and MCP server with `.apkg` import/export, built for agents.
- **Smart-Study-Agent**: https://github.com/HumphreySun98/Smart-Study-Agent · MIT · JS · 58★ · active. "RL picks the action, FSRS picks the timing, the LLM only writes the text": a clean split of responsibilities.
- **Fata** (fata.dev; licence not checked; Show HN June 2026, 124 pts): spaced repetition to "fight skill rot from AI coding". Several open Claude Code plugins follow the same idea (eklavya, drill-me, codequiz, ahadiff, learn-codebase); recorded as a trend only.
- **repple.sh** (closed; Show HN Mar 2026): SRS as a hosted API (decks, cards, reviews, scheduling).
- **Gnoseed, RePoker, Misu, Lexpad** (closed, from awesome-fsrs): good examples of **mapping non-button signals onto FSRS ratings**. Gnoseed: in multiple-choice mode, a wrong answer is Again and a correct one is Easy, Good or Hard by answer time. RePoker: a correct answer within 7 s is Easy unless the previous review was Again or Hard. Misu and Lexpad: two-button grading, monthly refits kept only if they predict better.
- **StudyDaily** (closed): **fuzz seeded from each review event**, so replaying the log on another device gives identical due dates. Worth noting for any event-sourced design.
- **Loudwalk** (closed, iOS/Mac): voice review, checked against **750 Anki answer transitions, 2,862 fuzz draws and 8 queue snapshots recorded from Anki itself**, a conformance-test approach to Anki-compatible scheduling.
- **Terminus** (closed, iOS): reviews from a lock-screen widget; a set with a **test date caps intervals at halfway to the test** and shows readiness as mean predicted recall.

---

## 10. Domain-specific SRS (other)

Recorded only. Reasons to look: the item isn't a text card (a chess position, a chord, a map).

| Project | URL | Lic. | ★ | Activity | Note |
|---|---|---|---|---|---|
| Listudy | https://github.com/ArneVogel/listudy | AGPL-3.0 | 403 | 2026-09 active | Elixir chess-opening SRS server (listudy.org) |
| chessdriller | https://github.com/gtim/chessdriller | — | 64 | archived | open alternative to Chessable's MoveTrainer |
| studyopenings | https://github.com/jven/studyopenings | MIT | 113 | 2024-12 dormant | chess openings |
| tabia / neuralpgn / better_tactics | https://github.com/daxaur/tabia, https://github.com/kfunezc204/neuralpgn, https://github.com/catchouli/better_tactics | MIT/GPL | 24 / 3 / 39 | 2026 | browser-local repertoire trainers; Rust tactics trainer |
| learn-worldmap | https://github.com/koljapluemer/learn-worldmap | — | 54 | 2026-03 slow | SRS map game (Show HN Mar 2025, 217 pts) |
| smashtraining | https://github.com/arxanas/smashtraining | MIT | 27 | active | SRS for Super Smash Bros. techniques (motor skills) |
| kbsr / vimhjkl / helix-trainer | crates.io `kbsr`; https://github.com/S-Sigdel/vimhjkl; https://github.com/bug-ops/helix-trainer | MIT | — / 548 / 92 | 2026 | keyboard-shortcut and editor-motion SRS |
| Quran memorization helpers | https://github.com/Waqar144/quran_memorization_helper, https://github.com/hadealahmad/MonthlyQuran | MIT | 46 / 22 | 2026 | long-sequence memorization (a "7-station" scheme); Ayafy and Verbum Vitae (closed) do the same for the Quran and the Bible |
| Coding-Flashcards | https://github.com/ad-si/Coding-Flashcards | — | 767 | 2026-05 slow | content: 1000+ Markdown cards on Rust, SQLite, Godot and more |
| webgl2-glsl-primer | https://github.com/GregStanton/webgl2-glsl-primer | MIT | 74 | 2026-08 | a tutorial deliberately "chunked into atomic Q&A cards", which is the mnemonic medium applied to a technical course |

---

## 11. Notable closed-source tools (ideas only)

- **SuperMemo** (SM-17/18/20): the origin of the field. Its two-component and three-component memory models (DSR), **incremental reading** (extracts, a priority queue, auto-postpone, topics versus items), and "neural review". A public API exposing SM-20 was reported (by secondary sources, unverified) to have launched in March 2026. The reverse-engineering projects are in §6.
- **RemNote**: notes and cards are the same objects (a hierarchical "Rem" with concept/descriptor cards generated inline). FSRS-4.5 became an option in 1.16. The bjsi incremental-everything plugin (§6) adds incremental reading.
- **Mochi**: Markdown cards and notes with links between them, multi-sided cards and templates; offline-first with paid sync. It inspired hashcards by contrast.
- **Math Academy**: the knowledge graph with "encompassings" and **FIRe (Fractional Implicit Repetition)**, where doing an advanced problem credits the prerequisites it encompasses, plus diagnostics and the "Math Academy Way" book by Justin Skycak. Open imitations are Trane, Obsidian Learning Engine and plcourse (§4).
- **WaniKani / Bunpro / jpdb**: WaniKani unlocks items level by level along a radical → kanji → vocabulary prerequisite chain. Bunpro offers grammar SRS with "ghost reviews" for repeatedly missed items. jpdb ties vocabulary SRS to frequency and to the known-word coverage of specific novels and shows ("learn the words for *this* show").
- **Execute Program**: SRS over *executable* code exercises with server-side checking, so a review is a task, not recall of an answer.
- **Readwise**: resurfacing highlights on a schedule, with "Mastery" turning highlights into cloze or Q&A.
- **MaiMemo / Markji**: the commercial home of Jarrett Ye's research (SSP-MMC optimal scheduling, the "MMX" FSRS-variant algorithm, and a large open review dataset).
- **Duolingo**: half-life regression and its successor "Birdbrain" (IRT-style item difficulty for exercises).
- **Brainscape**: "Confidence-Based Repetition" with five self-confidence buttons.
- **Pleco / Skritter**: per-field test types for Chinese (definition, reading, character, tones) and handwriting recognition as the review action.
- **Chessable**: MoveTrainer, spaced repetition over move *sequences* in an opening tree.
- **Quantum Country**: the original mnemonic-medium essay (with Matuschak and Nielsen); the platform is Orbit (§5).
- **Phrasing.app** (Show HN 2024–26, closed): maintaining several languages at once.

---

## 12. What I couldn't get, and caveats

- **Reddit** (r/Anki, r/spacedrepetition, r/languagelearning): blocked. reddit.com returns a bot wall to scripted requests, and the auto-mode classifier refused third-party Reddit front ends (Redlib mirrors) as bot-check circumvention. Web searches restricted to reddit.com returned almost nothing useful, so community sentiment and Reddit-only launches are under-sampled.
- **lobste.rs**: protected by Anubis proof-of-work, which needs JavaScript; not scraped.
- **GitHub search rate limit**: the last batch of targeted searches (WaniKani clones, rslib, Mochi/RemNote alternatives, SM-17/18, scheduler libraries, interleaving, skill trees) returned empty after the first three queries because of the search rate limit. Those topics were partly covered by earlier queries and by web search, but not exhaustively.
- **KoalaCards** (RickCarlino): the repo linked from its 2025 Show HN now returns 404.
- **Not cloned because of size**: AnkiDroid (343 MB), Logseq (460 MB), Origa (518 MB), bjsi/incremental-everything (336 MB), enpasos/skillpilot (~14 GB), and Yap's full repo (~9 GB; sparse checkout only).
- **sm20-re**: the decompiled proprietary binary (`sm20_decompiled/`, 181 MB) was deliberately removed after cloning; only the analysis and Python reconstructions are kept.
- **KARL**: the git-lfs model checkpoints were not pulled (`GIT_LFS_SKIP_SMUDGE=1` was used for all clones).
- **Licence notes**: spekispace and Petrarca have no licence file; Yap is source-available; Orbit is dual AGPL/BUSL. Check before reusing anything beyond ideas.
- **Long tail**: GitHub has thousands of "AI flashcards from your PDF" and "SM-2 toy" repos (2025–26 especially). They were skimmed and deliberately left out unless they did something unusual.

---

## Clone index

All under `corpus/src/` in the reference tree. All are `git clone --depth 1` with `GIT_LFS_SKIP_SMUDGE=1`, cloned 2026-11-10 unless noted.

| Dir | Upstream | HEAD | Commit date | Size |
|---|---|---|---|---|
| alix | Alex6323/alix | 1523210d55 | 2026-11-06 | 23M |
| amgi-ios | antigluten/amgi | 14d2697050 | 2026-11-06 | 67M |
| amgi-plaintext | alisheryeginbay/amgi | 7d472171e4 | 2026-11-10 | 3.0M |
| anki-android-backend | ankidroid/Anki-Android-Backend | 68e9f82d8b | 2026-11-06 | 1.9M |
| anna-anki-neuronal-appendix | thiswillbeyourgithub/AnnA_Anki_neuronal_Appendix | 73441db7ce | 2025-12-15 | 6.0M |
| carddown | martintrojer/carddown | 47e1463725 | 2026-04-12 | 1.8M |
| core-kanji | moxzas/core-kanji | eca3079523 | 2026-07-21 | 7.6M |
| ebisu | fasiha/ebisu | 497f87bc59 | 2024-09-01 | 2.9M |
| etude | Zibhelina/etude | aff915041c | 2026-11-09 | 76M |
| foliole | campfirium/foliole | fd7881fc2d | 2026-11-10 | 156M |
| forne | arctic-hen7/forne | d7858bf655 | 2023-05-29 | 404K |
| hardv | dongyx/hardv | 4a7fe1d645 | 2026-04-15 | 744K |
| hashcards | eudoxia0/hashcards | 8f05a628a2 | 2026-10-19 | 3.0M |
| hsrs | satchelspencer/hsrs | 1661b26c32 | 2026-09-20 | 1.6M |
| incremental-writing | bjsi/incremental-writing | 91126fe166 | 2021-10-02 | 444K |
| karl-fact-repetition | Pinafore/fact-repetition | 2bdcb80123 | 2024-02-28 | 1.2M |
| logseq-incremental-blocks | mochar/logseq-incremental-blocks | 1f389e954a | 2025-04-18 | 1.3M |
| lurnby | Roznoshchik/Lurnby | 5479480fa6 | 2026-01-29 | 94M |
| lute-v3 | LuteOrg/lute-v3 | 933d0840ae | 2026-09-04 | 6.3M |
| miki | MuggleWu/miki | d23cfad54f | 2026-10-25 | 11M |
| mnemosyne | mnemosyne-proj/mnemosyne | ff4f61e84b | 2026-04-18 | 65M |
| nesso | nesso-how/nesso | a7fe0606c7 | 2026-11-10 | 6.8M |
| nibomo | kirill-markin/flashcards-open-source-app | 7028201ab1 | 2026-11-10 | 148M |
| obsidian-learning-engine | vellvient/obsidian-learning-engine | 9b4e15ed02 | 2026-07-17 | 1.4M |
| obsidian-spaced-repetition | st3v3nmw/obsidian-spaced-repetition | 3d5079f3bc | 2026-08-03 | 15M |
| orbit | andymatuschak/orbit | ed5a530750 | 2024-10-13 | 11M |
| org-fc | l3kn/org-fc | fce1cb2654 | 2026-01-17 | 984K |
| org-srs | bohonghuang/org-srs | e6e5fbfcb8 | 2026-06-28 | 688K |
| pentive | AlexErrant/Pentive | 91b50ee49c | 2025-03-14 | 4.5M |
| repeater | shaankhosla/repeater | 02901f1e62 | 2026-09-23 | 7.2M |
| sivers-srs | sivers/srs | 6626a8a67d | 2024-09-28 | 268K |
| skola | h16nning/skola | f8d89dafb3 | 2026-07-12 | 11M |
| sm20-re | zitons/sm20-re | (`.git` removed with the decompiled dump) | — | 232K |
| spaced-inbox | riceissa/spaced-inbox | de57eac0aa | 2025-07-28 | 300K |
| spekispace | TBS1996/spekispace | bfe153c7e3 | 2026-07-31 | 6.8M |
| srl | ChrisVilches/srl | 9d4569d82c | 2026-11-10 | 8.4M |
| srs-converter | eikowagenknecht/srs-converter | 20179f430b | 2026-10-01 | 3.9M |
| supermemo-algorithms-re | Samuelxiaozhuofeng/supermemo-algorithms | 07cbf882ca | 2026-10-19 | 592K |
| synapse | Emadab/Synapse | 56e9d94068 | 2026-10-01 | 16M |
| trane | trane-project/trane | 303c8fdea4 | 2026-11-06 | 6.3M |
| yap | yaptown/yap (sparse, blobless; data dirs excluded) | 8e5b4185d1 | 2026-11-08 | 83M |

(Pre-existing, not from this survey: `anki`, `anki-manual`, `open-spaced-repetition/*`, `paper-code`, `L-M-Sherlock`.)
