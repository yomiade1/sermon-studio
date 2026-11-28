# Phase 1: Foundation

**Goal:** a repository that builds, tests and ships an empty app; proof that old data opens losslessly; and the decisions the later phases depend on.

**Needs:** read access to `yomiade1/sermon-project` (the legacy app) for golden files and behaviour.

## Work packages

Packages in the same wave have no dependency on each other and may run in parallel.

### Wave A

**P1-01 Workspace and CI**
- Owns: `Cargo.toml`, `crates/*/Cargo.toml` skeletons, `src-tauri/`, `ui/` scaffold, `.github/workflows/`, `rust-toolchain.toml`, `deny.toml`, `.gitignore`.
- Do: create the Cargo workspace and the eight crates as empty libraries; scaffold Tauri 2 with Svelte 5, TypeScript and Vite; set up `tauri-specta`; CI on Windows runs `cargo fmt --check`, `clippy -D warnings`, `cargo nextest`, `cargo deny check`, `pnpm lint`, `pnpm test`, and a debug build.
- Accept: CI is green on an empty app; `pnpm tauri dev` opens a window; one sample command and one sample event round-trip with generated types.

**P1-02 Golden files from the legacy app**
- Owns: `tools/capture-golden/`, `fixtures/golden/`, `fixtures/media/`.
- Do: write a Python script that imports the legacy `sermon_studio.core` and, for each fixture recording, writes: probe result, peaks, service segments, section labels, boundary proposals with reasons, sermon cues, paragraphs, review items, Bible references, and every export (`transcript.txt`, `verbatim.txt`, `recognized.txt`, `transcript_timestamped.txt`, `.srt`, `.vtt`, DOCX text, PDF text, `metadata.json`, `preset.json`, `manifest.json`, `checksums.json`). Make recognition optional: for logic-only goldens, feed stored segments so no model is needed. Create small synthetic recordings under `fixtures/media/` (tone, silence, speech samples that are free to redistribute).
- Accept: `fixtures/golden/README.md` lists every file and how to regenerate it; the script runs from a clean checkout of the legacy repo; no real church recording is committed.
- Note: real services for the engine benchmark stay outside the repository; the owner supplies them.

**P1-03 Design system**
- Owns: `ui/src/lib/tokens/`, `ui/src/lib/components/`, `design/DESIGN.md`.
- Do: lift the tokens from the prototype (light, dark, higher contrast, `forced-colors`); build the component kit: button, icon button, field, select, switch, segmented control, tabs, pill, progress bar, note, card, sheet (dialog), menu, toast with undo, command palette, tooltip, list row. Add a gallery route for visual review. Add a token contrast test.
- Accept: every component is keyboard-operable, has an `axe-core` test, and renders in light, dark and forced colours; the contrast test passes.

### Wave B

**P1-04 Core types and canonical JSON** (after P1-01)
- Owns: `crates/ss-core/`.
- Do: ids, time in integer milliseconds with the legacy rounding rules (`core/timeutil.py`), stage enum with the legacy strings, metadata, error types; canonical JSON and SHA-256 fingerprint identical to `core/checkpoints.py:13-26` (sorted keys, compact separators, non-ASCII kept, integral floats as integers, NaN rejected); safe file names (`core/fileutil.py:34-57`); atomic write with retry and back-off.
- Accept: fingerprints match the legacy output on every golden manifest; property tests for time formatting and parsing; Windows reserved names and long paths covered.

**P1-05 Store and legacy import** (after P1-04)
- Owns: `crates/ss-store/`, `fixtures/legacy/`.
- Do: schema version 3 as in the plan; migrations; the single writer thread with batched transactions; the change log; hash cache. Legacy import: read `library.sqlite3` version 2 (`core/repository.py:86-123`), each `snapshot_json`, `job_manifest.json` mirrors, recovery drafts, stage receipts, chunk records, hidden-library entries, the import catalogue, settings and vocabulary lists. Back up before importing. Never write to the legacy files.
- Accept: importing each fixture library and exporting it back to the legacy manifest shape gives an equal canonical fingerprint; damaged and mid-save fixtures import with a clear report and no loss; a save of one cue is under 5 ms; a newer schema is refused.

**P1-06 Speech engine benchmark and decision** (after P1-01)
- Owns: `tools/bench/speech/`, `crates/ss-speech/` (trait only), `docs/reference/ENGINE_DECISION.md`.
- Do: define the `Recognizer` trait (load, transcribe a range with word times and probabilities, cancel, report device). Benchmark candidates on the owner's real services: `whisper.cpp` through `whisper-rs`, and CTranslate2 (the legacy engine) through a Rust binding or a helper process. Measure word error rate against the legacy output and against hand-corrected transcripts where available, speed on CPU and on a graphics card, memory, and binary size. Check current library documentation; do not rely on remembered APIs.
- Accept: a written decision with the numbers; the chosen engine passes a smoke test in CI on a short clip.

**P1-07 Editor spike** (after P1-03)
- Owns: `ui/src/routes/spike-editor/` (removed at the end of the phase), `docs/reference/EDITOR_DECISION.md`.
- Do: load a 1,500-cue transcript into CodeMirror 6 with a time gutter, word decorations and soft wrap; measure keystroke latency; test with Narrator and NVDA, an input method editor, and Windows contrast themes.
- Accept: a written decision: CodeMirror 6, or the fallback of a virtualised list of per-cue editors.

### Wave C

**P1-08 App shell** (after P1-03 and P1-05)
- Owns: `src-tauri/src/`, `ui/src/routes/` (shell, library list read-only, settings appearance).
- Do: the window, top bar, sidebar, command palette, appearance settings (theme, text size, higher contrast, reduced motion), F6 region cycling, single-instance lock tied to the library file, logging to a rotating file, a panic hook that shows a recovery screen, strict CSP and capability file. The library lists imported legacy projects read-only from a paged query.
- Accept: window visible in under 1 second with a 1,000-project library; no interface stall over 50 ms while scrolling; `axe-core` clean; Playwright smoke test in CI.

## Gate

1. A 1.1.1 library and its project folders import with nothing lost (P1-05 tests).
2. Canonical fingerprints match the legacy app on all golden manifests (P1-04 tests).
3. The window opens in under 1 second and lists 1,000 projects (P1-08 tests).
4. The engine and editor decisions are written and accepted by the owner.
5. CI is green and required on `main`.
