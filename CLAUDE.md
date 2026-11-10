# Ezber

Ezber is a spaced-repetition system for mass memorization — the goal is "a better Anki". It is one fragment of a larger self-directed-learning megaproject (combining ideas from Anki, Khan Academy, Beast Academy, and Duolingo); for now the megaproject is mostly out of scope, but decisions that would needlessly foreclose it are worth flagging.

## Standards

The following files are part of these instructions; read and follow them:

- `CLAUDE-general.md` — language-agnostic standards (interaction, commits, workflow, coding, testing).
- `CLAUDE-rust.md` — the expected language for the spaced-repetition core.
- `CLAUDE-typescript.md` — the expected language for web/desktop UI.
- `CLAUDE-python.md` — research tooling, data analysis, and algorithm experiments (the FSRS research ecosystem is largely Python).

## Target shape (tentative)

- Combined desktop + web app, highly cross-platform, in the spirit of Anki.
- The scheduling / memory-model core is likely to be a library linkable from multiple languages (desktop shell, web via WASM, possibly mobile). Rust is the leading candidate; this is not yet decided.
- Persisted user data (collections, review history) falls under the "Persisted formats" rule in `CLAUDE-general.md`: old data must always load. Review logs in particular are irreplaceable research data — never discard or lossily transform them.

## Layout

- `DESIGN.md` — what the ideal program would do and why, with evidence labels and open decisions.
- `inbox/` — drop directory for files to be filed into the reference tree. Ignored by git.

Reference material is kept outside this repository, in the sibling directory `../ezber-reference/`. It is not checked in anywhere: it is large, third-party, or private. A checkout on another machine will not have it. Paths in this repository that begin `corpus/` or `personal/` are relative to that directory.

- `../ezber-reference/corpus/` — reference material gathered for design research. Third-party content; not our code. See its `README.md`.
  - `corpus/src/` — cloned source of Anki and other SRS projects. Read-only reference: don't build or execute code from here without a specific reason.
  - `corpus/papers/` — research papers, organized by topic subdirectory, each with a `README.md` index.
  - `corpus/data/` — datasets (or, for large ones, a record of where to get them).
  - `corpus/projects.md` — survey of open-source Anki alternatives and related projects, with status.
- `../ezber-reference/personal/` — the owner's own Anki collection snapshot and browser visit timestamps. Private. See its `README.md`.
- `../ezber-reference/.venv-hf/` and `.hf-home/` — the Hugging Face CLI used to fetch gated datasets, and its auth token. Never copy the token into this repository.
