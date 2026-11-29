# Sermon Studio 1.1.1 feature inventory (no-regression checklist)

Every line is something a volunteer can see or do in 1.1.1. In the rebuild each line is marked **kept**, **changed on purpose** or **dropped with a reason**. Release needs 100% of lines marked.

Source: a read of `sermon_studio/ui`, the help topics and the docs on 28 November 2026. Dialog internals were extracted by control, string and shortcut, not line by line, so check each dialog once more when its milestone starts.

## Shell and player

- [ ] Menu bar: File, Tools, Help, Navigate
- [ ] Sidebar: Recordings (count), Import a service, This recording card, three numbered steps with ticks and locked tooltips — partly: **changed on purpose** to Library filters with counts (P1-08); Import, the recording card and the steps come in Phases 2 and 3
- [x] Auto / Light / Dark switch; Settings; On this computer — **kept** (P1-08)
- [x] Sidebar collapses to an icon rail when narrow — **changed on purpose** (P1-08): becomes a drawer under 820 px, as in the prototype
- [ ] Toolbar: page title, crumb, save state (Saved locally / Unsaved changes / Processing… / Changes not saved), search
- [ ] Window size, splitter and disclosure states persist
- [ ] Player: play/pause, scrub, time, −5s/+5s, speed 1–2×, volume, range previews

## Recordings

- [x] Month groups; All / To do / Published filters — month groups **kept**; filters **changed on purpose** to All sermons / Needs you / Working / Published (P1-08)
- [ ] Live search over titles, details and transcript text — partly: titles and details (P1-08); transcript text waits for the cue index in Phase 2
- [ ] Detail pane: next-step box with Continue, details with Change, 5-step list
- [ ] Enter or double-click opens the next step; multi-select
- [ ] Right-click: Remove from the list, Remove all…, Open the recording's folder
- [ ] Library tools: status filter, Edit details…, Remove selected, Remove all…, Watched folders…, Import several files…, Open output folder
- [ ] Footer: Process N recordings / Pause / Stop processing; live Transcript so far preview; library notices; watched-folder status
- [ ] Empty state: drop zone and tutorial link
- [ ] Row states (wording **kept** in P1-08; live progress per stage comes with the job queue in Phase 2): Not processed yet; Preparing the audio; Listening to the service; Finding the sermon; Saving the sermon audio; Writing the transcript; Creating files (each with n%); Boundaries to check; Transcript to review; Published; Needs retry; Paused; Stopped; Ready to carry on

## Import

- [ ] File by drop, click or Enter; title; speaker; date; Bible passage; check answers with Change
- [ ] Title and date guessed from the file name; church carried over
- [ ] Start processing, or Add without processing
- [ ] Multi-file import, drag-drop onto the list, folder import
- [ ] Formats: MP4, MOV, MKV, MP3, M4A, WAV, FLAC; duplicates skipped

## Processing

- [ ] Pause, resume, stop; 5-minute checkpoints; retry; safe stop on close
- [ ] Check this recording's files (verify and repair)

## Boundaries

- [ ] Suggestion with confidence, reasons, evidence and alternative times
- [ ] Waveform coloured by music / Scripture / prayer / preaching / other, with legend, handles and playhead
- [ ] Two ±40 s close-ups (click to place); four 10-second listen buttons
- [ ] What we heard list with Listen
- [ ] Start/End fields with ±1s; sermon length; Approve and continue
- [ ] Waveform tools: zoom in/out, earlier/later, whole service, show the sermon, arrow-key target
- [ ] Boundary tools: choose from service transcript lines, Parts of the service, Check who is speaking, Names and words
- [ ] Add another section; section selector; corrected sections are boundary-locked

## Transcript

- [ ] Corrected / As heard / Readable
- [ ] Serif editor with margin times; autosave with Saved / Saving…; Undo; Follow playback; Playing line; Continue to publish; stats
- [ ] Find, replace, replace all, Match capitals, Whole words only
- [ ] Undo/Redo; Earlier versions (save named, diff, go back)
- [ ] Tidy paragraphs; Check spelling
- [ ] Edit lines and timings (join, add, remove, retime)
- [ ] Apply approved corrections / Undo last corrections
- [ ] Review passages one by one; Suggest tidier wording

## Passages and Bible references

- [ ] Types: Hard to hear, Bible reference, Wording suggestion
- [ ] Show / Keep / Change / Undo; progress meter; Matches / Check tags
- [ ] I listened… confirmation before accepting suggested wording
- [ ] Bible references list (click seeks)

## Speakers

- [ ] How many; Guess who is speaking; turns table (start, end, speaker, talking over, checked)
- [ ] Add/rename speaker; add/remove part; Listen (Alt+P); choose preacher

## Names and words

- [ ] Word lists (church, preachers, Bible names, other); Add common Bible names; speech-model hint toggle
- [ ] Corrections table (Find, Replace with, Approved, Match capitals, Whole words only); Show what would change; import/export list

## Polishing (test feature)

- [ ] Local llama-cli and GGUF; hash check; per-line suggestion; diff; protected terms; approve/reject

## Details

- [ ] Title, church, preacher, date, passage, series, topics
- [ ] Details heard candidates with Listen and Use this detail

## Publish

- [ ] Section; Recording details; four audience tiles
- [ ] File tiles: sermon.wav, untreated.wav, transcript/verbatim/recognized/timestamped .txt, .srt, .vtt, .docx, .pdf
- [ ] Folder name; Save in; Preview tree with content preview; error summary
- [ ] Create the files (cancellable); Files created sheet (package reference, Show in folder, Back to recordings)
- [ ] Saved choices (save/load preset JSON)
- [ ] Document options: text version, Letter/A4, 11/12/14 pt, timestamps
- [ ] Improve the sound: master, noise, balance, LUFS, dBTP, 48/44.1 kHz, stereo/mono, Compare before and after
- [ ] Credits and permissions
- [ ] Recreate basic files

## WordPress (test feature)

- [ ] Package folder, site, username, application password (remember/forget), permission checkbox, Check and send, confirm, draft only

## Archive search

- [ ] Words, passage, preacher, church, series, date range, status; Refresh; rebuild; Open at line; 200-result cap

## Folder monitor

- [ ] Folder, subfolders, .ready marker, wait seconds, batch limit
- [ ] Check the folder; Import the ticked recordings; Keep watching; Save / Stop watching
- [ ] States: off, enabled, scanning, deferred, waiting, duplicate, error

## Setup and settings

- [ ] FFmpeg status / Install / Find (**planned drop:** Install, replaced by the bundled copy only)
- [ ] Model (tiny–medium); processor (CPU or CUDA / compute type) (**planned change:** Faster / Balanced / Most accurate, raw choices behind Advanced)
- [ ] Recommended settings; download; Check the model; Import a model pack
- [ ] Save files in; Appearance; Text size (Standard / Large / Extra large); High contrast; Reduce movement — partly: appearance, text size, higher contrast and reduce motion **kept** (P1-08, renamed "Higher contrast" and "Reduce motion"); "Save files in" comes with exports

## Updates

- [ ] Consent checkbox; Check now; update file; Download this update; previous speech model; Show the downloaded installers

## Help and other

- [ ] 26 topics; search; Back; All guides; F1 context; Help with this page links
- [ ] About; Software licences
- [ ] Backup / restore / go back to last saved version
- [ ] Support report with privacy opt-in

## Keyboard

- [ ] Global: Ctrl+O, Ctrl+1–4, Ctrl+K / Ctrl+L, F6, F1, Ctrl+Q, Alt-mnemonics
- [ ] Transcript: Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z
- [ ] Waveform and handles: ←/→ (Shift = 10 s, Alt = 0.1 s), Home/End, I/O, +/−, PgUp/PgDn
- [ ] Alt+P (speakers); Help centre Ctrl+F, Back, Esc; arrows on segmented controls and tiles; Enter on list and file chooser

## Data and safety rules (tested, not just listed)

- [x] Reads `library.sqlite3` schema version 2 and `job_manifest.json`; refuses newer schemas; backs up before converting — **kept** (P1-05)
- [ ] Canonical JSON and SHA-256 fingerprints reproduced byte for byte
- [x] Recovery drafts replayed at first start — **kept** (P1-05, at import)
- [ ] Project folder layout, file names and stage receipts honoured — partly: receipts and folder names are imported as they are (P1-05); honouring them in the pipeline is Phase 2
- [ ] Text, SRT, VTT, package and backup formats unchanged; old packages still verify
- [ ] Never writes to the original recording
- [ ] Never replaces text a person edited
- [ ] Recognition never goes online
- [ ] The words as first recognised are always kept
- [ ] A package is never overwritten
