/**
 * Design tokens for the Studio look.
 *
 * This file is the typed mirror of `tokens.css`. The stylesheet is what the
 * interface uses; this export lets code and tests read the same values. A test
 * (`tokens.test.ts`) checks that the two never drift apart.
 */

/** Every colour token, without the leading `--`. */
export const colorTokenNames = [
	'bg',
	'surface',
	'surface-2',
	'sunken',
	'sidebar',
	'text',
	'muted',
	'subtle',
	'border',
	'border-strong',
	'accent',
	'accent-hover',
	'on-accent',
	'accent-soft',
	'accent-ink',
	'now',
	'now-soft',
	'on-now',
	'ok',
	'ok-soft',
	'warn',
	'warn-soft',
	'danger',
	'danger-soft',
	'focus',
	'inverse',
	'on-inverse',
	'focus-inverse',
	'wave',
	'wave-in',
	's-music',
	's-scripture',
	's-prayer',
	's-preach',
	's-other'
] as const;

export type ColorToken = (typeof colorTokenNames)[number];

/** A six-digit hex colour such as `#1D4FD7`. */
export type Hex = `#${string}`;

export type Palette = Readonly<Record<ColorToken, Hex>>;

export type ThemeName = 'light' | 'dark';

export const light: Palette = {
	bg: '#F4F5F8',
	surface: '#FFFFFF',
	'surface-2': '#F8F9FB',
	sunken: '#ECEEF2',
	sidebar: '#E9ECF1',
	text: '#16181D',
	muted: '#4D5361',
	subtle: '#626977',
	border: '#DCDFE6',
	'border-strong': '#7A8191',
	accent: '#1D4FD7',
	'accent-hover': '#163FB0',
	'on-accent': '#FFFFFF',
	'accent-soft': '#E6EDFF',
	'accent-ink': '#163A9E',
	now: '#D9982F',
	'now-soft': '#FBEBC8',
	'on-now': '#1D1915',
	ok: '#1A6E36',
	'ok-soft': '#E3F3E7',
	warn: '#7A5000',
	'warn-soft': '#FBF0D0',
	danger: '#B3261E',
	'danger-soft': '#FBE7E5',
	focus: '#1D4FD7',
	inverse: '#16181D',
	'on-inverse': '#F4F5F8',
	'focus-inverse': '#86AEFF',
	wave: '#B9BEC9',
	'wave-in': '#2A2F3A',
	's-music': '#7D4FA5',
	's-scripture': '#00687D',
	's-prayer': '#936F38',
	's-preach': '#1D4FD7',
	's-other': '#8A91A0'
};

export const dark: Palette = {
	bg: '#0F1115',
	surface: '#181B21',
	'surface-2': '#1E222A',
	sunken: '#0B0D10',
	sidebar: '#14171C',
	text: '#F1F3F7',
	muted: '#B4BAC6',
	subtle: '#969DAA',
	border: '#2B303A',
	'border-strong': '#6C7381',
	accent: '#86AEFF',
	'accent-hover': '#A7C4FF',
	'on-accent': '#0A1A3F',
	'accent-soft': '#1B2A4D',
	'accent-ink': '#C5D7FF',
	now: '#F0B95A',
	'now-soft': '#4A3716',
	'on-now': '#1A0D06',
	ok: '#7CC48C',
	'ok-soft': '#14301C',
	warn: '#E9B44C',
	'warn-soft': '#3A2C0C',
	danger: '#FF8A80',
	'danger-soft': '#40191A',
	focus: '#86AEFF',
	inverse: '#F1F3F7',
	'on-inverse': '#0F1115',
	'focus-inverse': '#1D4FD7',
	wave: '#4A505C',
	'wave-in': '#E8EBF1',
	's-music': '#B48FE0',
	's-scripture': '#3FC4D9',
	's-prayer': '#D6A75F',
	's-preach': '#86AEFF',
	's-other': '#7A8190'
};

/**
 * Higher contrast is not a separate palette: it darkens secondary text and
 * strengthens borders on top of light or dark, as `[data-contrast="more"]`
 * does in the stylesheet.
 */
export const higherContrastOverrides = {
	muted: 'text',
	subtle: 'text',
	border: 'border-strong',
	'border-strong': 'text'
} as const satisfies Partial<Record<ColorToken, ColorToken>>;

export function withHigherContrast(base: Palette): Palette {
	const out: Record<ColorToken, Hex> = { ...base };
	for (const [token, from] of Object.entries(higherContrastOverrides) as [
		ColorToken,
		ColorToken
	][]) {
		out[token] = base[from];
	}
	return out;
}

export const themes = {
	light,
	dark,
	'light-more': withHigherContrast(light),
	'dark-more': withHigherContrast(dark)
} as const satisfies Record<string, Palette>;

export type ThemeVariant = keyof typeof themes;

/**
 * Colours used under `forced-colors: active` (Windows contrast themes). These
 * are CSS system colours, so the person's theme decides the actual values.
 */
export const forcedColors: Readonly<Partial<Record<ColorToken, string>>> = {
	bg: 'Canvas',
	surface: 'Canvas',
	'surface-2': 'Canvas',
	sunken: 'Canvas',
	sidebar: 'Canvas',
	text: 'CanvasText',
	muted: 'CanvasText',
	subtle: 'CanvasText',
	border: 'CanvasText',
	'border-strong': 'ButtonBorder',
	accent: 'Highlight',
	'accent-hover': 'Highlight',
	'on-accent': 'HighlightText',
	'accent-soft': 'Canvas',
	'accent-ink': 'LinkText',
	now: 'Highlight',
	'now-soft': 'Mark',
	'on-now': 'HighlightText',
	ok: 'CanvasText',
	'ok-soft': 'Canvas',
	warn: 'CanvasText',
	'warn-soft': 'Canvas',
	danger: 'CanvasText',
	'danger-soft': 'Canvas',
	focus: 'Highlight',
	inverse: 'CanvasText',
	'on-inverse': 'Canvas',
	'focus-inverse': 'Highlight'
};

/** Sizes. Rem values assume the browser's 16 px root, which follows Windows text size. */
export const size = {
	/** Spacing comes in steps of 4 px. */
	space: {
		'1': '0.25rem',
		'2': '0.5rem',
		'3': '0.75rem',
		'4': '1rem',
		'5': '1.25rem',
		'6': '1.5rem',
		'8': '2rem'
	},
	radius: { s: '6px', m: '10px', l: '14px', pill: '999px' },
	/** Smallest target for anything that can be pressed: 32 px. */
	targetMin: '2rem',
	/** Main actions: 38 px. */
	targetMain: '2.375rem',
	ringWidth: '2px',
	ringOffset: '2px',
	icon: { md: '1.25rem', sm: '1rem' },
	font: {
		xs: '0.78rem',
		sm: '0.86rem',
		md: '0.92rem',
		base: '0.9375rem',
		lg: '1.05rem',
		xl: '1.2rem',
		'2xl': '1.7rem'
	},
	duration: { fast: '120ms' }
} as const;

export const fonts = {
	ui: '"Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif',
	display: '"Segoe UI Variable Display", "Segoe UI", system-ui, sans-serif',
	read: '"Source Serif 4", "Sitka Text", Georgia, serif',
	mono: 'ui-monospace, "Cascadia Mono", Consolas, monospace'
} as const;

/** `var(--name)` for a colour token, typed so a misspelt name fails the type check. */
export function cssVar(name: ColorToken): string {
	return `var(--${name})`;
}
