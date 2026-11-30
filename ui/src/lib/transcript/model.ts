/**
 * The Transcript page's plain logic, kept apart from the editor so it can be
 * tested on its own: times, the words for Undo and Redo, find as the core's
 * Replace all finds (1.1.1 `Replacement`: the text as typed, Match capitals,
 * Whole words only), the playing word, and the page's numbers.
 */
import type { StepKind } from '../bindings';
import { clock, spoken } from '../player/format';

/** Milliseconds as on a clock: "12:34", or "1:02:03". */
export function clockMs(ms: number): string {
	return clock(ms / 1000);
}

/** Milliseconds in words for screen readers: "12 minutes, 34 seconds". */
export function spokenMs(ms: number): string {
	return spoken(ms / 1000);
}

/** Reads `at` from a found line's address ("12:34" or "1:02:03") as milliseconds. */
export function parseClock(at: string | null | undefined): number | null {
	if (!at) return null;
	const parts = at.trim().split(':');
	if (parts.length < 2 || parts.length > 3 || parts.some((p) => !/^\d+$/.test(p))) return null;
	const n = parts.map(Number);
	const seconds = n.length === 3 ? n[0] * 3600 + n[1] * 60 + n[2] : n[0] * 60 + n[1];
	return seconds * 1000;
}

const STEP_WORDS: Record<StepKind, string> = {
	typing: 'typing',
	edit: 'edit',
	replace: 'Replace all',
	goBack: 'going back to a version',
	review: 'checking',
	speakers: 'speaker change',
	corrections: 'corrections',
	lines: 'line change',
	tidy: 'Tidy paragraphs'
};

/** "Undo typing", "Redo Replace all"; plain "Undo" when there is nothing to undo. */
export function stepLabel(action: 'Undo' | 'Redo', kind: StepKind | null | undefined): string {
	return kind ? `${action} ${STEP_WORDS[kind]}` : action;
}

/** The line that holds time `ms`: the last whose start is at or before it (-1 before the first). */
export function lineAt(starts: readonly number[], ms: number): number {
	let lo = 0;
	let hi = starts.length - 1;
	let found = -1;
	while (lo <= hi) {
		const mid = (lo + hi) >> 1;
		if (starts[mid] <= ms) {
			found = mid;
			lo = mid + 1;
		} else hi = mid - 1;
	}
	return found;
}

/** Python's IGNORECASE equivalences beyond simple lower case, as the core folds them. */
const EQUIVALENT: Record<string, string> = {
	ı: 'i',
	ſ: 's',
	µ: 'μ',
	'ͅ': 'ι',
	ι: 'ι',
	ϐ: 'β',
	ϵ: 'ε',
	ϑ: 'θ',
	ϰ: 'κ',
	ϖ: 'π',
	ϱ: 'ρ',
	ς: 'σ',
	ϕ: 'φ',
	ẛ: 'ṡ'
};

function fold(c: string): string {
	const lower = c.toLowerCase();
	// Some characters lower-case to two; the core keeps the first.
	const first = [...lower][0] ?? c;
	return EQUIVALENT[first] ?? first;
}

const WORD_CHAR = /[\p{Alphabetic}\p{N}_]/u;

/** A word character for Whole words only: a letter, a digit or `_`. */
export function isWordChar(c: string | undefined): boolean {
	return c !== undefined && WORD_CHAR.test(c);
}

export interface FindOptions {
	text: string;
	matchCase: boolean;
	wholeWord: boolean;
}

/**
 * Where `find` is in `text`, left to right and not overlapping, in UTF-16
 * positions, as the core's Replace all finds it.
 */
export function findIn(text: string, find: FindOptions): [number, number][] {
	const pattern = [...find.text].map((c) => (find.matchCase ? c : fold(c)));
	if (pattern.length === 0) return [];
	const chars = [...text];
	const offsets: number[] = [];
	let at = 0;
	for (const c of chars) {
		offsets.push(at);
		at += c.length;
	}
	offsets.push(at);
	const same = (x: string, p: string) => (find.matchCase ? x === p : fold(x) === p);
	const out: [number, number][] = [];
	let i = 0;
	while (i + pattern.length <= chars.length) {
		let hit = true;
		for (let k = 0; k < pattern.length; k++) {
			if (!same(chars[i + k], pattern[k])) {
				hit = false;
				break;
			}
		}
		if (
			hit &&
			find.wholeWord &&
			(isWordChar(chars[i - 1]) || isWordChar(chars[i + pattern.length]))
		)
			hit = false;
		if (hit) {
			out.push([offsets[i], offsets[i + pattern.length]]);
			i += pattern.length;
		} else i += 1;
	}
	return out;
}

/** How many words the lines have, as `str.split()` counts them. */
export function countWords(texts: readonly string[]): number {
	let n = 0;
	for (const t of texts) {
		const words = t.split(/\s+/u);
		for (const w of words) if (w) n += 1;
	}
	return n;
}

/** "1,500" */
export function count(n: number): string {
	return n.toLocaleString('en');
}

/** "3 words", "1 word" */
export function plural(n: number, one: string, many = `${one}s`): string {
	return `${count(n)} ${n === 1 ? one : many}`;
}
