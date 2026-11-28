# Handoff from the planning session

Written on 28 November 2026 at the end of the session that reviewed Sermon Studio 1.1.1 and planned the rebuild. The next session, the orchestrator, starts here.

## What happened

1. **Review.** Four parallel reviews read the legacy Python app in `yomiade1/sermon-project`: core and pipeline, security, interface performance, and UX with accessibility. Nothing was run, because the app needs Windows; findings were checked against the source. The result is [reference/REVIEW.md](reference/REVIEW.md).
2. **Main findings.**
   - The lag comes from three design choices: whole-project saves on the interface thread, recomputing everything per keystroke, and rebuilding long lists as widget trees. A one-to-one port to Rust would keep the stalls.
   - Three defects can lose work today: a boundary nudge deletes the transcript; removing a recording has no undo; approving one sermon starts every queued recording.
   - Words can be dropped or doubled where 5-minute recognition chunks join.
   - Nothing shipped is signed, and trust settings and FFmpeg sit in user-writable folders.
   - Processing locks the whole app; tools are spread over 16 dialogs; no screen-reader testing has been done; nine light-theme contrast failures.
   - Missing: MP3 export, time remaining, word-level seek, language choice, undo for removal.
3. **Design.** A clickable prototype of a new direction was built and accepted: [../design/sermon-studio-prototype.html](../design/sermon-studio-prototype.html). One window, a library sidebar, three steps per sermon (Boundaries, Transcript, Publish), a fixed player, a command palette, background processing. Two looks were offered; the owner chose **Studio** and dropped Lamplight.
4. **Decisions by the owner.** Rebuild in Rust with a web-technology interface (Tauri 2 on WebView2). New repository. Five phases, run by an orchestrator session.
5. **Plan.** [PLAN.md](PLAN.md) with one file per phase in [phases/](phases/), the feature inventory in [reference/PARITY_CHECKLIST.md](reference/PARITY_CHECKLIST.md), and the formats to preserve in [reference/COMPATIBILITY.md](reference/COMPATIBILITY.md).

## What exists in this repository

| Path | What it is |
| --- | --- |
| `CLAUDE.md` | Rules and method for the orchestrator |
| `docs/PLAN.md` | Master plan: goals, architecture, data model, bridge contract, budgets, phases |
| `docs/phases/phase-1` to `phase-5` | Work packages, acceptance tests and gates |
| `docs/STATUS.md` | Tracker, decisions and open questions |
| `docs/reference/REVIEW.md` | The full review findings with legacy file references |
| `docs/reference/PARITY_CHECKLIST.md` | Every user-visible feature of 1.1.1 |
| `docs/reference/COMPATIBILITY.md` | On-disk formats and invariants to preserve |
| `design/DESIGN.md` | Design principles, tokens and components |
| `design/sermon-studio-prototype.html` | The prototype; open it in a browser |

There is no code yet. That is deliberate: Phase 1 starts with package P1-01.

## What the orchestrator does next

1. Read `CLAUDE.md`, `docs/PLAN.md` and `docs/phases/phase-1-foundation.md`.
2. Ask the owner the open questions in `docs/STATUS.md`, but do not wait on them to begin: only P1-06 (real services) and Phase 4 (certificate) depend on answers.
3. Attach `yomiade1/sermon-project` read-only for the golden files and for porting behaviour.
4. On the owner's word, start Phase 1, wave A: P1-01 (workspace and CI), P1-02 (golden files) and P1-03 (design system) in parallel. Then wave B and wave C as the phase file sets out.
5. Keep `docs/STATUS.md` current. Check the Phase 1 gate by running its tests, report, and wait for the owner before Phase 2.

## Things to know before starting

- **The session environment is Linux.** The app targets Windows only. Every crate except `src-tauri` must build and test on Linux; Windows-only checks (Tauri build, job objects, notifications, signing, screen readers) run in CI on a Windows runner or on the owner's machine. Plan each package so most of its tests do not need Windows.
- **Library knowledge may be out of date.** Verify current APIs for Tauri 2, `tauri-specta`, Svelte 5, CodeMirror 6 and the speech libraries from their documentation. The speech engine is decided by the P1-06 benchmark, and the editor by the P1-07 spike.
- **Golden files need the legacy Python app to run.** Its dependencies are pinned in `requirements.txt` there. For logic-only goldens, feed stored segments so no speech model is needed.
- **Two findings need a Windows check** before being treated as facts: Ctrl+Z inside the legacy transcript editor, and opening a library on a network path.
- **Performance numbers for the legacy app are estimates** from reading code and release notes. Measure before quoting them.

## Separate track: urgent fixes in the legacy app

These belong in `yomiade1/sermon-project`, not here, and only if the owner says to go ahead:

1. `sermon_studio/ui/cut_review.py:716`: a boundary change clears the transcript and autosaves. Confirm first, or defer the discard to Approve, and save the old text as a version.
2. `sermon_studio/application/controller.py:435`: approving boundaries calls `start_processing()` with no ids. Pass the approved recording's id.
3. `sermon_studio/ui/queue_view.py:199` and `application/controller.py:278`: removal is immediate. Add a confirmation or an undo.
4. Optional: `sermon_studio/app.py:9` discards the error stream. Add a log file and an exception hook.

## Links

- Review and plan document: https://claude.ai/artifact/EwhMVLBHVMLW8AmCf5eTZv
- Prototype (published): https://claude.ai/artifact/Hha84gZGFCMfujsbbqskww
- Legacy repository: `yomiade1/sermon-project`, branch `y/admiring-bardeen-sou9i3` holds the prototype and the checklist.
