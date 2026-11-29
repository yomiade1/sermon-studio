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
