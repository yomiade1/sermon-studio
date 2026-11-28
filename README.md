# Sermon Studio

Sermon Studio is an offline Windows desktop app for church media volunteers. It finds the sermon in a recording of a whole service, writes a transcript to check and correct, and makes the files to publish: audio, transcripts, captions and Word or PDF documents. Everything happens on the computer; nothing is uploaded.

This repository holds the rebuild: a Rust core with a Tauri 2 and Svelte interface. It replaces the Python app (version 1.1.1) in `yomiade1/sermon-project`. There is no code yet; the work starts with Phase 1.

## Start here

| For | Read |
| --- | --- |
| What was decided and what happens next | [docs/HANDOFF.md](docs/HANDOFF.md) |
| The plan | [docs/PLAN.md](docs/PLAN.md) |
| Where the work stands | [docs/STATUS.md](docs/STATUS.md) |
| Work packages for each phase | [docs/phases/](docs/phases/) |
| Why the rebuild: the review of 1.1.1 | [docs/reference/REVIEW.md](docs/reference/REVIEW.md) |
| Every 1.1.1 feature, as a checklist | [docs/reference/PARITY_CHECKLIST.md](docs/reference/PARITY_CHECKLIST.md) |
| Formats that must not change | [docs/reference/COMPATIBILITY.md](docs/reference/COMPATIBILITY.md) |
| The design | [design/DESIGN.md](design/DESIGN.md) and [the prototype](design/sermon-studio-prototype.html) |
| Rules for the orchestrator session | [CLAUDE.md](CLAUDE.md) |

## Phases

1. **Foundation:** workspace, golden files from 1.1.1, engine decision, store with import of old libraries, design system, app shell.
2. **Engine and library:** media, speech, pipeline, job queue, library, import, settings.
3. **Review:** player, boundaries, transcript editor and every review tool.
4. **Publish and trust:** exporters, packages, WordPress, backup, signed installer and updates.
5. **Hardening and release:** accessibility, recovery, help, performance at scale, side-by-side trial.
