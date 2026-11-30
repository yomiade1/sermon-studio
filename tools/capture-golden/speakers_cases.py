"""Data-driven cases for the speakers port (P3-07): 1.1.1 ``core/speakers.py``.

``speakers_cases`` runs the legacy ``diarize`` on synthetic recordings and
records what it returned (the speaker names, every part with its exact times
and speaker, the method), or the exception it raised.

The recordings are made here from integer recipes that the Rust test
(``crates/ss-transcript/tests/speakers_golden.rs``) rebuilds sample for sample:
square and sawtooth waves, noise from a fixed linear congruential generator
smoothed by a running mean, and silence, as 16-bit values divided by 32768 the
way 1.1.1's ``decode_pcm`` gives them. Two cases use the legacy test's own sine
recordings (``tests/test_speakers.py``); their samples are not reproduced bit
for bit in Rust, so only clear-cut results are recorded for them. Everything
is invented; no real voice or recording is used.

Run on its own, it writes the file without the rest of the capture:

    python tools/capture-golden/speakers_cases.py --legacy /path/to/sermon-project \\
        --out fixtures/golden/common/speakers_cases.json
"""
from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path
from types import SimpleNamespace

import numpy as np

AMP = 6000


def piece(kind, seconds, rate, arg, seed):
    """One stretch of a recording as int64 values, by ``kind``."""
    n = int(seconds * rate)
    i = np.arange(n, dtype=np.int64)
    if kind == "silence":
        return np.zeros(n, dtype=np.int64)
    if kind == "square":  # arg: period in samples
        return np.where((i % arg) < arg // 2, AMP, -AMP).astype(np.int64)
    if kind == "saw":  # arg: period in samples
        return (i % arg) * (2 * AMP) // arg - AMP
    if kind == "noise":  # arg: running-mean length
        state = seed
        raw = np.empty(n + arg, dtype=np.int64)
        for k in range(n + arg):
            state = (state * 1103515245 + 12345) % 2147483648
            raw[k] = (state >> 16) - 16384
        sums = np.cumsum(raw)
        out = (sums[arg:] - sums[:-arg]) // arg
        return out[:n] * 2
    if kind == "quiet":  # a square wave too quiet to count
        return np.where((i % arg) < arg // 2, 20, -20).astype(np.int64)
    raise ValueError(kind)


def build(recipe, rate):
    """The float32 samples of ``recipe``: [kind, seconds, arg, seed] stretches."""
    parts = [piece(k, s, rate, a, seed) for k, s, a, seed in recipe]
    values = np.clip(np.concatenate(parts), -32768, 32767).astype(np.int16)
    return values.astype(np.float32) / 32768.0


def sines(rate):
    """The legacy test's two tones, 8 s each (``tests/test_speakers.py``)."""
    t = np.arange(rate * 8) / rate
    return np.concatenate([.2 * np.sin(2 * np.pi * 180 * t), .2 * np.sin(2 * np.pi * 800 * t)])


A = ["square", 6, 80, 0]        # 200 Hz square
B = ["noise", 6, 3, 7]          # bright noise
C = ["saw", 6, 37, 0]           # 432 Hz sawtooth
D = ["noise", 6, 24, 11]        # dull noise
GAP = ["silence", 1, 0, 0]

CASES = [
    # name, recording, rate, segments [[start, end]], count
    ("silence, insufficient evidence (legacy test)", ["zeros", 64000], 16000, [[0, 4]], 2),
    ("two tones (legacy test)", ["sines"], 16000, [[0, 16]], 2),
    ("two voices taking turns", [A, B, A, B, A, B], 16000, [[0, 36]], 2),
    ("two voices with gaps and odd times", [A, GAP, B, GAP, A, GAP, B, GAP, A, GAP, B], 16000,
     [[0.25, 5.9], [5.5, 6.75], [7.0, 13.0], [14.1, 20.000000000000004], [21.0, 27.0],
      [28.0, 34.3], [35.0, 371.40999999999997], [35.5, 41.0]], 2),
    ("three voices", [A, C, D, A, C, D, A, C, D], 16000, [[0, 54]], 3),
    ("three groups asked of two voices", [A, B, A, B, A, B], 16000, [[0, 36]], 3),
    ("one voice", [A, A, A], 16000, [[0, 18]], 1),
    ("quiet and short parts are not known", [A, ["quiet", 4, 80, 0], B, A, B], 16000,
     [[0, 6], [6, 10], [10.0, 10.5], [10.9, 16.0], [16.0, 28.0]], 2),
    ("segments out of order, outside and backwards", [A, B, A, B], 16000,
     [[12, 24], [0, 6], [-1, 3], [6, 12], [30, 20], [20, 24.05], [23, 24.2], [24.0, 25.0]], 2),
    ("8 kHz recording", [A, B, A, B], 8000, [[0, 24]], 2),
    ("too little speech for the groups", [A, B], 16000, [[0, 3]], 2),
    ("no segments", [A, B], 16000, [], 2),
    ("too many groups", [A], 16000, [[0, 6]], 13),
    ("no groups", [A], 16000, [[0, 6]], 0),
    ("rate under 8 kHz", [A], 7999, [[0, 6]], 2),
]


def recording(spec, rate):
    if spec[0] == "zeros":
        return np.zeros(spec[1])
    if spec[0] == "sines":
        return sines(rate)
    return build(spec, rate)


def speakers_cases(L):
    """Runs 1.1.1 ``diarize`` on each case."""
    out = []
    for name, spec, rate, segments, count in CASES:
        samples = recording(spec, rate)
        segs = [SimpleNamespace(start=float(a), end=float(b)) for a, b in segments]
        case = {"name": name, "recording": spec, "rate": rate, "segments": segments, "count": count,
                "samples": int(len(samples))}
        try:
            result = L.speakers.diarize(samples, rate, segs, count)
        except ValueError as error:
            case["error"] = str(error)
        else:
            case["result"] = {
                "labels": result["labels"],
                "turns": [[t["start"], t["end"], t["speaker"]] for t in result["turns"]],
                "method": result["method"],
                "preacher": result["preacher"],
                "experimental": result["experimental"],
                "all_unverified": all(not t["verified"] and not t["overlap"] for t in result["turns"]),
            }
            assert all(math.isfinite(x) for t in result["turns"] for x in (t["start"], t["end"]))
        out.append(case)
    return out


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--legacy", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.legacy.resolve()))
    from sermon_studio.core import speakers
    cases = speakers_cases(SimpleNamespace(speakers=speakers))
    args.out.write_text(json.dumps(cases, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
