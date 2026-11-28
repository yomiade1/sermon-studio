# Design: Studio

The look and behaviour of the rebuilt Sermon Studio. The prototype in [sermon-studio-prototype.html](sermon-studio-prototype.html) is the reference; open it in a browser. Its `<style>` block holds the tokens, and P1-03 lifts them into `ui/src/lib/tokens/`.

## Idea

One window, one sermon, one next step. A quiet library on the left. The open sermon fills the page with three steps: Boundaries, Transcript, Publish. A player sits at the bottom and never moves.

## Principles

1. **One main action per view.** It is the only filled blue button. Everything else is secondary or quiet.
2. **Amber means "you are here".** The playhead and the word being spoken. Never a button, never decoration.
3. **Nothing blocks.** Processing runs in the background and shows in the activity button. Any other sermon stays usable.
4. **In place, not in windows.** Tools open beside the work. Messages are notes in the page or toasts with Undo. A sheet (dialog) is for a short, self-contained task: import, details, settings.
5. **Every destructive action can be undone.** Use an Undo toast, not a confirmation, unless the action cannot be reversed.
6. **Status is never colour alone.** Pair it with a word and an icon.
7. **Plain words.** Sentence case, short sentences, Grade 6. Say sermon, recording, passage, boundaries, transcript. A button says what happens: "Create the files", then "The files are made and checked."

## Layout

- **Top bar** (about 50 px): app name, search and command field (Ctrl+K), activity, help, settings.
- **Sidebar** (about 232 px; a drawer under 820 px): Import a service; Library filters with counts (All sermons, Needs you, Working, Published); Continue (recent sermons that need the person); a privacy note; Settings; Help.
- **Library page**: title, search, Import; a Next up card; rows grouped by month.
- **Sermon workspace**: header with back, title, details line, Details button; three tabs with ticks; one save indicator; the page; the player.
- **Reading column**: 44 rem wide, serif, times in the margin.
- **Minimum window**: 960 by 600. Everything reflows to 400 px wide without sideways scrolling.

## Tokens

Values are in the prototype's `:root` block. Light and dark are both designed; `forced-colors` uses system colours.

| Role | Light | Dark |
| --- | --- | --- |
| Window `--bg` | `#F4F5F8` | `#0F1115` |
| Surface `--surface` | `#FFFFFF` | `#181B21` |
| Sidebar `--sidebar` | `#E9ECF1` | `#14171C` |
| Text `--text` | `#16181D` | `#F1F3F7` |
| Secondary text `--muted` | `#4D5361` | `#B4BAC6` |
| Hairline `--border` | `#DCDFE6` | `#2B303A` |
| Control border `--border-strong` | `#858C9B` | `#6C7381` |
| Action `--accent` | `#1D4FD7` | `#86AEFF` |
| You are here `--now` | `#D9982F` | `#F0B95A` |
| Done `--ok` | `#1A6E36` | `#7CC48C` |
| Caution `--warn` | `#7A5000` | `#E9B44C` |
| Problem `--danger` | `#B3261E` | `#FF8A80` |

Service parts on the waveform: music, Scripture, prayer, preaching, other, each with its own colour and always with its name.

**Type.** Interface: Segoe UI Variable, then Segoe UI. Reading: Source Serif 4 (bundled, SIL OFL), then Sitka Text. Base size 15 px, following the Windows text-size setting, with 100, 115 and 130% in the app. Times use tabular numerals.

**Shape.** Radius 6 (fields, small buttons), 10 (buttons, notes), 14 (cards, sheets). Spacing in steps of 4. Hairlines before shadows; shadows only for things that float.

**Targets.** 32 px minimum; 38 px for main actions.

**Focus.** A 2 px ring in the action colour, offset 2 px, drawn outside the control so a focused main button still looks like the main button.

**Motion.** Colour and width transitions of 120 ms. Nothing slides or bounces. Reduced motion removes all of it.

## Components

Button (primary, secondary, quiet, danger, icon), field, select, switch, segmented control, tabs with step ticks, pill (to do, done, problem), progress bar with minutes left, note (info, caution, done, problem), card, sheet, menu, toast with Undo, command palette, list row, file tree, waveform with slider handles, transport bar, review card.

## Not drawn yet

The prototype names these but does not draw them. Design each beside the transcript or boundaries page, as a side panel, in the package that builds it: speakers, names and words, earlier versions, lines and timings, spelling suggestions, archive search results, watched folders, first run, crash recovery, help centre.
