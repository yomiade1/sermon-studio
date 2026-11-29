"""Fetch and prepare the speech benchmark corpus and models.

    python3 -I tools/bench/speech/fetch.py [--dir BENCH_DIR] [--only models|corpus] [--models ID,...]

Everything lands under BENCH_DIR (default: $SS_SPEECH_BENCH_DIR), never in the
repository:

    BENCH_DIR/downloads/<id>/       one new folder per download, verified by SHA-256
    BENCH_DIR/models/<model-id>/    model files, verified by SHA-256
    BENCH_DIR/corpus/<rec-id>.wav   16 kHz mono 16-bit audio, trimmed (and mixed)
    BENCH_DIR/corpus/<rec-id>.ref.txt   the reference text for that audio

Downloads are untrusted data: each goes into a fresh temporary folder, is
checked against the size and SHA-256 recorded in corpus.json, and only then is
renamed into place. Nothing downloaded is executed or imported. FFmpeg reads
the audio with `-protocol_whitelist file,pipe`. Run Python with `-I`.

Needs: Python 3.10 or later (standard library only), ffmpeg on PATH.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
CORPUS = HERE / "corpus.json"
RATE = 16000
USER_AGENT = "speech-bench-fetch/1"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def download(url: str, dest: Path, size: int | None, sha256: str | None) -> tuple[int, str]:
    """Download url into a new folder, verify, then move to dest.

    With sha256 None (only with --pin), the file is kept and its size and hash
    are returned so they can be written into corpus.json.
    """
    if dest.is_file() and sha256 and sha256_file(dest) == sha256:
        return dest.stat().st_size, sha256
    dest.parent.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix=".fetch-", dir=dest.parent))
    try:
        part = work / "download"
        request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
        print(f"fetch {url}", file=sys.stderr, flush=True)
        with urllib.request.urlopen(request, timeout=120) as response, part.open("wb") as out:
            got = 0
            for block in iter(lambda: response.read(1 << 20), b""):
                got += len(block)
                if size is not None and got > size:
                    raise ValueError(f"{url}: larger than the recorded {size} bytes")
                out.write(block)
        if size is not None and got != size:
            raise ValueError(f"{url}: {got} bytes, expected {size}")
        actual = sha256_file(part)
        if sha256 is not None and actual != sha256:
            raise ValueError(f"{url}: SHA-256 {actual}, expected {sha256}")
        os.replace(part, dest)
        return got, actual
    finally:
        shutil.rmtree(work, ignore_errors=True)


def fetch_models(bench: Path, spec: dict, only: set[str] | None) -> None:
    for model in spec["models"]:
        if only and model["id"] not in only:
            continue
        folder = bench / "models" / model["id"]
        for item in model["files"]:
            download(item["url"], folder / item["name"], item.get("bytes"), item["sha256"])
        print(f"model {model['id']}: ok", file=sys.stderr)


def fetch_sources(bench: Path, spec: dict, pin: bool) -> bool:
    """Fetch every source. Returns True when new hashes were pinned."""
    changed = False
    for source in spec["sources"]:
        name = source.get("name") or Path(source["url"]).name
        if not source.get("sha256") and not pin:
            raise ValueError(f"source {source['id']} has no SHA-256; run with --pin to record one")
        size, digest = download(source["url"], bench / "downloads" / source["id"] / name,
                                source.get("bytes"), source.get("sha256"))
        if not source.get("sha256"):
            source["bytes"], source["sha256"] = size, digest
            changed = True
    return changed


def source_path(bench: Path, spec: dict, source_id: str) -> Path:
    source = next(s for s in spec["sources"] if s["id"] == source_id)
    return bench / "downloads" / source_id / (source.get("name") or Path(source["url"]).name)


# ---------------------------------------------------------------- text --

def clean_text(raw: str, rules: dict) -> str:
    """Cut the read passage out of a source text and drop what is not read."""
    text = raw.replace("\r\n", "\n")
    origin = 0
    if rules.get("after"):
        # A heading that comes first, for passages whose opening words also
        # appear earlier in the book.
        origin = text.find(rules["after"])
        if origin < 0:
            raise ValueError(f"heading not found: {rules['after']!r}")
    start = text.find(rules["start"], origin)
    if start < 0:
        raise ValueError(f"start marker not found: {rules['start']!r}")
    end = text.find(rules["end"], start)
    if end < 0:
        raise ValueError(f"end marker not found: {rules['end']!r}")
    text = text[start:end + len(rules["end"])]
    for pattern in rules.get("drop", []):
        text = re.sub(pattern, " ", text, flags=re.S)
    for old, new in rules.get("replace", []):
        text = text.replace(old, new)
    return re.sub(r"\s+", " ", text).strip() + "\n"


def html_to_text(raw: str) -> str:
    raw = re.sub(r"(?is)<(script|style).*?</\1>", " ", raw)
    raw = re.sub(r"(?i)<br\s*/?>|</p>|</h\d>|</div>", "\n", raw)
    raw = re.sub(r"<[^>]+>", " ", raw)
    import html
    return html.unescape(raw)


def reference_text(bench: Path, spec: dict, rec: dict) -> str:
    parts = []
    for piece in rec["text"]:
        raw = source_path(bench, spec, piece["source"]).read_text(encoding=piece.get("encoding", "utf-8"))
        if piece.get("html"):
            raw = html_to_text(raw)
        parts.append(clean_text(raw, piece))
    return " ".join(p.strip() for p in parts) + "\n"


# --------------------------------------------------------------- audio --

FFMPEG = ["ffmpeg", "-nostdin", "-hide_banner", "-loglevel", "error", "-protocol_whitelist", "file,pipe"]


def decode(path: Path, start: float, end: float | None) -> list[str]:
    args = ["-ss", f"{start:.3f}"]
    if end is not None:
        args += ["-to", f"{end:.3f}"]
    return args + ["-i", str(path)]


def build_audio(bench: Path, spec: dict, rec: dict, out: Path) -> None:
    """Trim each audio piece, join them with gaps, and mix in any beds."""
    work = Path(tempfile.mkdtemp(prefix=".build-", dir=out.parent))
    try:
        pieces = []
        for n, piece in enumerate(rec["audio"]):
            dest = work / f"piece{n}.wav"
            if "silence" in piece:
                cmd = FFMPEG + ["-f", "lavfi", "-i", f"anullsrc=r={RATE}:cl=mono", "-t", str(piece["silence"])]
            else:
                src = source_path(bench, spec, piece["source"])
                cmd = FFMPEG + decode(src, piece.get("start", 0.0), piece.get("end"))
                filters = []
                if piece.get("gain_db"):
                    filters.append(f"volume={piece['gain_db']}dB")
                if piece.get("fade"):
                    f = piece["fade"]
                    dur = piece["end"] - piece.get("start", 0.0)
                    filters.append(f"afade=t=in:d={f},afade=t=out:st={dur - f:.3f}:d={f}")
                if filters:
                    cmd += ["-af", ",".join(filters)]
            cmd += ["-ac", "1", "-ar", str(RATE), "-c:a", "pcm_s16le", str(dest)]
            subprocess.run(cmd, check=True)
            pieces.append(dest)
        joined = work / "joined.wav"
        listing = work / "list.txt"
        listing.write_text("".join(f"file '{p.name}'\n" for p in pieces))
        subprocess.run(FFMPEG + ["-f", "concat", "-safe", "0", "-i", str(listing),
                                 "-c:a", "pcm_s16le", str(joined)], check=True)
        current = joined
        for n, bed in enumerate(rec.get("beds", [])):
            # A bed is a quiet loop under the whole recording: room noise,
            # crowd murmur or music, at a fixed level below the speech.
            # A generated bed (FFmpeg's noise source, a fixed seed) is ours and CC0.
            if "lavfi" in bed:
                bed_input = ["-f", "lavfi", "-i", bed["lavfi"]]
            else:
                src = source_path(bench, spec, bed["source"])
                bed_input = ["-stream_loop", "-1"] + decode(src, bed.get("start", 0.0), bed.get("end"))
            mixed = work / f"mixed{n}.wav"
            subprocess.run(FFMPEG + ["-i", str(current)] + bed_input + [
                "-filter_complex",
                f"[1:a]aformat=channel_layouts=mono,aresample={RATE},volume={bed['gain_db']}dB[b];"
                f"[0:a][b]amix=inputs=2:duration=first:normalize=0[m]",
                "-map", "[m]", "-ac", "1", "-ar", str(RATE), "-c:a", "pcm_s16le", str(mixed)], check=True)
            current = mixed
        if rec.get("reverb"):
            # Room echo: a short multi-tap echo, like a hall heard from the back.
            echoed = work / "echo.wav"
            subprocess.run(FFMPEG + ["-i", str(current), "-af", rec["reverb"], "-ac", "1", "-ar", str(RATE),
                                     "-c:a", "pcm_s16le", str(echoed)], check=True)
            current = echoed
        os.replace(current, out)
    finally:
        shutil.rmtree(work, ignore_errors=True)


def build_corpus(bench: Path, spec: dict, only: set[str] | None, pin: bool) -> None:
    if fetch_sources(bench, spec, pin):
        CORPUS.write_text(json.dumps(spec, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        print("pinned new source hashes in corpus.json", file=sys.stderr)
    folder = bench / "corpus"
    folder.mkdir(parents=True, exist_ok=True)
    manifest = []
    for rec in spec["recordings"]:
        if only and rec["id"] not in only:
            continue
        wav = folder / f"{rec['id']}.wav"
        ref = folder / f"{rec['id']}.ref.txt"
        if not wav.is_file():
            build_audio(bench, spec, rec, wav)
        ref.write_text(reference_text(bench, spec, rec), encoding="utf-8")
        seconds = (wav.stat().st_size - 44) / (2 * RATE)
        manifest.append({"id": rec["id"], "wav": wav.name, "ref": ref.name, "seconds": round(seconds, 2),
                         "wav_sha256": sha256_file(wav)})
        print(f"recording {rec['id']}: {seconds / 60:.1f} min", file=sys.stderr)
    (folder / "corpus.built.json").write_text(json.dumps(manifest, indent=2) + "\n")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--dir", default=os.environ.get("SS_SPEECH_BENCH_DIR"))
    parser.add_argument("--only", choices=["models", "corpus"])
    parser.add_argument("--models", help="comma-separated model ids (default: all)")
    parser.add_argument("--recordings", help="comma-separated recording ids (default: all)")
    parser.add_argument("--pin", action="store_true",
                        help="record size and SHA-256 of sources that have none yet (maintainers only)")
    args = parser.parse_args()
    if not args.dir:
        parser.error("give --dir or set SS_SPEECH_BENCH_DIR")
    bench = Path(args.dir).resolve()
    repo = HERE.parents[2]
    if repo in bench.parents or bench == repo:
        parser.error("keep the benchmark folder outside the repository")
    spec = json.loads(CORPUS.read_text(encoding="utf-8"))
    if args.only != "corpus":
        fetch_models(bench, spec, set(args.models.split(",")) if args.models else None)
    if args.only != "models":
        build_corpus(bench, spec, set(args.recordings.split(",")) if args.recordings else None, args.pin)
    return 0


if __name__ == "__main__":
    sys.exit(main())
