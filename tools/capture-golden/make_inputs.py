"""Generate the synthetic fixture recordings and their stored segments.

    python tools/capture-golden/make_inputs.py [--media fixtures/media]

Writes, for each fixture in ``fixture_defs.FIXTURES``:

* ``<media>/<name>.flac`` or ``.wav``: the recording.
* ``<media>/<name>.segments.json``: the timed lines "heard" in it, which the
  capture script feeds to the legacy logic in place of a speech model.

The audio is tones and digital silence drawn with numpy (no recorded sound),
plus, for ``speech-clip``, speech synthesised offline by espeak-ng. The
committed files are the inputs of record; regenerating them with a different
FFmpeg or espeak-ng build may change their bytes (and so every golden hash),
so only regenerate when a fixture is deliberately changed.

Needs: numpy, ffmpeg on PATH (FLAC encoding), espeak-ng on PATH (speech-clip).
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from fixture_defs import FIXTURES, SAMPLE_RATE, layout  # noqa: E402

REPO = Path(__file__).resolve().parents[2]


def _tone(n, freq, amp, rate):
    t = np.arange(n) / rate
    wave_ = amp * np.sin(2 * np.pi * freq * t)
    ramp = min(n // 2, int(0.01 * rate))
    if ramp:
        env = np.ones(n)
        env[:ramp] = np.linspace(0, 1, ramp)
        env[-ramp:] = np.linspace(1, 0, ramp)
        wave_ *= env
    return wave_


def draw(blocks, duration, segments, rate=SAMPLE_RATE):
    """Song blocks: a 0.5 s 440 Hz tone every 5 s. Speech: a 0.5 s 220 Hz tone at each line start."""
    out = np.zeros(int(round(duration * rate)), dtype=np.float64)

    def put(at, length, freq, amp):
        a = int(round(at * rate))
        b = min(len(out), a + int(round(length * rate)))
        if b > a:
            out[a:b] += _tone(b - a, freq, amp, rate)

    for start, end, kind, _lines in blocks:
        if kind == "song":
            t = start
            while t + 0.5 <= end:
                put(t, 0.5, 440.0, 0.25)
                t += 5.0
    for seg in segments:
        block = next(b for b in blocks if b[0] <= seg["start"] < b[1])
        if block[2] == "speech":
            put(seg["start"], min(0.5, seg["end"] - seg["start"]), 220.0, 0.08)
    return out


def write_wav(path, samples, rate):
    pcm = np.clip(np.round(samples * 32767), -32768, 32767).astype("<i2")
    with wave.open(str(path), "wb") as handle:
        handle.setnchannels(1)
        handle.setsampwidth(2)
        handle.setframerate(rate)
        handle.writeframes(pcm.tobytes())


def to_flac(wav, flac):
    subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i", str(wav),
                    "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact",
                    "-c:a", "flac", "-compression_level", "12", str(flac)], check=True)


def speech_clip(lines, tmp):
    """espeak-ng each sentence, then join with fixed pauses so line times are exact."""
    rate = 16000
    lead, pause = 0.5, 0.6
    pieces, segments, t = [np.zeros(int(lead * rate))], [], lead
    for index, line in enumerate(lines):
        raw = Path(tmp) / f"line{index}.wav"
        subprocess.run(["espeak-ng", "-v", "en-us", "-s", "150", "-w", str(raw), line], check=True)
        resampled = Path(tmp) / f"line{index}-16k.wav"
        subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i", str(raw),
                        "-ac", "1", "-ar", str(rate), "-c:a", "pcm_s16le", str(resampled)], check=True)
        with wave.open(str(resampled), "rb") as handle:
            data = np.frombuffer(handle.readframes(handle.getnframes()), dtype="<i2").astype(np.float64) / 32768
        # Trim espeak's own leading/trailing silence so the stored times are tight.
        loud = np.flatnonzero(np.abs(data) > 0.01)
        data = data[loud[0]:loud[-1] + 1] if len(loud) else data
        length = len(data) / rate
        segments.append(dict(start=round(t, 2), end=round(t + length, 2), text=" " + line))
        pieces += [data, np.zeros(int(pause * rate))]
        t += length + pause
    return np.concatenate(pieces), rate, segments


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--media", type=Path, default=REPO / "fixtures" / "media")
    parser.add_argument("--only", nargs="*", help="fixture names to (re)generate")
    args = parser.parse_args(argv)
    args.media.mkdir(parents=True, exist_ok=True)
    for name, spec in FIXTURES.items():
        if args.only and name not in args.only:
            continue
        with tempfile.TemporaryDirectory() as tmp:
            if spec.get("speech"):
                samples, rate, segments = speech_clip(spec["speech"], tmp)
            else:
                segments = layout(spec["blocks"])
                samples, rate = draw(spec["blocks"], spec["duration"], segments), SAMPLE_RATE
            target = args.media / f"{name}.{spec['container']}"
            if spec["container"] == "wav":
                write_wav(target, samples, rate)
            else:
                wav = Path(tmp) / "out.wav"
                write_wav(wav, samples, rate)
                to_flac(wav, target)
        (args.media / f"{name}.segments.json").write_text(
            json.dumps(segments, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        print(f"{target.name}: {target.stat().st_size} bytes, {len(segments)} segments")


if __name__ == "__main__":
    main()
