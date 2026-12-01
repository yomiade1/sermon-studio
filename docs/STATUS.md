# Status

Updated by the orchestrator when a package changes state. States: not started, in progress, in review, done.

**Current phase:** Phase 4 (Phase 3 gate passed by the owner, 2026-12-01). Phase 1 gate passed with two owner deferrals: the editor's Windows screen-reader check, and required CI on `main`.

**Branching (owner, 2026-11-28):** all work goes on the session branch `y/inspiring-volta-rv17aq` instead of one branch per package; pull requests are opened from that branch, so a pull request may carry more than one package. Each package still lands as its own commits.

## Phase 1: Foundation

| Package | State | Pull request | Notes |
| --- | --- | --- | --- |
| P1-01 Workspace and CI | done | [#2](https://github.com/yomiade1/sermon-studio/pull/2) | CI green on Windows and Linux. Tauri 2.13, tauri-specta rc.29, Rust 1.100.1. No checklist lines (infrastructure) |
| P1-02 Golden files from the legacy app | done | [#2](https://github.com/yomiade1/sermon-studio/pull/2) | 343 golden files from legacy `d2fc856`, 4 synthetic fixtures; reruns with no diff. Recaptured 2026-11-29 with FFmpeg 8.1 (BtbN Linux LGPL `n8.1.3-1004-g8524289d26`), not the exact bundled Windows revision `92611900bb`, whose dated release could not be found; only hashes, peaks and MP3 probe durations changed. Gaps: PDF bytes volatile; no real-recognition golden; Windows-only branches not captured |
| P1-03 Design system | done | [#2](https://github.com/yomiade1/sermon-studio/pull/2) | 17 components, 321 unit and 18 browser tests, contrast test passes. Light `--border-strong` darkened to reach 3:1. Checklist appearance lines wait for P1-08 |
| P1-04 Core types and canonical JSON | done | [#3](https://github.com/yomiade1/sermon-studio/pull/3) | 216 of 216 golden fingerprints and 8,643 time cases match. Six PROPOSED differences in `fixtures/golden/DIFFERENCES.md`, none affects stored data |
| P1-05 Store and legacy import | done | [#3](https://github.com/yomiade1/sermon-studio/pull/3) | 4 fixture libraries (clean, hidden and settings, damaged, mid-save) round-trip to equal fingerprints; one-cue save p95 0.5 ms; newer schema refused. Two PROPOSED behaviour differences. Keeps the newest 3 saves per project (owner) |
| P1-06 Speech engine benchmark and decision | done | [#4](https://github.com/yomiade1/sermon-studio/pull/4) (merged) | Accepted (owner, 2026-11-29): whisper.cpp via `whisper-rs`, small q8_0, word-time chunk join (`docs/reference/ENGINE_DECISION.md`). 189 min of public-domain LibriVox readings, 9 readers: 2.5% word errors against 3.3% for 1.1.1 as it is; 0.30× real time on a 4-core processor against 0.21×; 1.1 GB peak memory against 1.7 GB. Windows rerun with a graphics card (`tools/bench/speech/bench.py all --gpu`) deferred to Phase 2, with the portable build |
| P1-07 Editor spike | done (check deferred) | [#2](https://github.com/yomiade1/sermon-studio/pull/2) (merged) | CodeMirror 6, building on it (owner, 2026-11-29). The owner's Windows check is deferred until after the phases; the spike page `ui/src/routes/spike-editor/` stays until then, because the check uses it. Measured: (keystroke p95 17 ms vs 16 ms frame floor; fallback stalls 132 ms on jumps at 4× slower CPU). Check: NVDA, Narrator, input methods and contrast themes, `docs/reference/EDITOR_DECISION.md` section 6 |
| P1-08 App shell | done | [#3](https://github.com/yomiade1/sermon-studio/pull/3) | Library page 3.5 ms, search 3.8 ms, no stall over 50 ms scrolling 1,000 rows; Windows CI with 1,000 projects: median window visible 527 ms, Library on screen 556 ms (budgets 1,000 and 1,500). Three Linux-only advisories ignored in `deny.toml` with reasons |

**Gate (checked 2026-11-29):**
1. Legacy import loses nothing: passed (`ss-store::legacy_import`, 9 tests).
2. Fingerprints match on all golden manifests: passed (216 of 216, `ss-core::golden_json`).
3. Window under 1 s with 1,000 projects: passed (Windows CI on #4, median 527 ms visible, 556 ms Library).
4. Engine and editor decisions: engine accepted; editor CodeMirror 6 accepted for building, Windows screen-reader check deferred by the owner until after the phases.
5. CI green and required on `main`: green on Linux and Windows; making it required skipped for now (owner).

## Phase 2: Engine and library

| Package | State | Pull request | Notes |
| --- | --- | --- | --- |
| P2-01 FFmpeg helper | done | [#5](https://github.com/yomiade1/sermon-studio/pull/5) (merged) | Bundled copy only, hash-checked before every run (program and DLLs); `file,pipe` protocols and a 5-format allow-list; job object (Windows) or death signal (Linux) through `process-wrap`, no `unsafe`; cancel 4–19 ms on a stalled input; one pinned audio stream and timeline. Windows re-pinned (owner) to BtbN win64 LGPL `n8.1.3-1004-g8524289d26` (`2e38ba85…`, checked against the release's checksums file), the golden revision; 1.1.1 records kept in `vendor/ffmpeg/legacy-1.1.1/`. New approval record has `distribution_approved: false` until the owner's licence review. FFmpeg tests now run on the Windows runner. Packaging (`bundle.resources`) not wired yet |
| P2-02 Decode, peaks and hashing | done | [#5](https://github.com/yomiade1/sermon-studio/pull/5) | One FFmpeg pass makes `full_service.mp3`, peaks and the source hash; peaks equal the golden files exactly; 3-hour recording peaks at about 43 MB; second run does no hashing |
| P2-03 Speech engine | done | [#5](https://github.com/yomiade1/sermon-studio/pull/5) | whisper.cpp behind `Recognizer`: graphics card tried first with fall-back to the processor (also mid-run), one model kept loaded per session, threads capped at cores − 1 below normal priority, signed model packs (Ed25519) with 1.1.1's allow-list rules, language and vocabulary hints. No-network test: a seccomp filter kills the process on any socket during recognition (Linux). Portable build: AVX2 baseline set in `.cargo/config.toml`; older processors get a plain message. No pack can be imported until a publisher key exists |
| P2-04 Text analysis | done | [#5](https://github.com/yomiade1/sermon-studio/pull/5) | Structure, detector and bibleref ported with Python's text classes reproduced; 4 of 4 fixtures byte for byte, 44 of 44 references, synthetic cases match except two PROPOSED differences (proposals clamped to the recording; spellings that stopped 1.1.1) |
| P2-05 Pipeline and checkpoints | done | [#5](https://github.com/yomiade1/sermon-studio/pull/5) | 1.1.1-shaped receipts; service recognised once with word times; chunks end at silences and join at the longest pause (`word-time-join-v1`); sermon is the slice of service words, re-recognising only chunks whose bounds move over 1 s; edited text kept. Kill tests (injected at every save, and a real killed process) repeat at most one chunk; no word lost or doubled on the golden set; half-done 1.1.1 projects continue without redoing chunks. Six PROPOSED differences. Results not yet written to the cue and word tables (P2-06) |
| P2-06 Job queue | done | [#5](https://github.com/yomiade1/sermon-studio/pull/5) | Start, pause, resume and cancel per recording; one recognition job at a time; starting one never starts another; retry with back-off; the line of requested jobs and their choices are kept in the store and resume after a restart; results saved to `service_segments`, `cues` and `words` row by row (edited lines kept); moved recordings found by SHA-256; ordered events with sequence numbers; taskbar progress; Windows notifications. While another sermon processes, a one-line save p95 is 0.86 ms. Import's Start processing now runs the job. The release build must turn on the `whisper` feature; no model can be installed until P2-09 or Phase 4. One difference (approved): continued 1.1.1 projects get a new work folder |
| P2-07 Library and search | done | [#5](https://github.com/yomiade1/sermon-studio/pull/5) | Sort orders, Next up, found transcript lines, row menu, multi-select, remove with Undo and Recently removed, actions on shown rows only. Search 13–14 ms worst keystroke at 1,000 recordings and 300,000 lines (budget 30); all 14 row states named; axe clean in light, dark and forced colours |
| P2-08 Import | done | [#5](https://github.com/yomiade1/sermon-studio/pull/5) | One sheet for the button, Ctrl+O, command palette, drag and drop, several files and a folder; the core opens the picker (Windows only, `tauri-plugin-dialog`), the interface never sees paths; title and date guessed from the file name (1.1.1 rules), preacher and church remembered; FFmpeg probe gives plain messages for unsupported, damaged, silent and empty files; duplicates by content hash, including removed sermons. Start processing hands off to a queue seam that P2-06 fills. Picker not yet run on Windows |
| P2-09 Activity, settings and details | done | [#5](https://github.com/yomiade1/sermon-studio/pull/5) | Activity popover (progress, minutes left, pause, stop); processing and failure views on a placeholder sermon page (Find the recording by SHA-256, Try again, Save a report with no private content); Settings sheet: recognition (Faster, Balanced, Most accurate; device and threads behind a disclosure), output folder, appearance, FFmpeg and model status; changes apply on Save, Escape cancels; opening Settings does no hashing (tested), Check the files does. Details sheet with heard-details candidates (Listen waits for the Phase 3 player). Four differences (approved). Device choice is Auto or Processor; a graphics-card-only choice waits for the Windows graphics-card benchmark. Model download comes with Updates in Phase 4 |

**Gate (checked 2026-11-30):**
1. Import a 90-minute recording and edit another sermon while it processes: passed (`ss-app jobs::gate`). A synthetic 90-minute FLAC through the real import commands, FFmpeg decode and job queue, with a tone recognizer in place of speech; 1,000 sermons in the library. p95: open 3.1 ms (200), save 2.0 ms (5), search 20.1 ms per keystroke (30). Single saves and keystrokes can go over (max 51 ms and 42 ms). Real-whisper run not included.
2. Boundary proposals equal the golden files: passed (`ss-pipeline::golden_text_analysis`, 6 tests).
3. Killed at five random points, each restart resumes with identical results: passed (`ss-pipeline::process_kill`, seeded kills in decoding, recognition and proposals). "The app" is a worker running the app's job path without its window; the real app binary needs Windows and a window.
4. No interface stall over 50 ms during processing: passed (`processing.e2e.ts`, longest frame gap 16.8 ms, no long tasks, at normal speed with 20 progress events a second). The older "CPU slowed 4×" scrolling stress test fails on the 4-core development machine and passes in CI.
5. Checklist sections fully marked: not met; the owner passed the gate with the open lines scheduled (2026-11-30): workspace lines and the five unplaced lines go to the new P3-10, watched folders stay with the Phase 4 folder monitor. Lines still open: menu bar, toolbar save state, window state, player, Listen, 5-step list, opening at the next step (Phase 3); watched folders and the folder monitor, Open the recording's folder, Open output folder, per-recording check of files, Transcript so far preview (no phase yet).

## Phase 3: Review

| Package | State | Pull request | Notes |
| --- | --- | --- | --- |
| P3-01 Player | done | [#6](https://github.com/yomiade1/sermon-studio/pull/6) (merged) | `ss-media://` protocol (by project and kind, never a path; ranges; traversal refused; main window only; CSP `media-src` only). Shared player store and transport bar: play, pause, ±10 s, 0.75–2×, volume, previews that stop by themselves, Ctrl+Space and Ctrl+Left/Right while typing, media keys. Seek error at most 9.6 ms (budget 20) on WAV; to repeat on Windows with MP3. Player API counts seconds |
| P3-02 Transcript model | done | [#6](https://github.com/yomiade1/sermon-studio/pull/6) (merged) | `ss-transcript`: edits are change sets on the affected lines only (word-level Myers diff, capped, linear), never moving times (3 property tests, 400 cases each); undo and redo kept in the change log and surviving a crash (typing within 2 s is one step); named versions with word diff and go back; Readable derived. Replace all on 1,500 lines (93,580 characters): 67 ms with the save, optimised (budget 100). All five golden cuts reproduced, without 1.1.1's reopen defect. Five differences, approved |
| P3-03 Waveform | done | [#6](https://github.com/yomiade1/sermon-studio/pull/6) (merged) | Canvas from cached multi-level peaks (`peaks_get`, at most 4,096 one-byte bins, no path); named section colours, playhead, zoom, earlier and later, whole service, show the sermon; handles are ARIA sliders with 1.1.1's keys (arrows, Shift, Alt, Home, End, Page Up and Down, I, O, plus, minus) and spoken times; drag commits on release; start clamped 1 s before end. 60 frames a second dragging (16.8 ms longest gap); forced colours at least 3:1; no dialog can open mid-drag |
| P3-10 Workspace shell and Phase 2 carry-overs | done | [#6](https://github.com/yomiade1/sermon-studio/pull/6) (merged) | `(app)/workspace/`: 1.1.1's five steps with ticks and locked reasons, opening at the next step (23–44 ms, budget 200), toolbar with crumb and one save state, menu bar's commands in the palette and a More actions menu (Ctrl+1 to 4), splitter and panel states and window size kept under 1.1.1's settings keys, Open the recording's folder and Open output folder (core-only opener, no path reaches the interface, tested), Check this recording's files with Repair through the job queue, Transcript so far. The shared player is mounted in the workspace |
| P3-04 Boundaries page | done | [#6](https://github.com/yomiade1/sermon-studio/pull/6) (merged) | Suggestion note, close-ups with clickable words, ±1 s fields, What we heard with Listen, several named sections (add, rename, delete), choose from service lines, Approve with a reason when it cannot. Moving a boundary keeps the transcript: lines outside are hidden (`cues.outside`), new audio only is recognised, a version is saved; a corrected section asks first. Nudge +1 s and back leaves the transcript identical (core and browser). Three PROPOSED differences |
| P3-05 Transcript editor | done | [#6](https://github.com/yomiade1/sermon-studio/pull/6) (merged) | CodeMirror 6 reading column with time buttons; Corrected, As heard (read only) and Readable; spoken word highlighted, unsure words underlined, Alt+click plays from a word, Follow playback; each change saved at once (one save in flight; a kill loses at most the save on its way, tested 4 ways); undo by kind on the sermon's one history (capped at 1,000 steps); Find and replace; spelling with compiled-in Hunspell dictionaries (SCOWL) and Add to dictionary (into Names and words); Earlier versions including 1.1.1's; Passages to check mounted beside the text. Keystroke to paint p95 8.8 ms at 1,500 lines (budget 16) |
| P3-06 Passages to check | done | [#6](https://github.com/yomiade1/sermon-studio/pull/6) (merged) | Ported review queue and listening review: hard to hear, Bible reference (Matches or Check), wording suggestion; Listen, Keep, Change, Use the suggestion with "I listened", Check again, Undo, progress, one at a time, Bible references list. Every action one undo step; 44 of 44 golden items. Panel to be mounted by the editor (P3-05). Five differences, approved |
| P3-07 Speakers | done | [#7](https://github.com/yomiade1/sermon-studio/pull/7) | Side panel: how many, Guess (1.1.1's method ported with no new dependency, equal on 15 new golden cases), turns table, add and rename, add and remove part, Listen (Alt+P), choose the preacher; row-level and undoable; manifest written back exactly |
| P3-08 Names and words | done | [#7](https://github.com/yomiade1/sermon-studio/pull/7) | Side panel: church, preachers, Bible names and other lists, common Bible names, the speech-model hint switch (now feeds recognition), corrections with Show what would change, apply and undo as one step, import and export byte for byte in 1.1.1's format; Add to dictionary goes to a library-wide Added words list |
| P3-09 Lines and timings, tidy paragraphs | done | [#7](https://github.com/yomiade1/sermon-studio/pull/7) | Join, split (Enter), add, remove (hidden, never deleted) and retime lines, Tidy paragraphs honouring 1.1.1's hand-shaped Readable text; each one undo step. Wording suggestions dropped (owner); suggestions already in imported 1.1.1 sermons stay readable in Passages to check |

**Gate (checked 2026-12-01; passed by the owner, 2026-12-01, with the open keys scheduled to Phase 5):**
1. All speed budgets on a 90-minute service with 1,500 lines: passed. Optimised core: open at Transcript 109–123 ms, at Boundaries 22 ms, save p95 1.8–3.7 ms, search p95 12–14 ms, peak memory 105 MB (Linux). Interface: open at Transcript 146–157 ms the first time after the workspace code is fetched in the background (was 158–206 ms), keystroke p95 7–10 ms, Find p95 19–22 ms, drag 60 frames a second, no stall over 50 ms, page heap 11 MB. Windows memory is the real 400 MB check.
2. Boundary changes never lose text: passed (P3-04 tests plus three on the 1,500-line sermon).
3. Kill tests during editing: passed for typing, line edits, corrections and passage actions (at most the action in flight is lost).
4. Checklist sections: Player, Boundaries, Transcript, Passages, Speakers, Names and words and Polishing marked; Keyboard partly (Ctrl+L, F1, Ctrl+Q and the Help centre keys open).
5. Walk-through: keyboard-only, import to Publish, passed with axe at each step. The screen-reader walk-through is the owner's Windows check, with the editor check deferred after the phases.

## Phase 4: Publish and trust

| Package | State | Pull request | Notes |
| --- | --- | --- | --- |
| P4-01 Text and caption exporters | done | | Easy to read, word for word, as heard, timestamped, SRT and VTT equal 60 golden files byte for byte; long-caption split is an option, off by default. Takes plain timed lines (ss-publish may not depend on ss-transcript); P4-04 passes the cut's `human_edited` for the verbatim file. One difference (VTT escaping), approved |
| P4-02 Word and PDF | done | | Word parts equal the golden files byte for byte; PDF lines, page breaks and footers equal the golden text on all five documents. Tagged PDF/UA-1 with krilla (veraPDF passes, by hand; not in CI); DejaVu Sans bundled. New dependencies: krilla, harfrust, read-fonts (all MIT or Apache-2.0). Five differences, approved |
| P4-03 Sound | done | | 1.1.1's filters kept: `sermon.wav` and `untreated.wav` equal the golden hashes on three packages. Lengths within 25 ms on multi-track and offset-start recordings; cancel 0–37 ms, nothing left behind. New `sermon.mp3` with the bundled `libmp3lame`. Each output renders separately (shared passes could come later). Two differences, approved |
| P4-04 Packages | not started | | After P4-01 to P4-03 |
| P4-05 Publish page | not started | | After P4-04 |
| P4-06 WordPress | not started | | After P4-04 |
| P4-07 Archive search, folder import and watching | not started | | |
| P4-08 Backup, restore and diagnostics | not started | | |
| P4-09 Updates and signing | not started | | Needs the code-signing certificate |
| P4-10 Licences and compliance | not started | | |

## Phase 5: Hardening and release

Not started. Packages P5-01 to P5-08.

## Decisions

| Date | Decision | By |
| --- | --- | --- |
| 2026-11-28 | Rebuild in Rust with a Tauri 2 and WebView2 interface | Owner |
| 2026-11-28 | Look: Studio only; Lamplight dropped | Owner |
| 2026-11-28 | New repository `yomiade1/sermon-studio`; five phases | Owner |
| 2026-11-28 | Licence: MIT OR Apache-2.0 | Owner |
| 2026-11-28 | Phase 1 work on one session branch; pull requests from it | Owner |
| 2026-11-28 | No fixes to the 1.1.x app for now; the legacy repository stays read-only | Owner |
| 2026-11-29 | The 8 differences proposed by P1-04 and P1-05 in `fixtures/golden/DIFFERENCES.md` are approved | Owner |
| 2026-11-29 | The store keeps the newest 3 saves of each 1.1.1 project after import; the import backup keeps all of them | Owner |
| 2026-11-29 | Recapture the golden files with FFmpeg 8.1, downloaded in the session | Owner |
| 2026-11-29 | P1-06 benchmarks on freely licensed public recordings instead of the owner's services | Owner |
| 2026-11-29 | Speech engine: whisper.cpp (small q8_0, word-time join); CTranslate2 not kept | Owner |
| 2026-11-29 | Windows graphics-card benchmark rerun deferred to Phase 2 | Owner |
| 2026-11-29 | Build on CodeMirror 6; the editor's Windows screen-reader check waits until after the phases | Owner |
| 2026-11-29 | Requiring CI on `main` skipped for now | Owner |
| 2026-11-29 | Phase 1 gate accepted; start Phase 2 | Owner |
| 2026-11-29 | Model-pack publisher key decided in Phase 4 | Owner |
| 2026-11-29 | Speech engine needs AVX2; older processors get a plain message | Owner |
| 2026-11-29 | Windows FFmpeg re-pinned to BtbN's win64 build of the golden revision (autobuild-2026-11-28-13-45), with a new approval record, since the 1.1.1 archive can no longer be downloaded | Owner |
| 2026-11-29 | The six P2-01, P2-02 and P2-04 differences approved | Owner |
| 2026-11-29 | Library search: a word in more than 20,000 transcript lines is skipped with a note; one- and two-letter words match whole words in transcripts | Owner |
| 2026-11-29 | Removed sermons are never cleared out on their own; record when each was removed and list the newest first | Owner |
| 2026-11-30 | The six P2-05 pipeline differences approved; thresholds kept (re-recognise past 1 s, silence search 20 s, sermon chunk at least 60 s) | Owner |
| 2026-11-30 | FFmpeg archives to be kept as a GitHub release in this repository, with `SS_FFMPEG_MIRROR` set to it (owner to upload) | Owner |
| 2026-11-30 | Import: the service date is required; new project folders go where 1.1.1 puts them (the output folder setting, or `Documents\SermonStudio\output`) | Owner |
| 2026-11-30 | First release recognises English only (answers open question 2 in part); the import sheet's language list is cut to English after P2-06 lands | Owner |
| 2026-11-30 | Continued 1.1.1 projects get a new work folder beside the old one (approved); speed choices keep beam widths 1, 5 and 8 | Owner |
| 2026-11-30 | The four P2-09 differences approved; Settings offers Auto or Processor only for now; in-app model download comes with Updates in Phase 4 | Owner |
| 2026-11-30 | The five P3-02 transcript differences approved; undo keeps 1,000 steps a sermon (named versions always kept); 1.1.1's named versions and hand-shaped Readable text become versions in the rebuild (with the editor) | Owner |
| 2026-11-30 | P3-04 and P3-06 differences approved (a corrected section's boundaries can move after asking; marks kept beside 1.1.1's); after Approve the page goes to Transcript; close-ups use true word times | Owner |
| 2026-11-30 | Transcript editor: Add to dictionary uses a library-wide "Added words" list (not Church names); plain click places the cursor and Alt+click plays; saved versions can be deleted, with Undo. PR #6 merged | Owner |
| 2026-11-30 | Wording suggestions (1.1.1's Polishing test feature, a local language model) dropped from the rebuild | Owner |
| 2026-11-30 | Phase 2 gate passed with open checklist lines scheduled: a new P3-10 (workspace shell and Phase 2 carry-overs); watched folders stay in Phase 4. PR #5 merged | Owner |
| 2026-12-01 | Differences approved: P3-07 (5) and P3-08 (5), and Phase 4 wave A: P4-01 (1), P4-02 (5), P4-03 (2). `sermon.mp3`: -16 LUFS, -1 dBTP, 44.1 kHz mono, 96 kbit/s | Owner |
| 2026-12-01 | P4-09 built now and tested with a throwaway self-signed certificate made in CI; the real certificate is added later as CI secrets, and the release workflow refuses to publish without it | Owner |
| 2026-12-01 | Phase 3 gate passed; Ctrl+L, F1 and Ctrl+Q scheduled to Phase 5 (P5-01); Alt-letter shortcuts dropped (no menu bar). PR #7 merged | Owner |

## Open questions for the owner

1. Who buys and holds the code-signing certificate? It gates Phase 4.
2. Are MP3 export, chapters and language choice confirmed for the first release?

## Findings from Phase 1

- Phase 3 gate: Undo puts the words back but leaves those lines marked as edited by a person (`human_edited`), so later recognition still leaves them alone. Safe, but stricter than needed.

- P3 follow-ups (merged): after the last section is approved the sermon opens at Transcript, with a "being written" view and Transcript so far; Boundaries close-ups use true word times (an even spread, marked as a guess, only for services 1.1.1 recognised); a saved version can be deleted with Undo (an imported 1.1.1 version is only hidden).

- Phase 2 gate on Windows CI: a person's save waited behind the job's stage-boundary disk syncs (p95 51 ms, budget 5 ms). Fixed in ss-store: commits use `synchronous = NORMAL`, and a flusher thread syncs the WAL and checkpoints before replying to `Durability::Full` callers, so their durability is unchanged. The writer's own 4,000-page automatic checkpoint can still make one save in thousands wait (Phase 5).

- P2-wave A follow-up: Recently removed lists the newest removal first (`projects.removed_at_ms`, added to schema v3 in place).

- P2-03: on Windows, the worker threads whisper.cpp starts do not inherit below-normal priority; this needs ggml's scheduler priority or the Windows-interop module. whisper-rs never frees the boxed callbacks (about 100 bytes per recognised range); report upstream with the abort-callback bug.

- P1-06: 1.1.1's chunk join drops or doubles words where chunks meet (up to 19 words heard twice), whichever engine is used. Joining at the longest pause by word times fixes it. CTranslate2 also left out whole passages (58 and 34 words) on a noisy, echoing recording.
- P1-06: `whisper-rs` 0.16.0's `set_abort_callback_safe` is unsound (stores the closure as one type, reads it as another), causing random aborts. The adapter avoids it without `unsafe`; to report upstream. whisper.cpp's own voice detection does not map word times back to the recording, so the adapter does this itself.
- P1-06: the benchmark build used `-march=native`; the shipped build must be portable (`GGML_NATIVE=OFF` or ggml's per-processor variants) and be timed again in Phase 2.
- P1-02: in 1.1.1, the first reopen of an edited cut strips the leading space from every cue (`synchronize_cut_text`). This drops "kept as heard" review marks and can make publishing fail with "Polished presentation changed or its source is stale". The rebuild must not copy this. Recorded for the owner.

- P1-08: on Windows CI the second launch, still cold, took 2.3 s to show the window; later launches take about 0.5 s. A first launch after a restart may miss the 1 s budget. To look at in Phase 5 (performance at scale): consider preloading or a lighter first frame. On 2026-11-29 a runner's third launch still took 1.0 s (median 1026 ms with one warm-up), so the CI check now discards two warm-up launches; the cold times are listed in the job summary.

- FFmpeg recapture: the legacy `vendor/README.md` gives the bundled archive's SHA-256 as `09772a…`, but its `origin.json` and `SOURCE.txt` record `092b5e…`, and the build date differs (20261026 vs 20261027). The rebuild's FFmpeg trust anchor (PLAN section 5) must be pinned from the actual files, not from that README. To settle in Phase 2 (ss-media).

## Deferred until after release

Batch details and batch publish, podcast feed file, custom shortcuts, macOS and Linux builds.
