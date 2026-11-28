# Compatibility: what the rebuild must preserve

Formats and invariants of Sermon Studio 1.1.1 that existing libraries, project folders and published packages depend on. File references are to `sermon_studio/` in `yomiade1/sermon-project`. Read the referenced code before implementing; this page is a map, not a specification.

## Where 1.1.1 keeps things

| Data | Location |
| --- | --- |
| Settings | `%APPDATA%\SermonStudio\settings.json` (keys: `core/settings.py:70-102`) |
| Library | `%APPDATA%\SermonStudio\library.sqlite3` |
| Recovery drafts | `<library-stem>-recovery/pending-<uuid>.json`, and `mirror-*.json` for differing mirrors |
| Project folders and default output | `Documents\SermonStudio\output` (configurable) |
| Speech models | `%LOCALAPPDATA%\SermonStudio\models` |
| Portable mode | `portable.txt` beside the program redirects everything to `Data` beside it |

The rebuild uses its own data folder and imports a copy. It never modifies these.

## Library database, schema version 2

`core/repository.py:16,86-123`. `user_version = 2`, WAL, `synchronous = FULL`.

- `projects(id, folder UNIQUE, source_path, stage, updated_at, search_text, snapshot_json, revision, snapshot_sha256)`
- `project_revisions(job_id, revision, created_at, snapshot_json, snapshot_sha256)`, last 20 kept per project
- `stage_records`
- `library_hidden`
- Archive full-text index (`core/archive.py:22-25`) and import catalogue tables (`core/ingestion.py:58-59`)

Rules: refuse newer schema versions; version 1 is backed up before migration; SQLite is authoritative and JSON mirrors only discover unknown projects.

## Canonical JSON and fingerprints

`core/checkpoints.py:13-26`. Sorted keys, compact separators, non-ASCII characters kept, integral floats written as integers, NaN rejected. The fingerprint is the SHA-256 of the UTF-8 bytes. Existing `snapshot_sha256`, receipt fingerprints and package references depend on this byte for byte. This is the first thing to implement and test.

## Save protocol

`core/repository.py:221-266,299-337`. Optimistic check `revision == base`; write a `pending-<uuid>.json` draft holding `{job_id, base_revision, job, snapshot_sha256}`; commit; then write the mirror. At start-up, drafts are replayed against their base revision or kept for review. The importer must replay or surface drafts, never drop them.

## Project manifest

`job_manifest.json` in each project folder, indent 2, UTF-8. Fields: `core/models.py:121-143,246-274`. Stage strings: `core/models.py:29-42` (`queued`, `preparing_audio`, `analyzing_service`, `proposing_cuts`, `awaiting_approval`, `extracting_sermon`, `transcribing_sermon`, `awaiting_text_review`, `exporting`, `completed`, `failed`, `paused`, `cancelled`). `history` and `history_index` inside `transcript_state` are session-only and never saved. Unknown fields must be kept, not dropped.

## Project folder layout

`core/models.py:178-183,220-223`, `core/fileutil.py:34-57`.

```
<output>/<safe stem>_<ext>[_n]/
  full_service.mp3           mono, 16 kHz, 64k
  service_timestamps.txt
  waveform_peaks.npy         float32, 10 bins per second
  job_manifest.json
  sermon.mp3                 96k            (cut_1 lives in the root)
  transcript.txt
  transcript_timestamped.txt
  sermon.srt
  manifest.json
  <cut_id>/                  later cuts, same files
```

## Processing receipts and chunks

`core/checkpoints.py:67-121`, `core/pipeline.py:189-197,258,293,441`. Record shape: `{status, provenance, input_fingerprint, inputs, artifacts[{path, size, mtime_ns, sha256}], data_fingerprint}`, with algorithm id strings. Chunk records: `core/chunks.py:20-28,58` (300 seconds with 5 seconds of context, `timing-ownership-v1`). Honour them so finished work is not redone. The rebuild's improved chunk merging gets a new algorithm id; it does not invalidate text a person has edited.

## Export formats

`core/exporters.py`, `core/timeutil.py:52-64`.

- Timestamped text: `[HH:MM:SS] text`, seconds truncated.
- SRT: `HH:MM:SS,mmm`.
- Paragraphs: about 500 characters, joined by blank lines.
- Cue times are relative to the cut start.
- Three text versions: easy to read, word for word with corrections, word for word as heard.

## Publication package

`core/publication.py:11-23,57,126-227`.

- Files: `sermon.wav`, `untreated.wav` (when sound is improved), `transcript.txt`, `verbatim.txt`, `recognized.txt`, `transcript_timestamped.txt`, `sermon.srt`, `sermon.vtt`, `transcript.docx`, `transcript.pdf`, `metadata.json`, `preset.json`, `manifest.json` (`schema 1`, `state "ready"`), `checksums.json`.
- Four presets: Church Website, Podcast, Sermon Archive, Research Collection.
- Reference `SS-XXXX-XXXX`, derived from `checksums.json`.
- Written to a `.partial-*` staging folder, then renamed. An existing package is never replaced. Publication refuses the project folder or the source path as a destination.
- New files in the rebuild (`sermon.mp3`, `chapters.txt`) are additions and must not change the reference of a package that does not include them.

## Backup format

`core/repository.py:412-446`: `{format: "sermon-studio-project", version: 1, job, sha256}`. The rebuild restores these.

## Invariants (each becomes a test)

1. Never write over the source recording (`core/fileutil.py:154-163`).
2. Never replace human-edited text (`core/pipeline.py:200-210,454`).
3. Transcription stays offline (`core/transcriber.py:154`).
4. The original recognition is kept (`transcript_state.source`).
5. Wording suggestions need explicit confirmation and respect protected terms (`core/polishing.py:137-174`).
6. Packages are immutable and verified by checksum before being called ready.
7. Support reports leave out paths, titles, transcripts and full error text unless the person opts in (`core/diagnostics.py`).
8. Network use happens only when a person starts it: update check, model download, WordPress draft.

## Security behaviour to carry over unchanged

- Model packs: exact file-name allow-list, links and encrypted or duplicate entries rejected, size and hash bounded per file, staged then atomically renamed (`core/model_pack.py:58-133`).
- Update manifests: strict JSON with duplicate keys rejected, signature checked before parsing, expiry enforced, HTTPS and host allow-list re-checked on every redirect, proxies disabled, size and SHA-256 enforced while streaming (`core/updates.py:66-201`).
- WordPress: HTTPS only, redirects refused, CR/LF and user-info rejected, endpoint allow-list, response size cap, draft only, bound to a verified package (`core/publisher.py`).
- Folder scans skip symlinks and junctions.
- Word and PDF text is escaped (`core/document_export.py:68-72`).
