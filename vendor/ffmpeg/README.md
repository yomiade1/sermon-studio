# Bundled FFmpeg for Windows x64

Sermon Studio runs one FFmpeg: the copy shipped in an `ffmpeg` folder beside the app. It never looks on `PATH`, in the current folder or in WinGet, and nothing can point it elsewhere. Before every run, `ss-media` hashes the program and its libraries and compares them with SHA-256 values compiled into the app (`crates/ss-media/src/ffmpeg/pins.rs`); a changed or missing file stops the run.

The build is BtbN's Windows x64 LGPL shared build `n8.1.3-1004-g8524289d26-20261128` (FFmpeg source revision [8524289d26](https://github.com/FFmpeg/FFmpeg/commit/8524289d26)), from release [`autobuild-2026-11-28-13-45`](https://github.com/BtbN/FFmpeg-Builds/releases/tag/autobuild-2026-11-28-13-45) of [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds). It is the same FFmpeg 8.1 revision, from the same release, as the Linux build the golden files were captured with (`fixtures/golden/README.md`).

## Why not the 1.1.1 build

Sermon Studio 1.1.1 ships `n8.1.3-24-g92611900bb-20261027` (archive SHA-256 `092b5e24…adb5`). That archive came from BtbN's floating `latest` release, which now holds newer builds, and BtbN's dated releases are kept for a few weeks only, so it can no longer be downloaded. On 2026-11-29 the owner approved re-pinning to the golden revision instead. The 1.1.1 record is kept unchanged in [`legacy-1.1.1/`](legacy-1.1.1/) for history (the record files with their CRLF line endings, and its `ffmpeg-approval.json`); nothing reads it.

## What is here, and what is not

| File | What it is |
| --- | --- |
| `origin.json` | The archive: name `ffmpeg-n8.1.3-1004-g8524289d26-win64-lgpl-shared-8.1.zip`, size 81,587,807 bytes, SHA-256 `2e38ba854a985c50a7aa75ddff5a7390fb5eadb541854a5e70636eccfdbfdcd3`, its address and how it was checked |
| `SOURCE.txt` | Where the archive, build recipes and source come from, and what licence compliance still needs |
| `BUILD.txt` | The version, compiler and configuration compiled into `ffmpeg.exe` and `ffprobe.exe`, and the library versions from the archive's headers |
| `upstream/LICENSE.txt` | The licence text shipped in the archive (the same bytes as in the 1.1.1 archive) |
| `../ffmpeg-approval.json` | The SHA-256 of every file of the bundle (225 files), and the approval state |
| `legacy-1.1.1/` | The 1.1.1 record, for history only |

The programs, the libraries and the rest of the upstream tree are **not** in the repository. `fetch_bundle.py` rebuilds the bundle from the archive.

### How the archive was checked

On 2026-11-29 the archive and the release's [`checksums.sha256`](https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-11-28-13-45/checksums.sha256) were downloaded from their release-asset addresses, and `sha256sum -c --ignore-missing checksums.sha256` passed. The same checksum file lists the Linux archive the golden files used (`675c01f8…6d9b6`). GitHub's release API was not reachable from that session, so `origin.json` has no asset id or publish time, unlike the 1.1.1 one.

### What differs from the 1.1.1 record

The 1.1.1 integration tool ran each program on Windows and kept its `-version` output (`ffmpeg.exe.version.txt`, `ffprobe.exe.version.txt`) and `ffmpeg -L` output (`LICENSE.txt`). This bundle was pinned without a Windows machine, so those three files are replaced by `BUILD.txt`, which says the same things read from the files themselves, and `version_output_sha256` in the approval record is empty. Running the programs is done instead by `fetch_bundle.py --check-run` in the Windows CI job: it refuses the bundle unless both programs report `n8.1.3-1004-g8524289d26-20261128`, a configuration with `--enable-version3` and `--enable-libmp3lame` and without `--enable-gpl` or `--enable-nonfree`, and `ffmpeg -L` reports the LGPL version 3.

The configuration matches 1.1.1's except `--disable-libzvbi` (1.1.1 had `--enable-libzvbi`, a teletext decoder Sermon Studio does not use).

## Licence: LGPL, not GPL

The build is BtbN's `lgpl` variant: FFmpeg under the GNU Lesser General Public License, version 3 or later, as shared libraries the app does not link against (it runs the programs). BtbN's `gpl` variants of the same release add GPL-only parts (such as libx264) and would make the bundle GPL; do not switch to them. Keep the `lgpl-shared` archive.

`distribution_approved` in `../ffmpeg-approval.json` is `false`. Only the owner sets it to `true`, after the licence review (A10): the exact corresponding source, patches and dependency sources must be kept and offered before a public release.

## Building the bundle

```bash
python3 -I vendor/ffmpeg/fetch_bundle.py --archive path/to/ffmpeg-n8.1.3-1004-g8524289d26-win64-lgpl-shared-8.1.zip
# or
python3 -I vendor/ffmpeg/fetch_bundle.py --url https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-11-28-13-45/ffmpeg-n8.1.3-1004-g8524289d26-win64-lgpl-shared-8.1.zip
```

It checks the archive's size and SHA-256 against `origin.json`, extracts it as the 1.1.1 integration tool did (`ffmpeg.exe`, `ffprobe.exe` and the seven DLLs at the top, everything else under `upstream/`, `ffplay.exe` left out), adds the record files, and refuses the result unless it holds exactly the files in `ffmpeg-approval.json` with exactly those hashes. The bundle lands in `vendor/ffmpeg/dist/` (ignored by git); the installer ships it as the `ffmpeg` folder beside the app, and the ss-media tests use it on Windows. `--check-run` (Windows only) runs the programs as described above. `--release` refuses while distribution is not approved.

On Windows, `bash crates/ss-media/tests/fetch-ffmpeg.sh` fetches the archive into `~/.cache/ss-media-ffmpeg` (checked against the same SHA-256), builds `dist/` with `--check-run`, and runs the ss-media tests against it. CI does this on every run.

BtbN's dated releases are kept for a few weeks only. Before this one goes, the owner should put the archive somewhere durable they control, such as a release of this repository, and set the repository variable `SS_FFMPEG_MIRROR` to that folder's address; CI and the fetch script check a mirrored copy against the same hash.

## Re-pinning

1. Download a new `win64-lgpl-shared` archive and its release's `checksums.sha256`; check one against the other.
2. Update `origin.json`, `SOURCE.txt` and `BUILD.txt`, then run `fetch_bundle.py --archive … --write-approval`, which writes `../ffmpeg-approval.json` with `distribution_approved: false`.
3. Copy the program and DLL hashes into `pins.rs`; its tests check them against the approval record and the version against `origin.json`.
4. Update the archive hash in `crates/ss-media/tests/fetch-ffmpeg.sh` and the cache key in `.github/workflows/ci.yml`.
5. Move the old record into a `legacy-<version>/` folder, and get the owner's approval.

## Linux, for tests only

The Linux tests use BtbN's Linux x64 LGPL static build `n8.1.3-1004-g8524289d26-20261128`, the build the golden files were captured with. `crates/ss-media/tests/fetch-ffmpeg.sh` fetches and checks it; its two programs are pinned in `pins.rs` for Linux builds only. It is never shipped.
