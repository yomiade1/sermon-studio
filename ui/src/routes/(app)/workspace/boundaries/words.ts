/**
 * Words around a boundary, for the close-ups, from the service's lines.
 *
 * The service's lines have times, and their words are spread evenly across
 * each line, so a word's time is a good guess, not exact: the close-up says
 * so, and Listen checks it.
 */
import type { ServiceLine } from '#lib/bindings.js';

export interface NearWord {
	/** Where the word seems to start, from the start of the recording. */
	timeMs: number;
	text: string;
	/** Unique on the page: line and word. */
	key: string;
}

/** Each word of `line`, with a time spread evenly across the line. */
export function lineWords(line: ServiceLine, index: number): NearWord[] {
	const words = line.text.split(/\s+/).filter(Boolean);
	const step = (line.endMs - line.startMs) / Math.max(1, words.length);
	return words.map((text, i) => ({
		timeMs: Math.round(line.startMs + i * step),
		text,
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
 * either side: what a close-up shows.
 */
export function wordsNear(
	lines: readonly ServiceLine[],
	atMs: number,
	each = 12,
	spanMs = 40_000
): { before: NearWord[]; after: NearWord[] } {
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
	return { before: before.slice(-each), after: after.slice(0, each) };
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
