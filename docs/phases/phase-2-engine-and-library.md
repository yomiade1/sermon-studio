# Phase 2: Engine and library

**Goal:** a recording can be imported and processed to proposed boundaries in the background, while the person works on something else.

**Starts when:** the Phase 1 gate has passed.

## Work packages

### Wave A

**P2-01 FFmpeg helper**
- Owns: `crates/ss-media/src/ffmpeg/`, `vendor/ffmpeg/` (copied from the legacy repo with its approval record).
- Do: locate the bundled binary only; verify its SHA-256 against a compiled-in value before each run; run with `-protocol_whitelist file,pipe` and an allow-list of formats; Windows job object with kill-on-close; watchdog timeout; non-blocking stdout and stderr; cancellation that always works; progress parsing. Probe, pinning one audio stream and one timeline for every later step (legacy bug: `core/ffmpeg.py:223` against `core/mastering.py:76`).
- Accept: cancel returns within 1 second on a stalled input; a killed parent leaves no FFmpeg process; a tampered binary is refused; a file with a leading `-` in its name and a playlist disguised as `.mp4` are handled safely.

**P2-02 Decode, peaks and hashing**
- Owns: `crates/ss-media/src/{decode,peaks,hash}.rs`.
- Do: one streaming decode that produces the 16 kHz mono working audio (`full_service.mp3`, same settings as legacy), multi-level waveform peaks, and the source SHA-256 in the same pass; never hold the whole recording in memory; write `waveform_peaks.npy` in the legacy shape for compatibility; hash cache keyed by path, size and modified time.
- Accept: peaks match the golden files within tolerance; peak memory under 200 MB for a 3-hour recording; a second run does no hashing.

**P2-03 Speech engine**
- Owns: `crates/ss-speech/`.
- Do: implement the engine chosen in Phase 1 behind `Recognizer`; keep one model loaded for the session; verify model files against compiled-in hashes; model pack import with the legacy allow-list rules (`core/model_pack.py:58-133`) plus a signature; device selection (graphics card when present, with automatic fallback); language option; vocabulary hints; thread cap of `cores − 1` at below-normal priority.
- Accept: recognition never opens a network connection (tested); a changed model file is refused; fallback to CPU works when the graphics card fails.

**P2-04 Text analysis**
- Owns: `crates/ss-pipeline/src/{structure,detector,bibleref}.rs`.
- Do: port `core/structure.py` (section labels), `core/detector.py` (boundary proposals with reasons, alternatives and confidence) and `core/bibleref.py`. Use one authoritative duration and clamp proposals to it (legacy bug: `core/pipeline.py:269`).
- Accept: outputs equal the golden files for the same input segments; the end-of-recording case is covered.

### Wave B

**P2-05 Pipeline and checkpoints** (after P2-01 to P2-04)
- Owns: `crates/ss-pipeline/src/{stages,checkpoints,chunks}.rs`.
- Do: stages with receipts compatible with `core/checkpoints.py:67-121`. Transcribe the service **once**, with word times; the sermon transcript is the slice of those words inside the approved bounds, re-recognised only for chunks whose bounds change by more than a threshold. Chunking cuts at silences and merges overlaps by word times (fixes `core/chunks.py:37-81`); honour legacy chunk records so finished work is not redone. Never replace text a person edited. Progress with a time-remaining estimate, kept out of the change log.
- Accept: resume after a kill at any point repeats at most one chunk; no word is lost or doubled across joins on the golden set; a legacy half-processed project continues without redoing finished chunks; recorded differences from legacy are listed in `DIFFERENCES.md`.

**P2-06 Job queue** (after P2-05)
- Owns: `crates/ss-pipeline/src/queue.rs`, `src-tauri/src/jobs.rs`.
- Do: start, pause, resume, cancel per recording; one recognition job at a time, light jobs in parallel; starting one recording never starts others (fixes `application/controller.py:435`); automatic retry with back-off for transient file errors; safe stop on close and resume on next start; taskbar progress and a Windows notification on completion or failure; relink a moved source by content identity.
- Accept: editing a second project during processing stays within the speed budgets; events are ordered and gap-detectable.

**P2-07 Library and search** (after P1-08)
- Owns: `ui/src/routes/library/`, `crates/ss-store/src/search.rs`.
- Do: the library as in the prototype: month groups, sidebar filters, Next up, row states for every legacy stage, row menu, multi-select, sort options; full-text search over titles, details and cue text with jump-to-line; remove with an Undo toast and a Recently removed view (fixes `ui/queue_view.py:199`); actions apply only to shown rows.
- Accept: search under 30 ms per keystroke at 1,000 recordings; every row state in the checklist is rendered and named for screen readers.

**P2-08 Import** (after P2-01, P2-07)
- Owns: `ui/src/lib/import/`, `src-tauri/src/import.rs`.
- Do: one sheet for every path (button, Ctrl+O, drag and drop, several files, folder); guesses for title and date from the file name, remembered preacher and church; one date picker; duplicate detection; Start processing or Add without processing; recognition options (language, speed or accuracy).
- Accept: every import path ends with a titled, dated row; unsupported and damaged files give a plain message.

**P2-09 Activity, settings and details** (after P2-06)
- Owns: `ui/src/lib/activity/`, `ui/src/routes/settings/`, `ui/src/lib/details/`.
- Do: activity popover with progress, minutes left, pause and stop; processing view inside a sermon; failure view with Find the recording, Try again and Save a report; settings for recognition (Faster, Balanced, Most accurate; advanced choices behind a disclosure), files, appearance; changes apply on Save and Esc cancels; recording details sheet with heard-details candidates.
- Accept: settings round-trip; opening settings does no hashing; the checklist lines for Setup and Details are marked.

## Gate

1. Import a 90-minute recording, and while it processes, open and edit another sermon within the speed budgets.
2. Boundary proposals equal the golden files for the same segments.
3. Kill the app at five random points during processing; each restart resumes and finishes with identical results.
4. No interface stall over 50 ms during processing.
5. Checklist sections Shell, Recordings, Import, Processing, Setup and Details are fully marked.
