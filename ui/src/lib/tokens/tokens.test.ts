import { describe, expect, it } from 'vitest';
import css from './tokens.css?raw';
import { colorTokenNames, dark, forcedColors, higherContrastOverrides, light, size } from './tokens';

/** The declarations inside the first block whose selector matches exactly. */
function block(selector: string): Map<string, string> {
	const start = css.indexOf(`${selector} {`);
	if (start < 0) throw new Error(`No block for ${selector}`);
	const open = css.indexOf('{', start);
	const close = css.indexOf('}', open);
	const out = new Map<string, string>();
	for (const decl of css.slice(open + 1, close).split(';')) {
		const m = /^\s*--([\w-]+)\s*:\s*([\s\S]+?)\s*$/.exec(decl);
		if (m) out.set(m[1], m[2]);
	}
	return out;
}

function mediaBlock(query: string, selector: string): Map<string, string> {
	const at = css.indexOf(`@media ${query}`);
	if (at < 0) throw new Error(`No media block ${query}`);
	const rest = css.slice(at);
	const start = rest.indexOf(`${selector} {`);
	const open = rest.indexOf('{', start);
	const close = rest.indexOf('}', open);
	const out = new Map<string, string>();
	for (const decl of rest.slice(open + 1, close).split(';')) {
		const m = /^\s*--([\w-]+)\s*:\s*([\s\S]+?)\s*$/.exec(decl);
		if (m) out.set(m[1], m[2]);
	}
	return out;
}

describe('tokens.css and tokens.ts agree', () => {
	it('light colours', () => {
		const b = block(':root');
		for (const name of colorTokenNames) expect(b.get(name)?.toUpperCase(), name).toBe(light[name]);
	});

	it('dark colours, chosen in the app', () => {
		const b = block(':root[data-theme="dark"]');
		for (const name of colorTokenNames) expect(b.get(name)?.toUpperCase(), name).toBe(dark[name]);
	});

	it('dark colours, following Windows', () => {
		const b = mediaBlock('(prefers-color-scheme: dark)', ':root:not([data-theme="light"])');
		for (const name of colorTokenNames) expect(b.get(name)?.toUpperCase(), name).toBe(dark[name]);
	});

	it('higher contrast', () => {
		const b = block(':root[data-contrast="more"]');
		for (const [token, from] of Object.entries(higherContrastOverrides)) {
			expect(b.get(token)).toBe(`var(--${from})`);
		}
	});

	it('forced colours use system colours only', () => {
		const b = mediaBlock('(forced-colors: active)', ':root:root:root');
		for (const [token, value] of Object.entries(forcedColors)) expect(b.get(token), token).toBe(value);
	});

	it('sizes', () => {
		const b = block(':root');
		expect(b.get('target-min')).toBe(size.targetMin);
		expect(b.get('target-main')).toBe(size.targetMain);
		expect(b.get('r-s')).toBe(size.radius.s);
		expect(b.get('r-m')).toBe(size.radius.m);
		expect(b.get('r-l')).toBe(size.radius.l);
		for (const [k, v] of Object.entries(size.space)) expect(b.get(`space-${k}`)).toBe(v);
		for (const [k, v] of Object.entries(size.font)) expect(b.get(`fs-${k}`)).toBe(v);
	});

	it('targets are at least 32 px, main actions at least 38 px', () => {
		expect(Number.parseFloat(size.targetMin) * 16).toBeGreaterThanOrEqual(32);
		expect(Number.parseFloat(size.targetMain) * 16).toBeGreaterThanOrEqual(38);
	});
});

describe('components use tokens, not colours', () => {
	const sources = import.meta.glob('../components/**/*.svelte', {
		query: '?raw',
		import: 'default',
		eager: true
	}) as Record<string, string>;

	it('finds the components', () => {
		expect(Object.keys(sources).length).toBeGreaterThan(10);
	});

	it.each(Object.entries(sources))('%s has no colour literals', (_file, src) => {
		expect(src).not.toMatch(/#[0-9a-fA-F]{3,8}\b(?![\w-])/);
		expect(src).not.toMatch(/\b(rgb|rgba|hsl|hsla|oklch)\(/);
	});
});
