# Deliberate differences from 1.1.1

Each entry says what 1.1.1 does, what the rebuild does, why, and whether any stored data (manifests, fingerprints, packages, folder names already on disk) is affected. An entry is **PROPOSED** until the owner approves it; approved entries say so in their heading.

## P1-04 Core types and canonical JSON

Canonical JSON and fingerprints have no differences: all 216 entries in `fingerprints.json` are reproduced from the stored files, every expressible case in `common/canonical_json_cases.json` matches byte for byte, and every golden JSON file is written back byte for byte in the 1.1.1 indented form. All 8,643 cases in `common/timeutil_cases.json` pass.

### 1. Safe names never produce a Windows device name: APPROVED by the owner, 2026-11-29

- **1.1.1** (`core/fileutil.py` `safe_name`) adds `_` before `CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9` and `LPT1`-`LPT9`, alone or with an extension. It checks before cutting the name to length, and it misses `CONIN$`, `CONOUT$`, `COM0`, `LPT0`, the superscript forms `COM¹`-`COM³` and `LPT¹`-`LPT³`, and a device name with spaces before the extension (`PRN .mp3`). Windows documents all of these as reserved.
- **Rebuild** (`ss_core::names::safe_name`) also adds `_` for those names, and checks again after cutting to length.
- **Golden cases that differ (14 of 235):** `COM0` (80, 10, 3, 1 → `_COM0`, `_COM0`, `_CO`, `_`), `PRN .mp3` (→ `_PRN .mp3`, `_PRN .mp3`, `_PR`, `_`), `CONIN$` (→ `_CONIN$`, `_CONIN$`, `_CO`, `_`), `AUX_1` at length 3 (1.1.1 gives `AUX`, rebuild `_AU`) and `nul\0char` at length 3 (1.1.1 gives `nul`, rebuild `_nu`). Pinned in `crates/ss-core/tests/golden_names.rs`.
- **Why:** a folder or file named after a device cannot be created or opened normally on Windows, so the import or export would fail.
- **Stored data:** none. Only new names change; the importer reads existing folder paths from 1.1.1 data and never recomputes them. `job_folder_name` gives the same result on every golden case, because `<stem>_<ext>` has no dot after the stem.

### 2. Escaped lone surrogates are refused when reading JSON: APPROVED by the owner, 2026-11-29

- **1.1.1:** `json.loads` reads `"\ud800"` as a one-character string; `canonical_json` then succeeds and `fingerprint` fails ("surrogates not allowed").
- **Rebuild:** `ss_core::json::parse` refuses the text with a "damaged file" error, since a Rust string cannot hold half of a character pair.
- **Why and stored data:** none affected. 1.1.1 writes files and SQLite rows as UTF-8, which cannot hold a lone surrogate, so no 1.1.1 file or row contains one. Golden case `lone surrogate` is checked as a refusal.

### 3. Non-text map keys are sorted as text: APPROVED by the owner, 2026-11-29

- **1.1.1:** `json.dumps(sort_keys=True)` sorts keys by their Python value before turning them into text (`{10: …, 9: …}` gives `"9"` first), and raises on mixed key types.
- **Rebuild:** keys from typed Rust maps are turned into text the way Python writes them (`1` → `"1"`, `1.0` → `"1.0"`, `True` → `"true"`), then sorted as text. A Rust map has one key type, so the mixed-type case cannot arise (golden case `mixed key types fail to sort` is not expressible).
- **Stored data:** none. Every key read from a 1.1.1 file is already text. Only Rust code that fingerprints a map with number keys would see the difference; none exists yet.

### 4. Very large or unusual typed times give a plain message: APPROVED by the owner, 2026-11-29

- **1.1.1:** `to_seconds` and `parse_time` use Python's `int()` and `float()`, which have no size limit (and refuse more than 4,300 digits), and accept any character `str.isdigit()` accepts in the fraction, failing later with Python's own message for characters such as `²`.
- **Rebuild:** accepts the same forms (a leading `+`, spaces around parts, `_` between digits, decimal digits from any script, frozen at Unicode 14.0 as in Python 3.11). A total beyond 64 bits of seconds gives "That time is too long"; a fraction with a non-decimal digit gives "Use numbers only, like 00:32:10".
- **Stored data:** none. Messages only; every golden case gives the 1.1.1 message.

### 5. Times are whole milliseconds, so display rounding can differ by one: APPROVED by the owner, 2026-11-29

- **1.1.1** formats float seconds directly: `timestamp` and `clock` cut the fraction off and `human_duration` rounds half to even.
- **Rebuild** stores every time as whole milliseconds (`docs/PLAN.md` section 3.4), converting a 1.1.1 float with `round(seconds * 1000)` as `srt_timestamp` does. Formatting from milliseconds then differs from formatting the float in two narrow cases: a time within half a millisecond below a whole second (`2.9999999999999996` shows `00:00:03`, 1.1.1 `00:00:02`), and a duration within half a millisecond of a half second (`3.4996` shows `4 sec`, 1.1.1 `3 sec`). SRT times are identical, and for every whole-millisecond time all four formatters agree with 1.1.1 (property-tested).
- **Why:** row-level saves in milliseconds are a plan decision; the float formatters stay in `ss_core::time::legacy` for any output that must match 1.1.1 byte for byte.
- **Stored data:** none. This can only change `[HH:MM:SS]` lines in newly exported files and durations on screen. The exporter package decides which formatter it uses.

### 6. A long sermon detail names its field: APPROVED by the owner, 2026-11-29

- **1.1.1** says "Title, church, and preacher must each be 200 characters or fewer." for any of six fields, including passage, series and topics.
- **Rebuild** says "The passage must be 200 characters or fewer." (with the field that is too long). The date message is unchanged.
- **Stored data:** none. Message only.

## P1-05 Store and legacy import

Exported manifests and settings have no differences: each fixture library in `fixtures/legacy/` imports and exports back to the same canonical fingerprint. The two entries below are differences in behaviour, not in output.

### 1. Importing writes nothing and does not raise revision numbers: APPROVED by the owner, 2026-11-29

- **1.1.1:** at start-up, `restore()` repairs mirrors, writes `damaged-*` and `mirror-*` files, re-saves recovered projects with a higher revision and runs `migrate_cut_audio`.
- **Rebuild:** the importer applies the same recovery rules to copies, writes nothing into the 1.1.1 library or project folders, and keeps the revision numbers it found.
- **Why:** legacy data is read-only (CLAUDE.md), and the person may still open the library in 1.1.1.
- **Stored data:** none in 1.1.1's files. If 1.1.1 itself is started again on the same library, it does its own repair as before.

### 2. Unknown fields are kept: APPROVED by the owner, 2026-11-29

- **1.1.1:** `Job.from_dict` drops members it does not know.
- **Rebuild:** unknown members are kept and written back on export.
- **Why:** nothing written by a newer or patched 1.1.x is lost.
- **Stored data:** an export can contain members 1.1.1 would have dropped; 1.1.1 ignores them when reading.

## P2-01 FFmpeg helper and P2-02 working audio

The working audio has no differences on the golden recordings: with the FFmpeg build the goldens were captured with, `full_service.mp3`, `waveform_peaks.npy`, the source SHA-256 and the probed durations of all four fixtures equal the 1.1.1 receipts and files byte for byte (`crates/ss-media/tests/decode.rs`). The rebuild makes `full_service.mp3` and its peaks in one FFmpeg run, decoding the MP3 as it is written (FFmpeg's loopback decoder), so the peaks are those of the MP3, as in 1.1.1. The entries below change what happens with recordings unlike the fixtures.

### 1. One audio stream for every step: APPROVED by the owner, 2026-11-29

- **1.1.1** made the review audio with FFmpeg's automatic choice of audio stream (`core/ffmpeg.py:223`: a stream marked as the default first, then the one with the most channels), but cut the published audio from the first audio stream, `-map 0:a:0` (`core/mastering.py:76`).
- **Rebuild:** the probe makes FFmpeg's automatic choice once (default first, then most channels, then the earliest), and every step, the published audio included, maps that stream by its index (`ss_media::ffmpeg::MediaInfo::map`).
- **Why:** in a video with two audio tracks, 1.1.1 could transcribe one track and publish the other.
- **Stored data:** none for a recording with one audio stream (every fixture), and the review audio is the one 1.1.1 made. What changes is the published audio of a recording with several tracks where the chosen one is not the first: it now comes from the track the transcript was made from. Existing packages are never rewritten.

### 2. One timeline: late audio is padded with silence: APPROVED by the owner, 2026-11-29

- **1.1.1** started the review audio at the audio stream's first sample, while `-ss` on the original counts from the file's start time, so in a video whose sound starts after its picture, the transcript's times and the published cut disagreed by that gap.
- **Rebuild:** the review audio is resampled with `aresample=async=1:first_pts=0`: silence is added at the start when the audio begins after the file does, and gaps of more than 0.1 s in the audio's own timestamps are filled with silence (overlaps trimmed), so a sample's position is its time on the clock `-ss` uses.
- **Why:** boundaries chosen on the waveform must cut the original at the same moment.
- **Stored data:** none for a recording whose audio starts with the file and has no gaps (every fixture; the MP3 is byte for byte 1.1.1's). Otherwise a new `full_service.mp3` is longer by the padding than 1.1.1's would be; an imported project keeps its existing one.

### 3. Only the 1.1.1 containers are opened, whatever the file is called: APPROVED by the owner, 2026-11-29

- **1.1.1** accepted a file by its extension (`core/fileutil.py` `SUPPORTED`) and then let FFmpeg open it as whatever its content said, through any protocol.
- **Rebuild:** every FFmpeg and ffprobe input carries `-protocol_whitelist file,pipe` and `-format_whitelist mp3,mov,wav,flac,matroska`, and the probe refuses any other container. A playlist, concat list or other container renamed `.mp4` is refused with "Sermon Studio cannot read this kind of file", and so is, for example, raw AAC renamed `.m4a`.
- **Why:** PLAN section 5, item 4: a crafted file must not make FFmpeg read other files or the network.
- **Stored data:** none. A file 1.1.1 accepted only because FFmpeg guessed past its extension now needs converting first.

### 4. A recording with no container length uses its audio stream's length: APPROVED by the owner, 2026-11-29

- **1.1.1** (`probe_duration`) asked ffprobe for the container's duration and, failing that, read `Duration:` from FFmpeg's console output.
- **Rebuild:** uses the container's duration, as 1.1.1 does, and, failing that, the chosen audio stream's duration from the same ffprobe run; FFmpeg's console text is not parsed. After the working audio is made, its sample count gives the length every later step uses (`WorkingAudio::duration`).
- **Stored data:** none when ffprobe reports a container duration (every fixture: `probe.json` durations are equal).

## P2-04 Text analysis

Bible references, cues, section labels and proposals have no other differences. All four fixtures give `service_cues.json`, `section_labels.json`, `proposals.json` and `bible_references.json` byte for byte, all 44 references in `common/bibleref_cases.json` match, and so does every case in `common/text_analysis_cases.json` except those named below. Python's `re` classes (`\w`, `\d`, `\s`, case folding) are reproduced exactly, from tables checked against `common/python_text_classes.json`, and the arithmetic (floor division, `round(x, 2)`, `:.0f` and `:.3f`, sort ties) follows Python's.

### 1. A proposal never ends after the recording: APPROVED by the owner, 2026-11-29

- **1.1.1** (`core/detector.py` `propose`) replaces the recording's length with the last line's end when that is later, and measures windows, cue searches and the end of each proposal against it. A line the recogniser times past the end of the recording (or a line that starts after it) gives a proposal, and the first cut, that ends after the recording; `SermonCut.validate_bounds` and `approve_boundaries` then refuse it with no reason shown (`core/pipeline.py:269`, `application/controller.py:420`; review item "A sermon that runs to the end of the recording cannot be approved"). Rounding the end to 0.01 s can also carry it past a length that is not a whole hundredth.
- **Rebuild** (`ss_pipeline::detector::propose`) takes the recording's length as the one authority: windows and cue searches use it, the run end is clamped to it, and the end is rounded and then clamped, so `end <= duration` always holds. A candidate that would not start before the end is dropped, and with no known length (zero, negative, not a number) nothing is proposed. Lines whose times are not numbers are left out (1.1.1's results with such lines depend on how its sort treats NaN).
- **Golden cases that differ (3 of 33 services in `common/text_analysis_cases.json`):** "last line ends after the recording" (1.1.1 ends at 1357.2 in a 1354.2 s recording; the rebuild at 1354.2), "float drift, ties and unsorted lines" (1.1.1 ends at 1395.84 in a 1395.835714… s recording; the rebuild at the length), and "a line starts after the recording ends" (1.1.1 ends at 1358.2 and takes "Go in peace.", heard after the end, as its end cue; the rebuild ends at 1354.2 and its last cue inside the recording is "Amen."). Pinned in `crates/ss-pipeline/tests/golden_text_analysis.rs`.
- **Why:** a suggestion the person cannot approve, with no reason given, is the bug the plan asks P2-04 to fix (PLAN, phase 2).
- **Stored data:** none rewritten. Proposals 1.1.1 stored stay as they are; only new proposals differ, and only for recordings whose lines run past their end.

### 2. Spellings that stop 1.1.1 name the book: APPROVED by the owner, 2026-11-29

- **1.1.1** (`core/bibleref.py`) matches "Pſalm 23", "İsaiah 40" and "Phılippians 4:13" (Python's IGNORECASE folds `ſ`, `İ` and `ı` to ASCII letters), then looks the book up by `str.lower()`, finds nothing and raises `StopIteration`. The error stops `find_cues`, `propose` and the whole service analysis for that recording.
- **Rebuild** (`ss_pipeline::bibleref::find_references`) names the book the pattern matched ("Psalm 23", "Isaiah 40", "Philippians 4:13").
- **Golden cases that differ (24 of 499 references and 7 of 573 cue lines in `common/text_analysis_cases.json`):** every case that holds an error: references with one of those spellings, and the cue lines that contain them (each case says `"error": "StopIteration"`). The test checks that each holds `ſ`, `İ` or `ı`.
- **Why:** one unusual letter in a transcript should not stop a recording from being processed.
- **Stored data:** none. 1.1.1 could not store a result for such a recording.

## P2-05 Pipeline and checkpoints

Receipts keep 1.1.1's shape, key names and fingerprints: every `input_fingerprint`, chunk `digest`, and the `service/transcript` and `service/proposals` data fingerprints in the golden manifests are reproduced from the same values, and 1.1.1's own chunk records for all four fixtures join to its `service_segments.json` line for line (`crates/ss-pipeline/tests/service.rs`). The entries below change what new processing does.

### 1. Chunks end at silences and are joined by word times: APPROVED by the owner, 2026-11-30

- **1.1.1** (`core/chunks.py:37-81`, `timing-ownership-v1`) cuts chunks at exactly every 300 s, keeps each recognised line whose midpoint falls in its chunk, and folds a line that overlaps the one before it by removing the longest run of repeated words. Words are lost or doubled where chunks meet (`docs/reference/ENGINE_DECISION.md`, section 1: 11 to 12 runs of 3 or more words on the benchmark, up to 19 words).
- **Rebuild** (`ss_pipeline::chunks`, `word-time-join-v1`) ends each chunk at the quietest half second within 20 s of the five-minute mark (from the waveform peaks), recognises it with 5 s of each neighbour as before, and places the join at the longest pause between the earlier chunk's words in the overlap, at least 1 s from its edges. Each word is kept by the chunk on its side of the join, by its midpoint. Nothing is merged by text, so a phrase said twice is kept twice. Chunk records hold every word's start, end and probability.
- **Why:** the join bug is in the rule, not the engine (ENGINE_DECISION, section 4.2). On the golden fixtures, with every chunk's lines split and timed differently and words cut by a window's edge garbled, no word is lost or doubled.
- **Stored data:** a new `service/chunks` (and `<cut>/chunks`) record has `"algorithm": "word-time-join-v1"`, its own `identity`, `inputs`, and chunks with `start_ms`, `end_ms`, `window_ms` and `segments` with `words`. 1.1.1 finds the identity differs and starts that stage again if it is reopened there; it never misreads the record. 1.1.1 records already on disk are not rewritten until the rebuild continues that stage (entry 3).

### 2. The sermon is the service's words, not a second recognition: APPROVED by the owner, 2026-11-30

- **1.1.1** (`core/pipeline.py:415-538`, `process_cut_transcription`) cuts `sermon.mp3` and recognises it again from the start (a second pass over the sermon).
- **Rebuild** (`ss_pipeline::stages::sermon_transcript`) takes the words the service recognition heard inside the approved bounds, by each word's midpoint, with cue and word times from the cut start as 1.1.1 stores them. Nothing is recognised again (PLAN section 8: one pass over the service, no second pass for the sermon). Where the service has no word times (it was recognised by 1.1.1), the sermon is recognised in chunks that follow the service's, each hearing 5 s past the bounds; when the bounds move later, a chunk is recognised again only if its new bounds go more than 1 s past what it heard, and otherwise its words are cut to the new bounds.
- **Why:** recognition is the slowest step; the second pass doubled it for the sermon. Hearing past the bounds means the first and last words are not cut in half.
- **Stored data:** `<cut>/transcript` receipts have `inputs` `{algorithm: "sermon-slice-v1", service_chunks, start, end}` (or `"sermon-chunks-v1"` with the audio and recognition), and no artifacts, since there is no second audio file to hash. The text at a sermon's very first and last words can differ from what 1.1.1 would have heard from `sermon.mp3`. Edited text is untouched (invariant 2): an edited cut keeps its text for the same bounds and refuses other bounds, as 1.1.1 does.

### 3. Finished 1.1.1 chunks are kept without 1.1.1's identity: APPROVED by the owner, 2026-11-30

- **1.1.1** reuses a chunk record only when its identity, the fingerprint of the audio, length, bounds, recognition settings, model files and engine versions (`faster-whisper`, `ctranslate2`), matches exactly.
- **Rebuild** cannot make 1.1.1's identity (it has another engine), so it keeps a 1.1.1 `service/chunks` record when the `service/audio` receipt names the same `full_service.mp3` (by SHA-256), every chunk has 1.1.1's 300 s geometry for the working audio's length, and every digest holds; for `<cut>/chunks`, also when the cut's `audio_bounds` equal its bounds. The kept chunks are joined among themselves with 1.1.1's rule, so their lines are 1.1.1's; recognition goes on from the end of the last one, and the next chunk keeps only words after the last kept line.
- **Why:** a project 1.1.1 stopped half-way continues without redoing finished chunks (COMPATIBILITY: "Honour them so finished work is not redone").
- **Stored data:** the continued record keeps the 1.1.1 chunks byte for byte, with `"provenance": "legacy"` added, followed by new chunks. A transcript can hold 1.1.1's lines (no word times) and new words; ENGINE_DECISION section 7, item 6 already says old projects keep their recognised text.

### 4. A finished 1.1.1 service transcript stands whatever its engine settings: APPROVED by the owner, 2026-11-30

- **1.1.1** (`reconcile_processing`) marks `service/transcript` invalid, and recognises the service again, when the recognition settings or engine versions in its receipt differ from the current ones.
- **Rebuild** keeps a `service/transcript` receipt with 1.1.1's `recognition-v1` inputs (or none) when it names the same `full_service.mp3`, its data fingerprint matches the project's lines, and its file is unchanged. Its own receipts (`recognition-whisper-v1`) must match exactly.
- **Why:** every 1.1.1 receipt names `faster-whisper` and `ctranslate2`, which the rebuild never has, so every imported project would be recognised again.
- **Stored data:** none rewritten.

### 5. Recognition receipts leave out the device and thread count: APPROVED by the owner, 2026-11-30

- **1.1.1** (`recognition_inputs`) puts every option, `device`, `compute_type` and `cpu_threads` among them, into the recognition receipt, so changing threads redoes recognition.
- **Rebuild** (`recognition_inputs`) records the model's id and SHA-256 and the settings that change the words (language, beam size, vocabulary prompt, carried context), with `"algorithm": "recognition-whisper-v1"` and `"engine": "whisper.cpp"`.
- **Why:** the graphics-card fall-back to the processor (P2-03) must not throw away finished chunks.
- **Stored data:** new receipts only. 1.1.1 sees the recognition inputs differ from its own, which it would for any rebuild recognition.

### 6. Receipts over times use whole milliseconds: APPROVED by the owner, 2026-11-30

- **1.1.1** fingerprints its float seconds, including drift such as `371.40999999999997`.
- **Rebuild** keeps times as whole milliseconds (P1-04 entry 5), so the `service/transcript` data fingerprint, the `segments` fingerprint in `service/proposals` and the proposals' evidence times are computed from `371.41`. To the millisecond the proposals are 1.1.1's (`proposals_use_the_working_audio_length`).
- **Stored data:** new receipts only. Receipts 1.1.1 wrote are kept and compared with the same values 1.1.1 had.

## P2-06 Job queue

### 1. A continued 1.1.1 project gets a new work folder beside the old one: APPROVED by the owner, 2026-11-30

- **1.1.1** writes every new file into the project's own folder.
- **Rebuild** never writes into a 1.1.1 project folder (legacy data is read-only). The first time an imported 1.1.1 project is processed, it makes a new folder in the output folder (the `output_dir` setting, or the default), named as 1.1.1 names folders with the next free suffix (for example `service-a_flac_2`), and saves it as the project's work folder. 1.1.1's `full_service.mp3` and `waveform_peaks.npy` are copied there so its receipts still hold and its finished chunks are not recognised again.
- **Why:** the importer copies and never modifies a 1.1.1 library, project folder or package.
- **Stored data:** the 1.1.1 folder is unchanged, byte for byte (tested). New files appear only in the new folder.

## P2-09 Activity, settings and details

### 1. Recognition settings are a speed, a device and threads: APPROVED by the owner, 2026-11-30

- **1.1.1** (`core/settings.py`) keeps `model_name` (tiny to medium), `device` and `compute_type` (`cpu`/`int8`, `cuda`/…) and `cpu_threads`, with `beam_size` fixed at 5.
- **Rebuild** keeps the speed as `beam_size` (1 Faster, 5 Balanced, 8 Most accurate; owner, 2026-11-30), keeps `cpu_threads` as 1.1.1 does (0 for as many as suit), and adds `speech_device` (`auto`, `cpu` or `gpu`). 1.1.1's `model_name`, `device` and `compute_type` are left in the library as they were and not read: they described its old engine, and the rebuild has one model (ENGINE_DECISION). Reading a 1.1.1 `beam_size` of 5 gives Balanced; anything from 2 to 7 also reads as Balanced.
- **Why:** the planned change in the parity checklist (Faster, Balanced, Most accurate, with raw choices behind Advanced), and 1.1.1's `device` names CTranslate2 devices the rebuild does not have.
- **Stored data:** settings rows only. A settings file written for 1.1.1 gets `beam_size` 1 or 8 when those speeds are chosen, which 1.1.1 also accepts, and an extra `speech_device` member, which 1.1.1's `AppSettings.from_dict` ignores.

### 2. The usual output folder is saved as empty: APPROVED by the owner, 2026-11-30

- **1.1.1** fills `output_dir` with `Documents\SermonStudio\output` (or a portable folder) whenever it is empty, and saves that path.
- **Rebuild** saves `output_dir` as empty when the person keeps the usual folder, and works the folder out when it is needed; a folder the person chose is saved as its full path.
- **Why:** a library moved to another computer or user keeps using that computer's Documents folder.
- **Stored data:** settings rows only. 1.1.1 reads an empty `output_dir` as its default, as before.

### 3. Opening Settings checks no files' contents: APPROVED by the owner, 2026-11-30

- **1.1.1** (`ReadinessWorker`) verified the speech model's files each time its setup dialog opened.
- **Rebuild** only looks at whether FFmpeg and the speech model are there with the right sizes when Settings opens; **Check the files** hashes them on request, and both are hashed before every use as before (P2-01, P2-03).
- **Why:** the package's acceptance test: opening Settings does no hashing (it takes seconds).
- **Stored data:** none.

### 4. The service date is required in Recording details: APPROVED by the owner, 2026-11-30

- **1.1.1** (`metadata_dialog.py`) lets every detail be empty, the date included.
- **Rebuild** asks for the date of the service before saving the details, as Import does (owner, 2026-11-30).
- **Why:** one rule for the date wherever it is entered.
- **Stored data:** none rewritten. A 1.1.1 project with no date keeps it empty until its details are next saved.

## P3-02 Transcript model

The paragraphs and Readable text of all five golden cuts are reproduced exactly, straight after recognition and after each fixture's review edits, and every edited line has its golden words and times (`crates/ss-transcript/tests/golden.rs`). White space and IGNORECASE follow Python's own tables (`crates/ss-transcript/tests/text_classes.rs`). The entries below are what differs.

### 1. Opening an edited sermon leaves every line as it was: APPROVED by the owner, 2026-11-30

- **1.1.1** (`core/exporters.py` `synchronize_cut_text`, run each time the editor opens a sermon) cleans every line once the sermon has a person's edit, which strips the leading space the recogniser gives each line. Review marks hash the exact line text, so a "Kept as heard" mark made before that reopen is lost, and an approved wording suggestion makes publishing refuse ("Polished presentation changed or its source is stale") (`docs/STATUS.md`, P1-02).
- **Rebuild** (`ss_transcript::Transcript::reconcile_draft`) changes a line only when its words differ from the saved draft; when the draft has the lines' words, nothing changes at all.
- **Golden cases that differ:** `service-a/cut_1/edited/sermon_cues.json`, 71 of 72 lines: the rebuild keeps the leading space of the lines no one edited (1.1.1 stripped it on the scenario's reopen). Words, times, paragraphs and `raw_text` are identical.
- **Why:** the reopen changed text no one edited and broke review marks and publishing.
- **Stored data:** none rewritten. Lines imported from 1.1.1 keep their text as stored. Exports clean each line's white space, so `transcript.txt`, `transcript_timestamped.txt` and `sermon.srt` are unaffected.

### 2. Edits are matched to lines by words: APPROVED by the owner, 2026-11-30

- **1.1.1** (`core/exporters.py` `edit_timed_segments`) maps an edit of the whole text to the lines with a character diff (`difflib.SequenceMatcher`, quadratic in the worst case). Characters typed between two lines always go to the line after, because the space before a line belongs to it (typing "x" right after "hope" in "…hope faith…" gives the next line "x faith…"). Every line the full path touches is cleaned.
- **Rebuild** (`ss_transcript::align::distribute`) diffs words (Myers, at most 512 differences per pass, then window by window), so its cost is at most the length times a constant. Kept words stay in their line; new words that replace old ones go to the line of the first word they replace, as in 1.1.1; words typed between lines go to the line before, or to the line after when typed after a line break; a line whose words do not change keeps its text exactly. With the same number of lines shown, line *n* of the edit is simply line *n*.
- **Why:** the speed budget (keystroke to screen under 16 ms, Replace all over 60,000 characters under 100 ms), and edits that land where they were typed.
- **Stored data:** none. Only how new edits are split between lines changes; no line's times ever move, as in 1.1.1.

### 3. Replace all works line by line: APPROVED by the owner, 2026-11-30

- **1.1.1** (`ui/transcript_review.py` `_replace_all`) applies `Replacement` to the whole text, so a phrase can match across the break between two lines; Whole words only uses Python's `\w`.
- **Rebuild** (`ss_transcript::Transcript::replace_all`) applies the same rule (the text as typed, Match capitals, Whole words only, Python's IGNORECASE equivalences) to each line, so a match never spans two lines. Whole words only also counts as part of a word the combining marks that Unicode calls letters (U+0345 and U+0363 to U+036F) and letters added after Unicode 14; every character Python counts is counted.
- **Why:** each line keeps its own words and times, and Replace all changes only the lines it matches. 1.1.1's own vocabulary rules (`core/vocabulary.py` `apply_approved`) already work line by line; the `service-b` golden edit is reproduced exactly.
- **Stored data:** none.

### 4. Undo is kept with the library: APPROVED by the owner, 2026-11-30

- **1.1.1** (`core/transcript.py` `record_edit`) keeps the last 100 snapshots of the whole transcript in memory (`history`, never saved), so Undo is lost when the app closes or crashes.
- **Rebuild** (`ss_transcript::undo`, store `edit_steps`) makes each edit one step over the change log, kept in the library: Undo and Redo survive closing and a crash, with no limit but the change log's cap. Typing in the same lines within 2 seconds is one step. Undo refuses, and changes nothing, if a line it would write changed some other way since.
- **Why:** PLAN section 3.4 (the change log drives undo and crash recovery).
- **Stored data:** a new `edit_steps` table. Nothing is written to `job_manifest.json`; 1.1.1 never saved `history`.

### 5. Named versions are change-log positions, and Readable is always made from the lines: APPROVED by the owner, 2026-11-30

- **1.1.1** saves a full copy of the transcript with each named version (`transcript_state.versions`), and keeps a separate Readable text (`transcript_state.readable`) once "Format readable" is used or a person types paragraph breaks into the whole text (`raw_text`).
- **Rebuild:** a named version is a position in the change log (`versions.change_seq`); its text is the lines now with every later change written back, and going back is one edit that Undo reverses. The Readable paragraphs are made from the lines each time (1.1.1's `paragraphs_from_segments` rule, which is what "Format readable" gives), never stored.
- **Why:** PLAN section 3.4 (versions as change-log positions; paragraphs derived, not stored twice).
- **Stored data:** none rewritten. A 1.1.1 project's `versions`, `readable` and `raw_text` stay in its kept 1.1.1 fields and are written back to `job_manifest.json` unchanged, but the rebuild does not yet list those older versions or use a Readable text a person shaped by hand. Saving a version marks the sermon as edited by a person, as 1.1.1 does, so new recognition never replaces it. The change log keeps every entry from a sermon's oldest named version on, whatever the cap.

## P3-06 Passages to check

All five cuts' golden review files (`review_before` and `review_after`: `review_items.json`, `passage_review_items.json`, `bible_tags.json`) and the passage marks and wording suggestions in `transcript_state.json` are reproduced byte for byte when the fixtures' review edits are made the 1.1.1 way, including its reopen (`crates/ss-transcript/tests/review_golden.rs`): 44 items in all. A 1.1.1 project imported after review lists exactly what 1.1.1 listed (`crates/ss-transcript/tests/review.rs`). The entries below are what differs.

### 1. A "Kept as heard" mark is not lost when an edited sermon is opened again: APPROVED by the owner, 2026-11-30

- **1.1.1** strips every line when an edited sermon is reopened (`synchronize_cut_text`). A passage's identity hashes its line's exact words, so every mark made before the reopen is lost, and the passage shows as not checked again.
- **Rebuild:** follows from P3-02, 1 (approved): opening a sermon leaves its lines as they were, so the marks stay.
- **Golden cases that differ:** `service-a/cut_1/review_after`: the first Bible reference stays checked (progress 2 of 9, not 1 of 9), and the 7 passages on lines no one edited keep the line's leading space in `text` and so have other identities. Checked by `without_the_reopen_strip_a_kept_mark_stays`.
- **Why:** the reopen threw away the volunteer's work.
- **Stored data:** none rewritten.

### 2. Every action is an undo step, including flagging a line and checking a passage again: APPROVED by the owner, 2026-11-30

- **1.1.1** records Keep, Change, Use and turning a suggestion down in its in-memory history; flagging a line as hard to hear (`passage_review.flag_uncertain`) records nothing, so Undo then reverses the edit before it.
- **Rebuild** (`ss_transcript::review`, store `Change::Review`): each action, Flag included, is one undo step in the change log, with the line edit it makes (a correction and its checked mark undo together, as in 1.1.1). A checked passage can also be marked to check again (the prototype's per-passage Undo); a used suggestion goes back to waiting. The line keeps its words either way.
- **Why:** every action must be reversible (P3-06), and Undo is kept with the library (P3-02, 4).
- **Stored data:** see 3.

### 3. Marks are kept in `review_items`, beside 1.1.1's own: APPROVED by the owner, 2026-11-30

- **1.1.1** keeps marks in `transcript_state.passage_review` and suggestions in `transcript_state.polish_proposals` (suggestions name their line by its position).
- **Rebuild:** a new mark or suggestion is a row of `review_items` (key, kind, line id, suggestion, state with 1.1.1's fields), logged in the change log so Undo writes it back. A 1.1.1 project's own marks and suggestions are read from its kept `transcript_state` and never rewritten; a row with the same key stands in front of them. Using a suggestion marks the sermon as edited by a person, as 1.1.1 does; the Readable text with suggestions in place is made when asked (`polished_readable`), never stored (P3-02, 5).
- **Why:** row-level saves; marks undo with the edits they go with.
- **Stored data:** new rows only. Rows are not yet written back into `job_manifest.json` (`legacy::project::compose` still gives the kept 1.1.1 values), so a project exported to the 1.1.1 format would not carry marks made in the rebuild. To settle before any export to 1.1.1 (owner).

### 4. The Bible references list is worked out line by line: APPROVED by the owner, 2026-11-30

- **1.1.1** (`ui/transcript_review.py` `_update_stats_and_bible_refs`) runs `bible_tags` over the whole text in the editor and selects a reference by its place in that text.
- **Rebuild** lists each line's references with the line and its time, and choosing one shows that line. A reference split across the break between two lines is not listed; each line's references are those the passage list flags.
- **Why:** the transcript is a list of lines; the list follows a line however the text is shown.
- **Stored data:** none.

### 5. Two of Python's character rules are near, not exact: APPROVED by the owner, 2026-11-30

- **Book names for Matches** are compared with simple case folding and `ß` as `ss`, not Python's full `str.casefold()`. Book names are ASCII in practice; none of the golden or synthetic cases differ.
- **Numbers in a wording suggestion** (`polishing.protected_changes`, `\b\d+(?::\d+)?\b`): any Unicode number counts as a digit, where Python counts decimal digits only, so a suggestion that changes a superscript or a fraction sign is also refused.
- **Why:** `ss-transcript` has no Unicode database of its own; P3-09 owns wording suggestions and may tighten the second.
- **Stored data:** none.

## P3-04 Boundaries page

### 1. Moving a boundary keeps the transcript: APPROVED by the owner, 2026-11-30

- **1.1.1** (`ui/cut_review.py:716`, `_set_bounds`) clears the section's lines, paragraphs, `raw_text` and replacements whenever its start or end moves, and recognises it again from the start once approved.
- **Rebuild** (`ss_store::Change::MergeCutText`, `ss_pipeline::stages::sermon_merge`) never touches a section's lines when its bounds move. When it is approved again, the job queue keeps every line: lines whose middle is inside the new bounds are shown, lines outside are hidden (`cues.outside`) and shown again if the bounds take them back in, lines are added only for audio the section never held (the service's words there, or chunks recognised again where the service has no word times), and times are moved to count from the new start. A named version, "Before the boundaries changed (start to end)", marks the text as it was. Nudging a boundary and back leaves lines, words, times and edits identical (`ss-pipeline` `nudging_a_boundary_and_back_leaves_the_transcript_identical`).
- **Why:** the package's rule: changing a boundary never discards a transcript by itself.
- **Stored data:** two nullable columns, `cuts.held_start_ms` and `held_end_ms`, and one, `cues.outside`, added to schema version 3 in place. Hidden lines are left out of `segments` in `job_manifest.json`, of search and of the transcript; 1.1.1 reading the manifest sees only the shown lines. A line straddling the new start keeps its words and can start slightly before 0; the Phase 4 exporters must clamp it. New `<cut>/transcript` receipts have `"algorithm": "sermon-merge-v1"` with `start`, `end`, `held_start` and `held_end`, and no data fingerprint.

### 2. A corrected section can be moved after the person says yes: APPROVED by the owner, 2026-11-30

- **1.1.1** refuses to move the start or end of a section whose text a person corrected ("add another section"), and the P2-05 pipeline refused other bounds for edited text.
- **Rebuild** asks first ("Move a corrected section?"), once per visit to the page, and then moves it; every correction is kept, as entry 1 says. The pipeline's refusal stays only for a section with edited text and no recorded text bounds (none made by the rebuild).
- **Why:** the package asks for sections with human edits to ask before any change, and with entry 1 nothing is lost by moving.
- **Stored data:** none beyond entry 1.

### 3. Sections can be renamed and deleted, and a new section never reuses an old id: APPROVED by the owner, 2026-11-30

- **1.1.1** has Add another section only, naming the new one `cut_<number of sections + 1>`.
- **Rebuild** also renames (1 to 200 characters) and deletes sections (never the last one; one with a transcript asks first, one without has Undo). A new section takes the first `cut_<n>`, from the number of sections + 1, that no section, receipt or package of the recording uses, so it never takes a deleted section's files. Every change is logged (`cut.bounds`, `cut.approved`, `cut.add`, `cut.name`, `cut.delete`).
- **Why:** the package asks for several sections with names, rename and delete; publication packages are never overwritten.
- **Stored data:** cut rows only. Approving or moving a section puts a recording at Awaiting text review or Completed back to Awaiting cut approval while any section is not approved, as 1.1.1's `refresh_job_stage` does.

## P3-07 Speakers

The guess itself has no differences: on the 15 cases in `common/speakers_cases.json` (made by `tools/capture-golden/speakers_cases.py` with 1.1.1 `core/speakers.py` and numpy 2.4.6), every speaker, every part's exact start and end, and the method are reproduced (`crates/ss-transcript/tests/speakers_golden.rs`), and the three refusals give 1.1.1's message. Fed the same samples in uneven pieces, and told only the range the length is in, the guess is the same.

### 1. Each change is saved at once and can be undone; there is no Save or Cancel: APPROVED by the owner, 2026-12-01

- **1.1.1** (`ui/speakers_dialog.py`) edits a copy in a dialog and writes it on Save; Cancel discards everything since the dialog opened. Guessing again asks "Guess again?" because it replaces changes not yet saved.
- **Rebuild** is a side panel. Each change (add or rename a speaker, add, change or remove a part, choose the preacher, a guess) is saved at once, row by row, and is one step on the sermon's undo history, so Undo in the panel or the transcript (Ctrl+Z) reverses it. A guess does not ask first; the panel says that guessing again replaces the speakers and parts and that Undo brings them back, and the message after it says how many speakers were found.
- **Why:** the package rules: row-level saves, undoable on the sermon's one history; the design's "Undo, not a confirmation".
- **Stored data:** the same `speakers` and `speaker_turns` rows the importer writes. Each change is logged (`speaker.label`, `speaker.turn`, `speaker.info`) with the row before and after; `speaker.info` holds what the manifest's `speakers` object keeps beside the names and parts (`preacher`, `method`, `experimental`, unknown members), kept in the project's `extra` as before. `overlap` and `verified` stay in each part's `extra`, so a 1.1.1 project writes back to its manifest exactly, and Undo puts it back byte for byte (`crates/ss-store/tests/speakers.rs`). No schema change.

### 2. A new speaker never takes a key in use: APPROVED by the owner, 2026-12-01

- **1.1.1** (`change_label`) names a new speaker `speaker_<number of speakers + 1>`. After a guess that left a group empty (labels `speaker_1` and `speaker_3`), Add a speaker takes `speaker_3` and renames Speaker 3 instead of adding one.
- **Rebuild** takes the first free `speaker_<n>` from the number of speakers + 1 (`speaker_4` there).
- **Why:** adding a speaker must not rename another; its parts would change hands.
- **Stored data:** none beyond new keys.

### 3. Add a part starts at the playhead: APPROVED by the owner, 2026-12-01

- **1.1.1** adds a part from 0:00 to 0:02 (or to the end of a shorter recording), which the person then retypes.
- **Rebuild** adds a 2-second part at the playhead (the start of the sermon when nothing has played), moved back to fit inside the recording, and puts focus on its times. Like 1.1.1's Save, a part that overlaps another is marked as talking over, and so is the other part; the rebuild does this for the part being saved and the parts it overlaps, not for every pair in the recording.
- **Why:** the part is usually wanted where the person is listening; row-level saves touch only the rows a change concerns.
- **Stored data:** none.

### 4. Parts are shown and written back in time order; times are shown to the tenth of a second: APPROVED by the owner, 2026-12-01

- **1.1.1** sorts the parts by start time on Save and shows each time as Python's `str(float)` (`371.40999999999997`).
- **Rebuild** keeps each part's identity (`speaker_turns.ord`) and reads and writes them ordered by start time, then that identity; the manifest gets them in that order too. Times show as `6:11.4` and are read back from that, `M:SS`, `H:MM:SS` or seconds; a time whose text is not changed keeps its exact value. A guessed part's times are kept as 1.1.1 works them out, so the manifest has `371.40999999999997` where 1.1.1 would.
- **Why:** plain times; editing one part never renumbers the others.
- **Stored data:** a 1.1.1 manifest whose parts were not in time order (only by hand-editing; 1.1.1 itself always sorted) would be written back sorted.

### 5. The guess reads the audio as it streams: APPROVED by the owner, 2026-12-01

- **1.1.1** decodes the whole service into memory (about 230 MB an hour) before guessing, and takes the stretches of speech from the service lines' times as stored.
- **Rebuild** feeds the guess as FFmpeg decodes `full_service.mp3`, keeping only the part being measured (and the last seconds, whose parts depend on the exact length). The service lines' times are whole milliseconds in the rebuild's store, so for a 1.1.1 project whose lines had times like `371.40999999999997` a stretch can start or end up to half a millisecond differently. The guess runs on its own thread, one at a time, and Stop leaves everything as it was.
- **Why:** the memory budget (under 400 MB with a sermon open).
- **Stored data:** none.

## P3-08 Names and words

The approved correction of the golden `service-b` sermon (Habakuk → Habakkuk) changes the same two lines, with the same words before and after, as 1.1.1's `transcript_state.applied_rules`, and leaves the lines as `edited/sermon_cues.json` has them (`crates/ss-transcript/tests/vocabulary.rs`). The list file is written byte for byte as 1.1.1's "Export this list…" writes it, and read with every rule of `validate_profile`. The legacy vocabulary tests are ported. The entries below are what differs.

### 1. Add to dictionary goes to a library-wide Added words list: APPROVED by the owner, 2026-12-01 (behaviour decided by the owner, 2026-11-30)

- **1.1.1** has no Add to dictionary (its spelling check only lists the unknown words). P3-05 first put the word in the sermon's Church names.
- **Rebuild:** the word goes to Added words, one list for the whole library (new table `added_words`), shown as a fifth list in Names and words and known to every sermon's spelling check. The spelling check also knows every term in any sermon's four lists, as P3-05 built it. Added words is not one of the sermon's lists, so it is not part of the speech-model hint, of a list file (Export this list), or of `job_manifest.json`.
- **Words added before this change:** when a store from an earlier development build opens, the words in Church names of projects the rebuild made (`origin = 'new'`) move to Added words, once, since Add to dictionary was the only way a word reached those lists. In a project imported from 1.1.1 they cannot be told from imported words, so they stay in Church names.
- **Stored data:** a new table; a 1.1.1 export never carries Added words.

### 2. Names and words saves each change as it is made: APPROVED by the owner, 2026-12-01

- **1.1.1** (`ui/vocabulary_dialog.py`) edits a copy in a dialog with Save and Cancel; each list is a box of lines, kept as typed (trimmed) with any repeats.
- **Rebuild:** a side panel beside the transcript. Adding or removing a word, and changing, adding or removing a correction, saves only that row at once; removing offers Undo in a toast. A list keeps each word once, whatever its capitals. Import a list replaces the sermon's lists and corrections at once and offers Undo (1.1.1 replaced the dialog's contents until Save). As in 1.1.1, an imported list's corrections come in not approved, with the policy set to only suggest and the hint off.
- **Why:** row-level saves; tools open beside the work; every destructive action can be undone (DESIGN principles 4 and 5).
- **Stored data:** lists imported from 1.1.1 keep their repeats until a word is changed; the manifest is written from the rows.

### 3. Applied corrections are an undo step, not an `applied_rules` batch: APPROVED by the owner, 2026-12-01

- **1.1.1** (`core/vocabulary.py` `apply_approved`) stores each batch in `transcript_state.applied_rules` with a full copy of the sermon before it, and `reverse_last_batch` puts that copy back while the text's digest is unchanged. Show what would change also lists every past batch.
- **Rebuild:** Apply approved corrections is one step of the sermon's undo history (kind `corrections`, P3-02 entry 4) that changes only the matched lines and never a time. Undo last corrections reverses it while it is the latest change, and refuses otherwise ("There are later changes…"), which is when 1.1.1's digest would differ; the transcript's own Undo ("Undo corrections") reverses it too. Show what would change lists, for each correction that matches, every line before and after; past batches are in the undo history and Earlier versions instead.
- **Why:** the change log already keeps every edit for Undo and crash recovery; a second copy of the sermon per batch is not needed (PLAN section 3.4).
- **Stored data:** a 1.1.1 project's own `applied_rules` stay in its kept `transcript_state` and are written back unchanged, but are not offered for undo. Corrections applied in the rebuild are not written to `applied_rules`.

### 4. A damaged vocabulary does not stop processing; messages are plain: APPROVED by the owner, 2026-12-01

- **1.1.1** runs `validate_profile` before each recognition (`recognition_options`), so a project whose vocabulary breaks a rule fails to process; its messages are technical ("Vocabulary must be an object").
- **Rebuild:** a kept policy or hint switch of the wrong kind reads as the default (only suggest, hint off), and processing goes on. An imported list file is checked with every rule of `validate_profile`, with plain messages ("Each list holds up to 1,000 words or names of up to 200 characters.").
- **Stored data:** none.

### 5. A list is exported only as a `.json` file outside the sermon's and library's folders: APPROVED by the owner, 2026-12-01

- **1.1.1** writes the list wherever the person chooses.
- **Rebuild:** the core refuses a name that does not end in `.json`, and a place inside the sermon's folders or the library's folder ("Save the list as a .json file, somewhere other than the sermon's or the library's folder."), as it does for reports.
- **Why:** 1.1.1 project folders and publication packages are never written to.
- **Stored data:** none.

## P3-09 Lines and timings and Tidy paragraphs

### 1. Wording suggestions (Polishing) dropped: APPROVED by the owner, 2026-11-30

- **1.1.1** (`core/polishing.py`, "Suggest tidier wording") could ask a local language model, run through `llama-cli` with a model file the person chose, for tidier wording of one line. The suggestion went to the review queue, and a person could use it after listening. It was an optional test feature, off unless turned on.
- **Rebuild:** there is no way to make a new wording suggestion: no runner, no setting, no command and no button. Wording suggestions already in a project imported from 1.1.1 are still read: Passages to check lists them and a person can still Keep or use them (P3-06), and one already used still reads in the Readable text. The golden review files, which hold such suggestions, are still reproduced.
- **Why:** a test feature in 1.1.1, needing a large local model; dropped to keep the app small and simple.
- **Stored data:** none changed. 1.1.1's `transcript_state.polish_proposals` in imported data is kept and written back unchanged, with each suggestion's state as a person leaves it in Passages to check.

## P4-01 Text and caption exporters

### 1. sermon.vtt is built from the captions, with WebVTT escaping: APPROVED by the owner, 2026-12-01

- **1.1.1** (`core/publication.py` `text_payloads`) writes `WEBVTT` and a blank line, then the SRT text with every `00:00:00,000`-shaped time changed to use a full stop, including any inside the words. Nothing is escaped.
- **Rebuild:** the same numbered cues and times, written from the captions; `&`, `<` and `>` in the words become `&amp;`, `&lt;` and `&gt;`, and times inside the words are left alone.
- **Why:** an unescaped `<` starts a tag and a `-->` in the words breaks the caption, so players drop or garble it.
- **Golden files that differ:** none (no golden caption has these characters). **Stored data:** none; old packages' checksums are not recomputed.

The long-caption split (by length and line count) is a new option, off by default; with it off every text, SRT and VTT file equals the golden bytes (60 files).

## P4-02 Word and PDF

### 1. Characters a document cannot hold are left out instead of failing: APPROVED by the owner, 2026-12-01

- **1.1.1** refuses to make the document when the text has control characters XML cannot hold.
- **Rebuild:** those characters (control codes other than tab, line feed and carriage return; U+FFFE; U+FFFF) are left out, and vertical tab and form feed become a space. The stored text is never changed.
- **Why:** the plan asks for it; one stray character should not stop a publication. **Stored data:** none.

### 2. Each PDF line is written once: APPROVED by the owner, 2026-12-01

- **1.1.1** draws each page through a clip, so the last line of one page and the first of the next are often also written, hidden, on the neighbouring page; screen readers and text extraction read them twice.
- **Rebuild:** each line is written once. The golden comparison allows those hidden copies and checks everything else exactly. **Stored data:** none.

### 3. The PDF is tagged (PDF/UA-1) with a title, language and outline: APPROVED by the owner, 2026-12-01

- **1.1.1** writes an untagged Qt PDF.
- **Rebuild:** PDF/UA-1, with headings and paragraphs tagged, page numbers marked as artifacts, `/Lang` (default `en`), `/Title` shown as the window title, and an outline. veraPDF 1.30 passes all five golden documents.
- **Why:** accessibility (plan section 4). **Stored data:** none.

### 4. The PDF always uses the bundled DejaVu Sans: APPROVED by the owner, 2026-12-01

- **1.1.1** uses the system font through Qt (Segoe UI on Windows; the goldens were captured on Linux with DejaVu Sans), with Qt's fallback fonts for missing characters.
- **Rebuild:** DejaVu Sans 2.37 is compiled in, so line and page breaks are the same on every machine and match the goldens; on Windows they differ from 1.1.1's Segoe UI layout. A character the font lacks is drawn as a replacement mark, with the real words kept as ActualText for copying and screen readers. Mixed right-to-left text on one line is not reordered.
- **Why:** the same document on every machine, with no dependence on installed fonts. **Stored data:** none.

### 5. The same content gives the same bytes: APPROVED by the owner, 2026-12-01

- **1.1.1** stamps the current time in the PDF and in the Word zip, so their hashes change on every run (marked VOLATILE in the goldens).
- **Rebuild:** no creation date in the PDF, and a fixed 1980-01-01 date on Word zip entries. **Stored data:** none; P4-04 may later stop marking these hashes as volatile, as a separate change.

## P4-03 Sound

### 1. sermon.mp3 with podcast loudness: APPROVED by the owner, 2026-12-01

- **1.1.1** has no MP3.
- **Rebuild:** a new `sermon.mp3`: levelled to -16 LUFS with a -1 dBTP ceiling (the usual podcast delivery advice), 44.1 kHz, mono, 96 kbit/s constant bit rate, with the recording's own tags not copied. Noise and balance apply when Improve the sound is on; levelling always applies. The ceiling is checked on the decoded MP3 with 1.1.1's 0.1 dB tolerance. The encoder is the bundled FFmpeg's LGPL `libmp3lame`.
- **Stored data:** none.

### 2. An existing sound file is never replaced: APPROVED by the owner, 2026-12-01

- **1.1.1** runs FFmpeg with `-y`, replacing any file of the same name.
- **Rebuild:** each file is written under a `.partial` name, checked (length within 25 ms of the cut, true peak under the ceiling) and only then renamed; an existing file is refused.
- **Why:** a publication package is never overwritten. **Stored data:** none. The `sermon.wav` and `untreated.wav` of three golden packages are equal byte for byte, as are their manifest entries.
