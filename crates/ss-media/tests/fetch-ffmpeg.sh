#!/usr/bin/env bash
# FFmpeg for the ss-media tests on Linux, as CI runs them.
#
#   bash crates/ss-media/tests/fetch-ffmpeg.sh            # fetch, then run the tests
#   bash crates/ss-media/tests/fetch-ffmpeg.sh --fetch    # fetch only; prints the folder
#
# Fetches BtbN's Linux x64 LGPL static FFmpeg 8.1 build, the one the golden
# files were captured with (fixtures/golden/README.md), into
# ~/.cache/ss-media-ffmpeg unless it is already there with the right SHA-256.
# The archive is checked against its pinned SHA-256, and the two programs
# against the pins compiled into ss-media (crates/ss-media/src/ffmpeg/pins.rs),
# so a changed download is refused either way.
#
# BtbN keeps dated releases for a few weeks only. If the release is gone, set
# SS_FFMPEG_MIRROR to a folder URL holding the same archive (for example a
# release of this repository); it is checked against the same hash.
#
# The app never uses this: it ships with the Windows bundle in vendor/ffmpeg/.
set -euo pipefail

tag=autobuild-2026-11-28-13-45
name=ffmpeg-n8.1.3-1004-g8524289d26-linux64-lgpl-8.1
archive_sha=675c01f8ecb1bd656f4c9b0772f5bd7cebc565fab34594e06d3a63677fb6d9b6
ffmpeg_sha=3fe85649a83ac5e41ff028f71a11321dec9293948c84c84d4af41a58b3630e3c
ffprobe_sha=0a2f04fa3757a70f6c1b2dae435f979d0222ef27005252bbc0c24c9708104c58

cache="${HOME}/.cache/ss-media-ffmpeg"
dir="$cache/linux64-n8.1.3-1004-g8524289d26"

have() { # file sha256
  echo "$2  $1" | sha256sum -c --status 2>/dev/null
}

if ! have "$dir/ffmpeg" "$ffmpeg_sha" || ! have "$dir/ffprobe" "$ffprobe_sha"; then
  mkdir -p "$cache"
  work="$(mktemp -d "$cache/fetch.XXXXXX")"
  trap 'rm -rf "$work"' EXIT
  fetched=""
  for base in "https://github.com/BtbN/FFmpeg-Builds/releases/download/$tag" ${SS_FFMPEG_MIRROR:+"$SS_FFMPEG_MIRROR"}; do
    if curl -fsSL --retry 3 -o "$work/$name.tar.xz" "$base/$name.tar.xz"; then
      if have "$work/$name.tar.xz" "$archive_sha"; then
        fetched=yes
        break
      fi
      echo "::warning::$base gave an archive with the wrong SHA-256; not used" >&2
    fi
  done
  if [ -z "$fetched" ]; then
    echo "::error::Could not fetch $name.tar.xz with SHA-256 $archive_sha. Set SS_FFMPEG_MIRROR." >&2
    exit 1
  fi
  # Only the two programs; nothing else from the archive is used.
  tar -xJf "$work/$name.tar.xz" -C "$work" "$name/bin/ffmpeg" "$name/bin/ffprobe"
  have "$work/$name/bin/ffmpeg" "$ffmpeg_sha"
  have "$work/$name/bin/ffprobe" "$ffprobe_sha"
  rm -rf "$dir"
  mkdir -p "$dir"
  mv "$work/$name/bin/ffmpeg" "$work/$name/bin/ffprobe" "$dir/"
fi
echo "$ffmpeg_sha  $dir/ffmpeg" | sha256sum -c
echo "$ffprobe_sha  $dir/ffprobe" | sha256sum -c

if [ "${1:-}" = "--fetch" ]; then
  echo "$dir"
  exit 0
fi

SS_FFMPEG_DIR="$dir" SS_FFMPEG_REQUIRED=1 \
  cargo nextest run -p ss-media --locked --no-capture
