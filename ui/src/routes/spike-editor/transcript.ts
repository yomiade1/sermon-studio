/**
 * Synthetic sermon-like transcript for the editor spike (P1-07). Every word is made up from
 * the lists below with a seeded random generator, so runs are repeatable and no real church
 * content is in the repository.
 */

export interface Word {
	/** Character offset of the word inside its cue's text. */
	from: number;
	to: number;
	/** Seconds from the start of the sermon. */
	start: number;
	end: number;
	/** Recognition confidence, 0 to 1. Under UNSURE_BELOW the word is marked "unsure". */
	probability: number;
}

export interface Cue {
	id: number;
	start: number;
	end: number;
	text: string;
	words: Word[];
}

export const UNSURE_BELOW = 0.5;

const OPENERS = [
	'So',
	'And',
	'Now',
	'Friends,',
	'You see,',
	'Here',
	'Listen,',
	'Today',
	'Again',
	'But'
];
const SUBJECTS = [
	'the shepherd',
	'the old road',
	'a quiet river',
	'the lantern',
	'our neighbour',
	'the open door',
	'a small seed',
	'the morning light',
	'the long table',
	'the narrow bridge',
	'every one of us',
	'the travelling stranger'
];
const VERBS = [
	'waits for',
	'remembers',
	'carries',
	'gathers',
	'looks toward',
	'welcomes',
	'holds on to',
	'walks beside',
	'listens for',
	'gives back'
];
const OBJECTS = [
	'the people who are tired',
	'a word of hope',
	'the bread we share',
	'the promise made long ago',
	'the children in the square',
	'a song at evening',
	'the stones along the path',
	'the patience of the farmer',
	'the friend who was lost',
	'the harvest still to come'
];
const TAILS = [
	'and that is good news.',
	'even when the night is long.',
	'week after week.',
	'without counting the cost.',
	'and we are invited too.',
	'because love keeps going.',
	'in the middle of an ordinary day.',
	'so think about that.',
	'before anyone asks.',
	'and the story is not over.'
];

/** Mulberry32: small, fast, seeded. */
function rng(seed: number): () => number {
	let a = seed >>> 0;
	return () => {
		a = (a + 0x6d2b79f5) >>> 0;
		let t = a;
		t = Math.imul(t ^ (t >>> 15), t | 1);
		t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
}

function pick<T>(r: () => number, list: readonly T[]): T {
	return list[Math.floor(r() * list.length)];
}

/** Build `count` cues of about 7 to 16 words, 0.32 to 0.48 s a word, with short pauses. */
export function makeTranscript(count = 1500, seed = 7): Cue[] {
	const r = rng(seed);
	const cues: Cue[] = [];
	let t = 2;
	for (let id = 0; id < count; id++) {
		const parts = [pick(r, OPENERS), pick(r, SUBJECTS), pick(r, VERBS), pick(r, OBJECTS)];
		if (r() < 0.6) parts.push(pick(r, TAILS));
		const tokens = parts.join(' ').split(' ');
		const words: Word[] = [];
		let offset = 0;
		const start = t;
		for (const token of tokens) {
			const length = 0.32 + r() * 0.16;
			const probability = r() < 0.06 ? 0.2 + r() * 0.29 : 0.55 + r() * 0.45;
			words.push({
				from: offset,
				to: offset + token.length,
				start: t,
				end: t + length,
				probability
			});
			offset += token.length + 1;
			t += length;
		}
		cues.push({ id, start, end: t, text: tokens.join(' '), words });
		t += 0.3 + r() * 0.9;
	}
	return cues;
}

/** 0:04, 12:30, 1:02:03. Tabular numerals are set by the `.num` class where shown. */
export function formatTime(seconds: number): string {
	const s = Math.max(0, Math.floor(seconds));
	const h = Math.floor(s / 3600);
	const m = Math.floor((s % 3600) / 60);
	const ss = String(s % 60).padStart(2, '0');
	return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

/** Spoken form for screen readers: "4 minutes 31 seconds". */
export function spokenTime(seconds: number): string {
	const s = Math.max(0, Math.floor(seconds));
	const h = Math.floor(s / 3600);
	const m = Math.floor((s % 3600) / 60);
	const ss = s % 60;
	const parts: string[] = [];
	if (h) parts.push(`${h} hour${h === 1 ? '' : 's'}`);
	if (m) parts.push(`${m} minute${m === 1 ? '' : 's'}`);
	parts.push(`${ss} second${ss === 1 ? '' : 's'}`);
	return parts.join(' ');
}

/** Index of the last cue that starts at or before `t` (binary search), or -1. */
export function cueAt(cues: readonly Cue[], t: number): number {
	let lo = 0;
	let hi = cues.length - 1;
	let found = -1;
	while (lo <= hi) {
		const mid = (lo + hi) >> 1;
		if (cues[mid].start <= t) {
			found = mid;
			lo = mid + 1;
		} else hi = mid - 1;
	}
	return found;
}

/** Index of the last word in `cue` that starts at or before `t`, or -1. */
export function wordAt(cue: Cue, t: number): number {
	let found = -1;
	for (let i = 0; i < cue.words.length; i++) {
		if (cue.words[i].start <= t) found = i;
		else break;
	}
	return found;
}
