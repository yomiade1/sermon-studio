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

The tokens live in `ui/src/lib/tokens/`:

- `tokens.css`: CSS custom properties. The app imports it once, then `base.css` (reset, focus ring, `.sr-only`, `.num`).
- `tokens.ts`: the same values as a typed export (`light`, `dark`, `themes`, `forcedColors`, `size`, `fonts`, `cssVar()`). A test keeps the two files in step.
- `contrast-pairs.ts`: every foreground and background the kit puts together. `contrast.test.ts` checks each pair in light, dark and both higher-contrast variants: text at least 4.5:1; control borders, focus rings and state marks at least 3:1. Add a pair here when a component starts using one.

Themes are set on `<html>`: `data-theme="light"` or `"dark"` (absent: follow Windows), `data-contrast="more"`, `data-motion="less"`. Under `forced-colors: active` every colour token becomes a system colour (`Canvas`, `CanvasText`, `Highlight`, `ButtonBorder`, `LinkText`, `Mark`), and shadows are dropped.

| Role | Light | Dark |
| --- | --- | --- |
| Window `--bg` | `#F4F5F8` | `#0F1115` |
| Surface `--surface` | `#FFFFFF` | `#181B21` |
| Raised `--surface-2` | `#F8F9FB` | `#1E222A` |
| Sunken, hover `--sunken` | `#ECEEF2` | `#0B0D10` |
| Sidebar `--sidebar` | `#E9ECF1` | `#14171C` |
| Text `--text` | `#16181D` | `#F1F3F7` |
| Secondary text `--muted` | `#4D5361` | `#B4BAC6` |
| Quiet text `--subtle` | `#626977` | `#969DAA` |
| Hairline `--border` | `#DCDFE6` | `#2B303A` |
| Control border `--border-strong` | `#7A8191` | `#6C7381` |
| Action `--accent` / `--accent-hover` / `--on-accent` | `#1D4FD7` / `#163FB0` / `#FFFFFF` | `#86AEFF` / `#A7C4FF` / `#0A1A3F` |
| Action tint `--accent-soft` / `--accent-ink` | `#E6EDFF` / `#163A9E` | `#1B2A4D` / `#C5D7FF` |
| You are here `--now` / `--now-soft` / `--on-now` | `#D9982F` / `#FBEBC8` / `#1D1915` | `#F0B95A` / `#4A3716` / `#1A0D06` |
| Done `--ok` / `--ok-soft` | `#1A6E36` / `#E3F3E7` | `#7CC48C` / `#14301C` |
| Caution `--warn` / `--warn-soft` | `#7A5000` / `#FBF0D0` | `#E9B44C` / `#3A2C0C` |
| Problem `--danger` / `--danger-soft` | `#B3261E` / `#FBE7E5` | `#FF8A80` / `#40191A` |
| Focus ring `--focus` | `#1D4FD7` | `#86AEFF` |
| Toast and tooltip `--inverse` / `--on-inverse` / `--focus-inverse` | `#16181D` / `#F4F5F8` / `#86AEFF` | `#F1F3F7` / `#0F1115` / `#1D4FD7` |
| Waveform `--wave` / `--wave-in` | `#B9BEC9` / `#2A2F3A` | `#4A505C` / `#E8EBF1` |

Service parts on the waveform: `--s-music`, `--s-scripture`, `--s-prayer`, `--s-preach`, `--s-other`, each with its own colour and always with its name. Also `--scrim`, `--shadow-1`, `--shadow-2`.

**Higher contrast** is not a third palette. On top of light or dark it sets `--muted` and `--subtle` to `--text`, `--border` to the control border, and `--border-strong` to `--text`.

**Changes from the prototype.**
- Light `--border-strong` is `#7A8191`, not `#858C9B`: the prototype value was 2.85:1 on the sidebar and 2.91:1 on sunken surfaces, under the 3:1 needed for control borders.
- New `--inverse`, `--on-inverse` and `--focus-inverse` for toasts and tooltips, so the focus ring inside a dark toast is still 3:1.
- Inter, which the prototype fetched from the web, is dropped from the font stacks: the app is offline.
- Known gap for the waveform package: light `--now` is 2.5:1 against the surface. Fine as a highlight behind text (`--now-soft`), but a thin amber playhead needs a dark edge or a wider mark to reach 3:1.

**Type.** Interface: Segoe UI Variable, then Segoe UI (`--font-ui`, `--font-display`). Reading: Source Serif 4 (bundled, SIL OFL), then Sitka Text (`--font-read`). Code: `--font-mono`. The root stays at the browser's 16 px so it follows the Windows text-size setting; body text is `--fs-base` (15 px). Sizes: `--fs-xs` 0.78rem, `--fs-sm` 0.86, `--fs-md` 0.92, `--fs-base` 0.9375, `--fs-lg` 1.05, `--fs-xl` 1.2, `--fs-2xl` 1.7. Times use tabular numerals (`.num`).

**Shape.** `--r-s` 6 px (fields, small buttons), `--r-m` 10 px (buttons, notes), `--r-l` 14 px (cards, sheets), `--r-pill`. Spacing `--space-1` to `--space-8` in steps of 4 px. Hairlines before shadows; shadows only for things that float.

**Targets.** `--target-min` 32 px; `--target-main` 38 px for main actions. A browser test measures every control in the gallery.

**Focus.** A 2 px ring (`--ring-width`) in `--focus`, offset 2 px (`--ring-offset`), drawn outside the control so a focused main button still looks like the main button. Controls inside a row or list draw it inset.

**Motion.** Colour and width transitions of `--dur-fast` (120 ms). Nothing slides or bounces. `prefers-reduced-motion` or `data-motion="less"` removes all of it.

## Components

The kit is in `ui/src/lib/components/` and exported from `index.ts`. Svelte 5 runes, TypeScript strict, colours only through tokens (a test fails on any colour literal in a component). Each has axe-core and keyboard tests beside it; the gallery at `/gallery` shows every state with a theme switcher, and a Playwright test (`pnpm test:e2e`) runs axe there in light, dark, higher contrast, Windows dark and forced colours.

| Component | What it is for | Keyboard and screen reader |
| --- | --- | --- |
| `Button` | `primary` (one per view), `secondary`, `quiet`, `danger`; `md` 38 px or `sm` 32 px; optional icon | Native button. Primary keeps its fill in forced colours. |
| `IconButton` | Square icon button | `label` is required: it is the name and a tooltip. |
| `Tooltip` | Extra words on hover and focus | APG tooltip: shows on focus at once and on hover after a wait; Escape hides; the pointer can move onto it. `children` snippet receives the `aria-describedby` id. |
| `Field` | Text field with label, hint, error, optional icon | Label is bound; hint and error are joined by `aria-describedby`; error sets `aria-invalid` and shows an icon. |
| `Select` | Styled native select | Native keyboard and Narrator behaviour. |
| `Switch` | A setting that takes effect at once | `role="switch"` button; Space and Enter flip it; description read after the name. |
| `SegmentedControl` | One of a few views | APG radio group: one Tab stop; arrows move and choose; Home and End. |
| `Tabs` | Steps with ticks (Boundaries, Transcript, Publish) | APG tabs, automatic activation: one Tab stop; Left, Right, Home, End. A locked step can be focused but calls `onlocked` instead of opening. "Done" is said in words. |
| `Pill` | Status beside a sermon: to do, done, problem, neutral | Always a word and an icon. |
| `ProgressBar` | Progress with minutes left | `role="progressbar"` with the words in `aria-valuetext`; no value while the length is unknown. |
| `Note` | Message in the page: info, caution, done, problem | Tone said in hidden words; `live` makes it a status or alert. |
| `Card` | Grouped content | With a title it is a region named by its heading. |
| `Sheet` | Modal dialog for a short task | Native `<dialog>` with `showModal()`; focus moves in, Tab stays inside, Escape closes, focus goes back. |
| `Menu` | Menu button and menu | APG menu button: Enter, Space or Down open on the first item, Up on the last; arrows wrap; Home, End; type a letter to jump; Escape closes and returns focus; Tab closes. |
| `Toaster` and `toast()` | News after an action, with Undo | A hidden polite live region reads each toast. Toasts sit in a "Messages" region, wait while hovered or focused, close on Escape, and give focus back. |
| `CommandPalette` | Ctrl+K search of sermons and commands | Dialog with an APG combobox and listbox: focus stays in the box; Up and Down move via `aria-activedescendant`; Enter runs; Escape clears, then closes. |
| `List` and `ListRow` | Library rows | The title is the row's button (whole row clickable, one Tab stop); details are its description; actions such as a `Menu` are their own Tab stops. |

Still to design, in the package that needs them: file tree, waveform with slider handles, transport bar, review card.

## Not drawn yet

The prototype names these but does not draw them. Design each beside the transcript or boundaries page, as a side panel, in the package that builds it: speakers, names and words, earlier versions, lines and timings, spelling suggestions, archive search results, watched folders, first run, crash recovery, help centre.
