# Phase 3: Review

**Goal:** a volunteer can check the boundaries and correct the transcript faster and more safely than in 1.1.1.

**Starts when:** the Phase 2 gate has passed.

## Work packages

### Wave A

**P3-01 Player**
- Owns: `src-tauri/src/protocol_media.rs`, `ui/src/lib/player/`.
- Do: serve audio through the `ss-media://` protocol with range requests; a Web Audio player with play, pause, seek, back and forward 10 seconds, speed 0.75× to 2×, volume, range previews that stop by themselves; one shared transport bar; Ctrl+Space, Ctrl+Left and Ctrl+Right work while typing; position events at 30 per second without layout work.
- Accept: seeking is accurate to 20 ms; no interface stall when audio loads or clears; media keys work.

**P3-02 Transcript model**
- Owns: `crates/ss-transcript/src/{model,align,undo,versions}.rs`.
- Do: cues and words with a corrected text and a heard text; an edit is a change set applied to the affected cues only, keeping every cue's start and end (port the intent of `core/transcript.py` and `exporters.synchronize_cut_text`, with a word-level diff that is never quadratic); undo and redo from the change log, unlimited within the cap and surviving a crash; named versions with diff and go back; paragraphs (`Readable`) derived, not stored twice.
- Accept: property tests show edits never move cue times; Replace all over 60,000 characters completes in under 100 ms; the golden cue and paragraph outputs are reproduced.

**P3-03 Waveform**
- Owns: `ui/src/lib/waveform/`.
- Do: canvas rendering from cached multi-level peaks; section colours with names; playhead; zoom in and out, earlier and later, whole service, show the sermon; handles as ARIA sliders with spoken times and the legacy keys (arrows, Shift, Alt, Home, End, I, O, plus, minus, Page Up, Page Down); pointer drag updates visuals only and commits on release; handles clamp so start never passes end.
- Accept: 60 frames a second while dragging on the budget laptop; forced-colours rendering legible; no modal window can open during a drag.

**P3-10 Workspace shell and Phase 2 carry-overs** (added 2026-11-30, owner)
- Owns: `ui/src/routes/workspace/+layout.svelte` and the workspace shell, `src-tauri/src/workspace.rs`.
- Do: the sermon workspace that replaces the Phase 2 placeholder sermon page: the 5-step list with ticks and locked steps, opening a sermon at its next step (Enter, double-click, Continue), the toolbar with page title, crumb and one save state (Saved locally / Unsaved changes / Processing… / Changes not saved), the menu bar's commands (as menus or the command palette, decided with the design), window size, splitter and disclosure states that persist; Open the recording's folder and Open output folder (the core opens them; the interface sees no path); Check this recording's files (verify and repair, the per-recording side of Check the files); a live Transcript so far preview while a recording is processed.
- Accept: the Shell, Recordings and Processing checklist lines it names are marked; opening at the next step stays inside the 200 ms budget; no path reaches the interface.

### Wave B

**P3-04 Boundaries page** (after P3-01, P3-03, P3-10)
- Owns: `ui/src/routes/workspace/boundaries/`, `src-tauri/src/cuts.rs`.
- Do: the suggestion note with confidence, reasons, evidence and alternatives; close-ups with clickable words; start and end fields with ±1 second; What we heard table with Listen; several sections with names, rename and delete; choose from service transcript lines; Approve. **Changing a boundary never discards a transcript by itself** (fixes `ui/cut_review.py:716`): text inside the new bounds is kept, text now outside is hidden but restorable, new audio is recognised only where needed, and the previous state is saved as a version. Sections with human edits ask before any change.
- Accept: nudging a boundary by 1 second and back leaves the transcript identical; approve shows a reason when it cannot proceed.

**P3-05 Transcript editor** (after P3-01, P3-02, P3-10; uses the Phase 1 editor decision)
- Owns: `ui/src/routes/workspace/transcript/editor/`, `src-tauri/src/transcript.rs`.
- Do: the reading column with a time gutter whose times are buttons; Corrected, As heard (read only) and Readable; the spoken word highlighted, unsure words underlined, click a word to play from it; Follow playback; row-level saves with one save indicator; undo and redo keys handled in the editor; find and replace with Match capitals and Whole words only on Ctrl+F; inline spelling with suggestions and an add-to-dictionary action that feeds Names and words; cursor and scroll position survive every operation.
- Accept: keystroke to screen under 16 ms at 1,500 cues; a kill during typing loses at most the last keystroke; Narrator and NVDA read lines, times and unsure words.

**P3-06 Passages to check** (after P3-02)
- Owns: `crates/ss-transcript/src/review.rs`, `ui/src/routes/workspace/transcript/passages/`.
- Do: port `core/review_queue.py` and `core/passage_review.py`: hard to hear, Bible reference with Matches or Check, wording suggestion; Listen, Use the suggestion (with the listened confirmation), Keep, Change, Undo; progress meter; review one by one; Bible references list; rows update in place and keep focus.
- Accept: review items equal the golden files; every action is reversible; focus stays on the next item after Keep.

### Wave C

**P3-07 Speakers** (after P3-05)
- Owns: `crates/ss-transcript/src/speakers.rs`, `ui/src/lib/speakers/`.
- Do: port `core/speakers.py`; a side panel, not a window: how many, guess, turns table, add and rename, add and remove part, Listen (Alt+P), choose preacher.

**P3-08 Names and words** (after P3-05)
- Owns: `crates/ss-transcript/src/vocabulary.rs`, `ui/src/lib/vocabulary/`.
- Do: port `core/vocabulary.py`: word lists, common Bible names, speech-model hint toggle, corrections table, Show what would change, apply and undo, import and export in the legacy format.

**P3-09 Lines and timings, tidy paragraphs, wording suggestions** (after P3-05)
- Owns: `ui/src/lib/cues/`, `crates/ss-transcript/src/{cues,polish}.rs`.
- Do: join, add, remove and retime lines; tidy paragraphs; the optional local wording-suggestion feature (`core/polishing.py`) with one verified, persistent runner, protected terms and explicit approval.

All three open beside the transcript. Accept for each: the matching checklist section is fully marked, and outputs equal the golden files where they exist.

## Gate

1. All speed budgets pass on a 90-minute service with 1,500 cues.
2. Boundary changes never lose text (P3-04 tests).
3. Kill tests during editing lose at most one keystroke.
4. Checklist sections Player, Boundaries, Transcript, Passages, Speakers, Names and words, Polishing and Keyboard are fully marked.
5. An unaided walk-through with a keyboard only, and one with a screen reader, completes import to approved transcript.
