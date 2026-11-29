#!/usr/bin/env bash
# FFmpeg for the ss-media tests, as CI runs them (Linux and Windows Git Bash).
#
#   bash crates/ss-media/tests/fetch-ffmpeg.sh            # fetch, then run the tests
#   bash crates/ss-media/tests/fetch-ffmpeg.sh --fetch    # fetch only; prints the folder
#
# Both builds are BtbN's LGPL FFmpeg 8.1 from release autobuild-2026-11-28-13-45,
# revision n8.1.3-1004-g8524289d26, the one the golden files were captured with
# (fixtures/golden/README.md).
#
# Linux: the static Linux x64 build, fetched into ~/.cache/ss-media-ffmpeg unless
# it is already there with the right SHA-256. The archive is checked against its
# pinned SHA-256, and the two programs against the pins compiled into ss-media
# (crates/ss-media/src/ffmpeg/pins.rs). Never shipped.
#
# Windows: the shared Windows x64 build the app ships. The archive is cached in
# ~/.cache/ss-media-ffmpeg and checked against its pinned SHA-256 (the one in
# vendor/ffmpeg/origin.json); vendor/ffmpeg/fetch_bundle.py then builds the
# bundle in vendor/ffmpeg/dist, refusing any file that differs from
# vendor/ffmpeg-approval.json, and runs both programs to check their version and
# licence. ss-media checks the files again against its compiled-in pins.
#
# BtbN keeps dated releases for a few weeks only. If the release is gone, set
# SS_FFMPEG_MIRROR to a folder URL holding the same archive (for example a
# release of this repository); it is checked against the same hash.
set -euo pipefail

tag=autobuild-2026-11-28-13-45
cache="${HOME}/.cache/ss-media-ffmpeg"

case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) platform=windows ;;
  *) platform=linux ;;
esac

if [ "$platform" = windows ]; then
  name=ffmpeg-n8.1.3-1004-g8524289d26-win64-lgpl-shared-8.1
  ext=zip
  archive_sha=2e38ba854a985c50a7aa75ddff5a7390fb5eadb541854a5e70636eccfdbfdcd3
else
  name=ffmpeg-n8.1.3-1004-g8524289d26-linux64-lgpl-8.1
  ext=tar.xz
  archive_sha=675c01f8ecb1bd656f4c9b0772f5bd7cebc565fab34594e06d3a63677fb6d9b6
  ffmpeg_sha=3fe85649a83ac5e41ff028f71a11321dec9293948c84c84d4af41a58b3630e3c
  ffprobe_sha=0a2f04fa3757a70f6c1b2dae435f979d0222ef27005252bbc0c24c9708104c58
  dir="$cache/linux64-n8.1.3-1004-g8524289d26"
fi

have() { # file sha256
  echo "$2  $1" | sha256sum -c --status 2>/dev/null
}

fetch_archive() { # destination
  local base
  for base in "https://github.com/BtbN/FFmpeg-Builds/releases/download/$tag" ${SS_FFMPEG_MIRROR:+"$SS_FFMPEG_MIRROR"}; do
    if curl -fsSL --retry 3 -o "$1" "$base/$name.$ext"; then
      if have "$1" "$archive_sha"; then
        return 0
      fi
      echo "::warning::$base gave an archive with the wrong SHA-256; not used" >&2
    fi
  done
  rm -f "$1"
  echo "::error::Could not fetch $name.$ext with SHA-256 $archive_sha. Set SS_FFMPEG_MIRROR." >&2
  exit 1
}

if [ "$platform" = windows ]; then
  root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
  dir="$root/vendor/ffmpeg/dist"
  archive="$cache/$name.$ext"
  if ! have "$archive" "$archive_sha"; then
    mkdir -p "$cache"
    fetch_archive "$archive.part"
    mv "$archive.part" "$archive"
  fi
  echo "$archive_sha  $archive" | sha256sum -c
  # -I: the archive is untrusted input; nothing is imported from beside it.
  python -I "$root/vendor/ffmpeg/fetch_bundle.py" \
    --archive "$(cygpath -w "$archive")" --out "$(cygpath -w "$dir")" --check-run
else
  if ! have "$dir/ffmpeg" "$ffmpeg_sha" || ! have "$dir/ffprobe" "$ffprobe_sha"; then
    mkdir -p "$cache"
    work="$(mktemp -d "$cache/fetch.XXXXXX")"
    trap 'rm -rf "$work"' EXIT
    fetch_archive "$work/$name.$ext"
    # Only the two programs; nothing else from the archive is used.
    tar -xJf "$work/$name.$ext" -C "$work" "$name/bin/ffmpeg" "$name/bin/ffprobe"
    have "$work/$name/bin/ffmpeg" "$ffmpeg_sha"
    have "$work/$name/bin/ffprobe" "$ffprobe_sha"
    rm -rf "$dir"
    mkdir -p "$dir"
    mv "$work/$name/bin/ffmpeg" "$work/$name/bin/ffprobe" "$dir/"
  fi
  echo "$ffmpeg_sha  $dir/ffmpeg" | sha256sum -c
  echo "$ffprobe_sha  $dir/ffprobe" | sha256sum -c
fi

if [ "$platform" = windows ]; then
  dir="$(cygpath -w "$dir")"
fi

if [ "${1:-}" = "--fetch" ]; then
  echo "$dir"
  exit 0
fi

SS_FFMPEG_DIR="$dir" SS_FFMPEG_REQUIRED=1 \
  cargo nextest run -p ss-media --locked --no-capture
