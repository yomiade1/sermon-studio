# Status

Updated by the orchestrator when a package changes state. States: not started, in progress, in review, done.

**Current phase:** Phase 1. P1-01 to P1-05 and P1-08 done (#2, #3). P1-06 done: whisper.cpp accepted by the owner, Windows graphics-card rerun deferred to Phase 2; P1-07 waits on the owner's Windows screen-reader pass.

**Branching (owner, 2026-11-28):** all Phase 1 work goes on the session branch `y/inspiring-volta-rv17aq` instead of one branch per package; pull requests are opened from that branch, so a pull request may carry more than one package. Each package still lands as its own commits.

## Phase 1: Foundation

| Package | State | Pull request | Notes |
| --- | --- | --- | --- |
| P1-01 Workspace and CI | done | [#2](https://github.com/yomiade1/sermon-studio/pull/2) | CI green on Windows and Linux. Tauri 2.13, tauri-specta rc.29, Rust 1.100.1. No checklist lines (infrastructure) |
| P1-02 Golden files from the legacy app | done | [#2](https://github.com/yomiade1/sermon-studio/pull/2) | 343 golden files from legacy `d2fc856`, 4 synthetic fixtures; reruns with no diff. Recaptured 2026-11-29 with FFmpeg 8.1 (BtbN Linux LGPL `n8.1.3-1004-g8524289d26`), not the exact bundled Windows revision `92611900bb`, whose dated release could not be found; only hashes, peaks and MP3 probe durations changed. Gaps: PDF bytes volatile; no real-recognition golden; Windows-only branches not captured |
| P1-03 Design system | done | [#2](https://github.com/yomiade1/sermon-studio/pull/2) | 17 components, 321 unit and 18 browser tests, contrast test passes. Light `--border-strong` darkened to reach 3:1. Checklist appearance lines wait for P1-08 |
| P1-04 Core types and canonical JSON | done | [#3](https://github.com/yomiade1/sermon-studio/pull/3) | 216 of 216 golden fingerprints and 8,643 time cases match. Six PROPOSED differences in `fixtures/golden/DIFFERENCES.md`, none affects stored data |
| P1-05 Store and legacy import | done | [#3](https://github.com/yomiade1/sermon-studio/pull/3) | 4 fixture libraries (clean, hidden and settings, damaged, mid-save) round-trip to equal fingerprints; one-cue save p95 0.5 ms; newer schema refused. Two PROPOSED behaviour differences. Keeps the newest 3 saves per project (owner) |
| P1-06 Speech engine benchmark and decision | done | [#4](https://github.com/yomiade1/sermon-studio/pull/4) (merged) | Accepted (owner, 2026-11-29): whisper.cpp via `whisper-rs`, small q8_0, word-time chunk join (`docs/reference/ENGINE_DECISION.md`). 189 min of public-domain LibriVox readings, 9 readers: 2.5% word errors against 3.3% for 1.1.1 as it is; 0.30× real time on a 4-core processor against 0.21×; 1.1 GB peak memory against 1.7 GB. Windows rerun with a graphics card (`tools/bench/speech/bench.py all --gpu`) deferred to Phase 2, with the portable build |
| P1-07 Editor spike | in review | [#2](https://github.com/yomiade1/sermon-studio/pull/2) (merged) | Provisional: CodeMirror 6 (keystroke p95 17 ms vs 16 ms frame floor; fallback stalls 132 ms on jumps at 4× slower CPU). Waits on the owner's Windows pass with NVDA, Narrator, input methods and contrast themes: `docs/reference/EDITOR_DECISION.md` section 6 |
| P1-08 App shell | done | [#3](https://github.com/yomiade1/sermon-studio/pull/3) | Library page 3.5 ms, search 3.8 ms, no stall over 50 ms scrolling 1,000 rows; Windows CI with 1,000 projects: median window visible 527 ms, Library on screen 556 ms (budgets 1,000 and 1,500). Three Linux-only advisories ignored in `deny.toml` with reasons |

**Gate:** not checked.

## Phase 2: Engine and library

Not started. Packages P2-01 to P2-09.

## Phase 3: Review

Not started. Packages P3-01 to P3-09.

## Phase 4: Publish and trust

Not started. Packages P4-01 to P4-10.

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

## Open questions for the owner

1. Who buys and holds the code-signing certificate? It gates Phase 4.
2. Are MP3 export, chapters and language choice confirmed for the first release?

## Findings from Phase 1

- P1-06: 1.1.1's chunk join drops or doubles words where chunks meet (up to 19 words heard twice), whichever engine is used. Joining at the longest pause by word times fixes it. CTranslate2 also left out whole passages (58 and 34 words) on a noisy, echoing recording.
- P1-06: `whisper-rs` 0.16.0's `set_abort_callback_safe` is unsound (stores the closure as one type, reads it as another), causing random aborts. The adapter avoids it without `unsafe`; to report upstream. whisper.cpp's own voice detection does not map word times back to the recording, so the adapter does this itself.
- P1-06: the benchmark build used `-march=native`; the shipped build must be portable (`GGML_NATIVE=OFF` or ggml's per-processor variants) and be timed again in Phase 2.
- P1-02: in 1.1.1, the first reopen of an edited cut strips the leading space from every cue (`synchronize_cut_text`). This drops "kept as heard" review marks and can make publishing fail with "Polished presentation changed or its source is stale". The rebuild must not copy this. Recorded for the owner.

- P1-08: on Windows CI the second launch, still cold, took 2.3 s to show the window; later launches take about 0.5 s. A first launch after a restart may miss the 1 s budget. To look at in Phase 5 (performance at scale): consider preloading or a lighter first frame.

- FFmpeg recapture: the legacy `vendor/README.md` gives the bundled archive's SHA-256 as `09772a…`, but its `origin.json` and `SOURCE.txt` record `092b5e…`, and the build date differs (20261026 vs 20261027). The rebuild's FFmpeg trust anchor (PLAN section 5) must be pinned from the actual files, not from that README. To settle in Phase 2 (ss-media).

## Deferred until after release

Batch details and batch publish, podcast feed file, custom shortcuts, macOS and Linux builds.
