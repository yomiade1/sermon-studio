#!/usr/bin/env python3
"""Make the Sermon Studio 1.1.1 library fixtures in ``fixtures/legacy/``.

    python tools/make-legacy-fixtures/make_legacy_fixtures.py --legacy /path/to/sermon-project
    python tools/make-legacy-fixtures/make_legacy_fixtures.py --legacy ... --check

The legacy checkout can also be given as ``SS_LEGACY_REPO``. The script only
imports and runs the legacy code (``core/repository.py``, ``core/ingestion.py``,
``core/settings.py``); it never writes into the legacy checkout.

Each library is built under ``/tmp/ss-legacy-fixtures/<library>/`` (paths in
1.1.1 data are absolute, so the location is fixed) and then copied into
``fixtures/legacy/<library>/``. Projects come from the golden scenario: the
``job_manifest/*.json`` steps in ``fixtures/golden/<fixture>/`` are registered
and saved through the real ``ProjectRepository``, so revisions, stage records,
mirrors and recovery drafts are what 1.1.1 writes. Damage is added afterwards,
as a disk, a crash or another program would leave it.

See ``fixtures/legacy/README.md`` for what each library holds.
"""
from __future__ import annotations

import argparse
import filecmp
import hashlib
import json
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time
import uuid
from contextlib import closing
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
GOLDEN = REPO / "fixtures" / "golden"
OUT = REPO / "fixtures" / "legacy"
ROOT = Path("/tmp/ss-legacy-fixtures")
MEDIA = ROOT / "media"  # never created: tests point it at fixtures/media

# 2026-01-01T12:00:00.125Z, the golden capture's clock. Each library step
# moves it on by whole minutes so revisions and drafts have distinct times.
FIXED_EPOCH = 1767268800.125
FIXED_NS = 1767268800_125_000_000
LIBRARIES = ("clean", "hidden-and-settings", "damaged", "mid-save")


class Clock:
    now = FIXED_EPOCH

    @classmethod
    def advance(cls, minutes=1):
        cls.now += 60 * minutes


class Uuids:
    """uuid.uuid4 replacement: version-4 UUIDs from SHA-256 of ``<seed>:<n>``."""

    seed, count = "", 0

    @classmethod
    def reset(cls, seed):
        cls.seed, cls.count = seed, 0

    @classmethod
    def next(cls):
        cls.count += 1
        digest = hashlib.sha256(f"legacy:{cls.seed}:{cls.count}".encode()).digest()[:16]
        return uuid.UUID(bytes=digest, version=4)


def prepare_environment():
    """Fix the clock and ids before the legacy import (dataclass defaults bind time.time)."""
    os.environ["TZ"] = "UTC"
    time.tzset()
    real_strftime = time.strftime
    time.time = lambda: Clock.now
    time.strftime = lambda fmt, t=None: real_strftime(fmt, time.gmtime(Clock.now) if t is None else t)
    uuid.uuid4 = Uuids.next


class Legacy:
    def __init__(self, path: Path, app_dir: Path):
        sys.dont_write_bytecode = True  # leave no __pycache__ in the legacy checkout
        sys.path.insert(0, str(path))
        from sermon_studio.core import ingestion, models, repository, settings, vocabulary
        self.ingestion, self.models, self.repository = ingestion, models, repository
        self.settings, self.vocabulary = settings, vocabulary
        settings.get_default_app_dir = lambda: app_dir
        if not str(Path(repository.__file__).resolve()).startswith(str(path.resolve())):
            raise SystemExit(f"Imported sermon_studio from {repository.__file__}, not from {path}")


class SimulatedCrash(BaseException):
    """Stands in for the process dying at a save boundary."""


# ---------------------------------------------------------------------------
# Building blocks
# ---------------------------------------------------------------------------

def golden_steps(fixture):
    return [json.loads(p.read_text(encoding="utf-8"))
            for p in sorted((GOLDEN / fixture / "job_manifest").glob("*.json"))]


def relocate(data, fixture, library, job_id=None, folder=None):
    """Point a golden manifest at this library's folders (top-level paths only)."""
    old_folder = data["folder"]
    name = Path(data["source_path"]).name
    data["source_path"] = str(MEDIA / name)
    data["source_identity"] = dict(data["source_identity"], path=str(MEDIA / name))
    data["folder"] = str(ROOT / library / "output" / (folder or Path(old_folder).name))
    if job_id:
        data["id"] = job_id
    return data


class Library:
    def __init__(self, L: Legacy, name: str):
        self.L, self.name = L, name
        self.root = ROOT / name
        self.app = self.root / "app"
        self.output = self.root / "output"
        self.path = self.app / "library.sqlite3"
        Uuids.reset(name)
        Clock.now = FIXED_EPOCH
        self.repo = L.repository.ProjectRepository(self.path)

    def add(self, fixture, steps=None, job_id=None, folder=None, edit=None):
        """Register the first golden step, then save each later one (as autosaves do)."""
        manifests = golden_steps(fixture)
        chosen = manifests if steps is None else [manifests[i] for i in steps]
        Job = self.L.models.Job
        job = Job.from_dict(relocate(chosen[0], fixture, self.name, job_id, folder))
        Path(job.folder).mkdir(parents=True, exist_ok=True)
        Clock.advance()
        self.repo.register(job)
        for data in chosen[1:] or chosen[:1]:
            nxt = Job.from_dict(relocate(data, fixture, self.name, job.id, folder))
            nxt.revision = job.revision
            if edit:
                edit(nxt)
            Clock.advance()
            self.repo.save(nxt)
            job = nxt
        return job

    def save(self, job, change, crash_at=None):
        change(job)
        Clock.advance()
        if crash_at is None:
            return self.repo.save(job)

        def hook(_self, point):
            if point == crash_at:
                raise SimulatedCrash(point)
        cls = self.L.repository.ProjectRepository
        original = cls._checkpoint_hook
        cls._checkpoint_hook = hook
        try:
            self.repo.save(job)
        except SimulatedCrash:
            pass
        finally:
            cls._checkpoint_hook = original
        return None

    def settings(self, **values):
        s = self.L.settings.AppSettings(output_dir=str(self.output), models_dir=str(self.root / "models"),
                                        library_path=str(self.path), **values)
        s.save(self.app / "settings.json")
        return s


def set_title(title):
    def change(job):
        job.metadata.title = title
    return change


def corrupt_snapshot(db, job_id):
    """Change one stored byte of a project's current snapshot, as a bad disk might."""
    with closing(sqlite3.connect(db)) as connection, connection:
        text = connection.execute("SELECT snapshot_json FROM projects WHERE id=?", (job_id,)).fetchone()[0]
        damaged = text.replace('"title":"', '"title":"~', 1)
        connection.execute("UPDATE projects SET snapshot_json=? WHERE id=?", (damaged, job_id))


# ---------------------------------------------------------------------------
# The libraries
# ---------------------------------------------------------------------------

def make_clean(L):
    lib = Library(L, "clean")
    lib.add("service-a")
    lib.add("short-clip")
    lib.settings()


def make_hidden_and_settings(L):
    lib = Library(L, "hidden-and-settings")
    lib.add("service-b", steps=[0, 5])

    def words(job):
        job.vocabulary = dict(policy="suggest", hints_enabled=True,
                              church_terms=["Example Chapel"], preacher_terms=["Pat Example", "Renée Example"],
                              biblical_terms=["Melchizedek"], theological_terms=["sanctification"], rules=[])
        L.vocabulary.validate_profile(job.vocabulary)
    lib.add("speech-clip", edit=words)
    hidden = lib.add("short-clip", job_id="job_" + Uuids.next().hex, folder="short-clip_wav_1")
    lib.repo.set_library_visible([hidden.id], False)

    rule = L.ingestion.rule(lib.root / "incoming", recursive=True, stable_seconds=60, batch_limit=5,
                            require_marker=False, enabled=True)
    lib.settings(theme="dark", font_size_pt=14, high_contrast=True, reduced_motion=True,
                 preview_boundary_seconds=8, first_run_completed=True, model_name="base",
                 advanced_workspace=True, tool_disclosures={"library": True, "transcript": False},
                 panel_sizes={"workspace": [320, 900]}, window_size=[1280, 900], folder_rules=[rule])
    # A key from a newer version: 1.1.1 ignores it, the importer must keep it.
    settings = json.loads((lib.app / "settings.json").read_text(encoding="utf-8"))
    settings["future_option"] = {"kept": True}
    L.settings.atomic_write_json(lib.app / "settings.json", settings)

    # The folder-import catalogue: one recording seen and imported, one that failed.
    incoming = lib.root / "incoming"
    incoming.mkdir()
    clip = incoming / "short-clip.wav"
    shutil.copyfile(REPO / "fixtures" / "media" / "short-clip.wav", clip)
    os.utime(clip, ns=(FIXED_NS, FIXED_NS))
    catalog = L.ingestion.ImportCatalog(lib.app / "library.imports.sqlite3")
    sha = catalog.content_hash(clip)
    catalog.acknowledge(sha, hidden.id)
    catalog.failed(incoming / "unfinished-copy.mp3", Clock.now)
    shutil.rmtree(incoming)  # the catalogue outlives the files it saw


def make_damaged(L):
    lib = Library(L, "damaged")
    bad_hash = lib.add("short-clip")
    bad_mirror = lib.add("speech-clip")
    gone = lib.add("short-clip", job_id="job_" + Uuids.next().hex, folder="short-clip_wav_1")
    lost = lib.add("speech-clip", job_id="job_" + Uuids.next().hex, folder="speech-clip_flac_1")
    lib.repo.set_library_visible(["job_" + Uuids.next().hex], False)  # hidden entry for no project
    lib.settings()
    del lib.repo

    # A project folder the library lost track of: its row is gone, its manifest is not.
    with closing(sqlite3.connect(lib.path)) as connection, connection:
        for table in ("projects", "project_revisions", "stage_records"):
            column = "id" if table == "projects" else "job_id"
            connection.execute(f"DELETE FROM {table} WHERE {column}=?", (lost.id,))
    corrupt_snapshot(lib.path, bad_hash.id)
    manifest = Path(bad_mirror.folder) / "job_manifest.json"
    text = manifest.read_bytes()
    manifest.write_bytes(text[: len(text) // 2])
    shutil.rmtree(gone.folder)
    drafts = lib.app / "library-recovery"
    drafts.mkdir(exist_ok=True)
    (drafts / f"pending-{Uuids.next().hex}.json").write_bytes(b'{"job_id": "job_1", "base_revision": 3, "job": {"id": ')


def make_mid_save(L):
    lib = Library(L, "mid-save")
    pending = lib.add("short-clip")
    committed = lib.add("speech-clip")
    in_wal = lib.add("short-clip", job_id="job_" + Uuids.next().hex, folder="short-clip_wav_1")
    lib.settings()
    # Saved as a draft, then the program stopped before the library commit.
    lib.save(pending, set_title("Sound check, edited before the power cut"), crash_at="after_draft")
    # Committed, then the program stopped before the JSON mirror was refreshed.
    lib.save(committed, set_title("Spoken sample, edited"), crash_at="before_mirror")
    # A mirror write cut short: the temporary file beside the manifest is all that is left.
    data = json.loads((Path(committed.folder) / "job_manifest.json").read_text(encoding="utf-8"))
    data["metadata"]["title"] = "Spoken sample, half written"
    text = json.dumps(data, indent=2, ensure_ascii=False).encode("utf-8")
    (Path(committed.folder) / ".job_manifest.json.k2w9x1q4.tmp").write_bytes(text[: len(text) // 3])
    del lib.repo
    # Last: a save committed by a process that then died, so it lives only in the WAL file.
    subprocess.run([sys.executable, __file__, "--wal-save", str(lib.path), in_wal.id,
                    "--legacy", os.environ["SS_LEGACY_REPO"], "--clock", repr(Clock.now + 60)], check=True)


def wal_save(L, db, job_id, clock):
    Clock.now = clock
    Uuids.reset("mid-save-wal")
    repo = L.repository.ProjectRepository(Path(db), initialize=False)
    keep_open = sqlite3.connect(db)  # a second connection, so closing the first does not checkpoint
    keep_open.execute("SELECT count(*) FROM projects").fetchone()
    job = repo.get(job_id)
    job.metadata.title = "Sound check, saved just before a crash"
    repo.save(job)
    sys.stdout.flush()
    os._exit(0)


MAKERS = {"clean": make_clean, "hidden-and-settings": make_hidden_and_settings,
          "damaged": make_damaged, "mid-save": make_mid_save}


# ---------------------------------------------------------------------------
# Output and checking
# ---------------------------------------------------------------------------

def fix_mtimes(folder: Path):
    for path in sorted(folder.rglob("*")):
        os.utime(path, ns=(FIXED_NS, FIXED_NS), follow_symlinks=False)


def logical_dump(db: Path):
    """The rows of a SQLite file and its WAL, read from a copy (WAL salts are random)."""
    with tempfile.TemporaryDirectory() as tmp:
        copy = Path(tmp) / db.name
        shutil.copyfile(db, copy)
        wal = Path(str(db) + "-wal")
        if wal.exists():
            shutil.copyfile(wal, Path(str(copy) + "-wal"))
        connection = sqlite3.connect(copy)
        try:
            return "\n".join(connection.iterdump())
        finally:
            connection.close()


def compare(a: Path, b: Path):
    problems = []
    names = sorted({p.relative_to(a).as_posix() for p in a.rglob("*") if p.is_file()} |
                   {p.relative_to(b).as_posix() for p in b.rglob("*") if p.is_file()})
    for name in names:
        x, y = a / name, b / name
        if not x.is_file() or not y.is_file():
            problems.append(f"only in one: {name}")
        elif name.endswith(".sqlite3"):
            if logical_dump(x) != logical_dump(y):
                problems.append(f"rows differ: {name}")
        elif name.endswith("-wal"):
            continue  # compared through its database
        elif not filecmp.cmp(x, y, shallow=False):
            problems.append(f"bytes differ: {name}")
    return problems


def build(L, names, dest: Path):
    for name in names:
        shutil.rmtree(ROOT / name, ignore_errors=True)
        (ROOT / name).mkdir(parents=True)
        MAKERS[name](L)
        for leftover in (ROOT / name).rglob("*-shm"):
            leftover.unlink()  # rebuilt by SQLite; its bytes are not data
        shutil.rmtree(dest / name, ignore_errors=True)
        shutil.copytree(ROOT / name, dest / name)
        fix_mtimes(dest / name)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--legacy", default=os.environ.get("SS_LEGACY_REPO"), help="legacy sermon-project checkout")
    parser.add_argument("--only", choices=LIBRARIES, action="append", help="make one library (repeatable)")
    parser.add_argument("--check", action="store_true", help="make into a temporary folder and compare")
    parser.add_argument("--wal-save", nargs=2, metavar=("DB", "JOB"), help=argparse.SUPPRESS)
    parser.add_argument("--clock", type=float, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if not args.legacy:
        raise SystemExit("Give the legacy checkout with --legacy or SS_LEGACY_REPO.")
    os.environ["SS_LEGACY_REPO"] = str(Path(args.legacy).resolve())
    prepare_environment()
    if args.wal_save:
        L = Legacy(Path(args.legacy), Path(args.wal_save[0]).parent)
        wal_save(L, args.wal_save[0], args.wal_save[1], args.clock)
        return
    names = args.only or list(LIBRARIES)
    L = Legacy(Path(args.legacy), ROOT / "app-defaults")
    if args.check:
        with tempfile.TemporaryDirectory() as tmp:
            build(L, names, Path(tmp))
            problems = [f"{n}: {p}" for n in names for p in compare(OUT / n, Path(tmp) / n)]
        if problems:
            print("\n".join(problems))
            raise SystemExit(1)
        print("Fixtures are up to date:", ", ".join(names))
        return
    OUT.mkdir(parents=True, exist_ok=True)
    build(L, names, OUT)
    print("Made:", ", ".join(names))


if __name__ == "__main__":
    main()
