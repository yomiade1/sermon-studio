"""Speech engine benchmark: whisper.cpp (whisper-rs) against CTranslate2 (1.1.1's engine).

One command does everything, on Linux or Windows:

    python tools/bench/speech/bench.py all [--dir BENCH_DIR] [--gpu]

Steps (each can be run alone):

    fetch   download and check models and the corpus (fetch.py)
    setup   make the legacy venv (Python 3.11 + 1.1.1's pinned faster-whisper) with uv,
            and build the whisper.cpp runner (cargo, release)
    run     recognise every recording with every configuration
    score   word error rate, chunk-join errors, speed, memory and sizes -> results.json, results.md

BENCH_DIR (default $SS_SPEECH_BENCH_DIR) holds models, corpus, the venv and runs; keep it
outside the repository. `--gpu` adds the graphics-card configurations: CTranslate2 on CUDA
(float16) and whisper.cpp built with Vulkan (needs the Vulkan SDK) -- see ENGINE_DECISION.md.

Only the Python standard library is used here; the CTranslate2 runner runs in the venv.
"""
from __future__ import annotations

import argparse
import difflib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
LEGACY_PINS = ["faster-whisper==1.2.1", "ctranslate2==4.8.4", "onnxruntime==1.31.1", "tokenizers==0.23.3",
               "huggingface-hub==2.3.0", "av==18.1.0", "numpy==2.4.6"]
CHUNK_MS, OVERLAP_MS = 300_000, 5_000  # core/chunks.py: chunk_seconds=300, overlap=5
JOIN_WINDOW_MS = 10_000                # errors within this of a chunk join count as join errors
WINDOWS = os.name == "nt"

# name -> how to run it. "merge" lists the join rules scored for chunked runs.
CONFIGS = {
    # 1.1.1 itself: its own chunk code and settings (small, int8, beam 5, VAD).
    "ct2-small-legacy": {"engine": "ct2", "model": "faster-whisper-small", "legacy": True},
    # CTranslate2 kept, with word times and the join fixed.
    "ct2-small-words": {"engine": "ct2", "model": "faster-whisper-small", "words": True, "merge": ["words"]},
    # whisper.cpp, the same model ("small") at 8 bits, chunked like 1.1.1.
    "wcpp-small-q8": {"engine": "wcpp", "model": "ggml-small-q8_0", "merge": ["words", "legacy"]},
    # One size down for both engines.
    "ct2-base-legacy": {"engine": "ct2", "model": "faster-whisper-base", "legacy": True},
    "wcpp-base-q8": {"engine": "wcpp", "model": "ggml-base-q8_0", "merge": ["words"]},
    # Full precision small, and one size up: slower; run on a subset with --recordings.
    "wcpp-small-f16": {"engine": "wcpp", "model": "ggml-small", "merge": ["words"], "optional": True},
    "wcpp-medium-q5": {"engine": "wcpp", "model": "ggml-medium-q5_0", "merge": ["words"], "optional": True},
}
GPU_CONFIGS = {
    "ct2-small-legacy-cuda": {"engine": "ct2", "model": "faster-whisper-small", "legacy": True,
                              "device": "cuda", "compute_type": "float16"},
    "wcpp-small-q8-vulkan": {"engine": "wcpp", "model": "ggml-small-q8_0", "merge": ["words", "legacy"],
                             "gpu": "whisper-vulkan"},
}


def log(message: str) -> None:
    print(message, file=sys.stderr, flush=True)


# ------------------------------------------------------------------ setup --

def venv_python(bench: Path) -> Path:
    return bench / "venv-ct2" / ("Scripts/python.exe" if WINDOWS else "bin/python")


def setup(bench: Path, gpu: bool) -> None:
    py = venv_python(bench)
    if not py.exists():
        uv = shutil.which("uv")
        if not uv:
            raise SystemExit("Install uv (https://docs.astral.sh/uv/) to make the legacy venv")
        subprocess.run([uv, "venv", "-q", "-p", "3.11", str(bench / "venv-ct2")], check=True)
        subprocess.run([uv, "pip", "install", "-q", "--python", str(py), *LEGACY_PINS], check=True)
    for features in ["whisper"] + (["whisper-vulkan"] if gpu else []):
        subprocess.run(["cargo", "build", "--release", "--locked", "-p", "ss-speech", "--features", features,
                        "--example", "whisper_bench", "--target-dir", str(bench / "target" / features)],
                       cwd=REPO, check=True)


def runner(bench: Path, features: str) -> Path:
    return bench / "target" / features / "release" / "examples" / ("whisper_bench.exe" if WINDOWS else "whisper_bench")


# -------------------------------------------------------------------- run --

def chunk_ranges(duration_ms: int) -> list[tuple[int, int]]:
    """1.1.1's chunk geometry: 300 s chunks, each read with 5 s either side."""
    count = max(1, -(-duration_ms // CHUNK_MS))
    return [(max(0, i * CHUNK_MS - OVERLAP_MS), min(duration_ms, (i + 1) * CHUNK_MS + OVERLAP_MS))
            for i in range(count)]


def run_measured(cmd: list[str], env: dict | None = None) -> tuple[float, int | None]:
    """Run a child; return wall seconds and its peak memory in bytes."""
    started = time.perf_counter()
    proc = subprocess.Popen(cmd, env=env)
    peak = None
    if WINDOWS:
        proc.wait()
        peak = _windows_peak(proc)
    else:
        _, status, usage = os.wait4(proc.pid, 0)
        proc.returncode = os.waitstatus_to_exitcode(status)
        peak = usage.ru_maxrss * 1024  # KiB on Linux
    wall = time.perf_counter() - started
    if proc.returncode != 0:
        raise RuntimeError(f"{cmd[0]} failed with {proc.returncode}")
    return wall, peak


def _windows_peak(proc) -> int | None:
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
                    ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                    ("QuotaPeakPagedPoolUsage", ctypes.c_size_t), ("QuotaPagedPoolUsage", ctypes.c_size_t),
                    ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t), ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                    ("PagefileUsage", ctypes.c_size_t), ("PeakPagefileUsage", ctypes.c_size_t)]
    counters = Counters()
    counters.cb = ctypes.sizeof(Counters)
    ok = ctypes.windll.psapi.GetProcessMemoryInfo(wintypes.HANDLE(int(proc._handle)), ctypes.byref(counters),
                                                  counters.cb)
    return counters.PeakWorkingSetSize if ok else None


def model_path(bench: Path, model: str) -> Path:
    folder = bench / "models" / model
    return folder if model.startswith("faster-whisper") else folder / f"{model}.bin"


def run_one(bench: Path, name: str, cfg: dict, rec: dict, threads: int, legacy_repo: Path) -> None:
    out = bench / "runs" / name / f"{rec['id']}.json"
    if out.exists():
        return
    out.parent.mkdir(parents=True, exist_ok=True)
    wav = bench / "corpus" / rec["wav"]
    duration_ms = round(rec["seconds"] * 1000)
    ranges = ",".join(f"{a}:{b}" for a, b in chunk_ranges(duration_ms))
    part = out.with_suffix(".part")
    if cfg["engine"] == "ct2":
        cmd = [str(venv_python(bench)), "-I", "-B", str(HERE / "ct2_helper.py"), "--model",
               str(model_path(bench, cfg["model"])), "--audio", str(wav), "--out", str(part),
               "--threads", str(threads), "--device", cfg.get("device", "cpu"),
               "--compute-type", cfg.get("compute_type", "int8")]
        cmd += ["--legacy-repo", str(legacy_repo)] if cfg.get("legacy") else ["--ranges", ranges]
        if cfg.get("words"):
            cmd.append("--word-timestamps")
    else:
        cmd = [str(runner(bench, cfg.get("gpu", "whisper"))), "--model", str(model_path(bench, cfg["model"])),
               "--model-id", cfg["model"], "--vad", str(model_path(bench, "ggml-silero-v6.2.0")),
               "--audio", str(wav), "--ranges", ranges, "--threads", str(threads), "--out", str(part)]
        if not cfg.get("gpu"):
            cmd.append("--cpu")
    log(f"run {name} {rec['id']} ({rec['seconds'] / 60:.1f} min)")
    env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1")
    wall, peak = run_measured(cmd, env)
    data = json.loads(part.read_text(encoding="utf-8"))
    data.update({"config": name, "recording": rec["id"], "wall_seconds": wall, "peak_bytes": peak,
                 "threads": threads, "host": host_info()})
    out.write_text(json.dumps(data), encoding="utf-8")
    part.unlink()
    log(f"  {wall:.0f} s wall, RTF {data['transcribe_seconds'] / data['audio_seconds']:.3f}, "
        f"peak {peak / 2**20 if peak else 0:.0f} MiB")


def host_info() -> dict:
    return {"os": platform.platform(), "machine": platform.machine(), "processor": platform.processor(),
            "cpus": os.cpu_count()}


# ------------------------------------------------------------- normaliser --

UK_US = {"neighbour": "neighbor", "neighbours": "neighbors", "honour": "honor", "honours": "honors",
         "honoured": "honored", "labour": "labor", "labours": "labors", "favour": "favor", "favours": "favors",
         "favoured": "favored", "behaviour": "behavior", "colour": "color", "saviour": "savior",
         "endeavour": "endeavor", "endeavours": "endeavors", "endeavoured": "endeavored", "rumour": "rumor",
         "vapour": "vapor", "colours": "colors", "coloured": "colored", "laboured": "labored",
         "honourable": "honorable", "neighbourhood": "neighborhood", "favourable": "favorable", "splendour": "splendor", "clamour": "clamor", "candour": "candor",
         "fervour": "fervor", "rigour": "rigor", "ardour": "ardor", "harbour": "harbor", "odour": "odor",
         "humour": "humor", "valour": "valor", "vigour": "vigor", "parlour": "parlor", "armour": "armor",
         "practise": "practice", "worshipped": "worshiped", "worshipping": "worshiping",
         "worshipper": "worshiper", "worshippers": "worshipers", "travelled": "traveled", "practised": "practiced", "judgement": "judgment", "grey": "gray",
         "connexion": "connection", "shew": "show", "shewed": "showed", "shewn": "shown", "shews": "shows",
         "shewing": "showing", "centre": "center", "theatre": "theater", "realise": "realize",
         "recognise": "recognize", "baptise": "baptize", "baptised": "baptized", "chastise": "chastise",
         "today": "to day", "tomorrow": "to morrow", "forever": "for ever", "everyone": "every one",
         "anyone": "any one", "someone": "some one", "cannot": "can not", "ok": "okay", "mr": "mister",
         "mrs": "missus", "st": "saint", "dr": "doctor"}
ONES = "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen " \
       "sixteen seventeen eighteen nineteen".split()
TENS = "_ _ twenty thirty forty fifty sixty seventy eighty ninety".split()
ORDINAL = {"one": "first", "two": "second", "three": "third", "five": "fifth", "eight": "eighth",
           "nine": "ninth", "twelve": "twelfth"}


def say(n: int) -> str:
    """Numbers as read aloud: 1741 -> seventeen forty one (years), 23 -> twenty three."""
    if n < 20:
        return ONES[n]
    if n < 100:
        return TENS[n // 10] + ("" if n % 10 == 0 else " " + ONES[n % 10])
    if 1100 <= n <= 1999 and n % 100 != 0:
        return say(n // 100) + " " + (say(n % 100) if n % 100 >= 10 else "oh " + ONES[n % 100])
    if n < 1000:
        return ONES[n // 100] + " hundred" + ("" if n % 100 == 0 else " " + say(n % 100))
    if n < 1_000_000:
        return say(n // 1000) + " thousand" + ("" if n % 1000 == 0 else " " + say(n % 1000))
    return " ".join(ONES[int(d)] for d in str(n))


def ordinal(n: int) -> str:
    words = say(n).split()
    last = words[-1]
    words[-1] = ORDINAL.get(last) or (last[:-1] + "ieth" if last.endswith("y") else last + "th")
    return " ".join(words)


def normalise(text: str) -> list[str]:
    """The one normaliser for references and for every engine's output.

    Lower case; curly quotes straightened; apostrophes removed (god's -> gods); hyphens,
    dashes and slashes split words; other punctuation removed; digits read out (years as
    pairs, 19th -> nineteenth, 23:24 -> twenty three twenty four); a short British-to-
    American and compound-word list; nothing else.
    """
    text = text.lower().replace("’", "'").replace("‘", "'").replace("“", '"').replace("”", '"')
    text = re.sub(r"(\d)[,](\d{3})", r"\1\2", text)
    text = re.sub(r"\b(\d+)(st|nd|rd|th)\b", lambda m: " " + ordinal(int(m.group(1))) + " ", text)
    text = re.sub(r"\d+", lambda m: " " + say(int(m.group(0))) + " ", text)
    text = text.replace("'", "")
    text = re.sub(r"[-‐-―/:]", " ", text)
    text = re.sub(r"[^a-z0-9\s]", " ", text)
    words = []
    for word in text.split():
        words.extend(UK_US.get(word, word).split())
    return words


# ---------------------------------------------------------------- scoring --

def align(ref: list[str], hyp: list[str]) -> list[tuple[str, int | None, int | None]]:
    """Word alignment: ('=', i, j), ('S', i, j), ('D', i, None), ('I', None, j).

    Exact matching blocks (difflib, no junk heuristic) anchor the alignment; the gaps
    between them are aligned by Levenshtein distance. On these lengths that is the same as
    a full Levenshtein alignment except, rarely, around long repeated passages.
    """
    ops: list[tuple[str, int | None, int | None]] = []
    matcher = difflib.SequenceMatcher(None, ref, hyp, autojunk=False)
    i = j = 0
    for block in matcher.get_matching_blocks():
        ops.extend(_levenshtein(ref, hyp, i, block.a, j, block.b))
        ops.extend(("=", block.a + k, block.b + k) for k in range(block.size))
        i, j = block.a + block.size, block.b + block.size
    return ops


def _levenshtein(ref, hyp, i0, i1, j0, j1):
    n, m = i1 - i0, j1 - j0
    if n == 0:
        return [("I", None, j0 + k) for k in range(m)]
    if m == 0:
        return [("D", i0 + k, None) for k in range(n)]
    if n * m > 4_000_000:  # a huge gap (a lost chunk): count it without aligning inside
        common = min(n, m)
        return [("S", i0 + k, j0 + k) for k in range(common)] + \
               [("D", i0 + k, None) for k in range(common, n)] + [("I", None, j0 + k) for k in range(common, m)]
    d = [[0] * (m + 1) for _ in range(n + 1)]
    for a in range(n + 1):
        d[a][0] = a
    for b in range(m + 1):
        d[0][b] = b
    for a in range(1, n + 1):
        ra, row, prev = ref[i0 + a - 1], d[a], d[a - 1]
        for b in range(1, m + 1):
            cost = 0 if ra == hyp[j0 + b - 1] else 1
            row[b] = min(prev[b - 1] + cost, prev[b] + 1, row[b - 1] + 1)
    out, a, b = [], n, m
    while a > 0 or b > 0:
        if a > 0 and b > 0 and d[a][b] == d[a - 1][b - 1] + (ref[i0 + a - 1] != hyp[j0 + b - 1]):
            out.append(("=" if ref[i0 + a - 1] == hyp[j0 + b - 1] else "S", i0 + a - 1, j0 + b - 1))
            a, b = a - 1, b - 1
        elif a > 0 and d[a][b] == d[a - 1][b] + 1:
            out.append(("D", i0 + a - 1, None))
            a -= 1
        else:
            out.append(("I", None, j0 + b - 1))
            b -= 1
    return out[::-1]


def wer_counts(ops) -> dict:
    c = {"S": 0, "D": 0, "I": 0, "=": 0}
    for op, _, _ in ops:
        c[op] += 1
    n = c["S"] + c["D"] + c["="]
    return {"ref_words": n, "sub": c["S"], "del": c["D"], "ins": c["I"],
            "wer": (c["S"] + c["D"] + c["I"]) / n if n else 0.0}


# -------------------------------------------------------- joining chunks --

def timed_words(segments: list[dict]) -> list[tuple[str, float, float]]:
    """(text, start ms, end ms) per word; segment-only output gets times spread evenly."""
    out = []
    for s in segments:
        words = s.get("words") or []
        if words:
            out.extend((w["text"], w["start"], w["end"]) for w in words)
            continue
        pieces = s["text"].split()
        span = (s["end"] - s["start"]) / max(1, len(pieces))
        out.extend((p, s["start"] + k * span, s["start"] + (k + 1) * span) for k, p in enumerate(pieces))
    return out


def merge_words(ranges: list[dict], duration_ms: int) -> list[tuple[str, float, float]]:
    """The proposed join: cut each overlap at its longest pause between words, then keep
    the words of the earlier chunk before the cut and of the later chunk after it."""
    result: list[tuple[str, float, float]] = []
    count = len(ranges)
    cuts = []
    for k in range(1, count):
        boundary = k * CHUNK_MS
        lo, hi = boundary - OVERLAP_MS, boundary + OVERLAP_MS
        words = [w for w in timed_words(ranges[k - 1]["segments"]) if w[2] >= lo and w[1] <= hi]
        best, cut = -1.0, boundary
        for a, b in zip(words, words[1:]):
            gap = b[1] - a[2]
            mid = (a[2] + b[1]) / 2
            if lo <= mid <= hi and gap > best:
                best, cut = gap, mid
        cuts.append(cut)
    for k, r in enumerate(ranges):
        start = cuts[k - 1] if k > 0 else -1
        end = cuts[k] if k < count - 1 else float("inf")
        result.extend(w for w in timed_words(r["segments"]) if start <= (w[1] + w[2]) / 2 < end)
    return result


def merge_legacy(ranges: list[dict], duration_ms: int) -> list[tuple[str, float, float]]:
    """1.1.1's join (core/chunks.py): each chunk keeps the segments whose midpoint is in
    its own 300 s; a segment overlapping the previous one in time is folded into it after
    removing the longest run of repeated words."""
    count = len(ranges)
    merged: list[dict] = []
    for index, r in enumerate(ranges):
        start, end = index * CHUNK_MS, min(duration_ms, (index + 1) * CHUNK_MS)
        owned = [s for s in r["segments"]
                 if count == 1 or start <= (s["start"] + s["end"]) / 2 < end
                 or (index == count - 1 and (s["start"] + s["end"]) / 2 == end)]
        for s in owned:
            if merged and s["start"] < merged[-1]["end"]:
                prev = merged[-1]
                before, after = prev["text"].split(), s["text"].split()
                dup = next((n for n in range(min(len(before), len(after)), 0, -1)
                            if [w.casefold() for w in before[-n:]] == [w.casefold() for w in after[:n]]), 0)
                if dup:
                    merged[-1] = {"start": prev["start"], "end": max(prev["end"], s["end"]),
                                  "text": prev["text"].rstrip() + (" " + " ".join(after[dup:]) if after[dup:] else "")}
                    continue
            merged.append({"start": s["start"], "end": s["end"], "text": s["text"]})
    return timed_words(merged)


def hypotheses(run: dict) -> dict[str, list[tuple[str, float, float]]]:
    """Every scored output of one run, by join rule."""
    if "merged" in run:
        return {"legacy": timed_words(run["merged"])}
    duration = round(run["audio_seconds"] * 1000)
    rules = {"words": merge_words, "legacy": merge_legacy}
    cfg = {**CONFIGS, **GPU_CONFIGS}.get(run["config"], {})
    return {rule: rules[rule](run["ranges"], duration) for rule in cfg.get("merge", ["words"])}


def join_errors(ops, hyp_words, hyp_times, duration_ms) -> dict:
    """Errors near chunk joins against the same number of windows elsewhere."""
    joins = [k * CHUNK_MS for k in range(1, -(-duration_ms // CHUNK_MS))]
    if not joins:
        return {"joins": 0}
    # A time for every op: from its hyp word, else from the nearest hyp word before it.
    times, last = [], 0.0
    for op, _, j in ops:
        if j is not None:
            last = (hyp_times[j][0] + hyp_times[j][1]) / 2
        times.append(last)
    near = {"ref": 0, "err": 0, "ins": 0, "del": 0}
    far = {"ref": 0, "err": 0, "ins": 0, "del": 0}
    for (op, i, _), t in zip(ops, times):
        bucket = near if any(abs(t - jt) <= JOIN_WINDOW_MS for jt in joins) else far
        if i is not None:
            bucket["ref"] += 1
        if op != "=":
            bucket["err"] += 1
        if op == "I":
            bucket["ins"] += 1
        if op == "D":
            bucket["del"] += 1
    # Runs of 3 or more words dropped (D) or added (I) in a row: the shape of the
    # 1.1.1 join defect, where a chunk's overlap is lost or heard twice.
    for bucket in (near, far):
        bucket["runs"] = bucket["run_words"] = 0
    k = 0
    while k < len(ops):
        op = ops[k][0]
        end = k
        while end < len(ops) and ops[end][0] == op:
            end += 1
        if op in ("I", "D") and end - k >= 3:
            bucket = near if any(abs(times[k] - jt) <= JOIN_WINDOW_MS for jt in joins) else far
            bucket["runs"] += 1
            bucket["run_words"] += end - k
        k = end
    rate = lambda b: b["err"] / b["ref"] if b["ref"] else 0.0
    return {"joins": len(joins), "near": near, "far": far, "near_wer": rate(near), "far_wer": rate(far)}


def score(bench: Path) -> dict:
    corpus = json.loads((bench / "corpus" / "corpus.built.json").read_text(encoding="utf-8"))
    refs = {r["id"]: normalise((bench / "corpus" / r["ref"]).read_text(encoding="utf-8")) for r in corpus}
    runs: dict[str, dict[str, dict]] = {}
    for path in sorted((bench / "runs").glob("*/*.json")):
        run = json.loads(path.read_text(encoding="utf-8"))
        runs.setdefault(run["config"], {})[run["recording"]] = run
    legacy = {rid: [w[0] for w in hypotheses(run)["legacy"]] for rid, run in runs.get("ct2-small-legacy", {}).items()}
    legacy = {rid: normalise(" ".join(words)) for rid, words in legacy.items()}
    results = {"normaliser": normalise.__doc__.strip(), "configs": {}}
    for name, by_rec in runs.items():
        for rule in hypotheses(next(iter(by_rec.values()))):
            key = f"{name}/{rule}"
            entry = {"recordings": {}, "totals": {}}
            tot = {"ref_words": 0, "sub": 0, "del": 0, "ins": 0}
            vs_legacy = {"ref_words": 0, "sub": 0, "del": 0, "ins": 0}
            zero = {"ref": 0, "err": 0, "ins": 0, "del": 0, "runs": 0, "run_words": 0}
            join_tot = {"near": dict(zero), "far": dict(zero), "joins": 0}
            audio = transcribe = wall = load = 0.0
            peak = 0
            for rid, run in sorted(by_rec.items()):
                words = hypotheses(run)[rule]
                hyp, times = [], []
                for text, s, e in words:
                    for w in normalise(text):
                        hyp.append(w)
                        times.append((s, e))
                ops = align(refs[rid], hyp)
                counts = wer_counts(ops)
                joins = join_errors(ops, hyp, times, round(run["audio_seconds"] * 1000))
                rec = {"wer": counts, "joins": joins, "rtf": run["transcribe_seconds"] / run["audio_seconds"],
                       "load_seconds": run["load_seconds"], "peak_bytes": run["peak_bytes"]}
                if rid in legacy and name != "ct2-small-legacy":
                    rec["vs_legacy"] = wer_counts(align(legacy[rid], hyp))
                    for k in vs_legacy:
                        vs_legacy[k] += rec["vs_legacy"][k]
                entry["recordings"][rid] = rec
                for k in tot:
                    tot[k] += counts[k]
                if joins.get("joins"):
                    join_tot["joins"] += joins["joins"]
                    for side in ("near", "far"):
                        for k in join_tot[side]:
                            join_tot[side][k] += joins[side][k]
                audio += run["audio_seconds"]
                transcribe += run["transcribe_seconds"]
                wall += run["wall_seconds"]
                load = max(load, run["load_seconds"])
                peak = max(peak, run["peak_bytes"] or 0)
            rate = lambda c: (c["sub"] + c["del"] + c["ins"]) / c["ref_words"] if c["ref_words"] else None
            entry["totals"] = {
                "recordings": len(by_rec), "audio_minutes": audio / 60, "wer": rate(tot), **tot,
                "wer_vs_legacy": rate(vs_legacy) if vs_legacy["ref_words"] else None,
                "rtf": transcribe / audio, "wall_rtf": wall / audio, "max_load_seconds": load,
                "peak_mib": peak / 2**20, "joins": join_tot["joins"],
                "join_near_wer": join_tot["near"]["err"] / join_tot["near"]["ref"] if join_tot["near"]["ref"] else None,
                "join_far_wer": join_tot["far"]["err"] / join_tot["far"]["ref"] if join_tot["far"]["ref"] else None,
                "join_near": join_tot["near"], "join_far": join_tot["far"],
                "model_bytes": model_bytes(bench, run_model(by_rec)),
                "host": next(iter(by_rec.values()))["host"], "threads": next(iter(by_rec.values()))["threads"],
                "engine": next(iter(by_rec.values()))["engine"]}
            results["configs"][key] = entry
    results["sizes"] = sizes(bench)
    return results


def run_model(by_rec: dict) -> str:
    return next(iter(by_rec.values()))["model"]


def model_bytes(bench: Path, model: str) -> int:
    folder = bench / "models" / (model[:-4] if model.endswith(".bin") else model)
    return sum(p.stat().st_size for p in folder.glob("*") if p.is_file()) if folder.is_dir() else 0


def sizes(bench: Path) -> dict:
    """What each engine adds to the installed app, besides the model."""
    out = {}
    for features in ("whisper", "whisper-vulkan"):
        exe = runner(bench, features)
        if exe.exists():
            out[f"whisper_bench ({features})"] = exe.stat().st_size
    site = next((bench / "venv-ct2").glob("lib/python3.11/site-packages"), None) or bench / "venv-ct2" / "Lib" / "site-packages"
    if site.is_dir():
        total = 0
        for name in ("ctranslate2", "ctranslate2.libs", "faster_whisper", "onnxruntime", "av", "av.libs",
                     "numpy", "numpy.libs", "tokenizers", "huggingface_hub"):
            p = site / name
            if p.is_dir():
                total += sum(f.stat().st_size for f in p.rglob("*") if f.is_file())
        out["CTranslate2 Python stack (site-packages, without Python itself)"] = total
    return out


def table(results: dict) -> str:
    rows = ["| Configuration | Recordings | Minutes | WER | vs 1.1.1 | WER near joins | WER elsewhere | "
            "Ins / del near joins | 3+ word drops or doubles near joins (words) | elsewhere | "
            "RTF (CPU) | Load s | Peak MiB | Model MB |",
            "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"]
    pct = lambda v: "" if v is None else f"{100 * v:.1f}%"
    for key, entry in results["configs"].items():
        t = entry["totals"]
        rows.append(f"| {key} | {t['recordings']} | {t['audio_minutes']:.0f} | {pct(t['wer'])} | "
                    f"{pct(t['wer_vs_legacy'])} | {pct(t['join_near_wer'])} | {pct(t['join_far_wer'])} | "
                    f"{t['join_near']['ins']} / {t['join_near']['del']} | "
                    f"{t['join_near']['runs']} ({t['join_near']['run_words']}) | "
                    f"{t['join_far']['runs']} ({t['join_far']['run_words']}) | {t['rtf']:.3f} | "
                    f"{t['max_load_seconds']:.1f} | {t['peak_mib']:.0f} | {t['model_bytes'] / 1e6:.0f} |")
    return "\n".join(rows) + "\n"


# ------------------------------------------------------------------- main --

def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("step", choices=["all", "fetch", "setup", "run", "score"])
    parser.add_argument("--dir", default=os.environ.get("SS_SPEECH_BENCH_DIR"))
    parser.add_argument("--gpu", action="store_true", help="add the graphics-card configurations")
    parser.add_argument("--configs", help="comma-separated configuration names (default: all but optional ones)")
    parser.add_argument("--recordings", help="comma-separated recording ids (default: all)")
    parser.add_argument("--threads", type=int, default=os.cpu_count() or 4)
    parser.add_argument("--legacy-repo", help="the 1.1.1 repository (sermon-project), read only",
                        default=os.environ.get("SS_LEGACY_REPO"))
    args = parser.parse_args()
    if not args.dir:
        parser.error("give --dir or set SS_SPEECH_BENCH_DIR")
    bench = Path(args.dir).resolve()
    if REPO in bench.parents or bench == REPO:
        parser.error("keep the benchmark folder outside the repository")
    bench.mkdir(parents=True, exist_ok=True)

    if args.step in ("all", "fetch"):
        subprocess.run([sys.executable, "-I", str(HERE / "fetch.py"), "--dir", str(bench)], check=True)
    if args.step in ("all", "setup"):
        setup(bench, args.gpu)
    if args.step in ("all", "run"):
        if not args.legacy_repo:
            parser.error("give --legacy-repo (or SS_LEGACY_REPO) for the 1.1.1 configurations")
        configs = {**CONFIGS, **(GPU_CONFIGS if args.gpu else {})}
        names = args.configs.split(",") if args.configs else [n for n, c in configs.items() if not c.get("optional")]
        corpus = json.loads((bench / "corpus" / "corpus.built.json").read_text(encoding="utf-8"))
        wanted = set(args.recordings.split(",")) if args.recordings else None
        for name in names:
            for rec in corpus:
                if wanted is None or rec["id"] in wanted:
                    run_one(bench, name, configs[name], rec, args.threads, Path(args.legacy_repo))
    if args.step in ("all", "score"):
        results = score(bench)
        (bench / "results.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
        (bench / "results.md").write_text(table(results), encoding="utf-8")
        print(table(results))
    return 0


if __name__ == "__main__":
    sys.exit(main())
