import { describe, expect, it } from 'vitest';
import { clampBound, clampBounds } from './bounds';
import { keyAction, step, type KeyInput, type KeyState } from './keys';

const MIN = 60_000;
const state: KeyState = {
	startMs: 10 * MIN,
	endMs: 40 * MIN,
	positionMs: 20 * MIN,
	durationMs: 90 * MIN,
	minLengthMs: 1000
};

const k = (key: string, mods: Partial<KeyInput> = {}): KeyInput => ({ key, ...mods });

describe('handle keys, as 1.1.1 has them', () => {
	it('arrows move 1 second; Shift 10 seconds; Alt a tenth, and Alt wins', () => {
		expect(step(k('ArrowLeft'))).toBe(1000);
		expect(step(k('ArrowLeft', { shiftKey: true }))).toBe(10_000);
		expect(step(k('ArrowLeft', { altKey: true }))).toBe(100);
		expect(step(k('ArrowLeft', { altKey: true, shiftKey: true }))).toBe(100);

		const s = state.startMs;
		expect(keyAction('start', k('ArrowLeft'), state)).toEqual({
			kind: 'bound',
			edge: 'start',
			ms: s - 1000
		});
		expect(keyAction('start', k('ArrowDown'), state)).toEqual({
			kind: 'bound',
			edge: 'start',
			ms: s - 1000
		});
		expect(keyAction('start', k('ArrowRight'), state)).toEqual({
			kind: 'bound',
			edge: 'start',
			ms: s + 1000
		});
		expect(keyAction('start', k('ArrowUp'), state)).toEqual({
			kind: 'bound',
			edge: 'start',
			ms: s + 1000
		});
		expect(keyAction('start', k('ArrowRight', { shiftKey: true }), state)).toMatchObject({
			ms: s + 10_000
		});
		expect(keyAction('start', k('ArrowLeft', { altKey: true }), state)).toMatchObject({
			ms: s - 100
		});
		expect(keyAction('end', k('ArrowRight', { altKey: true }), state)).toEqual({
			kind: 'bound',
			edge: 'end',
			ms: state.endMs + 100
		});
	});

	it('Home and End go to the ends of the recording, clamped by the other handle', () => {
		expect(keyAction('start', k('Home'), state)).toMatchObject({ edge: 'start', ms: 0 });
		expect(keyAction('end', k('End'), state)).toMatchObject({ edge: 'end', ms: 90 * MIN });
		// The start cannot pass the end, nor the end the start.
		expect(keyAction('start', k('End'), state)).toMatchObject({
			edge: 'start',
			ms: state.endMs - 1000
		});
		expect(keyAction('end', k('Home'), state)).toMatchObject({
			edge: 'end',
			ms: state.startMs + 1000
		});
	});

	it('Page Up and Page Down move a handle 10 seconds, as the slider’s page step', () => {
		expect(keyAction('start', k('PageUp'), state)).toMatchObject({ ms: state.startMs + 10_000 });
		expect(keyAction('end', k('PageDown'), state)).toMatchObject({ ms: state.endMs - 10_000 });
	});

	it('I and O put the start and end at the playhead, from a handle or the waveform', () => {
		for (const target of ['start', 'end', 'playhead'] as const) {
			expect(keyAction(target, k('i'), state)).toEqual({
				kind: 'bound',
				edge: 'start',
				ms: 20 * MIN
			});
			expect(keyAction(target, k('I'), state)).toEqual({
				kind: 'bound',
				edge: 'start',
				ms: 20 * MIN
			});
			expect(keyAction(target, k('o'), state)).toEqual({
				kind: 'bound',
				edge: 'end',
				ms: 20 * MIN
			});
			expect(keyAction(target, k('O'), state)).toEqual({
				kind: 'bound',
				edge: 'end',
				ms: 20 * MIN
			});
		}
	});

	it('I and O clamp when the playhead is past the other edge', () => {
		const late = { ...state, positionMs: 50 * MIN };
		expect(keyAction('playhead', k('i'), late)).toMatchObject({
			edge: 'start',
			ms: state.endMs - 1000
		});
		const early = { ...state, positionMs: 5 * MIN };
		expect(keyAction('playhead', k('o'), early)).toMatchObject({
			edge: 'end',
			ms: state.startMs + 1000
		});
	});

	it('plus, equals and minus zoom from anywhere', () => {
		for (const target of ['start', 'end', 'playhead'] as const) {
			expect(keyAction(target, k('+'), state)).toEqual({ kind: 'zoom', factor: 2 });
			expect(keyAction(target, k('='), state)).toEqual({ kind: 'zoom', factor: 2 });
			expect(keyAction(target, k('-'), state)).toEqual({ kind: 'zoom', factor: 0.5 });
		}
	});

	it('keys with Ctrl are left for the player and the app', () => {
		for (const key of ['ArrowLeft', 'ArrowRight', 'Home', 'i', '+', ' ', 'PageUp']) {
			expect(keyAction('start', k(key, { ctrlKey: true }), state)).toBeNull();
			expect(keyAction('playhead', k(key, { metaKey: true }), state)).toBeNull();
		}
		expect(keyAction('start', k('Tab'), state)).toBeNull();
		expect(keyAction('start', k('Enter'), state)).toBeNull();
	});
});

describe('waveform keys move the playhead', () => {
	it('arrows seek with the same steps; Home and End go to the ends', () => {
		expect(keyAction('playhead', k('ArrowRight'), state)).toEqual({
			kind: 'seek',
			ms: 20 * MIN + 1000
		});
		expect(keyAction('playhead', k('ArrowLeft', { shiftKey: true }), state)).toEqual({
			kind: 'seek',
			ms: 20 * MIN - 10_000
		});
		expect(keyAction('playhead', k('ArrowLeft', { altKey: true }), state)).toEqual({
			kind: 'seek',
			ms: 20 * MIN - 100
		});
		expect(keyAction('playhead', k('Home'), state)).toEqual({ kind: 'seek', ms: 0 });
		expect(keyAction('playhead', k('End'), state)).toEqual({ kind: 'seek', ms: 90 * MIN });
		const start = { ...state, positionMs: 500 };
		expect(keyAction('playhead', k('ArrowLeft'), start)).toEqual({ kind: 'seek', ms: 0 });
	});

	it('Page Up and Page Down show an earlier or later stretch', () => {
		expect(keyAction('playhead', k('PageUp'), state)).toEqual({ kind: 'pan', direction: -1 });
		expect(keyAction('playhead', k('PageDown'), state)).toEqual({ kind: 'pan', direction: 1 });
	});
});

describe('clamping', () => {
	const b = { startMs: 10_000, endMs: 20_000 };

	it('keeps the start before the end by the shortest length, inside the recording', () => {
		expect(clampBound('start', -5000, b, 60_000)).toBe(0);
		expect(clampBound('start', 19_500, b, 60_000)).toBe(19_000);
		expect(clampBound('start', 25_000, b, 60_000)).toBe(19_000);
		expect(clampBound('end', 10_200, b, 60_000)).toBe(11_000);
		expect(clampBound('end', 5_000, b, 60_000)).toBe(11_000);
		expect(clampBound('end', 70_000, b, 60_000)).toBe(60_000);
		expect(clampBound('start', 19_950, b, 60_000, 0)).toBe(19_950);
		expect(clampBound('start', 12_345.6, b, 60_000)).toBe(12_346);
	});

	it('never lets the start pass the end, whatever is asked', () => {
		for (let ms = -100_000; ms <= 100_000; ms += 777) {
			const start = clampBound('start', ms, b, 60_000);
			const end = clampBound('end', ms, b, 60_000);
			expect(start).toBeLessThan(b.endMs);
			expect(end).toBeGreaterThan(b.startMs);
			expect(start).toBeGreaterThanOrEqual(0);
			expect(end).toBeLessThanOrEqual(60_000);
		}
	});

	it('ignores a value that is not a number', () => {
		expect(clampBound('start', Number.NaN, b, 60_000)).toBe(10_000);
		expect(clampBound('end', Number.POSITIVE_INFINITY, b, 60_000)).toBe(20_000);
	});

	it('mends bounds that came in the wrong order or outside the recording', () => {
		expect(clampBounds({ startMs: 30_000, endMs: 10_000 }, 60_000)).toEqual({
			startMs: 30_000,
			endMs: 31_000
		});
		expect(clampBounds({ startMs: -1, endMs: 99_000 }, 60_000)).toEqual({
			startMs: 0,
			endMs: 60_000
		});
		expect(clampBounds({ startMs: 60_000, endMs: 60_000 }, 60_000)).toEqual({
			startMs: 59_000,
			endMs: 60_000
		});
		// A recording shorter than the shortest section.
		expect(clampBounds({ startMs: 0, endMs: 500 }, 500)).toEqual({ startMs: 0, endMs: 500 });
	});
});
