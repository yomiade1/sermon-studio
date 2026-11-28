# Sermon Studio 1.1.1: review findings

28 November 2026. Exported from the review document written in the planning session.

## Summary

Sermon Studio 1.1.1 has a careful, well-tested core and a slow interface, and the slowness comes from three design choices, not from Python alone. A Rust rebuild is worth doing, but only if it changes those three choices; ported one-to-one, the same stalls would return.

Four reviewers read the code in parallel: core and pipeline, security, interface performance, and UX with accessibility. Nothing was run, because the app needs Windows. Every finding below was checked against the source, and the few that depend on Windows behaviour are marked.

| Area | Verdict | Count |
| --- | --- | --- |
| Speed | Saves, start-up and file checks run on the interface thread and redo all the work every time | 22 causes |
| Bugs and reliability | Two can lose work today; one can drop or repeat words at 5-minute joins | 29 findings |
| Security | No live exploit; the gaps are unsigned files and user-writable trust settings | 20 findings |
| UX | Processing locks the whole app, and tools hide in 16 dialogs | 25 findings |
| Accessibility | Good intent, never tested with a screen reader; 9 contrast failures | 15 findings |
| Features | MP3 export, time remaining, word-level seek and language choice are missing | 20 gaps |

**Recommendation.** Rebuild as a Rust core with a web-technology interface (Tauri 2 on WebView2), keep the on-disk formats exactly, and take a new interface direction. A clickable prototype of that direction is ready: [Sermon Studio Prototype](https://claude.ai/artifact/Hha84gZGFCMfujsbbqskww).

**Fix first, in the current app, before any rebuild.** Three defects are cheap to fix and hurt people now: a boundary nudge silently deletes the transcript, approving one sermon starts processing every queued recording, and removing a recording has no confirmation or undo.

## Why it feels slow

The lag has three roots: every save rewrites the whole project several times on the interface thread, derived state is recomputed from scratch on every keystroke, and long lists are rebuilt as widget trees. Release 1.1.1 shrank the save but left it on the interface thread.

| When you feel it | Cause | Where |
| --- | --- | --- |
| A hitch at every typing pause | 650 ms after typing, the whole project is serialised, written with three disk flushes and inserted twice into SQLite | `ui/transcript_review.py:1071`, `core/repository.py:221` |
| A second hitch 300 ms after typing | Every passage row is destroyed and rebuilt, and a full undo copy is taken | `ui/transcript_review.py:1058` |
| Each keystroke in a long sermon | One list item per line with word wrap, so one edit re-measures every row | `ui/transcript_review.py:381` |
| Slow start that grows with the library | Integrity check and a full parse of every project before the window shows | `application/controller.py:186` |
| Freeze after Create the files | Every output file is hashed on the interface thread, including large WAVs | `ui/publication_panel.py:682` |
| Typing in Publish fields | All transcripts and captions are regenerated per keystroke | `ui/publication_panel.py:580` |
| Search and returning to Recordings | Every transcript is re-read and every file re-checked per keystroke | `ui/queue_view.py:297` |
| Dragging a boundary | Each mouse move repaints three waveforms with no cache and re-scans every line | `ui/waveform.py:264`, `ui/cut_review.py:701` |
| Replace all, or a large paste | A character-level comparison that is quadratic in transcript length | `core/exporters.py:187` |
| Sluggish while processing | Recognition takes every core, and a full save runs every 5 seconds | `core/settings.py:84`, `application/worker.py:84` |
| Long processing overall | The service is transcribed, then the sermon is transcribed again from scratch | `core/pipeline.py:326` and `:475` |
| Large recordings | A multi-gigabyte source is hashed two or three times per pass with no cache | `core/checkpoints.py:29` |

**What Rust fixes and what it does not.** Rust removes four real limits: Python's single interpreter lock, the 1 to 2 second import floor, the cost of an app-wide Qt style sheet, and Python paint loops. It does not fix three flushes per save, twenty full copies per project, hashing a gigabyte on the interface thread or quadratic comparisons. Those are design choices and must be redesigned, not translated. Recognition speed stays about the same, because the speech engine is already native code; the gains there come from transcribing once and using the graphics card.

**The honest alternative.** The performance reviewer estimates that 80 to 90% of the felt lag could be fixed inside the current Python app. That is cheaper and safer in the short term. The rebuild is still the better path for the goals you set: a new interface, instant start, one small signed file, and no class of freezes caused by the interpreter lock.

## Bugs and reliability

Two defects can lose a volunteer's work today, and one can damage the transcript without anyone noticing. The table lists the findings that change behaviour; the performance causes are in the section above.

| Severity | What goes wrong | Where | Fix |
| --- | --- | --- | --- |
| Critical | Any boundary change, even a 1-second nudge, deletes the transcript and saves 500 ms later with no warning or undo | `ui/cut_review.py:716` | Ask first; discard only on Approve; keep the old text as a version |
| Critical | Removing a recording acts at once, with no confirmation or undo, and cancels processing | `ui/queue_view.py:199`, `application/controller.py:278` | Undo toast and a Recently removed list |
| High | Words can be dropped or repeated where 5-minute chunks join, because each chunk splits the overlap differently | `core/chunks.py:37` | Cut at silences and merge by word times |
| High | Approving one sermon starts every queued, failed or paused recording | `application/controller.py:435` | Start only that recording |
| High | The processing thread changes the same objects the interface is reading, with no lock; a list change mid-read can raise an error | `application/worker.py:71`, `ui/queue_view.py:399` | Worker owns its state and sends read-only copies |
| High | Errors vanish: the error stream is discarded and nothing catches unexpected failures, so Saving… can show forever | `app.py:9`, `ui/transcript_review.py:1076` | Log file, error dialog, crash-recovery screen |
| High | If a save fails, the close button does nothing, with no message | `ui/main_window.py:739` | Offer to keep the draft and exit |
| High | A status save every 5 seconds pushes all 20 recovery copies out in under two minutes | `application/worker.py:84`, `core/repository.py:18` | Keep progress out of the revision history |
| Medium | Dragging the start past the end opens a message box per mouse move and the drag sticks | `ui/cut_review.py:707` | Clamp in the control; never open a window during a drag |
| Medium | Stop does nothing if FFmpeg stalls; a crash leaves FFmpeg running | `core/ffmpeg.py:164` | Watchdog timeout and a Windows job object |
| Medium | Recordings with several audio tracks can publish a different track from the one transcribed, and captions can drift | `core/ffmpeg.py:223`, `core/mastering.py:76` | Pin one track and one timeline |
| Medium | A sermon that runs to the end of the recording cannot be approved, and no reason is shown | `core/pipeline.py:269`, `application/controller.py:420` | One authoritative length; show the reason |
| Medium | A library on a network or redirected folder may fail to open (needs a Windows check) | `core/repository.py:155` | Open by plain path |
| Medium | A moved recording cannot be relinked; projects store absolute paths | `core/models.py:209` | Relink action; identify files by content |
| Medium | Antivirus or OneDrive briefly locking a file fails the save or discards a finished package | `core/fileutil.py:71`, `core/publication.py:225` | Retry with back-off; sweep stray temporary files |
| Medium | An unreadable settings file silently becomes defaults and is then overwritten | `core/settings.py:138` | Tell missing from unreadable; keep a backup |
| Medium | Old recovery drafts are reported at every start and never expire | `core/repository.py:299` | Resolve or age them out |
| Medium | Undo, Keep and Change jump the transcript to the top and drop keyboard focus | `ui/transcript_review.py:796` | Update in place |
| Medium | Ctrl+Z and Ctrl+Y probably do nothing inside the transcript (needs a Windows check) | `ui/transcript_review.py:296` | Handle the keys in the editor |
| Medium | Settings changes apply at once and Esc does not cancel them; opening Settings hashes the whole speech model | `ui/setup_dialog.py:66` | Edit a copy; verify on request |
| Medium | Closing during a render says Closing when… and then never closes | `ui/main_window.py:719` | Close when the work ends |
| Low | Captions are not split by length, and Explorer adding `desktop.ini` makes a package fail its check | `core/publication.py:100` | Split long captions; ignore system files |
| Low | Copying or restoring a project folder marks everything as needing processing | `core/checkpoints.py:54` | Fall back to size and hash |
| Low | An older build opening a newer library drops fields it does not know | `core/models.py:276` | Keep unknown fields |

**Already solid, and to be kept.** Atomic writes, numbered revisions with conflict detection, resumable checkpoints, never writing over the original recording, never replacing text a person edited, and packages that are checked and never overwritten.

## Security

There is no live exploit, and no secrets are in the repository or its history. The real exposure is that nothing shipped is signed and the settings that decide what to trust sit in folders any program running as the user can change. The update feed is not switched on yet, so the update findings are design issues to fix before it is.

| Severity | Finding | Where | Fix in the rebuild |
| --- | --- | --- | --- |
| High | The app, launcher and installer are unsigned, and the launcher's checksum sits inside the same file, so it catches a broken download but not tampering | `installer/launcher/Launcher.cs:268`, `tools/build_exe.py:199` | Code-sign everything; verify a signature made with a built-in public key before unpacking |
| High | The launcher runs whatever is in the unpack folder without checking it again | `Launcher.cs:109` | One signed program file, or verify a signed file list at each start |
| High | The update trust settings and `ffmpeg.exe` are read from a user-writable folder with no check | `installer/SermonStudio.iss:19`, `ui/updates_dialog.py:19`, `core/ffmpeg.py:46` | Build trust keys into the program; check FFmpeg's hash before each run |
| Medium | If the bundled FFmpeg is missing, the app runs one found in the current folder, a WinGet folder or PATH | `core/ffmpeg.py:57` | Bundled copy only; stop with a clear message otherwise |
| Medium | Any file, including one dropped in a watched folder, reaches a full FFmpeg with no format or protocol limits | `core/ffmpeg.py:122`, `core/ingestion.py:190` | Allow only file input, limit formats, run FFmpeg in a restricted process |
| Medium | Speech models are accepted as downloaded, with no pinned version or hash; model packs are unsigned | `core/transcriber.py:141`, `core/model_pack.py:58` | Built-in hash per model file; signed packs |
| Medium | Install FFmpeg runs an unpinned third-party package and accepts its terms automatically | `ui/setup_dialog.py:102` | Remove; ship the vetted copy only |
| Medium | Update checks call PowerShell found through environment settings, which a local attacker can redirect | `core/updates.py:39` | Verify signatures inside the program |
| Medium | A verified installer waits in a user-writable folder to be double-clicked later, and can be swapped | `core/updates.py:166`, `ui/updates_dialog.py:186` | Hold the file locked, re-verify, start it directly |
| Medium | Dependencies are pinned by version, not by hash | `requirements.txt` | `Cargo.lock` with `cargo-deny` and `cargo-vet` |
| Low | An older signed update can be replayed: the counter is in a deletable file and expiry has no limit | `core/updates.py:100` | Minimum version built in; cap lifetime |
| Low | The publisher is pinned by one certificate's fingerprint, so renewal breaks updates | `core/updates.py:205` | Pin the key, with a signed rotation path |
| Low | The WordPress password is saved even when Remember is not ticked | `ui/publishing_dialog.py:116` | Keep in memory unless asked; use Windows Credential Manager |
| Low | Preparing an update copies the whole library into a cache and never removes it | `ui/updates_dialog.py:169` | Keep one dated backup in a visible place |
| Low | The licence viewer opens links of any kind from third-party text | `ui/license_dialog.py:27` | Web links only |
| Low | Test switches ship in the released program | `run_app.py:6`, `Launcher.cs:41` | Compile them out of release builds |
| Low | If a folder named `output` exists where the app starts, files are written there | `core/settings.py:63` | Configured path only |
| Low | Build tools are found through environment settings, and the FFmpeg download is a moving latest file | `tools/build_exe.py:63`, `tools/vendor_ffmpeg.py:21` | Pinned hashes and fixed tool paths |

**Done well, and to be carried over unchanged.** All database queries use parameters. Model packs are unpacked against an exact list of allowed file names. Update files are checked for signature, expiry, host and size while downloading, and nothing is checked or installed automatically. WordPress is HTTPS only, refuses redirects and sends a draft only. Support reports leave out paths, titles and transcripts unless the person opts in. Word and PDF output is escaped.

## UX and accessibility

The biggest UX problem is that the app tells people they can keep working while it processes, then locks every other page until it finishes. The biggest accessibility problem is that no one has ever run it with a screen reader.

### UX

| Problem as the volunteer meets it | Where | New design |
| --- | --- | --- |
| Everything is blocked while any recording processes | `application/state.py:50` | Processing runs in the background; any other sermon stays fully usable |
| Two long waits with no time remaining, and estimates that disagree (a quarter of the length, or 10 to 20 minutes) | `ui/recordings_list.py:56`, `ui/import_sheet.py:293` | One progress line with minutes left, a taskbar bar and a notification when done |
| 16 dialogs and 50 message boxes; import to published takes at least 10 clicks, 3 windows and 2 waits | across `ui/` | One window; tools open beside the work; messages become inline notes and toasts |
| Three different step counts: 3 in the sidebar, 5 in the detail pane, Step 2 of 3 in the transcript | `ui/shell.py:180`, `ui/recording_detail.py:87` | One model everywhere: Boundaries, Transcript, Publish |
| Find, replace, redo, spelling, versions and zoom are hidden in collapsed panels; no Ctrl+F | `ui/transcript_review.py:395`, `ui/cut_review.py:153` | Visible toolbar, Ctrl+F, and a command palette on Ctrl+K |
| Reasons for a blocked action flash in the status bar and vanish | `ui/main_window.py:453` | The reason stays beside the control |
| Dates are asked three ways: month/day/year, `2026-10-25`, and 25 October 2026 | `ui/import_sheet.py:251`, `ui/metadata_dialog.py:39` | One date picker, read from the file name |
| Dropping files skips the details sheet and leaves untitled rows | `ui/queue_view.py:420` | Every import path shows the same one-step sheet |
| Three save indicators with different words | `ui/shell.py:308`, `ui/transcript_review.py:338` | One: All changes saved |
| Creating files shows a text-only window with no progress | `ui/publication_panel.py:36` | Progress in place, with the current file |
| Process N recordings includes rows hidden by the filter | `ui/queue_view.py:274` | Acts only on what is shown, and says how many |
| Spell check is a message box of 10 words | `ui/transcript_review.py:1173` | Underlines in the text with suggestions |
| Setup shows raw choices such as CPU / int8 | `ui/setup_dialog.py:392` | Faster, Balanced, Most accurate; details behind Advanced |
| View progress opens Publish | `ui/recording_detail.py:199` | Opens the progress view |
| A clicked main button turns pale and stops looking like the main action | `ui/theme.py:116` | Focus ring drawn outside the button |
| Too much fixed chrome for a 768-pixel-high laptop: menu bar, toolbar, step heading, player, approval card, status bar | `ui/main_window.py:51` | Two fixed bars only: the sermon header and the player |

### Accessibility

| Problem | Where | New design |
| --- | --- | --- |
| Never tested with Narrator or NVDA | `docs/REVIEW_AND_ACCESSIBILITY.md` | A scripted screen-reader pass is a release gate |
| Close-up waveforms are mouse only | `ui/waveform.py:465` | Each word near a boundary is a button |
| The waveform has no value a screen reader can read; handle positions are announced in milliseconds | `ui/waveform.py:113` | Handles are sliders that say 38 minutes 40 seconds, with a table of the service parts beside them |
| Finishing and failing are not announced | `ui/recordings_list.py:361` | Live announcements and a Windows notification |
| No keys for play, pause or seek | `ui/player.py` | Ctrl+Space, Ctrl+Left and Ctrl+Right, usable while typing |
| Nine contrast failures in the light theme: field borders 2.2:1, card borders 1.3:1, the yellow handles 1.7:1, the unplayed waveform 1.7:1 | `ui/design.py`, `ui/theme.py:132` | Control borders at 3:1 or more, text at 4.5:1 or more, checked by a test |
| Parts of the service are shown by colour alone | `ui/cut_review.py:126` | Colour plus a name in the legend and the table |
| Text size stops at 130% and ignores the Windows text-size setting | `ui/theme.py:333` | Follows Windows, plus 100, 115 and 130% in the app |
| Windows high contrast is replaced by a fixed black and yellow palette | `ui/theme.py:280` | Uses the person's own system colours |
| Small targets: 20 to 28 pixel buttons and links | `ui/theme.py:108` | 32 pixels minimum, 38 for main actions |
| Margin times are painted and cannot be reached or clicked | `ui/transcript_review.py:123` | Each time is a button that plays from there |
| Help says focus is a yellow outline; it is blue | `help/topics/keyboard.md` | Help text generated from the same tokens as the app |

## Feature gaps and additions

Twenty expected features are missing; eight belong in the first rebuilt release because they change the weekly job. All were confirmed absent by searching the code.

| Priority | Addition | Why it matters |
| --- | --- | --- |
| First release | MP3 audio export | Packages hold WAV only, and podcast and website hosts need MP3 |
| First release | Time remaining, taskbar progress and a done notification | The wait is 10 to 20 minutes and people walk away |
| First release | Work on one sermon while another processes | Removes the largest lock in the app |
| First release | Click a word to play from it, with word-level highlighting during playback | The fastest way to correct a transcript |
| First release | Unsure words underlined, not only whole lines | Shows exactly where to listen |
| First release | Undo for removal, and a Recently removed list | Removal is instant and permanent today |
| First release | Play, pause and seek keys, and 0.75× speed | Needed to correct while typing |
| First release | Ctrl+F, an Edit menu and a command palette | Core tools are hidden today |
| Second release | Language choice per recording | Recognition is fixed to English with no setting |
| Second release | Graphics-card use picked automatically, and one recognition pass, not two | Roughly halves the wait before any hardware gain |
| Second release | Inline spelling with suggestions | Replaces a message box of 10 words |
| Second release | Chapter times for YouTube and podcasts, and a short summary | Saves retyping after every publish |
| Second release | Search every transcript from the main window and jump to the line | Search only filters rows today |
| Second release | Whole-library backup and restore, with a schedule | Backup is per recording and leaves out audio |
| Second release | We restored your work screen after a crash | Nothing handles a crash today |
| Second release | First-run tour with a sample recording | Only a setup window exists |
| Later | Batch details and batch publish | For churches catching up on a backlog |
| Later | Sort and group options in the library | Order is fixed today |
| Later | Signed automatic updates with release notes | Updates are manual and not switched on |
| Later | Podcast feed file and custom shortcuts | Useful, not weekly |

Detection of the sermon and of Bible references is English-only by design (`core/detector.py:39`, `core/bibleref.py`). Other languages will get recognition first, and boundary detection that falls back to speech and music patterns.

## New design direction

The new direction is one window, one sermon, one next step. Open the prototype and click through it: [Sermon Studio Prototype](https://claude.ai/artifact/Hha84gZGFCMfujsbbqskww). It works in light and dark, at 100 to 130% text, with a keyboard, and down to phone width.

| Today | Proposed |
| --- | --- |
| Menu bar, sidebar, toolbar, status bar and 16 dialogs | A library sidebar, the open sermon, and a player that never moves |
| Three step models | Three tabs with ticks: Boundaries, Transcript, Publish |
| The app locks while processing | An activity button shows what is running; everything else stays usable |
| A three-step import wizard | One sheet, with the date and preacher already filled in |
| Tools in collapsed panels and separate windows | A toolbar, Ctrl+F, and Ctrl+K to search sermons and commands |
| Passages checked through Show, Keep, Change | Listen, a one-press suggested fix, Keep, Change, and Undo on each card |
| Message boxes | Notes in the page, and toasts with Undo |
| Fixed black and yellow high contrast | The person's Windows contrast colours, plus a Higher contrast switch |

**What to try in the prototype.**

1. In the library, watch Midweek service count down its minutes, then open The widow's offering.
2. Drag a boundary handle, or focus it and press the arrow keys. Select a word in a close-up to move the boundary there.
3. Approve, then press play in the transcript. The spoken word is marked in amber and the page follows.
4. In Passages to check, press Use "There is therefore", then Keep on another, then Undo.
5. Press Ctrl+F, then Ctrl+K.
6. In Publish, pick Podcast, change the folder name to include a slash, then create the files.
7. In Settings, switch theme and text size.

**One look.** The direction is Studio: a cool, native-Windows look in Segoe UI, with blue for the one action to press and amber only to mean you are here (the playhead and the word being spoken). The Lamplight alternative was dropped on 28 November 2026.

**Limits of the prototype.** It plays no real audio, the transcript is nine sample paragraphs, and specialist tools (speakers, names and words, versions, line timings) are named but not drawn. Their designs come in Phase 3.

## Target architecture

The rebuild is a Rust core that owns all state and work, with an interface that only draws. Nothing slow can run on the interface thread, because the interface has no access to files, the database or FFmpeg.

(Architecture diagram: see section 3 of [../PLAN.md](../PLAN.md).)

The interface sends commands and receives small changes, such as one edited line or one progress number, never a whole project.

| Part | Choice | Why |
| --- | --- | --- |
| Shell | Tauri 2 on WebView2 | The prototype's HTML and CSS carry straight into the product; WebView2 has mature screen-reader, text-input and high-contrast support; one small signed program file |
| Transcript editor | Web editor with a virtualised list of lines | Only visible lines exist, so a 1,500-line sermon costs the same as a 50-line one |
| Storage | SQLite through `rusqlite`, one row per line and per section, written by a background thread | A keystroke saves one row in under a millisecond, not the whole project three times |
| History | Small change records, capped | Replaces 100 full copies for undo and 20 full copies for recovery |
| Speech | `whisper.cpp` through `whisper-rs`, kept loaded, with graphics-card use when present | One pass, not two; decided by the benchmark in Phase 1 |
| Audio | The same vetted FFmpeg, run in a restricted process with a watchdog | Keeps the licence review already done; Stop always works |
| Waveform | Peaks at several zoom levels, computed during the one decode, drawn on a canvas | Dragging a handle redraws from cached bars |
| Documents | `docx-rs` for Word, a Rust PDF library for PDF | No Qt dependency |
| Secrets | Windows Credential Manager | Replaces a file any program can read |
| Updates | Signature check inside the program, with built-in keys | Replaces PowerShell and user-writable trust settings |

**Why not a pure-Rust interface toolkit.** Slint, egui and Iced draw fast, but none yet matches a web view for rich text editing, input methods, spelling and screen readers. The transcript editor is the heart of this app, and that is where those toolkits are weakest.

**Speech engine risk.** Today's engine is CTranslate2. Changing to `whisper.cpp` can change the words recognised. Phase 1 runs both on ten real services and compares accuracy and speed; if `whisper.cpp` is worse, the rebuild keeps CTranslate2 behind the same interface. My knowledge of current graphics-card support in these libraries may be out of date, so the benchmark decides, not this document.

## No-regression strategy

No regression is enforced three ways: the old app's outputs become the tests for the new one, existing libraries open unchanged, and every feature of 1.1.1 is on a checklist that must reach 100% before release.

**1. Golden tests from the current app.** Before any Rust is written, the Python core is run on a fixed set of recordings and its outputs are saved: boundary proposals, transcripts, SRT, VTT, text files, Word and PDF text, manifests and checksums. The Rust core must produce the same files. Where a fix changes output on purpose, such as the chunk-join bug, the difference is listed and approved one by one.

**2. Existing data keeps working.** The new app reads a 1.1.1 library and its project folders as they are, converts once, and keeps a dated backup first.

| Format | Rule | Source |
| --- | --- | --- |
| `library.sqlite3` at schema version 2 | Read and migrate; refuse newer versions; back up before converting | `core/repository.py:86` |
| `job_manifest.json` in each project folder | Read; keep writing a compatible copy | `core/models.py:246` |
| Canonical JSON and its SHA-256 | Reproduced byte for byte, or existing hashes stop matching | `core/checkpoints.py:13` |
| Recovery drafts `pending-*.json` | Replayed on first start | `core/repository.py:299` |
| Project folder layout and file names | Unchanged | `core/models.py:178` |
| Stage receipts and 5-minute chunk records | Honoured, so finished work is not redone | `core/checkpoints.py:67`, `core/chunks.py:20` |
| Text, SRT and VTT formats | Unchanged | `core/exporters.py`, `core/timeutil.py:52` |
| Publication package and its `SS-XXXX-XXXX` reference | Unchanged; old packages still verify | `core/publication.py:126` |
| Backup files | Restore in the new app | `core/repository.py:412` |
| Settings, watched folders, names and words lists | Carried over | `core/settings.py:70` |

**3. The feature checklist.** The UX review produced a full inventory of 1.1.1: every screen, option, recording state and keyboard shortcut. It becomes a tracked list where each line is marked kept, changed on purpose, or dropped with a reason. Planned drops so far: the Install FFmpeg button and the raw CPU / int8 choices, both replaced by something safer or simpler.

**Safety rules that carry over as tests.** Never write to the original recording. Never replace text a person edited. Recognition never goes online. The words as first recognised are always kept. A package is never overwritten.

**Running both side by side.** The new app installs beside 1.1.1 with its own data folder and imports a copy of the library. Volunteers can go back at any point until the new app has published several real sermons cleanly.

## Delivery plan

The rebuild runs in five phases in a new repository, yomiade1/sermon-studio, and each phase ends at a gate that must pass before the next begins. Three urgent fixes to the current app run as a separate small track. The full plan, with work packages for each phase, is in docs/PLAN.md in that repository.

(Roadmap: see section 9 of [../PLAN.md](../PLAN.md).)

The diamonds are the gates. No dates are set yet; they depend on who builds it.

| Phase | Delivers | Gate |
| --- | --- | --- |
| 1 Foundation | Workspace and CI, golden files from 1.1.1, speech-engine benchmark, core types, store with import of 1.1.1 libraries, design system, app shell | A 1.1.1 library imports with nothing lost; the window opens in under 1 second; engine chosen |
| 2 Engine and library | FFmpeg helper, one-pass recognition, pipeline, job queue, library, search, import, activity, settings | You can edit one sermon while another processes; boundary proposals match the old app |
| 3 Review | Player, boundaries, transcript editor, passages, speakers, names and words, line timings | Speed budgets below are met on a 90-minute service |
| 4 Publish and trust | Exporters, packages, MP3 and chapters, sound, WordPress, archive, folders, backup, signed installer and updates | Exports match the old app; every security finding closed or accepted in writing |
| 5 Hardening and release | Help centre, onboarding, crash recovery, Narrator and NVDA passes, performance at scale, side-by-side trial | Feature checklist at 100%; no open critical or high defect |

### Speed budgets

These are the numbers that define responsive. Each becomes an automated test on a mid-range laptop with a 90-minute service and a library of 1,000 recordings.

| Action | Budget | Today |
| --- | --- | --- |
| Window visible after launch | under 1 second | grows with library size |
| Keystroke to screen in the transcript | under 16 ms | about 60 ms at 1,500 lines, with hitches at each pause |
| Save after an edit | under 5 ms, never on the interface thread | about 100 ms after 1.1.1, on the interface thread |
| Dragging a boundary | 60 frames a second | three uncached repaints per mouse move |
| Opening a sermon | under 200 ms | full rebuild on each visit |
| Library search per keystroke | under 30 ms | re-reads every transcript |
| Interface stall at any time | never over 50 ms | seconds during hashing and publishing |

The Today column comes from reading the code and the release notes, not from measurement. Phase 1 measures it properly.

### Risks

| Risk | Response |
| --- | --- |
| A full rebuild takes longer than fixing the Python app | The urgent-fix track repairs the worst defects now; each phase ends in something that runs |
| A different speech engine changes the words recognised | Benchmark first; keep CTranslate2 if it wins |
| Accessibility work is lost in the move | Web standards give more than Qt did; the screen-reader pass is a release gate |
| WebView2 is missing on an old Windows 10 computer | The installer carries the fixed-version runtime |
| Hidden behaviour in 12,000 lines of Python is missed | Golden files and the feature checklist; the existing test suite is ported as specifications |
| Code signing needs a certificate and a publisher identity | Start the purchase during Phase 1; it gates Phase 4 |

### Decisions needed from you

- [x] Approve the direction: Rust core with a Tauri and WebView2 interface (decided)
- [x] Default look: Studio (decided)
- [ ] Approve the three urgent fixes to 1.1.x now
- [ ] Confirm the first-release additions, especially MP3 export and language choice
- [ ] Name ten real services for the benchmark and golden files
- [ ] Decide who holds the code-signing certificate
