#!/usr/bin/env bash
# Speech engine smoke test, as CI runs it (Linux and Windows Git Bash).
#
#   bash crates/ss-speech/tests/smoke.sh
#
# Fetches the two smallest pinned models into ~/.cache/ss-speech-models if they
# are not already there with the right SHA-256, lints the whisper.cpp engine,
# and runs crates/ss-speech/tests/smoke.rs against fixtures/media/speech-clip.flac.
# The URLs and hashes match crates/ss-speech/src/models.rs.
set -euo pipefail

dir="${HOME}/.cache/ss-speech-models"
mkdir -p "$dir"

fetch() { # name url sha256
  local file="$dir/$1"
  if ! echo "$3  $file" | sha256sum -c --status 2>/dev/null; then
    rm -f "$file" "$file.part"
    curl -fsSL --retry 3 -o "$file.part" "$2"
    mv "$file.part" "$file"
  fi
  echo "$3  $file" | sha256sum -c
}

fetch ggml-tiny.en-q5_1.bin \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-tiny.en-q5_1.bin \
  c77c5766f1cef09b6b7d47f21b546cbddd4157886b3b5d6d4f709e91e66c7c2b
fetch ggml-silero-v6.2.0.bin \
  https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin \
  2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987

cargo clippy -p ss-speech --all-targets --features whisper --locked -- -D warnings

native() { if command -v cygpath >/dev/null; then cygpath -w "$1"; else echo "$1"; fi; }
SS_SPEECH_SMOKE_MODEL="$(native "$dir/ggml-tiny.en-q5_1.bin")" \
SS_SPEECH_SMOKE_VAD="$(native "$dir/ggml-silero-v6.2.0.bin")" \
SS_SPEECH_SMOKE_REQUIRED=1 \
  cargo nextest run -p ss-speech --features whisper --locked --no-capture

# The pipeline end to end with the real engine (crates/ss-pipeline/tests/whisper_smoke.rs).
SS_SPEECH_SMOKE_MODEL="$(native "$dir/ggml-tiny.en-q5_1.bin")" \
SS_SPEECH_SMOKE_VAD="$(native "$dir/ggml-silero-v6.2.0.bin")" \
SS_SPEECH_SMOKE_REQUIRED=1 \
  cargo nextest run -p ss-pipeline --features whisper --test whisper_smoke --locked --no-capture
