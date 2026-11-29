import type { ColorToken } from './tokens';

/**
 * Every foreground and background the component kit puts together.
 * `tokens.test.ts` checks each pair in light, dark and higher contrast.
 * When a component starts using a new pair, add it here.
 */
export interface Pair {
	fg: ColorToken;
	bg: ColorToken;
	/** Where the pair shows up, for the failure message. */
	use: string;
}

/** Text and icons that carry meaning: at least 4.5:1. */
export const textPairs: readonly Pair[] = [
	...(['bg', 'surface', 'surface-2', 'sunken', 'sidebar'] as const).flatMap((bg) =>
		(['text', 'muted', 'subtle'] as const).map((fg) => ({ fg, bg, use: 'body and secondary text' }))
	),
	{ fg: 'text', bg: 'accent-soft', use: 'note (info), selected list items' },
	{ fg: 'muted', bg: 'accent-soft', use: 'hint inside an info note' },
	{ fg: 'text', bg: 'now-soft', use: 'word being spoken' },
	{ fg: 'text', bg: 'ok-soft', use: 'done note' },
	{ fg: 'text', bg: 'warn-soft', use: 'caution note' },
	{ fg: 'text', bg: 'danger-soft', use: 'problem note' },
	{ fg: 'on-accent', bg: 'accent', use: 'primary button' },
	{ fg: 'on-accent', bg: 'accent-hover', use: 'primary button, hovered' },
	{ fg: 'accent-ink', bg: 'accent-soft', use: 'to-do pill, selected palette option, note icon' },
	{ fg: 'accent-ink', bg: 'surface', use: 'links' },
	{ fg: 'accent-ink', bg: 'surface-2', use: 'links on raised areas' },
	{ fg: 'on-now', bg: 'now', use: 'flashed word' },
	{ fg: 'ok', bg: 'ok-soft', use: 'done pill' },
	{ fg: 'ok', bg: 'surface', use: 'done tick' },
	{ fg: 'warn', bg: 'warn-soft', use: 'caution icon' },
	{ fg: 'warn', bg: 'surface', use: 'caution text' },
	{ fg: 'danger', bg: 'danger-soft', use: 'problem pill, problem icon' },
	{ fg: 'danger', bg: 'surface', use: 'danger button, field error' },
	{ fg: 'danger', bg: 'sunken', use: 'danger button, hovered' },
	{ fg: 'on-inverse', bg: 'inverse', use: 'toast' },
	{ fg: 'surface', bg: 'ok', use: 'number in a done step tick' }
];

/** Control borders, focus rings and state indicators: at least 3:1. */
export const nonTextPairs: readonly Pair[] = [
	...(['bg', 'surface', 'surface-2', 'sidebar'] as const).map((bg) => ({
		fg: 'border-strong' as const,
		bg,
		use: 'control border'
	})),
	...(['bg', 'surface', 'surface-2', 'sunken', 'sidebar', 'accent-soft'] as const).map((bg) => ({
		fg: 'focus' as const,
		bg,
		use: 'focus ring'
	})),
	{ fg: 'focus-inverse', bg: 'inverse', use: 'focus ring inside a toast' },
	{ fg: 'accent', bg: 'surface', use: 'primary button edge, selected tab line, switch on' },
	{ fg: 'accent', bg: 'bg', use: 'primary button edge on the window' },
	{ fg: 'accent', bg: 'sunken', use: 'progress bar fill against its track' },
	{ fg: 'border-strong', bg: 'sunken', use: 'selected segment edge' },
	{ fg: 'ok', bg: 'surface', use: 'done step tick' }
];
