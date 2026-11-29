# Sermon Studio 1.1.1 libraries for import tests

Small libraries and project folders written by the legacy Python code, for the `ss-store` importer (`crates/ss-store/tests/legacy_import.rs`). Everything is synthetic: the projects are the golden scenario in [`../golden/`](../golden/) (the `job_manifest/*.json` steps of each fixture), and the recordings they point at are the ones in [`../media/`](../media/). No real church, person, recording or transcript is used. Recordings are not copied here.

## Layout

Each library is what 1.1.1 keeps on disk, from one root:

```
<library>/
  app/                     %APPDATA%\SermonStudio in 1.1.1
    settings.json
    library.sqlite3        schema version 2 (core/repository.py)
    library.sqlite3-wal    only where a save was left in the WAL file
    library-recovery/      recovery drafts (pending-<uuid>.json)
    library.imports.sqlite3  folder-import catalogue (core/ingestion.py)
  output/                  project folders, each with job_manifest.json
```

Paths inside the data are absolute and start with `/tmp/ss-legacy-fixtures/<library>/`, where the libraries were made. Recordings are referred to as `/tmp/ss-legacy-fixtures/media/<file>`. Tests copy a library to a temporary folder and tell the importer that those prefixes moved (the same thing happens when a portable copy moves to another drive).

## The libraries

| Library | Projects | What it exercises |
| --- | --- | --- |
| `clean` | `service-a` (six saved steps), `short-clip` | An ordinary library: revisions, stage records, chunk records, receipts, versions, review state and matching mirrors; default settings |
| `hidden-and-settings` | `service-b` (two steps, non-ASCII text, an approved vocabulary rule), `speech-clip` (all four word lists filled), a second `short-clip` that is hidden | Hidden-library entries; changed settings with a watched folder and a key from a newer version (`future_option`); the import catalogue with one imported and one failed recording |
| `damaged` | `short-clip`, `speech-clip`, a second `short-clip`, and a `speech-clip` the library lost | One snapshot whose stored bytes no longer match its SHA-256 (its revision history is intact); one truncated `job_manifest.json`; one project folder deleted; one project folder whose row is gone (only its manifest knows it); a hidden entry for a project that does not exist; an unreadable recovery draft |
| `mid-save` | `short-clip`, `speech-clip`, a second `short-clip` | A recovery draft newer than its snapshot (the save stopped after the draft, before the commit); a save committed but stopped before the mirror (its draft is left behind, the mirror is one revision old); a temporary `.job_manifest.json.*.tmp` left by a cut-short mirror write; a save that lives only in `library.sqlite3-wal`, because the process died before the WAL was checkpointed |

The damage is made after the legacy code has written the library: the snapshot byte, the deleted row and the truncated file are changed directly, the way a bad disk or another program would. Crashes are made through `ProjectRepository._checkpoint_hook`, the fault-injection seam the legacy tests use, and by a process that exits without closing the database.

## How to regenerate

Run on Linux with Python 3.11 and a clean, read-only checkout of the legacy app (the same set-up as [`../golden/README.md`](../golden/README.md); FFmpeg is not needed).

```bash
uv venv -p 3.11 .venv-legacy
grep -v '^#' /path/to/sermon-project/requirements.txt | grep -v '^$' > /tmp/legacy-requirements.txt
VIRTUAL_ENV=$PWD/.venv-legacy uv pip install -r /tmp/legacy-requirements.txt

PYTHONDONTWRITEBYTECODE=1 .venv-legacy/bin/python tools/make-legacy-fixtures/make_legacy_fixtures.py --legacy /path/to/sermon-project
# Prove nothing changed: make again into a temporary folder and compare.
PYTHONDONTWRITEBYTECODE=1 .venv-legacy/bin/python tools/make-legacy-fixtures/make_legacy_fixtures.py --legacy /path/to/sermon-project --check
```

`--only <library>` makes one library. The script writes under `/tmp/ss-legacy-fixtures/` and then copies into `fixtures/legacy/`.

## Determinism

Run twice, the script gives the same files:

- The clock is fixed at `2026-01-01T12:00:00.125Z` and moves on one minute per save; `TZ=UTC`.
- `uuid.uuid4` returns version-4 UUIDs from SHA-256 of `legacy:<library>:<n>`, so project ids and draft names are fixed.
- Every file's modified time is set to `2026-01-01T12:00:00.125Z`. Git does not keep modified times, so tests never rely on them.
- SQLite files are compared by their rows (`iterdump` of a copy, with its WAL), because a WAL header holds random salts. The `-shm` file is removed: SQLite rebuilds it, and its bytes are not data.

Made with the legacy app at commit `d2fc8560b7de560766fe0289b02f7d8516e889c0`, Python 3.11 from `uv`, and the SQLite that Python carries. The projects carry the golden files' audio hashes and fingerprints, so remake these libraries whenever the goldens are recaptured (they were last remade after the goldens moved to FFmpeg 8.1; see [`../golden/README.md`](../golden/README.md)).

## Licence

Made for this repository and released under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/), like the recordings they come from.
