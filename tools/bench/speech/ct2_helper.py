"""The benchmark's CTranslate2 runner: faster-whisper in the legacy venv.

Run with the legacy Python (3.11, `faster-whisper==1.2.1`, `ctranslate2==4.8.4`,
pinned as in the legacy requirements.txt); `bench.py` starts it once per
recording and reads the JSON it writes.

    python -I -B ct2_helper.py --model DIR --audio rec.wav --out result.json
        [--legacy-repo PATH]        # run 1.1.1's own chunking code (core/chunks.py)
        [--ranges 0:305000,...]     # or recognise these ranges (ms), one call each
        [--word-timestamps] [--threads 4] [--device cpu|cuda] [--compute-type int8]

With --legacy-repo the recording goes through 1.1.1's `transcribe_chunks` and
`transcribe_samples` exactly (300 s chunks, 5 s overlap, midpoint ownership),
with 1.1.1's settings: model small, int8, English, beam 5, VAD on. The legacy
code is only imported, never changed; nothing is written beside it (-B).
"""
from __future__ import annotations

import argparse
import json
import sys
import time
import wave
from pathlib import Path

import numpy as np


def read_wav(path: str) -> np.ndarray:
    with wave.open(path, "rb") as w:
        if w.getframerate() != 16000 or w.getnchannels() != 1 or w.getsampwidth() != 2:
            raise SystemExit("audio must be 16 kHz mono 16-bit WAV")
        return np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768.0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--audio", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--legacy-repo")
    parser.add_argument("--ranges")
    parser.add_argument("--word-timestamps", action="store_true")
    parser.add_argument("--threads", type=int, default=0)
    parser.add_argument("--device", default="cpu")
    parser.add_argument("--compute-type", default="int8")
    parser.add_argument("--beam", type=int, default=5)
    args = parser.parse_args()

    import ctranslate2
    import faster_whisper
    from faster_whisper import WhisperModel

    audio = read_wav(args.audio)
    seconds = len(audio) / 16000
    started = time.perf_counter()
    model = WhisperModel(args.model, device=args.device, compute_type=args.compute_type,
                         cpu_threads=args.threads, local_files_only=True)
    load_seconds = time.perf_counter() - started
    result = {"engine": f"CTranslate2 {ctranslate2.__version__} (faster-whisper {faster_whisper.__version__})",
              "model": Path(args.model).name, "device": {"kind": args.device, "threads": args.threads},
              "compute_type": args.compute_type, "beam_size": args.beam,
              "audio_seconds": seconds, "load_seconds": load_seconds}

    if args.legacy_repo:
        sys.path.insert(0, str(Path(args.legacy_repo).resolve()))
        from sermon_studio.core.chunks import transcribe_chunks
        from sermon_studio.core.transcriber import TranscribeOptions, transcribe_samples

        class Job:  # the parts of core/models.py Job that transcribe_chunks touches
            cuts: list = []
            processing_records: dict = {}

            def save_checkpoint(self):
                pass

        options = TranscribeOptions(model="small", device=args.device, compute_type=args.compute_type,
                                    beam_size=args.beam, vad_filter=True, cpu_threads=args.threads)
        options._recognition_receipt = {}  # skip hashing model files; not part of recognition
        started = time.perf_counter()
        segments = transcribe_chunks(Job(), "service/chunks", "bench", model, audio, options, transcribe_samples)
        result["transcribe_seconds"] = time.perf_counter() - started
        result["merged"] = [{"start": round(s.start * 1000), "end": round(s.end * 1000), "text": s.text}
                            for s in segments]
    else:
        ranges = [tuple(int(x) for x in r.split(":")) for r in args.ranges.split(",")] if args.ranges \
            else [(0, round(seconds * 1000))]
        out = []
        total = 0.0
        for start_ms, end_ms in ranges:
            a, b = start_ms * 16, min(len(audio), end_ms * 16)
            t = time.perf_counter()
            segs, _ = model.transcribe(audio[a:b], language="en", beam_size=args.beam, vad_filter=True,
                                       word_timestamps=args.word_timestamps)
            items = []
            for s in segs:  # the generator does the work
                item = {"start": round(s.start * 1000) + start_ms, "end": round(s.end * 1000) + start_ms,
                        "text": s.text, "words": []}
                for w in s.words or []:
                    item["words"].append({"start": round(w.start * 1000) + start_ms,
                                          "end": round(w.end * 1000) + start_ms,
                                          "text": w.word, "probability": w.probability})
                items.append(item)
            took = time.perf_counter() - t
            total += took
            print(f"range {start_ms}-{end_ms} ms: {took:.1f} s", file=sys.stderr, flush=True)
            out.append({"start_ms": start_ms, "end_ms": end_ms, "seconds": took, "segments": items})
        result["transcribe_seconds"] = total
        result["ranges"] = out

    Path(args.out).write_text(json.dumps(result), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
