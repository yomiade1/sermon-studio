/**
 * Words around a boundary, for the close-ups, from the service's lines.
 *
 * A service this build recognised has each word's true start and end, as
 * recognition heard it. A service version 1.1.1 recognised kept no word
 * times: there, its words are spread evenly across each line, so a word's
 * time is a good guess, not exact. Each word says which it is, and the
 * close-up says so when any shown is a guess.
 */
import type { ServiceLine } from '#lib/bindings.js';

export interface NearWord {
	/** Where the word starts, from the start of the recording. */
	timeMs: number;
	/** Where it ends. */
	endMs: number;
	text: string;
	/** The times are recognition's own, not spread evenly across the line. */
	exact: boolean;
	/** Unique on the page: line and word. */
	key: string;
}

/**
 * Each word of `line`: with its true times when recognition kept them,
 * otherwise spread evenly across the line.
 */
export function lineWords(line: ServiceLine, index: number): NearWord[] {
	if (line.words.length > 0) {
		return line.words.map((w, i) => ({
			timeMs: w.startMs,
			endMs: Math.max(w.startMs, w.endMs),
			text: w.text,
			exact: true,
			key: `${index}.${i}`
		}));
	}
	const words = line.text.split(/\s+/).filter(Boolean);
	const step = (line.endMs - line.startMs) / Math.max(1, words.length);
	return words.map((text, i) => ({
		timeMs: Math.round(line.startMs + i * step),
		endMs: Math.round(line.startMs + (i + 1) * step),
		text,
		exact: false,
		key: `${index}.${i}`
	}));
}

/** The first line that ends after `ms`, by binary search (lines are in order). */
function firstEndingAfter(lines: readonly ServiceLine[], ms: number): number {
	let lo = 0;
	let hi = lines.length;
	while (lo < hi) {
		const mid = (lo + hi) >> 1;
		if (lines[mid].endMs <= ms) lo = mid + 1;
		else hi = mid;
	}
	return lo;
}

/**
 * Up to `each` words before `atMs` and `each` from it on, within `spanMs`
 * either side: what a close-up shows. `exact` is whether every word shown
 * has its true times.
 */
export function wordsNear(
	lines: readonly ServiceLine[],
	atMs: number,
	each = 12,
	spanMs = 40_000
): { before: NearWord[]; after: NearWord[]; exact: boolean } {
	const from = firstEndingAfter(lines, atMs - spanMs);
	const before: NearWord[] = [];
	const after: NearWord[] = [];
	for (let i = from; i < lines.length && lines[i].startMs < atMs + spanMs; i++) {
		for (const word of lineWords(lines[i], i)) {
			if (word.timeMs < atMs - spanMs || word.timeMs >= atMs + spanMs) continue;
			(word.timeMs < atMs ? before : after).push(word);
		}
		if (after.length >= each) break;
	}
	const shown = [...before.slice(-each), ...after.slice(0, each)];
	return {
		before: before.slice(-each),
		after: after.slice(0, each),
		exact: shown.every((w) => w.exact)
	};
}

function shorten(text: string, last: boolean, most = 8): string {
	const parts = text.split(/\s+/).filter(Boolean);
	if (parts.length <= most) return parts.join(' ');
	return last ? `…${parts.slice(-most).join(' ')}` : `${parts.slice(0, most).join(' ')}…`;
}

/**
 * What was said just outside the section (1.1.1 `_update_hints`): the last
 * line before the start and the first after the end, within half a second.
 */
export function edgeHints(
	lines: readonly ServiceLine[],
	startMs: number,
	endMs: number
): { start: string; end: string } {
	const before = lines.filter((l) => l.endMs <= startMs + 500).at(-1);
	const after = lines.find((l) => l.startMs >= endMs - 500);
	return {
		start: before
			? `Just before: “${shorten(before.text, true)}”`
			: 'Nothing was heard just before the start.',
		end: after
			? `Just after: “${shorten(after.text, false)}”`
			: 'Nothing was heard just after the end.'
	};
}
