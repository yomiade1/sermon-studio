# Transcript editor decision (P1-07)

**Recommendation: CodeMirror 6.** This decision is **provisional**. It stands only once the owner has run the Windows test in [section 6](#6-windows-test-script-for-the-owner) and every "must pass" line passes. If CodeMirror fails a must-pass line that the fallback passes, we switch to the fallback (a virtualised list of per-cue editors). Section 5 explains how to decide.

Spike code: `ui/src/routes/spike-editor/` (removed at the end of Phase 1). Measurements are rerunnable (section 3).

## 1. What was built

Both candidates load the same synthetic transcript and do the same jobs.

**The transcript.** It has 1,500 cues, 19,743 words and 103,672 characters. That is about 150 minutes of speech, which is heavier than the 90-minute service in the budgets. 1,149 words (5.8 %) are "unsure" (probability under 0.5). The text comes from a seeded generator of made-up sentences (`transcript.ts`), so no church content is in the repository.

**CodeMirror 6** (`@codemirror/view` 6.43.15, `state` 6.7.6, `commands` 6.11.1). APIs were checked against the type definitions shipped with these versions and the codemirror.net guide.

- **One document, one line per cue.** Soft wrap uses `EditorView.lineWrapping`.
- **Time gutter.** A `gutter()` with a `lineMarker` per line shows the cue start time. The current cue's time is bold. Clicking a time plays from it.
- **Unsure words.** A `Decoration.mark` set held in a `StateField` and mapped through every change.
- **Spoken-word highlight.** A one-range `StateField`, moved by a `StateEffect` at 10 Hz. All word positions live in a `RangeSet<WordMark>` that is mapped through edits, so the highlight still finds the right word after typing in the same cue.
- **Cue boundaries.** A transaction filter (`keepCueBoundaries`) keeps lines and cues one-to-one:
  - A deletion across cues becomes one deletion per cue, and the line breaks stay.
  - A pasted or typed line break becomes a space.
  - Backspace at the start of a cue does nothing.
  - Split and join will be explicit commands, which carry an annotation that passes the filter.
- **Row-level saves.** `cueChangesOf(tr)` turns each transaction into the list of cue rows it touched, with the text before and after (section 4).
- **Native selection and caret.** The spike leaves out `drawSelection`, so Windows contrast themes and screen readers get the browser's own selection.
- **Keys.**
  - Alt+Enter plays from this line.
  - Alt+T speaks "Line *n* of 1,500, at *m* minutes *s* seconds" through `EditorView.announce`.
  - F8 and Shift+F8 select the next or previous unsure word and speak it.
  - Ctrl+Space plays or pauses.
  - Enter is held back. Splitting is not part of the spike.

**Fallback** (`fallback/`): a virtualised list.

- **Only the rows near the screen exist**, with an 800 px overscan. Row heights are measured by `ResizeObserver`.
- **The focused row is always kept**, even when it scrolls out of view.
- **Each row has a time button and a plain `<textarea>`.** The button has `tabindex=-1` and its name is "Play from 2:07". The textarea's name is "Line *n*, at *m* minutes *s* seconds".
- **The list has `role="list"`**, and each row has `aria-posinset` and `aria-setsize=1500`.
- **Word marks are drawn on a backdrop behind a transparent textarea.** A textarea cannot style parts of its text, so this is the only way to show them.
- **After an edit, words are matched to their recognised timing** by the words they share at the start and end of the cue. Words in a changed middle lose their timing.
- **Up at the start of a line and Down at the end** move to the next textarea.

## 2. Results against the budgets (PLAN.md section 8)

**How the numbers were taken.**

- **Machine.** Headless Chromium, as bundled with Playwright 1.63, on a 4-core, 16 GB Linux container. Runs were repeated with CDP CPU throttling at 4× slower, as a stand-in for a weaker laptop.
- **Pages.** Production build (`vite build`, then `vite preview`).
- **Typing.** 120 characters at 50 ms intervals, then 20 Backspaces, in cue 751 (the middle).
- **Latency** is measured from the keydown's timestamp to the first task after the next painted frame (requestAnimationFrame, then a posted message).
- **Frame loop.** The probe keeps a frame loop running, as playback will in the app. Each keystroke therefore waits for the next 16.7 ms frame, so **the method's floor is shown by a bare `<textarea>` measured the same way.**
- The numbers below come from the second of two full runs. Differences from the first run are noted.

### 2.1 Keystroke to screen (budget: under 16 ms) and stalls (budget: none over 50 ms)

| Scenario | Bare textarea (floor) | CodeMirror 6 | Fallback |
| --- | --- | --- | --- |
| Typing, p50 / p95 / max, ms | 9.0 / 16.3 / 17.4 | 9.3 / 17.1 / 18.7 | 9.7 / 17.3 / 19.4 |
| Typing with 10 Hz highlight, p95 / max | — | 17.3 / 18.0 | 17.3 / 18.6 |
| Typing with 10 Hz highlight and follow, p95 / max | — | 17.6 / 18.0 | 17.5 / 19.7 |
| Input method composition, p95 / max | — | 17.7 / 17.8 | 17.1 / 17.8 |
| Main-thread work per keystroke (script + layout + style) | — | 1.4 + 0.16 + 0.08 = **1.6 ms** | 0.55 + 0.53 + 0.03 = **1.1 ms** |
| Long tasks over 50 ms while typing | — | 0 | 0 |
| **At 4× slower CPU** | | | |
| Typing, p50 / p95 / max | 11.6 / 18.7 / 21.4 | 14.9 / 22.5 / 33.4 | 14.1 / 23.5 / 57.5 |
| Typing with 10 Hz highlight and follow, p95 / max | — | 21.8 / 26.4 | 24.2 / 32.4 |
| Input method, p95 / max | — | 20.8 / 20.8 | 31.0 / 31.4 |
| Work per keystroke | — | 5.8 + 0.73 + 0.40 = **6.9 ms** | 2.3 + 2.48 + 0.14 = **4.9 ms** |
| Longest blocking frame while typing | — | 5.4 ms | 56 ms |

**Reading the table.**

- **At normal speed, both editors sit at the measurement floor.** Their p95 is within 1 ms of a bare textarea. Both do 1 to 2 ms of work per keystroke, so the screen updates on the next frame: the "under 16 ms" budget is met for the work, and frame alignment is the only remaining wait.
- **At 4× slower, CodeMirror does more script work per key and the fallback does more layout.** Both stay well under 16 ms of work per key, but the fallback had one 56 ms blocking frame.
- **CodeMirror had one 57 ms long task while typing in the first run at 4×**, and none in the second. Treat 4× typing on both editors as "close to the stall budget, not reliably over it".
- **The 10 Hz spoken-word highlight adds nothing measurable to typing latency in either editor.** It moved 19 to 20 times in each 2-second window, as expected.

### 2.2 Load, memory, scrolling (budgets: open a sermon under 200 ms; under 400 MB; no stall over 50 ms)

| Measure | CodeMirror 6 | Fallback |
| --- | --- | --- |
| Navigation start to first painted editor, median of 3 | 58 ms | 72 ms |
| Of which: building the document and the editor | 23 ms | 25 ms |
| The same at 4× slower | 264 ms (build 79 ms) | 271 ms (build 88 ms) |
| JS heap after load / after the whole session | 5.6 MB / 7.2 MB | 4.6 MB / 5.6 MB |
| DOM nodes after load / after the session | 371 / 492 | 2,351 / 3,671 |
| Page script, minified (gzip) | 282 KB (90 KB) | 7 KB (3 KB) |
| Wheel scroll, 120 steps: frames over 50 ms, longest task | 0, none | 0, none |
| Jump scroll ×20 (scroll-bar drag): frames over 50 ms | 0 | 0 |
| **Wheel scroll at 4× slower** | 0 frames over 50 ms (first run: 2 long tasks, max 62 ms) | 0 frames over 50 ms; 3 long tasks, max 55 ms |
| **Jump scroll at 4× slower** | 0 frames over 50 ms, no long tasks | **19 frames over 50 ms; 19 long tasks, max 132 ms** |

- **Opening the transcript is well inside 200 ms for both** at normal speed. "Opening a sermon" in the app also includes the core query, which this spike does not cover.
- **Memory is negligible either way.** The 400 MB budget is decided by the rest of the app, not the editor.
- **Jumping through the transcript is where the fallback breaks the stall budget.** It has to build 30 or more Svelte rows, each with a textarea and a word backdrop, in one task. CodeMirror's own viewport handles the same jumps with no long task.

### 2.3 Accessibility, verified here

| Check | CodeMirror 6 | Fallback |
| --- | --- | --- |
| axe-core (light, dark, light higher contrast, forced colours light and dark) | Clean (after one fix below) | Clean (after one fix below) |
| Role and name in the Chromium accessibility tree | One `textbox` "Transcript", multi-line, described by the key help | `list` "Transcript" of `listitem`s (`aria-setsize` 1500), one `textbox` per rendered row, "Line *n*, at …" |
| Lines present in the accessibility tree at once | 24 of 1,500 | 33 of 1,500 |
| Time of a line, for screen readers | Gutter is `aria-hidden` (CodeMirror's choice). Spoken by Alt+T, Alt+Enter, F8, and in the status line | In each textarea's name; time button is mouse-only |
| Unsure words, for screen readers | Not exposed in the text; F8 selects and speaks each one | Not exposed; F8 does the same |
| Spoken-word highlight in forced colours | **Readable**: system Mark background with MarkText | **Unreadable in dark contrast themes**: system Mark background, but the textarea draws all its text in CanvasText (white on yellow) |
| Composition (CDP `Input.imeSetComposition`, then commit) | Lands in one cue, one row written | Same |
| One keystroke writes exactly one cue row | Yes (test) | Yes (test) |

**Fixes made during the spike.**

- **CodeMirror:** axe's `scrollable-region-focusable` rule does not count a `contenteditable` as focusable, so it flagged `.cm-scroller`. Giving the content `tabindex="0"` fixes this and changes no behaviour.
- **Fallback:** the time button's name must contain its visible text (`label-content-name-mismatch`).

**Not verifiable here:** how Narrator and NVDA actually read, navigate and echo in either editor; Windows input method editors (the CDP composition is a synthetic stand-in); real Windows contrast themes; WebView2 UI Automation. These are in the owner's script.

**Screen-reader reach (a shared risk).** Both editors render only the lines near the screen. In NVDA browse mode, or with "say all", a screen reader can reach only the lines that exist, about 25 to 35 at a time. Neither candidate fixes this; it comes with virtualisation.

The answer for both is the "Readable" view already in the design: a read-only, non-virtualised page of the whole transcript. Plain paragraphs for 20,000 words are cheap. It gives browse mode and say-all the whole text. Editing stays line by line in the editor. Phase 3 should build it.

## 3. How to rerun

```bash
pnpm --dir ui build
cd ui && SPIKE_MEASURE=1 pnpm exec playwright test spike-editor --workers=1
```

- **Output.** The run prints a table and writes `ui/test-results/spike-editor-results.json`.
- **What always runs.** Without `SPIKE_MEASURE`, the same file runs only the quick checks: axe, row-level writes, composition, highlight, forced colours and cue boundaries. These are part of `pnpm test:e2e`.
- **Unit tests.** `cm-transcript.test.ts` covers the cue-boundary filter and the cue-change mapping. It is part of `pnpm test`.

## 4. Edits and row-level saves (for Phase 3)

The data model (PLAN.md 3.4) writes one `cues` row and one `changes` row per keystroke. Each editor feeds that as follows.

**CodeMirror.** Every transaction carries a `ChangeSet`. Because the boundary filter keeps line *n* equal to cue *n − 1*, `iterChanges` maps each changed range to the cue lines it touched in the old document, so one transaction gives a short list of `{cue, before, after}`.

- **Typing:** one cue.
- **Deletion across 3 cues:** three cues, and each keeps its line.
- **Undo:** CodeMirror's history replays the inverse change set through the same path, so undo is row-level too.

What Phase 3 still has to build:

1. **Cue ids per line**, kept as a mapped `RangeSet` like `WordMark`. Line numbers shift only on split and join, and those are explicit commands.
2. **Text changes into commands.** Coalesce rapid typing per cue (for example, a 300 ms idle or a cue change) into one `update_cue_text` command. Send it to the core off the interface thread.
3. **Undo through the change log.** Write undo as a `changes` entry rather than relying only on in-editor history, so crash recovery and versions see it.

**Words.** The words table stays as recognised ("the words as first recognised are always kept"). The editor only maps word positions for display. A word deleted by an edit simply drops out of the mapped set.

**Fallback.** Each `input` event is trivially one cue. But the pieces that span cues have to be built by hand:

- undo across cues
- selection across cues
- find and replace
- moving the caret through the whole transcript (Ctrl+Home and End, Page Up and Down, Up and Down within wrapped lines)

Word timing after an edit is heuristic.

## 5. Recommendation and risks

**CodeMirror 6, provisionally.**

**Why.**

- **Speed is the same in normal use.** Both editors are at the measurement floor for keystrokes, and both carry the 10 Hz highlight for free.
- **CodeMirror handles the hard cases better.**
  - It has no stall when jumping through the transcript at 4× slower; the fallback stalls for up to 132 ms.
  - It keeps a readable spoken-word mark in Windows contrast themes; the fallback's overlay technique cannot.
  - It uses one sixth of the DOM.
- **It gives Phase 3 most of what it needs.** Precise change sets map directly to row-level saves. Word positions map exactly through edits. Undo, redo and selection work across the whole transcript. Search and replace are in `@codemirror/search`.
- **The fallback would need all of that built from scratch.** It would also need a workaround for a known contrast-theme defect.

**Where the fallback is better.** A plain `<textarea>` is the input that Narrator, NVDA and Windows input methods know best. Each line also carries its time in its accessible name. If the Windows pass shows CodeMirror's `contenteditable` misbehaving with a screen reader or an IME, that strength decides it.

**Risks and responses.**

| Risk | Response |
| --- | --- |
| NVDA or Narrator mis-read or mis-echo in CodeMirror's `contenteditable` (wrapped lines, words split by decoration spans, caret position after programmatic changes) | The owner's script (section 6) tests exactly these. Any must-pass failure that the fallback passes switches the decision. |
| Windows Japanese or Chinese IME misbehaves in CodeMirror (doubled text, lost characters, candidate window in the wrong place) | Script part E. CodeMirror has extensive composition handling. CDP composition passed here, but that is not a real IME. |
| Screen readers reach only the rendered lines (both editors) | Build the non-virtualised "Readable" view in Phase 3 for reading and say-all. Alt+T, F8 and the status line give position and time while editing. |
| Line time is hidden from screen readers in CodeMirror (gutter is `aria-hidden`) | Alt+T speaks it; the status line shows it. If the owner finds that not enough, Phase 3 can add a "Times" list (one button per cue, virtualised) beside the editor. |
| CodeMirror upgrades change behaviour | Versions pinned exactly. The always-on Playwright checks catch regressions in highlight, boundaries and composition. |
| 4× slower typing is close to the 50 ms stall budget in either editor (one 56 to 57 ms frame seen) | Phase 3 measures on the owner's real mid-range laptop. A per-keystroke save is a fire-and-forget command, never awaited on the interface thread. |
| Measurements are from headless Chromium on Linux, not WebView2 on Windows | Rerun the measurement command on the Windows CI runner in Phase 3, and in WebView2 once the app shell (P1-08) exists. |

## 6. Windows test script for the owner

Run this on a Windows 11 PC, ideally the volunteers' kind of laptop. It takes about 60 to 90 minutes. Use Microsoft Edge: it has the same engine and accessibility layer as the WebView2 the app will use. The app shell (P1-08) does not exist yet, so the pages run in the browser.

### Setup

1. Install Node 22 and pnpm. Then, in the repository on branch `p1-07-editor-spike`:
   ```bash
   pnpm --dir ui install
   pnpm --dir ui build
   pnpm --dir ui preview --port 4173
   ```
2. Open Edge at `http://localhost:4173/spike-editor/codemirror`. The fallback is at `/spike-editor/fallback`.
3. Install NVDA (latest release). Narrator is built in (Ctrl+Windows+Enter).
4. Add Japanese (Microsoft IME) under Settings > Time & language > Language & region. Chinese (Simplified, Microsoft Pinyin) is optional.
5. Keep a sheet with one row per test: Pass, Fail or Odd, plus a short note.

**Do every part on the CodeMirror page first, then repeat on the fallback page.** "Line 751" means: click any line, then press Ctrl+End and come back with Page Up. Any line in the middle will do.

### A. NVDA (must pass)

| # | Do | Listen for | Pass when |
| --- | --- | --- | --- |
| A1 | Press Tab from the page top until you reach the transcript. | NVDA moves to focus mode (a soft beep). It says "Transcript, edit, multi line", then the help text, then the first line. | Name and edit role are spoken; you can type straight away. |
| A2 | Press Down arrow 5 times. | Each line once, in full. A long line that wraps is read in its screen parts. | Words match the screen. No line is skipped, repeated or blank. |
| A3 | On a line with a dotted (unsure) underline, press Ctrl+Right through it, then Right letter by letter. | Words and letters as on screen. | A marked word is read as one word, not split (for example, never "far … mer"). |
| A4 | Type "grace " at the end of a line, then press Backspace twice. | Each letter as typed (with NVDA's typing echo on); "space"; the deleted letters. | The echo matches what you typed; nothing extra is read. |
| A5 | Shift+Down, then Shift+End. | "selected" with the selected text. | The selection read matches the screen. |
| A6 | Ctrl+Z, then Ctrl+Y. | The text change is undone and redone. | The text returns, and the caret stays in place or at the change. |
| A7 | Alt+T. | "Line *n* of 1500, at *m* minutes *s* seconds." | The line number and time match the status line at the top. |
| A8 | F8 three times, then Shift+F8. | "Unsure word *k* of 1149: *word*. Line at …" each time. | The word is selected on screen and spoken; the count goes up, then back. |
| A9 | Alt+Enter. Let it play 20 seconds, keeping your hands off the keyboard. | "Playing from …" once. Then silence while the amber highlight moves. | **NVDA says nothing while the highlight moves**, and the caret does not move. |
| A10 | While it plays (switch "Follow the spoken word" on), type a sentence on another line. | Only your typing. | Nothing is read because of the highlight or the page following it, and your typing is not lost or moved. Note whether the page jumping away is a problem. |
| A11 | Enter. | "Splitting a line is not part of this test." | Said once; no new line appears. |
| A12 | Ctrl+End, then Ctrl+Home. | The last line, then the first line. | Both are read, so the whole document is reachable by keyboard. |
| A13 | Press Escape (or NVDA+Space) for browse mode. Arrow down past the bottom of the screen. Then NVDA+Down (say all) from the top. | Lines read in order. | **Record** how far you get before it stops (expected: about 25 to 35 lines). This is the shared limit in section 2.3, not a fail, but note anything odd: jumps, repeats, the page scrolling away. |
| A14 | In browse mode, press B (next button) and Tab around the editor. | — | The time gutter is never read on the CodeMirror page. On the fallback page, times are not Tab stops. |

**Fallback only:** in A8 the fallback says "Unsure word: *word*" without a count. In A2, Down moves to the next box only when the caret is at the end of a line. Listen for "Line 752, at …, edit" and the line text. Note whether hearing the box name on every line is helpful or tiring.

### B. Narrator (must pass)

Repeat A1, A2, A3, A4, A7, A8, A9 and A12 with Narrator on (Ctrl+Windows+Enter). Use scan mode (Caps Lock+Space) in place of browse mode for A13. Narrator's typing echo may differ from NVDA's; it passes when it is consistent and matches the screen.

### C. Text size and zoom (must pass)

1. Settings > Accessibility > Text size: 150 %. Reload. Lines wrap, nothing is cut off, and times stay beside their lines.
2. Edge zoom 200 % (Ctrl+Plus). The same holds, and there is no sideways scrolling.

### D. Contrast themes (must pass)

Settings > Accessibility > Contrast themes. For each of Aquatic, Desert, Dusk and Night sky:

1. Reload the page. Press Alt+Enter to start the highlight, then pause.
2. Check:
   - text, caret and the native selection (Shift+Right) are clearly visible;
   - the spoken word has a visible mark **and its letters stay readable**;
   - dotted underlines on unsure words are visible;
   - the focus ring around the editor is visible;
   - the times are readable.
3. Expected: the fallback fails "letters stay readable" on dark themes (section 2.3). Record it anyway.

### E. Input method editors (must pass)

On line 751, mid-line:

1. **Japanese IME** (Windows+Space to switch, then Alt+\` for kana). Type `kanji`, press Space to convert, then Enter to commit.
   - Pass: the candidate window opens at the caret; the result appears once; no Latin letters are left behind; the caret is after the new text; lines 750 and 752 are unchanged.
   - Do it 5 times quickly, then once at the very start of a line and once at its end.
2. **Cancel a composition.** Type `kanji`, then press Escape.
   - Pass: nothing is inserted and the line is unchanged.
3. **Chinese Pinyin** (optional). Type `nihao`, press Space, then 1.
   - Pass: as in step 1.
4. **Emoji panel.** Press Windows+. and pick an emoji. **Dictation:** press Windows+H and say "the shepherd waits".
   - Pass: the text arrives once, in the line where the caret is.
5. **With NVDA on,** repeat step 1.
   - Pass: NVDA reads the candidates and the committed text.

### F. Optional: measurements on the owner's laptop

```bash
pnpm --dir ui exec playwright install chromium
cd ui && SPIKE_MEASURE=1 pnpm exec playwright test spike-editor --workers=1
```

Send `ui/test-results/spike-editor-results.json`. The "1× slower" rows are your laptop's real numbers.

### How to decide

- **CodeMirror passes every must-pass line (A, B, C, D, E):** accept CodeMirror 6. Note anything odd as a Phase 3 task.
- **CodeMirror fails a must-pass line and the fallback passes that same line:** switch to the fallback. Add the cross-cue work in section 4 to Phase 3, and fix the fallback's contrast-theme highlight (for example, an outline in place of a filled mark).
- **Both fail the same line:** it is a browser or screen-reader limit, not an editor choice. Keep CodeMirror and record the workaround.

Record the result in `docs/STATUS.md` (P1-07) and mark the decision here as accepted or changed.
