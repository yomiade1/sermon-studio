/**
 * A made-up service for the gallery, the browser tests and the mock core:
 * sections of music, Scripture, prayer, preaching and other parts, and peaks
 * that sound like them, answered the way `peaks_get` answers (100 ms bins at
 * the finest, coarser levels made from them, at most `TILE` bins a call).
 * No real recording is used.
 */
import type { PeakSlice } from '../bindings';
import { TILE, type PeakLoader } from './peaks';
import type { Section } from './sections';

/** A 90-minute service. */
export const SERVICE_MS = 90 * 60_000;

export const SECTIONS: Section[] = [
	{ startMs: 0, endMs: 6 * 60_000, kind: 'music', name: 'Opening songs' },
	{ startMs: 6 * 60_000, endMs: 9 * 60_000, kind: 'prayer', name: 'Prayer' },
	{ startMs: 9 * 60_000, endMs: 14 * 60_000, kind: 'other', name: 'Notices' },
	{ startMs: 14 * 60_000, endMs: 22 * 60_000, kind: 'music', name: 'Worship' },
	{ startMs: 22 * 60_000, endMs: 26 * 60_000, kind: 'scripture', name: 'Bible reading' },
	{ startMs: 26 * 60_000, endMs: 74 * 60_000, kind: 'preaching', name: 'Preaching' },
	{ startMs: 74 * 60_000, endMs: 79 * 60_000, kind: 'prayer', name: 'Prayer' },
	{ startMs: 79 * 60_000, endMs: 90 * 60_000, kind: 'music', name: 'Closing song' }
];

const LOUDNESS: Record<Section['kind'], number> = {
	music: 0.85,
	preaching: 0.55,
	prayer: 0.3,
	scripture: 0.45,
	other: 0.4
};

/** The same pseudo-random numbers every time. */
function random(seed: number) {
	let s = seed >>> 0;
	return () => {
		s = (s * 1664525 + 1013904223) >>> 0;
		return s / 2 ** 32;
	};
}

/** 100 ms peaks, 0 to 255, for a service of `durationMs` with `sections`. */
export function makePeaks(durationMs = SERVICE_MS, sections = SECTIONS): Uint8Array {
	const n = Math.ceil(durationMs / 100);
	const out = new Uint8Array(n);
	const rnd = random(7);
	let k = 0;
	for (let i = 0; i < n; i++) {
		const t = i * 100;
		while (k < sections.length - 1 && t >= sections[k].endMs) k++;
		const kind = sections[k]?.kind ?? 'other';
		let a = LOUDNESS[kind] * (0.45 + 0.55 * rnd());
		if (kind === 'preaching' && rnd() < 0.12) a *= 0.2;
		if (kind === 'music') a *= 0.8 + 0.2 * Math.sin(i / 30);
		out[i] = Math.round(Math.max(0.03, Math.min(1, a)) * 255);
	}
	return out;
}

function coarser(fine: Uint8Array, group: number): Uint8Array {
	const out = new Uint8Array(Math.ceil(fine.length / group));
	for (let i = 0; i < fine.length; i++) {
		const j = Math.floor(i / group);
		if (fine[i] > out[j]) out[j] = fine[i];
	}
	return out;
}

/** Answers like `peaks_get` from `fine` (100 ms bins). */
export function sliceFrom(fine: Uint8Array) {
	const levels = new Map<number, Uint8Array>([
		[100, fine],
		[1000, coarser(fine, 10)],
		[10_000, coarser(fine, 100)]
	]);
	return (binMs: number, fromMs: number, toMs: number): PeakSlice => {
		let chosen = 100;
		for (const level of levels.keys()) if (level <= binMs) chosen = level;
		const values = levels.get(chosen) ?? fine;
		const total = values.length;
		const first = Math.min(total, Math.floor(Math.max(0, fromMs) / chosen));
		const last = Math.min(first + TILE, Math.max(first, Math.min(total, Math.ceil(toMs / chosen))));
		return {
			binMs: chosen,
			firstBin: first,
			totalBins: total,
			values: Array.from(values.subarray(first, last))
		};
	};
}

/** A loader for the made-up service, answering after `delayMs`. */
export function syntheticLoader(delayMs = 0, durationMs = SERVICE_MS): PeakLoader {
	const answer = sliceFrom(makePeaks(durationMs));
	return (binMs, fromMs, toMs) =>
		new Promise((resolve) => {
			const done = () => resolve(answer(binMs, fromMs, toMs));
			if (delayMs > 0) setTimeout(done, delayMs);
			else queueMicrotask(done);
		});
}
