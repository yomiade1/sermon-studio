"""Rebuild the Windows FFmpeg bundle from its pinned archive, for packaging.

Usage:
    python3 -I vendor/ffmpeg/fetch_bundle.py --archive PATH [--out DIR] [--release]
    python3 -I vendor/ffmpeg/fetch_bundle.py --url URL [--out DIR] [--release]

The repository keeps only the bundle's record: origin.json (the publisher's
asset id, size and SHA-256 of the archive), SOURCE.txt, the licence and
version reports, and ../ffmpeg-approval.json (the SHA-256 of every file of the
bundle). This script takes the archive, checks its size and SHA-256 against
origin.json, extracts it the way the 1.1.1 integration tool did
(tools/vendor_ffmpeg.py in the legacy repository: ffmpeg.exe, ffprobe.exe and
the DLLs at the top, everything else under upstream/, ffplay.exe left out),
adds the record files, and then checks that the folder holds exactly the files
in ffmpeg-approval.json with exactly those hashes. Anything else is refused.

The result (default vendor/ffmpeg/dist/, which git ignores) is the folder the
installer ships as `ffmpeg` beside the app. ss-media checks ffmpeg.exe,
ffprobe.exe and the DLLs again, against hashes compiled into the app, before
every run, so this script is a packaging check, not the trust anchor.

The archive came from BtbN's floating `latest` release, which has moved on;
it is no longer at its original address. Use a retained copy (--archive) or a
mirror the owner controls (--url). Either way it must match the pinned hash.

--release refuses to build a bundle while the approval record says
distribution has not been approved (licence review A10), as the 1.1.1 release
builder did.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path, PurePosixPath

HERE = Path(__file__).resolve().parent
APPROVAL = HERE.parent / "ffmpeg-approval.json"
ORIGIN = HERE / "origin.json"
RECORD_FILES = (
    "LICENSE.txt",
    "SOURCE.txt",
    "origin.json",
    "ffmpeg.exe.version.txt",
    "ffprobe.exe.version.txt",
)
MAX_ENTRY = 512 * 1024 * 1024


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        while block := handle.read(1 << 20):
            digest.update(block)
    return digest.hexdigest()


def fail(message: str) -> None:
    print(f"error: {message}", file=sys.stderr)
    sys.exit(1)


def download(url: str, dest: Path, size: int) -> None:
    if not url.startswith("https://"):
        fail("only https:// addresses are accepted")
    with urllib.request.urlopen(url, timeout=60) as response, dest.open("wb") as out:
        total = 0
        while block := response.read(1 << 20):
            total += len(block)
            if total > size:
                fail("the download is larger than the pinned archive")
            out.write(block)


def extract(archive: Path, bundle: Path) -> None:
    with zipfile.ZipFile(archive) as zf:
        names = zf.namelist()
        if len(names) != len(set(names)):
            fail("the archive has duplicate entries")
        roots = {PurePosixPath(n).parts[0] for n in names}
        if len(roots) != 1:
            fail("unexpected archive layout")
        for entry in zf.infolist():
            path = PurePosixPath(entry.filename)
            is_link = (entry.external_attr >> 16) & 0o170000 == 0o120000
            if (
                path.is_absolute()
                or ".." in path.parts
                or any(":" in p for p in path.parts)
                or "\\" in entry.filename
                or is_link
                or entry.flag_bits & 0x1
                or entry.file_size > MAX_ENTRY
            ):
                fail(f"unsafe archive entry: {entry.filename!r}")
            if entry.is_dir():
                continue
            relative = PurePosixPath(*path.parts[1:])
            if relative.parts and relative.parts[0] == "bin":
                keep = relative.name in ("ffmpeg.exe", "ffprobe.exe") or relative.suffix.lower() == ".dll"
                if len(relative.parts) != 2 or not keep:
                    continue
                dest = bundle / relative.name
            else:
                dest = bundle / "upstream" / Path(*relative.parts)
            dest.parent.mkdir(parents=True, exist_ok=True)
            with zf.open(entry) as src, dest.open("xb") as out:
                shutil.copyfileobj(src, out)


def check_against_approval(bundle: Path, approval: dict) -> None:
    expected = approval["files"]
    found = {
        p.relative_to(bundle).as_posix(): p for p in bundle.rglob("*") if p.is_file()
    }
    missing = sorted(set(expected) - set(found))
    extra = sorted(set(found) - set(expected))
    if missing or extra:
        fail(f"the bundle differs from the approval record: missing {missing}, extra {extra}")
    for name, path in sorted(found.items()):
        if sha256(path) != expected[name]:
            fail(f"{name} does not match the approval record")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--archive", type=Path, help="a retained copy of the archive")
    source.add_argument("--url", help="an https:// address holding the same archive")
    parser.add_argument("--out", type=Path, default=HERE / "dist", help="where to build the bundle")
    parser.add_argument("--release", action="store_true", help="refuse an unapproved bundle")
    args = parser.parse_args()

    approval = json.loads(APPROVAL.read_text(encoding="utf-8"))
    origin = json.loads(ORIGIN.read_text(encoding="utf-8"))
    asset = origin["asset"]
    digest = asset["digest"].removeprefix("sha256:")
    if args.release and not approval.get("distribution_approved"):
        fail("ffmpeg-approval.json does not approve distribution (licence review A10 is pending)")

    for name in RECORD_FILES:
        if sha256(HERE / name) != approval["files"][name]:
            fail(f"vendor/ffmpeg/{name} does not match the approval record")

    with tempfile.TemporaryDirectory(prefix="ffmpeg-bundle-") as temp:
        temp = Path(temp)
        archive = args.archive
        if args.url:
            archive = temp / asset["name"]
            download(args.url, archive, asset["size"])
        if archive.stat().st_size != asset["size"] or sha256(archive) != digest:
            fail(f"the archive is not {asset['name']} with SHA-256 {digest}")
        bundle = temp / "ffmpeg"
        bundle.mkdir()
        extract(archive, bundle)
        for name in RECORD_FILES:
            shutil.copy2(HERE / name, bundle / name)
        check_against_approval(bundle, approval)
        if args.out.exists():
            shutil.rmtree(args.out)
        shutil.copytree(bundle, args.out)
    print(f"Built {origin['version']} in {args.out}")
    if not approval.get("distribution_approved"):
        print("warning: distribution is not approved yet (licence review A10); developer use only")


if __name__ == "__main__":
    main()
