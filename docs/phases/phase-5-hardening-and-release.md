# Phase 5: Hardening and release

**Goal:** prove the rebuild is ready for real Sundays, then release it beside 1.1.1.

**Starts when:** the Phase 4 gate has passed.

## Work packages

### Wave A

**P5-01 Help centre**
- Owns: `ui/src/routes/help/`, `help/topics/`.
- Do: port the 26 Markdown guides, updated for the new interface; search; context help on F1 and Help with this page links; the remaining global keys from Phase 3: Ctrl+L (focus Library search), F1 and Ctrl+Q (quit); a test that every link resolves and every button name quoted in a guide exists in the interface (as `tests/test_help.py` did); the keyboard guide is generated from the shortcut table.
- Accept: the help test passes; the guides read at Grade 6.

**P5-02 First run and onboarding**
- Owns: `ui/src/routes/welcome/`, `fixtures/media/sample/`.
- Do: a first-run screen that checks the model and FFmpeg, offers the 1.1.1 library import with a preview of what will be brought over, and a short tour with a bundled sample recording.
- Accept: a new person reaches a published sample package without help.

**P5-03 Crash and failure recovery**
- Owns: `src-tauri/src/recovery.rs`, `ui/src/lib/recovery/`.
- Do: a We restored your work screen after an unclean exit, listing what was recovered; close during work offers Keep working, Close when done, Close now (work resumes next time); a save failure never traps the window; disk-full, read-only folder, unplugged drive and locked-file cases each have a plain message and a way forward.
- Accept: fault-injection tests for each case; no silent failure.

### Wave B

**P5-04 Accessibility verification**
- Owns: `docs/reference/ACCESSIBILITY_REPORT.md`, fixes across `ui/`.
- Do: scripted passes of the whole flow with Narrator and NVDA; keyboard only; Windows contrast themes; 200% text and 400% zoom; reduced motion; `axe-core` on every route in CI; fix what is found.
- Accept: the report lists each WCAG 2.2 AA criterion as met, with evidence; no open accessibility defect above low.

**P5-05 Performance at scale**
- Owns: `tools/bench/ui/`, fixes as found.
- Do: automated budget tests on the reference laptop with 1,000 and 5,000 recordings and a 3-hour service; memory and handle-leak soak over 8 hours of scripted use; start-up trace.
- Accept: every budget in the plan passes; no growth in memory over the soak.

**P5-06 Security review**
- Owns: `docs/reference/SECURITY_REPORT.md`, fixes as found.
- Do: an independent review of the web view configuration, the command surface, the helper process handling, the updater and the installer; fuzz the media probe path, the legacy importer and the model-pack reader.
- Accept: no open finding above low; each plan requirement has a test reference.

### Wave C

**P5-07 Side-by-side trial**
- Owns: `docs/reference/TRIAL_NOTES.md`.
- Do: install beside 1.1.1 on volunteers' computers; import a copy of the real library; process and publish real services in both for several Sundays; compare packages; collect unaided-session notes.
- Accept: packages match or differ only as recorded; volunteers complete the flow unaided; the owner signs off.

**P5-08 Release**
- Owns: release notes, volunteer guide, technical guide, `README.md`.
- Do: final checklist review; signed installer and update manifest; documentation; a rollback note (1.1.1 stays installed and its data is never modified).
- Accept: the gate below.

## Gate

1. [../reference/PARITY_CHECKLIST.md](../reference/PARITY_CHECKLIST.md) is 100% marked.
2. No open critical or high defect.
3. Accessibility, performance and security reports are accepted by the owner.
4. The side-by-side trial is signed off.
5. The release is signed, and the update path from the previous build is tested.
