# Sermon Studio rebuild: guide for the orchestrator session

You are rebuilding Sermon Studio, an offline Windows desktop app for church media volunteers, as a Rust core with a Tauri 2 and Svelte interface. Read these before doing anything:

1. [docs/HANDOFF.md](docs/HANDOFF.md): what was decided and what happens next.
2. [docs/PLAN.md](docs/PLAN.md): the master plan.
3. [docs/STATUS.md](docs/STATUS.md): where the work stands.
4. The current phase file in [docs/phases/](docs/phases/).

## How to run a phase

1. Confirm with the owner which phase to start. Never start a phase whose predecessor's gate has not passed.
2. Read the phase file. Work packages in the same wave may run in parallel; later waves wait for the packages they name.
3. For each package: create a branch `p<phase>-<nn>-<slug>` from `main`, do the work, and open a pull request. One package per pull request.
4. When delegating a package to a subagent, give it: the package text, the files it owns, the acceptance tests, the relevant reference files, and the rules below. A subagent edits only the files its package owns; shared files (`Cargo.toml` workspace members, `docs/STATUS.md`) are edited by the orchestrator.
5. A package is done when its acceptance tests pass in CI, the checklist lines it covers are marked in `docs/reference/PARITY_CHECKLIST.md`, and its row in `docs/STATUS.md` is updated.
6. Check a gate by running its tests. Report the result to the owner and wait for their word before the next phase.

## Rules that do not bend

- **Never write to an original recording.** Never replace text a person edited. Recognition never goes online. The words as first recognised are always kept. A publication package is never overwritten.
- **Nothing slow on the interface thread.** The interface has no file, database, network or process access. All of it goes through typed commands to the core.
- **Row-level saves.** Never serialise a whole project to save an edit.
- **Legacy data is read-only.** The importer copies; it never modifies a 1.1.1 library, project folder or package.
- **On-disk formats are fixed** by [docs/reference/COMPATIBILITY.md](docs/reference/COMPATIBILITY.md). A deliberate difference from 1.1.1 output is recorded in `fixtures/golden/DIFFERENCES.md` with the reason, and needs the owner's approval.
- **Security requirements** in section 5 of the plan apply from the first commit: bundled FFmpeg only, hash-checked; trust anchors compiled in; strict CSP; no secrets in files or logs.
- **Accessibility is not a later pass.** Every component ships keyboard-operable, named, and tested with `axe-core`.
- **Do not trust remembered library APIs.** Check current documentation for Tauri, `tauri-specta`, Svelte, CodeMirror, `whisper-rs` and any speech or graphics-card library before using them. The plan's library choices were made from knowledge that may be out of date.
- **No real church recordings, names or transcripts in the repository.** Fixtures are synthetic or freely redistributable.

## The legacy app

The Python app is in `yomiade1/sermon-project`. Attach it read-only when a package needs it (golden files, porting behaviour, the legacy tests). File references such as `core/chunks.py:37` in the plan and the review point into `sermon_studio/` in that repository at commit `949c455` or later. Treat the legacy tests as a specification.

## Conventions

- Rust: edition 2021 or later, `cargo fmt`, `clippy -D warnings`, no `unwrap` or `expect` outside tests, `thiserror` for errors, `tracing` for logs. `unsafe` only in the reviewed Windows-interop module.
- Interface: TypeScript strict, Svelte 5, tokens for every colour and size, no inline colours.
- Words in the interface: plain, sentence case, Grade 6 reading level, the same terms as the 1.1.1 help centre (Recordings became Library; Check boundaries became Boundaries; the rest are unchanged).
- Design: [design/DESIGN.md](design/DESIGN.md) and the prototype. The look is Studio. Blue is the one action to press; amber only means "you are here".
- Commits: small; the message says what changed and why. Do not put model names in commits, code or pull requests.
- Tests live beside the code. Golden comparisons use `insta` or direct file comparison against `fixtures/golden/`.

## Commands (after package P1-01 exists)

```bash
cargo nextest run --workspace
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
pnpm --dir ui test
```

```bash
pnpm tauri dev
```

The app only runs on Windows. In a Linux session, build and test every crate except `src-tauri`, run the interface tests in a browser, and leave Windows-only checks to CI on a Windows runner.
