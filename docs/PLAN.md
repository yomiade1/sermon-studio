# Sermon Studio rebuild: master plan

This is the plan for rebuilding Sermon Studio as a Rust application with a web-technology interface. It is the single source of truth for scope, architecture and order of work. Each phase has its own file in [phases/](phases/), and progress is tracked in [STATUS.md](STATUS.md).

- **Legacy app:** Sermon Studio 1.1.1, Python 3.11 and PySide6, in `yomiade1/sermon-project`.
- **Review that led here:** [reference/REVIEW.md](reference/REVIEW.md).
- **Design direction:** [../design/DESIGN.md](../design/DESIGN.md) and the clickable prototype in [../design/sermon-studio-prototype.html](../design/sermon-studio-prototype.html).

## 1. Goals

1. **Responsive.** The interface never stalls for more than 50 ms. The budgets in section 8 are automated tests.
2. **No regression.** Every feature of 1.1.1 is kept, changed on purpose, or dropped with a written reason ([reference/PARITY_CHECKLIST.md](reference/PARITY_CHECKLIST.md)). Existing libraries, project folders and packages keep working ([reference/COMPATIBILITY.md](reference/COMPATIBILITY.md)).
3. **Reliable.** No path loses a volunteer's work. Every destructive action can be undone. A crash recovers to the last keystroke.
4. **Accessible.** WCAG 2.2 AA, verified with Narrator and NVDA, Windows contrast themes and 200% text.
5. **Trustworthy.** Signed binaries, signed updates, trust anchors compiled in, helpers verified before each run.
6. **Offline and private.** Unchanged from 1.1.1: nothing leaves the computer unless the person asks.

## 2. Non-goals

- macOS and Linux builds. The code should not prevent them, but only Windows 10 and 11 x64 are tested and shipped.
- Cloud sync, accounts or telemetry.
- Rewriting FFmpeg functionality in Rust. The vetted LGPL FFmpeg build stays as a helper process.
- Changing what the published files contain. New files (MP3, chapters) are additions.

## 3. Architecture

The interface only draws. The Rust core owns all state and all work. The interface has no access to files, the database, the network or helper processes; it sends commands and receives small state changes.

```
┌──────────────────────────────────────────────────────────────┐
│ ui/  Svelte 5 + TypeScript in WebView2 (no network, strict   │
│      CSP, no remote content)                                 │
│   Library · Sermon workspace · Player and waveform           │
└───────────────▲──────────────────────────────┬───────────────┘
        events  │ (typed, small)      commands │ (typed)
┌───────────────┴──────────────────────────────▼───────────────┐
│ src-tauri/  ss-app: command handlers, event bus, windowing,  │
│             Windows integration                              │
├──────────────────────────────────────────────────────────────┤
│ ss-store     ss-pipeline    ss-transcript   ss-publish       │
│ ss-media     ss-speech      ss-trust        ss-core          │
└───────────────┬──────────────────────────────┬───────────────┘
                ▼                              ▼
        FFmpeg (restricted child,       Speech model files
        hash-checked, job object)       (hash-pinned)
```

### 3.1 Technology choices

| Part | Choice | Reason |
| --- | --- | --- |
| Shell | Tauri 2, WebView2 | Small signed binary; mature UI Automation, text input and contrast-theme support |
| Interface | Svelte 5, TypeScript, Vite | Small runtime, fine-grained updates, no virtual DOM cost on large lists |
| Transcript editor | CodeMirror 6 | Viewport virtualisation, precise change sets, decorations for the spoken word and unsure words, a gutter for times, proven input-method and screen-reader behaviour |
| Typed bridge | `tauri-specta` | Commands and events are generated as TypeScript types from Rust; no hand-written bridge |
| Async runtime | `tokio` | Job queue, child processes, timers |
| Storage | SQLite via `rusqlite` (bundled, WAL) | Same engine as 1.1.1; row-level writes |
| Speech | `Recognizer` trait; `whisper.cpp` via `whisper-rs` as first candidate | Kept loaded; graphics-card use when present. **Decided by the Phase 1 benchmark, not by this document** |
| Audio and video decode, encode | Bundled FFmpeg as a child process | Licence review already done; isolates untrusted media |
| Playback | Web Audio in the web view, fed by the core through a custom protocol with range requests | No extra native audio stack; sample-accurate seeking |
| Word and PDF | `docx-rs`; PDF by a Rust library chosen in Phase 4 | No Qt dependency |
| Secrets | Windows Credential Manager via `keyring` | Replaces a readable file |
| Signatures | `ed25519-dalek` (or `minisign-verify`) and `WinVerifyTrust` via `windows` | In-process verification |
| Logging | `tracing` to a rotating local log | Replaces the discarded error stream |
| Tests | `cargo nextest`, `insta`, `proptest`, Vitest, Playwright, `axe-core` | Unit, snapshot, property, interface and accessibility |

Versions are pinned in `Cargo.lock` and `pnpm-lock.yaml`. Verify each library's current API against its documentation before use; the choices above were made from knowledge that may be out of date, especially for speech and graphics-card libraries.

### 3.2 Repository layout

```
Cargo.toml                 workspace
crates/
  ss-core/                 domain types, ids, time, canonical JSON, fingerprints, errors
  ss-store/                SQLite schema v3, migrations, row-level saves, change log, legacy import
  ss-media/                FFmpeg child (probe, decode, cut, master, encode), peaks, hash cache
  ss-speech/               Recognizer trait, engines, model verification
  ss-pipeline/             stages, checkpoints, job queue, chunking, structure, detector, Bible references
  ss-transcript/           editing model, cue alignment, review queue, vocabulary, speakers, versions
  ss-publish/              text, SRT, VTT, DOCX, PDF, packages, presets, WordPress
  ss-trust/                signatures, updates, credentials, diagnostics
src-tauri/                 ss-app: commands, events, protocol handlers, Windows integration
ui/                        Svelte interface
  src/lib/tokens/          design tokens (from the prototype)
  src/lib/components/      component kit
  src/routes/              library, workspace (boundaries, transcript, publish), settings, help
fixtures/
  golden/                  outputs captured from 1.1.1 (see section 7)
  media/                   small synthetic recordings for tests
tools/
  capture-golden/          Python script run against the legacy repo
  bench/                   speech and interface benchmarks
installer/                 installer recipe, signing scripts
docs/                      this plan, phases, reference
design/                    prototype and design notes
```

Dependency rule: `ss-core` depends on nothing internal. `ss-store`, `ss-media`, `ss-speech` and `ss-trust` depend only on `ss-core`. `ss-pipeline`, `ss-transcript` and `ss-publish` may depend on those. Only `src-tauri` depends on Tauri. Every crate except `src-tauri` builds and tests without a display.

### 3.3 Threading model

- **Interface thread:** draws and handles input. Never touches the disk.
- **Command handlers:** async; return quickly or return a job id.
- **Writer thread:** the only thread that writes to SQLite. Receives changes through a channel, batches them into transactions, and acknowledges.
- **Job runner:** one recognition job at a time by default (configurable), other jobs (hashing, peaks, export) on a bounded pool. Recognition uses at most `cores − 1` threads at below-normal priority.
- **Child processes:** every child is placed in a Windows job object with kill-on-close, has a watchdog timeout, and reads stdout and stderr without blocking.

### 3.4 Data model (schema version 3)

One row per thing that changes on its own. A keystroke writes one `cues` row and one `changes` row.

| Table | Holds |
| --- | --- |
| `projects` | id, source path, source identity (size, mtime, SHA-256), stage, metadata fields, folder, timestamps |
| `cuts` | id, project, name, start and end in milliseconds, approved, audio bounds, flags |
| `cues` | id, cut, order key, start, end, corrected text, heard text, flags (human-edited, checked) |
| `words` | cue, index, start, end, text, probability |
| `service_segments` | project, start, end, text, section label |
| `review_items` | id, cut, cue, kind, key, suggestion, state |
| `speakers`, `speaker_turns` | names and timed turns |
| `vocabulary`, `corrections` | word lists and approved replacements |
| `versions` | named transcript versions, stored as change-log positions |
| `changes` | append-only change log per project: sequence, time, kind, before, after. Drives undo, crash recovery and versions. Compacted beyond a cap |
| `receipts` | stage receipts: inputs, fingerprints, artifacts |
| `packages` | publication packages: folder, reference, preset, checksums |
| `hash_cache` | path, size, mtime, SHA-256 |
| `import_catalogue`, `watched_folders` | folder import state |
| `settings` | key and value |
| `fts_*` | full-text index over titles, details and cue text |

Rules: WAL mode; `synchronous = NORMAL` for edits with a full sync at stage boundaries and on close; `user_version = 3`; refuse to open a newer version; back up before any migration.

The legacy JSON mirror `job_manifest.json` is still written at stage boundaries, off the writer thread, so a project folder stays portable and 1.1.1 can read it.

### 3.5 Bridge contract

Commands are requests from the interface; events are pushed by the core. All are typed with `tauri-specta`. Events carry the smallest useful payload and a monotonically increasing sequence so the interface can detect a gap and re-query.

| Group | Commands (examples) | Events |
| --- | --- | --- |
| Library | `library_list(filter, query, page)`, `project_open(id)`, `project_remove(ids)`, `project_restore(ids)` | `library_changed`, `project_changed` |
| Import | `import_probe(paths)`, `import_start(items)` | `import_progress` |
| Jobs | `job_start(ids)`, `job_pause(id)`, `job_resume(id)`, `job_cancel(id)` | `job_progress {stage, fraction, eta_seconds}`, `job_finished`, `job_failed` |
| Boundaries | `cut_set_bounds(cut, start, end)`, `cut_approve(cut)`, `peaks_get(project, level, range)` | `cut_changed` |
| Transcript | `cues_page(cut, from, count)`, `cue_edit(change_set)`, `undo()`, `redo()`, `review_resolve(item, action)` | `cues_changed`, `save_state` |
| Publish | `package_preview(options)`, `package_create(options)` | `package_progress`, `package_finished` |
| System | `settings_get/set`, `update_check`, `diagnostics_save` | `notice` |

Audio is served by a custom `ss-media://` protocol with HTTP range support, not through commands.

## 4. Quality bars

- **Rust:** `#![forbid(unsafe_code)]` except in a reviewed Windows-interop module; `clippy -D warnings`; no `unwrap` or `expect` outside tests; errors use `thiserror` with messages a volunteer can read.
- **Interface:** TypeScript strict; no `any`; components keyboard-operable with visible focus; all colours from tokens.
- **Copy:** plain words, sentence case, Grade 6 reading level, the same terms as the 1.1.1 help centre.
- **Commits:** small, with a message that says what changed and why. One work package per pull request.

## 5. Security requirements

Each item closes a finding in [reference/REVIEW.md](reference/REVIEW.md).

1. Authenticode-sign the app and installer. Verify signatures in-process.
2. Trust anchors (update keys, publisher key, model hashes, FFmpeg hash) are compiled into the binary.
3. FFmpeg is the bundled copy only, verified by hash before each run; fail closed with a clear message. No PATH, current-folder or WinGet lookup. No Install FFmpeg button.
4. FFmpeg runs with `-protocol_whitelist file,pipe`, restricted formats, a job object and a watchdog.
5. Updates: Ed25519-signed manifests, compiled-in minimum version, capped lifetime, file held locked from verify to launch.
6. WordPress password in Windows Credential Manager, saved only when asked.
7. Web view: strict Content Security Policy, no remote content, no `eval`, navigation locked to the app, capabilities limited to the declared commands.
8. Supply chain: `Cargo.lock`, `cargo-deny`, `cargo-audit`, `pnpm` lockfile with integrity, SBOM generated at release.
9. Diagnostics stay allow-listed and opt-in for anything personal.
10. Test switches are compiled out of release builds.

## 6. Accessibility requirements

- Every control has a name, role and state; custom widgets follow the ARIA Authoring Practices patterns.
- Full keyboard operation; focus order follows reading order; F6 cycles regions; no focus traps.
- Text contrast at least 4.5:1, control borders and focus rings at least 3:1, checked by a token test.
- Follows Windows text scaling, contrast themes (`forced-colors`) and reduced motion, with in-app overrides.
- Targets at least 32 px, main actions at least 38 px.
- Progress, completion and failure are announced through live regions and Windows notifications.
- The waveform has slider handles with spoken times and a table of the service parts as an equivalent.
- Scripted Narrator and NVDA passes are a release gate.

## 7. No-regression method

1. **Golden files.** `tools/capture-golden` runs the legacy Python core on a fixed set of recordings and stores the outputs under `fixtures/golden/`: probe results, peaks, service segments, section labels, boundary proposals, sermon cues, review items, and every export format. Rust tests compare against them. A deliberate difference is recorded in `fixtures/golden/DIFFERENCES.md` with the reason.
2. **Legacy import.** A set of 1.1.1 libraries and project folders, including damaged and mid-save ones, is kept under `fixtures/legacy/`. Import must be lossless and repeatable.
3. **Parity checklist.** Every line in [reference/PARITY_CHECKLIST.md](reference/PARITY_CHECKLIST.md) is marked kept, changed on purpose or dropped with a reason before release.
4. **Ported tests.** The legacy test suite is read as a specification; each behavioural test gets a Rust or interface equivalent.
5. **Side-by-side.** The rebuild installs beside 1.1.1 with its own data folder and imports a copy of the library.

## 8. Speed budgets

Measured on a mid-range laptop (4 cores, 8 GB, SSD) with a 90-minute service and a library of 1,000 recordings. Each is an automated test.

| Action | Budget |
| --- | --- |
| Window visible after launch | under 1 second |
| Library interactive after launch | under 1.5 seconds |
| Keystroke to screen in the transcript | under 16 ms |
| Save after an edit | under 5 ms, never on the interface thread |
| Dragging a boundary handle | 60 frames a second |
| Opening a sermon | under 200 ms |
| Library search per keystroke | under 30 ms |
| Any interface stall | never over 50 ms |
| Memory with one sermon open | under 400 MB excluding the speech model |
| Recognition | one pass over the service; no second pass for the sermon |

## 9. Phases

| Phase | Name | Delivers | Gate |
| --- | --- | --- | --- |
| 1 | [Foundation](phases/phase-1-foundation.md) | Workspace, CI, golden files, engine decision, core types, store with legacy import, design system, app shell | A 1.1.1 library imports with nothing lost; the window opens in under 1 second; engine chosen |
| 2 | [Engine and library](phases/phase-2-engine-and-library.md) | Media, speech, pipeline, job queue, library, import, activity, settings, search | Import a recording and get boundaries proposed while editing another sermon; proposals match the golden files |
| 3 | [Review](phases/phase-3-review.md) | Boundaries, player, transcript editor, passages and every review tool | Speed budgets met on a 90-minute service; review sections of the checklist complete |
| 4 | [Publish and trust](phases/phase-4-publish-and-trust.md) | Exporters, packages, sound, MP3 and chapters, WordPress, archive, folders, backup, updates, signing, installer | Exports match the golden files; every security requirement met |
| 5 | [Hardening and release](phases/phase-5-hardening-and-release.md) | Accessibility passes, crash recovery, onboarding, help centre, performance at scale, side-by-side trial | Checklist at 100%; no open critical or high defect; signed release |

A separate, small track fixes three work-losing defects in the legacy app now. It is described in [HANDOFF.md](HANDOFF.md) and does not block this plan.

## 10. How the work is run

See [../CLAUDE.md](../CLAUDE.md) for the orchestrator's rules. In short:

1. One phase at a time. A phase starts only when the previous gate has passed and the owner has said so.
2. Each phase file lists work packages. A work package has an id, the files it owns, its inputs, its acceptance tests and what it depends on.
3. Packages with no dependency between them may run in parallel, each on its own branch, each ending in a pull request.
4. A package is done when its acceptance tests pass in CI, the checklist lines it covers are marked, and [STATUS.md](STATUS.md) is updated.
5. A gate is checked by running the gate's tests, not by reading the code.

## 11. Risks

| Risk | Response |
| --- | --- |
| A different speech engine changes the words recognised | Phase 1 benchmark on real services; keep CTranslate2 behind the `Recognizer` trait if it wins |
| CodeMirror does not meet the screen-reader bar for long documents | Phase 1 spike with Narrator and NVDA before the editor is built; fallback is a virtualised list of per-cue editors |
| Byte-for-byte canonical JSON parity is harder than expected | It is the first thing built and tested in Phase 1 |
| WebView2 is missing on an old Windows 10 computer | The installer carries the fixed-version runtime |
| Hidden behaviour in the Python code is missed | Golden files, the checklist, and ported tests |
| Code signing needs a certificate | The owner starts the purchase during Phase 1; it gates Phase 4 |
| Scope growth | New features outside this plan go to a list for after release |
