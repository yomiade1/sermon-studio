# Phase 4: Publish and trust

**Goal:** the rebuild produces the same verified packages as 1.1.1, plus MP3 and chapters, and ships as a signed product that updates safely.

**Starts when:** the Phase 3 gate has passed. The code-signing certificate must be in hand before P4-09.

## Work packages

### Wave A

**P4-01 Text and caption exporters**
- Owns: `crates/ss-publish/src/{text,srt,vtt}.rs`.
- Do: port `core/exporters.py` and `core/timeutil.py:52-64`: easy to read, word for word with corrections, word for word as heard, timestamped, SRT, VTT. VTT is generated from cues with proper escaping, not by rewriting SRT. Long captions are split by length and line count as an option that is off for legacy-identical output.
- Accept: byte-for-byte equal to the golden files with the option off.

**P4-02 Word and PDF**
- Owns: `crates/ss-publish/src/{docx,pdf}.rs`.
- Do: port `core/document_export.py`: text version, Letter or A4, 11, 12 or 14 point, timestamps; escape all text; strip or replace control characters instead of failing; tagged PDF with a title and language for accessibility.
- Accept: extracted text equals the golden files; the PDF passes a tagged-PDF check; documents open in Word and a PDF reader.

**P4-03 Sound**
- Owns: `crates/ss-media/src/master.rs`.
- Do: port `core/mastering.py`: cut the sermon audio from the pinned stream and timeline; optional improvement (noise, balance, loudness in LUFS, true peak, 48 or 44.1 kHz, stereo or mono); keep `untreated.wav`; compare before and after; **new:** `sermon.mp3` with podcast loudness. Progress and cancel for every pass.
- Accept: durations match captions within 25 ms on multi-track and offset-start fixtures; cancel works within 1 second.

### Wave B

**P4-04 Packages** (after P4-01 to P4-03)
- Owns: `crates/ss-publish/src/package.rs`, `src-tauri/src/publish.rs`.
- Do: port `core/publication.py:126-227`: staging folder then atomic rename with retry; `metadata.json`, `preset.json`, `manifest.json` (schema 1), `checksums.json`; the `SS-XXXX-XXXX` reference; never overwrite; verification ignores `desktop.ini` and `Thumbs.db`; all hashing and rendering off the interface thread with progress; **new:** `chapters.txt` from sections and Bible references.
- Accept: packages equal the golden files; a 1.1.1 package verifies; a locked file during rename is retried and the work is not lost.

**P4-05 Publish page** (after P4-04)
- Owns: `ui/src/routes/workspace/publish/`.
- Do: as in the prototype: audience tiles, file list, folder name with inline validation, Save in, Before you publish list with links, preview tree with file contents, saved choices, document options, sound options, credits; progress in place; the result view with the reference, Open the folder, Copy; Recreate basic files. Previews are computed in the core, debounced and cached by transcript position.
- Accept: typing in any field stays within the 16 ms budget; every Publish line in the checklist is marked.

**P4-06 WordPress** (after P4-04)
- Owns: `crates/ss-publish/src/wordpress.rs`, `ui/src/lib/wordpress/`.
- Do: port `core/publisher.py` with every guard: HTTPS only, no redirects, endpoint allow-list, size caps, draft only, bound to a verified package; password in Windows Credential Manager, saved only when Remember is ticked; explicit consent sheet.
- Accept: the legacy publisher tests pass in their Rust form; no credential is ever written to a file or a log.

### Wave C

**P4-07 Archive search, folder import and watching**
- Owns: `crates/ss-store/src/archive.rs`, `crates/ss-pipeline/src/ingest.rs`, `ui/src/lib/folders/`.
- Do: port `core/archive.py` (incremental indexing) and `core/ingestion.py` with `ui/folder_monitor.py` behaviour: folder, subfolders, `.ready` marker, wait, batch limit, tick to import, keep watching; a file watcher, not polling; nothing imports by itself; symlinks and junctions skipped.
- Accept: checklist sections Archive search and Folder monitor are marked; a watched folder causes no interface work.

**P4-08 Backup, restore and diagnostics**
- Owns: `crates/ss-store/src/backup.rs`, `crates/ss-trust/src/diagnostics.rs`, `ui/src/lib/backup/`.
- Do: per-recording backup in the legacy format (`core/repository.py:412-446`) and restore of legacy backups; **new:** whole-library backup and restore with an optional schedule; go back to the last saved version; Check this recording's files; support report with the legacy allow-list and opt-in.
- Accept: a 1.1.1 backup restores; a library backup restores to an identical fingerprint.

**P4-09 Updates and signing** (needs the certificate)
- Owns: `crates/ss-trust/src/{update,verify}.rs`, `installer/`, `.github/workflows/release.yml`, `ui/src/lib/updates/`.
- Do: Ed25519-signed update manifests with compiled-in keys, minimum version and capped lifetime; host allow-list; streaming size and hash checks; the downloaded installer is held locked from verification to launch; Authenticode verification through `WinVerifyTrust`; no automatic checks unless switched on; release notes shown before installing. Installer: per-user by default with a per-machine option, carries the fixed-version WebView2 runtime, keeps the speech model on uninstall, asks to close a running copy. Release workflow signs the app and installer, generates the SBOM and licence notices, and publishes checksums.
- Accept: a tampered manifest, an expired manifest, an older version and a swapped installer are each refused in tests; the installed app passes `signtool verify`.

**P4-10 Licences and compliance**
- Owns: `compliance/`, `ui/src/lib/licences/`.
- Do: generate third-party notices and a CycloneDX SBOM from `Cargo.lock` and the interface lockfile; carry over the FFmpeg approval record; the in-app licence viewer opens web links only.
- Accept: the release workflow fails if a dependency has no approved licence.

## Gate

1. Every export and package equals the golden files, or the difference is recorded and approved.
2. Every item in section 5 of the plan (security requirements) has a passing test or a written acceptance by the owner.
3. A full run on a clean Windows 10 and a clean Windows 11 machine: install, import, publish, update, uninstall.
4. Checklist sections Publish, WordPress, Archive search, Folder monitor, Updates, and Help and other (backup lines) are fully marked.
