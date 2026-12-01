# Sermon Studio 1.1.1 feature inventory (no-regression checklist)

Every line is something a volunteer can see or do in 1.1.1. In the rebuild each line is marked **kept**, **changed on purpose** or **dropped with a reason**. Release needs 100% of lines marked.

Source: a read of `sermon_studio/ui`, the help topics and the docs on 28 November 2026. Dialog internals were extracted by control, string and shortcut, not line by line, so check each dialog once more when its milestone starts.

## Shell and player

- [x] Menu bar: File, Tools, Help, Navigate — **changed on purpose** (P3-10): the commands are in the command palette (Ctrl+K) and the workspace's More actions menu, as in the prototype
- [x] Sidebar: Recordings (count), Import a service, This recording card, three numbered steps with ticks and locked tooltips — partly: **changed on purpose** to Library filters with counts (P1-08) and a Recently removed entry (P2-07); Import a service **kept** (P2-08); the recording card and the three steps become the workspace's step tabs and Steps and files panel, with ticks and locked reasons (P3-10)
- [x] Auto / Light / Dark switch; Settings; On this computer — **kept** (P1-08)
- [x] Sidebar collapses to an icon rail when narrow — **changed on purpose** (P1-08): becomes a drawer under 820 px, as in the prototype
- [x] Toolbar: page title, crumb, save state (Saved locally / Unsaved changes / Processing… / Changes not saved), search — **kept** (P3-10); search is the Library's and the palette's
- [x] Window size, splitter and disclosure states persist — **kept** (P3-10), under 1.1.1's settings keys
- [x] Player: play/pause, scrub, time, −5s/+5s, speed 1–2×, volume, range previews — **changed on purpose** (P3-01): ±10 s and 0.75–2× as the plan says; media keys added; Ctrl+Space and Ctrl+Left/Right work while typing

## Recordings

- [x] Month groups; All / To do / Published filters — month groups **kept**; filters **changed on purpose** to All sermons / Needs you / Working / Published (P1-08)
- [x] Live search over titles, details and transcript text — **kept** (P1-08, P2-07); **changed on purpose**: a word in more than 20,000 transcript lines is skipped with a note, and one- and two-letter words match whole words in transcripts (owner, 2026-11-29); a found line opens the sermon at that line
- [ ] Detail pane: next-step box with Continue, details with Change, 5-step list — partly: **changed on purpose** to the Next up card with Continue (P2-07) and the Recording details sheet (P2-09); the 5-step list comes with the workspace in Phase 3
- [ ] Enter or double-click opens the next step; multi-select — partly: multi-select **kept** (P2-07); Open goes to the sermon page (P2-09); opening at the next step comes with the workspace in Phase 3
- [ ] Right-click: Remove from the list, Remove all…, Open the recording's folder — partly: **changed on purpose** to a row menu button (P2-07): Remove from the library, and Select all shown then Remove selected, with Undo and Recently removed; Open the recording's folder not done
- [ ] Library tools: status filter, Edit details…, Remove selected, Remove all…, Watched folders…, Import several files…, Open output folder — partly: status filter is the sidebar filters (P1-08), Remove selected **kept** (P2-07), Import several files **kept** (P2-08), Edit details is the details sheet (P2-09); Watched folders (Folder monitor) and Open output folder not done
- [ ] Footer: Process N recordings / Pause / Stop processing; live Transcript so far preview; library notices; watched-folder status — partly: **changed on purpose** to the Activity popover with progress, minutes left, Pause and Stop (P2-09); Transcript so far and watched-folder status not done
- [ ] Empty state: drop zone and tutorial link — partly: drop anywhere on the window and "Import a service to get started" (P2-08); tutorial link with Help
- [x] Row states — **kept** (P1-08, P2-07), with live stage and percent from the job queue (P2-06), each read out with the row's title: Not processed yet; Preparing the audio; Listening to the service; Finding the sermon; Saving the sermon audio; Writing the transcript; Creating files (each with n%); Boundaries to check; Transcript to review; Published; Needs retry; Paused; Stopped; Ready to carry on

## Import

- [x] File by drop, click or Enter; title; speaker; date; Bible passage; check answers with Change — **changed on purpose** (P2-08): one sheet instead of three steps, no separate check step, "Speaker" is "Preacher", one date picker, and the date is required (owner, 2026-11-30)
- [x] Title and date guessed from the file name; church carried over — **kept** (P2-08); the preacher is remembered too, and a name with no date falls back to the day the file was last changed
- [x] Start processing, or Add without processing — **kept** (P2-08, P2-06)
- [x] Multi-file import, drag-drop onto the list, folder import — **kept** (P2-08); drop works anywhere on the window; a folder uses its top level only
- [x] Formats: MP4, MOV, MKV, MP3, M4A, WAV, FLAC; duplicates skipped — **kept** (P2-01, P2-08); files are also checked with the FFmpeg probe, and duplicates are matched by content hash, including removed sermons

## Processing

- [x] Pause, resume, stop; 5-minute checkpoints; retry; safe stop on close — **kept** (P2-05, P2-06, P2-09); chunks end at silences near each 5-minute mark; the line of jobs survives a restart
- [ ] Check this recording's files (verify and repair) — partly: "Check the files" in Settings checks FFmpeg and the speech model (P2-09); per-recording verify and repair not done

## Boundaries

- [x] Suggestion with confidence, reasons, evidence and alternative times — **kept** (P3-04)
- [x] Waveform coloured by music / Scripture / prayer / preaching / other, with legend, handles and playhead — **kept** (P3-03); handles are ARIA sliders with spoken times
- [x] Two ±40 s close-ups (click to place); four 10-second listen buttons — **kept** (P3-04), with clickable words at true word times
- [x] What we heard list with Listen — **kept** (P3-04)
- [x] Start/End fields with ±1s; sermon length; Approve and continue — **kept** (P3-04); Approve gives a reason when it cannot proceed and then opens Transcript
- [x] Waveform tools: zoom in/out, earlier/later, whole service, show the sermon, arrow-key target — **kept** (P3-03)
- [x] Boundary tools: choose from service transcript lines, Parts of the service, Check who is speaking, Names and words — **kept** (P3-04, P3-07, P3-08)
- [x] Add another section; section selector; corrected sections are boundary-locked — **changed on purpose** (P3-04, owner): sections can be renamed and deleted; a corrected section's boundaries can move after asking, and moving never loses text

## Transcript

- [x] Corrected / As heard / Readable — **kept** (P3-05)
- [x] Serif editor with margin times; autosave with Saved / Saving…; Undo; Follow playback; Playing line; Continue to publish; stats — **kept** (P3-05); "Saving…" is the toolbar's one save state
- [x] Find, replace, replace all, Match capitals, Whole words only — **kept** (P3-02, P3-05)
- [x] Undo/Redo; Earlier versions (save named, diff, go back) — **kept** (P3-02, P3-05), with 1.1.1's versions and delete with Undo; **changed on purpose**: undo survives closing and crashes (1,000 steps)
- [x] Tidy paragraphs; Check spelling — **kept** (P3-09, P3-05); Add to dictionary uses a library-wide Added words list (owner)
- [x] Edit lines and timings (join, add, remove, retime) — **kept** (P3-09); split added (Enter); a removed line is hidden, never deleted
- [x] Apply approved corrections / Undo last corrections — **kept** (P3-08)
- [x] Review passages one by one; Suggest tidier wording — review one by one **kept** (P3-06); Suggest tidier wording **dropped** with Polishing (owner, 2026-11-30)

## Passages and Bible references

- [x] Types: Hard to hear, Bible reference, Wording suggestion — **kept** (P3-06); wording suggestions only as imported from 1.1.1
- [x] Show / Keep / Change / Undo; progress meter; Matches / Check tags — **kept** (P3-06)
- [x] I listened… confirmation before accepting suggested wording — **kept** (P3-06)
- [x] Bible references list (click seeks) — **kept** (P3-06)

## Speakers

- [x] How many; Guess who is speaking; turns table (start, end, speaker, talking over, checked) — **kept** (P3-07)
- [x] Add/rename speaker; add/remove part; Listen (Alt+P); choose preacher — **kept** (P3-07), a side panel instead of a window

## Names and words

- [x] Word lists (church, preachers, Bible names, other); Add common Bible names; speech-model hint toggle — **kept** (P3-08)
- [x] Corrections table (Find, Replace with, Approved, Match capitals, Whole words only); Show what would change; import/export list — **kept** (P3-08), byte for byte in 1.1.1's format

## Polishing (test feature)

- [x] Local llama-cli and GGUF; hash check; per-line suggestion; diff; protected terms; approve/reject — **dropped** (owner, 2026-11-30): a test feature in 1.1.1 needing a large local model; dropped to keep the app small and simple

## Details

- [x] Title, church, preacher, date, passage, series, topics — **kept** (P2-09); the date is required (owner, 2026-11-30)
- [ ] Details heard candidates with Listen and Use this detail — partly: candidates and Use this detail **kept**, with the source recorded (P2-09); Listen waits for the player in Phase 3

## Publish

- [ ] Section; Recording details; four audience tiles
- [ ] File tiles: sermon.wav, untreated.wav, transcript/verbatim/recognized/timestamped .txt, .srt, .vtt, .docx, .pdf
- [ ] Folder name; Save in; Preview tree with content preview; error summary
- [ ] Create the files (cancellable); Files created sheet (package reference, Show in folder, Back to recordings)
- [ ] Saved choices (save/load preset JSON)
- [ ] Document options: text version, Letter/A4, 11/12/14 pt, timestamps — partly: core **kept** (P4-02); Publish page controls come with P4-05
- [ ] Improve the sound: master, noise, balance, LUFS, dBTP, 48/44.1 kHz, stereo/mono, Compare before and after — partly: core **kept** with golden-equal audio (P4-03); Publish page controls come with P4-05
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

- [x] FFmpeg status / Install / Find — **changed on purpose** (P2-01, P2-09): status kept; Install and Find dropped, the bundled, hash-checked copy only
- [x] Model (tiny–medium); processor (CPU or CUDA / compute type) — **changed on purpose** (P2-09): Faster / Balanced / Most accurate, with device (Auto or Processor) and threads behind More recognition choices
- [ ] Recommended settings; download; Check the model; Import a model pack — partly: Check the model **kept** as Check the files; Import a model pack **kept**, signed packs only (needs the Phase 4 key); Recommended settings **changed on purpose** to the defaults; download comes with Updates in Phase 4 (owner, 2026-11-30)
- [x] Save files in; Appearance; Text size (Standard / Large / Extra large); High contrast; Reduce movement — **kept** (P1-08, P2-09; renamed "Higher contrast" and "Reduce motion")

## Updates

- [ ] Consent checkbox; Check now; update file; Download this update; previous speech model; Show the downloaded installers

## Help and other

- [ ] 26 topics; search; Back; All guides; F1 context; Help with this page links
- [ ] About; Software licences
- [ ] Backup / restore / go back to last saved version
- [ ] Support report with privacy opt-in

## Keyboard

- [ ] Global: Ctrl+O, Ctrl+1–4, Ctrl+K / Ctrl+L, F6, F1, Ctrl+Q, Alt-mnemonics — partly: Ctrl+O, Ctrl+1–4, Ctrl+K and F6 **kept**; Ctrl+L, F1 and Ctrl+Q scheduled to Phase 5 (P5-01, owner 2026-12-01); Alt-mnemonics **dropped** (no menu bar; owner 2026-12-01)
- [x] Transcript: Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z — **kept** (P3-05)
- [x] Waveform and handles: ←/→ (Shift = 10 s, Alt = 0.1 s), Home/End, I/O, +/−, PgUp/PgDn — **kept** (P3-03)
- [ ] Alt+P (speakers); Help centre Ctrl+F, Back, Esc; arrows on segmented controls and tiles; Enter on list and file chooser — partly: Alt+P, arrows on segmented controls and Enter on lists **kept**; the Help centre comes in Phase 5

## Data and safety rules (tested, not just listed)

- [x] Reads `library.sqlite3` schema version 2 and `job_manifest.json`; refuses newer schemas; backs up before converting — **kept** (P1-05)
- [x] Canonical JSON and SHA-256 fingerprints reproduced byte for byte — **kept** (P1-04: 216 of 216 golden fingerprints; P2-05: every golden receipt fingerprint)
- [x] Recovery drafts replayed at first start — **kept** (P1-05, at import)
- [x] Project folder layout, file names and stage receipts honoured — **kept** (P1-05, P2-02, P2-05): 1.1.1 receipts and finished chunks are honoured; new folders are named as 1.1.1 names them; **changed on purpose**: continued 1.1.1 projects get a new work folder beside the old one (owner, 2026-11-30)
- [ ] Text, SRT, VTT, package and backup formats unchanged; old packages still verify — partly: text, SRT and VTT equal all 60 golden files (P4-01); packages (P4-04) and backups (P4-08) to come
- [ ] Never writes to the original recording — partly, tested so far in the FFmpeg helper (P2-01), import (P2-08), the pipeline (P2-05) and relinking (P2-06); exports come in Phase 4
- [ ] Never replaces text a person edited — partly, tested in the pipeline and job results (P2-05, P2-06); the editor comes in Phase 3
- [x] Recognition never goes online — **kept**, tested with a seccomp filter that kills the process on any socket during recognition (P2-03, Linux)
- [ ] The words as first recognised are always kept — partly: chunk records and `heard_text` keep them (P2-05, P2-06); the editor side comes in Phase 3; recognized.txt writes the heard words, never a correction (P4-01)
- [ ] A package is never overwritten
