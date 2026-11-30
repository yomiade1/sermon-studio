"""Rebuild the Windows FFmpeg bundle from its pinned archive.

Usage:
    python -I vendor/ffmpeg/fetch_bundle.py --archive PATH [--out DIR] [--release] [--check-run]
    python -I vendor/ffmpeg/fetch_bundle.py --url URL [--out DIR] [--release] [--check-run]
    python -I vendor/ffmpeg/fetch_bundle.py --archive PATH --write-approval

The pinned archive is BtbN's Windows x64 LGPL shared build
n8.1.3-1004-g8524289d26-20261128 (release autobuild-2026-11-28-13-45), the
FFmpeg 8.1 revision the golden files were captured with. The 1.1.1 build
(n8.1.3-24-g92611900bb-20261027) can no longer be downloaded; its record is
kept in legacy-1.1.1/ for history and is not used.

The repository keeps only the bundle's record: origin.json (the archive's
name, size and SHA-256), SOURCE.txt, BUILD.txt (the version and configuration
compiled into the programs) and ../ffmpeg-approval.json (the SHA-256 of every
file of the bundle). This script takes the archive, checks its size and
SHA-256 against origin.json, extracts it the way the 1.1.1 integration tool
did (tools/vendor_ffmpeg.py in the legacy repository: ffmpeg.exe, ffprobe.exe
and the DLLs at the top, everything else under upstream/, ffplay.exe left
out), adds the record files, and then checks that the folder holds exactly the
files in ffmpeg-approval.json with exactly those hashes. Anything else is
refused.

The result (default vendor/ffmpeg/dist/, which git ignores) is the folder the
installer ships as `ffmpeg` beside the app, and the folder the ss-media tests
use on Windows. ss-media checks ffmpeg.exe, ffprobe.exe and the DLLs again,
against hashes compiled into the app, before every run, so this script is a
packaging check, not the trust anchor.

--check-run (Windows only) runs both programs with -version, and ffmpeg with
-L, and refuses the bundle unless they report the pinned version and an LGPL
version 3 configuration with no GPL or non-free parts and with the MP3
encoder, as the 1.1.1 integration tool did.

--release refuses to build a bundle while the approval record says
distribution has not been approved (licence review A10), as the 1.1.1 release
builder did.

--write-approval is for re-pinning only: it writes ../ffmpeg-approval.json
from the extracted archive, with distribution_approved false, and builds
nothing. Only the owner sets distribution_approved to true, after the licence
review.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path, PurePosixPath

HERE = Path(__file__).resolve().parent
APPROVAL = HERE.parent / "ffmpeg-approval.json"
ORIGIN = HERE / "origin.json"
RECORD_FILES = (
    "BUILD.txt",
    "SOURCE.txt",
    "origin.json",
)
LICENSE_DECISION = (
    "LGPL version 3 shared configuration (--enable-version3, no --enable-gpl, no --enable-nonfree) "
    "read from the binaries; A10 source/license redistribution review pending"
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


def tree_hashes(bundle: Path) -> dict[str, str]:
    """Every file's SHA-256, in the order the 1.1.1 record lists them."""
    names = sorted(
        (p.relative_to(bundle).as_posix() for p in bundle.rglob("*") if p.is_file()),
        key=str.casefold,
    )
    return {name: sha256(bundle / name) for name in names}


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


def run(program: Path, flag: str) -> str:
    result = subprocess.run(
        [str(program), flag],
        capture_output=True,
        check=True,
        timeout=60,
        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
    )
    return result.stdout.decode("utf-8", errors="replace")


def check_run(bundle: Path, origin: dict) -> None:
    """Run the programs and check what they say they are."""
    if sys.platform != "win32":
        fail("--check-run runs the Windows programs, so it only works on Windows")
    for name in ("ffmpeg.exe", "ffprobe.exe"):
        lines = run(bundle / name, "-version").splitlines()
        expected = origin["version"].replace("ffmpeg version", name.removesuffix(".exe") + " version", 1)
        if not lines or not lines[0].startswith(expected + " "):
            fail(f"{name} -version does not report {expected!r}")
        flags = next((line for line in lines if line.startswith("configuration:")), "").split()
        if "--enable-version3" not in flags or "--enable-gpl" in flags or "--enable-nonfree" in flags:
            fail(f"{name} is not an LGPL version 3 build")
        if "--enable-libmp3lame" not in flags:
            fail(f"{name} has no MP3 encoder")
        print(f"{name}: {lines[0]}")
    licence = run(bundle / "ffmpeg.exe", "-L")
    if "GNU Lesser General Public License" not in licence or "version 3" not in licence:
        fail("ffmpeg.exe -L does not report the LGPL version 3")
    print("ffmpeg.exe -L: GNU Lesser General Public License, version 3 or later")


def write_approval(bundle: Path, asset: dict) -> None:
    record = {
        "format": 1,
        "distribution_approved": False,
        "approved_by": "",
        "approved_on": "",
        "source_url": asset["browser_download_url"],
        "license_decision": LICENSE_DECISION,
        "files": tree_hashes(bundle),
        "version_output_sha256": {},
    }
    with APPROVAL.open("w", encoding="utf-8", newline="\n") as out:
        out.write(json.dumps(record, indent=2) + "\n")
    print(f"Wrote {APPROVAL} ({len(record['files'])} files); distribution_approved is false")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--archive", type=Path, help="a copy of the archive")
    source.add_argument("--url", help="an https:// address holding the same archive")
    parser.add_argument("--out", type=Path, default=HERE / "dist", help="where to build the bundle")
    parser.add_argument("--release", action="store_true", help="refuse an unapproved bundle")
    parser.add_argument("--check-run", action="store_true", help="run the programs and check what they report (Windows)")
    parser.add_argument("--write-approval", action="store_true", help="re-pinning only: write ../ffmpeg-approval.json")
    args = parser.parse_args()

    origin = json.loads(ORIGIN.read_text(encoding="utf-8"))
    asset = origin["asset"]
    digest = asset["digest"].removeprefix("sha256:")
    approval: dict = {}
    if not args.write_approval:
        approval = json.loads(APPROVAL.read_text(encoding="utf-8"))
        if args.release and not approval.get("distribution_approved"):
            fail("ffmpeg-approval.json does not approve distribution (licence review A10 is pending)")
        for name in RECORD_FILES:
            if sha256(HERE / name) != approval["files"].get(name):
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
        if args.write_approval:
            write_approval(bundle, asset)
            return
        check_against_approval(bundle, approval)
        if args.check_run:
            check_run(bundle, origin)
        if args.out.exists():
            shutil.rmtree(args.out)
        shutil.copytree(bundle, args.out)
    print(f"Built {origin['version']} in {args.out}")
    if not approval.get("distribution_approved"):
        print("warning: distribution is not approved yet (licence review A10); developer use only")


if __name__ == "__main__":
    main()
