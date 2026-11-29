# Bundled FFmpeg for Windows x64

Sermon Studio runs one FFmpeg: the copy shipped in an `ffmpeg` folder beside the app. It never looks on `PATH`, in the current folder or in WinGet, and nothing can point it elsewhere. Before every run, `ss-media` hashes the program and its libraries and compares them with SHA-256 values compiled into the app (`crates/ss-media/src/ffmpeg/pins.rs`); a changed or missing file stops the run.

The build is the one Sermon Studio 1.1.1 ships: BtbN's Windows x64 LGPL shared build `n8.1.3-24-g92611900bb-20261027` (FFmpeg source revision [92611900bb](https://github.com/FFmpeg/FFmpeg/commit/92611900bb)), from [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds).

## What is here, and what is not

The repository keeps the bundle's record, copied unchanged from the 1.1.1 repository (`yomiade1/sermon-project`, `vendor/`):

| File | What it is |
| --- | --- |
| `origin.json` | The publisher's release metadata for the archive: asset id `682569185`, name `ffmpeg-n8.1-latest-win64-lgpl-shared-8.1.zip`, size 81,640,498 bytes, SHA-256 `092b5e24b2247a93aac5307507feee412c7dc8548d6aa94e8ccaaef3a3b1adb5`, published 2026-10-27 |
| `SOURCE.txt` | Where the archive, build recipes and source come from, and what licence compliance still needs |
| `LICENSE.txt` | `ffmpeg -L` output (LGPL version 3 or later) |
| `upstream/LICENSE.txt` | The licence text shipped in the archive |
| `ffmpeg.exe.version.txt`, `ffprobe.exe.version.txt` | `-version` output of each program: version and configuration |
| `../ffmpeg-approval.json` | The SHA-256 of every file of the bundle (227 files), and the approval state: `distribution_approved` is `false` until the licence review (A10) is done |

The record files are byte for byte the 1.1.1 ones (CRLF line endings included; `.gitattributes` keeps git from changing them), so their hashes still match `ffmpeg-approval.json`. `ffmpeg-approval.json` itself is stored with LF line endings, as the repository stores all text; its content is unchanged.

The programs, the libraries and the rest of the upstream tree are **not** in the repository. `fetch_bundle.py` rebuilds the bundle from the archive at packaging time.

## Building the bundle

```bash
python3 -I vendor/ffmpeg/fetch_bundle.py --archive path/to/ffmpeg-n8.1-latest-win64-lgpl-shared-8.1.zip
# or
python3 -I vendor/ffmpeg/fetch_bundle.py --url https://<a mirror the owner controls>/ffmpeg-n8.1-latest-win64-lgpl-shared-8.1.zip
```

It checks the archive's size and SHA-256 against `origin.json`, extracts it as the 1.1.1 integration tool did (`ffmpeg.exe`, `ffprobe.exe` and the seven DLLs at the top, everything else under `upstream/`, `ffplay.exe` left out), adds the record files, and refuses the result unless it holds exactly the files in `ffmpeg-approval.json` with exactly those hashes. The bundle lands in `vendor/ffmpeg/dist/` (ignored by git); the installer ships it as the `ffmpeg` folder beside the app. `--release` refuses while distribution is not approved.

**The archive cannot be downloaded from its original address any more.** It came from BtbN's floating `latest` release, which now holds newer builds, and BtbN's dated releases are kept for a few weeks only (in November 2026 the dated tags for 26 and 27 October no longer existed). A retained copy is needed: the 1.1.1 developer's `build/ffmpeg-verified.zip`, or the bundle inside a 1.1.1 installer. The owner should put that archive somewhere durable they control, such as a release of this repository, and pass its address with `--url`.

## The trust anchor: which hash is right

The 1.1.1 `vendor/README.md` says the archive's SHA-256 is `09772a308ccee4304e93ad1137d513e16710e83f56161bc626e2df4e5d3b6b5b` and the version `n8.1.3-24-g92611900bb-20261026`. `origin.json` and `SOURCE.txt` say `092b5e24b2247a93aac5307507feee412c7dc8548d6aa94e8ccaaef3a3b1adb5` and `…-20261027`. The rebuild pins the second pair:

- `origin.json` and `SOURCE.txt` were written by the 1.1.1 integration tool (`tools/vendor_ffmpeg.py`), which refuses to run unless the archive's SHA-256 and size equal the `digest` and `size` in the publisher's own release metadata. `origin.json` keeps that metadata: GitHub's asset record, digest included.
- `ffmpeg.exe.version.txt`, which is the program's own `-version` output, says `n8.1.3-24-g92611900bb-20261027`, and its hash is in `ffmpeg-approval.json`.
- The README was written by hand; its date and hash match neither.

The published release could not be checked directly: the `latest` release has moved on, the dated releases from October are gone, and the release listing (GitHub's API) was not reachable from the session that did this work. So the pin rests on the publisher metadata recorded at integration time. The app itself does not depend on the archive hash: it pins `ffmpeg.exe`, `ffprobe.exe` and the DLLs, whose hashes are in `ffmpeg-approval.json`.

## Linux, for tests only

The Linux tests use BtbN's Linux x64 LGPL static build `n8.1.3-1004-g8524289d26-20261128`, the build the golden files were captured with (`fixtures/golden/README.md`). `crates/ss-media/tests/fetch-ffmpeg.sh` fetches and checks it; its two programs are pinned in `pins.rs` for Linux builds only. It is never shipped.
