/**
 * The mock core's Transcript commands, for browser tests. `shell/mock.ts`
 * passes it every command the other mocks do not answer. Only a build with
 * `VITE_SS_MOCK=1` includes it.
 *
 * Every sermon has the same made-up transcript: `?mockCues=` lines (1,500 by
 * default, about two and a half hours), built from word lists with a seeded
 * generator, so no church content is in the repository. About one word in
 * eighteen is unsure; every 40th line has "recieve" in it, which the
 * spelling check does not know. One 1.1.1 version ("Checked once") and the
 * hand-shaped Readable text are kept, as an imported sermon has them.
 * `?mockFixture=service90` gives the Phase 3 gate's fixture instead: the
 * same 1,500 lines, timed to fill the sermon of a 90-minute service.
 *
 * Saves, Undo and Redo, Replace all, versions and spelling behave as the
 * core's do. Tests reach it as `window.__ssMock.transcript`: `edits` lists
 * every save as it arrived, `lines()` the text as saved, `fail` makes the
 * next save fail, and `delay` slows every answer.
 */
import type {
	EditOutcome_Serialize as EditOutcome,
	EditSort,
	History_Serialize as History,
	LineDiffView,
	LineEdit,
	LineSpelling,
	LineUpdate_Serialize as LineUpdate,
	LineView_Serialize as LineView,
	ParagraphView,
	ReplaceOutcome_Serialize as ReplaceOutcome,
	Span,
	StepKind,
	TranscriptView_Serialize as TranscriptView,
	VersionItem,
	WordView_Serialize as WordView
} from '../bindings';
import { NOT_MINE } from '../activity/mock';
import type { CuesHost } from '../cues/fake';
import { clockMs, findIn, spokenMs } from './model';
import { FIXTURE, SERVICE90, type FixtureCue } from '../testing/service90';

export interface TranscriptMockControl {
	/** Every save, in the order it arrived. */
	edits: { sort: EditSort; edits: LineEdit[] }[];
	/** The lines as saved now. */
	lines: () => string[];
	/** Fail the next save. */
	fail: boolean;
	/** Milliseconds every answer waits. */
	delay: number;
	/** Words added to the dictionary. */
	added: string[];
	/** Times the page closed. */
	closed: number;
}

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

/** Words the mock's spelling check does not know, with what to write instead. */
const MISSPELT: Record<string, string[]> = {
	recieve: ['receive', 'relieve', 'recite'],
	teh: ['the', 'tech', 'ten'],
	beleive: ['believe', 'belie']
};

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

interface Heard {
	text: string;
	start: number;
	unsure: boolean;
}

interface Line {
	id: number;
	start: number;
	end: number;
	text: string;
	heard: string;
	heardWords: Heard[];
	edited: boolean;
}

/**
 * `count` made-up lines. With `spanMs`, every time is scaled so the lines
 * fill that much of the sermon, as the Phase 3 gate's fixture needs
 * (`lib/testing/service90.ts`); the words stay the same.
 */
function makeLines(count: number, spanMs?: number): Line[] {
	const r = rng(7);
	const pick = <T>(list: readonly T[]) => list[Math.floor(r() * list.length)];
	const lines: Line[] = [];
	let t = 2_000;
	for (let i = 0; i < count; i++) {
		const parts = [pick(OPENERS), pick(SUBJECTS), pick(VERBS), pick(OBJECTS)];
		if (i % 40 === 3) parts.splice(2, 1, 'will recieve');
		if (r() < 0.6) parts.push(pick(TAILS));
		const tokens = parts.join(' ').split(' ');
		const start = t;
		const heardWords: Heard[] = tokens.map((text) => {
			const w = { text, start: t, unsure: r() < 0.055 };
			t += 320 + Math.floor(r() * 160);
			return w;
		});
		const text = tokens.join(' ');
		lines.push({ id: 1000 + i, start, end: t, text, heard: text, heardWords, edited: false });
		t += 200 + Math.floor(r() * 400);
	}
	if (spanMs === undefined) return lines;
	const f = spanMs / t;
	const at = (ms: number) => Math.round(ms * f);
	for (const l of lines) {
		l.start = at(l.start);
		l.end = at(l.end);
		for (const w of l.heardWords) w.start = at(w.start);
	}
	return lines;
}

/**
 * The Phase 3 gate's sermon (`lib/testing/service90.ts`): 1,500 lines that
 * fill 26:00 to 74:00 of the 90-minute service, each word with its times
 * (a word ends where the next starts, the last where its line ends). Times
 * count from the sermon's start. The Rust gate tests read the same lines
 * from `fixtures/synthetic/service-90/sermon.json`.
 */
export function fixtureCues(): FixtureCue[] {
	return makeLines(SERVICE90.cues, SERVICE90.sermonEndMs - SERVICE90.sermonStartMs).map((l) => ({
		startMs: l.start,
		endMs: l.end,
		text: l.text,
		words: l.heardWords.map((w, i) => ({
			startMs: w.start,
			endMs: l.heardWords[i + 1]?.start ?? l.end,
			text: w.text,
			unsure: w.unsure
		}))
	}));
}

/** Word places in `text` (UTF-16), as `str.split()` finds them. */
function wordPlaces(text: string): [number, number, string][] {
	const out: [number, number, string][] = [];
	const re = /\S+/g;
	let m: RegExpExecArray | null;
	while ((m = re.exec(text))) out.push([m.index, m.index + m[0].length, m[0]]);
	return out;
}

/** Corrected words matched to heard words by a longest common run, as the core times them. */
function timed(line: Line, text = line.text): WordView[] {
	const places = wordPlaces(text);
	const heard = line.heardWords;
	const key = (w: string) => w.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
	const n = places.length;
	const m = heard.length;
	const dp: number[][] = Array.from({ length: n + 1 }, () => new Array<number>(m + 1).fill(0));
	for (let i = n - 1; i >= 0; i--)
		for (let j = m - 1; j >= 0; j--)
			dp[i][j] =
				key(places[i][2]) === key(heard[j].text)
					? dp[i + 1][j + 1] + 1
					: Math.max(dp[i + 1][j], dp[i][j + 1]);
	const match = new Array<number>(n).fill(-1);
	for (let i = 0, j = 0; i < n && j < m;) {
		if (key(places[i][2]) === key(heard[j].text)) {
			match[i] = j;
			i++;
			j++;
		} else if (dp[i + 1][j] >= dp[i][j + 1]) i++;
		else j++;
	}
	let play = line.start;
	return places.map(([from, to], i) => {
		const h = match[i] >= 0 ? heard[match[i]] : null;
		if (h) play = h.start;
		return { from, to, start: h ? h.start : null, play, unsure: h ? h.unsure : false };
	});
}

function heardPlaces(line: Line): WordView[] {
	return wordPlaces(line.heard).map(([from, to], i) => {
		const h = line.heardWords[i];
		return {
			from,
			to,
			start: h?.start ?? null,
			play: h?.start ?? line.start,
			unsure: h?.unsure ?? false
		};
	});
}

interface Step {
	kind: StepKind;
	at: number;
	changes: { id: number; before: string; after: string }[];
	undone: boolean;
	/** Undoes (or, with `redo`, makes again) a step that is not a change of words: Lines and timings. */
	restore?: (redo: boolean) => void;
}

interface Saved {
	id: string;
	name: string;
	savedAt: number | null;
	old: boolean;
	texts: Map<number, string>;
	/** Deleted (a 1.1.1 one only hidden): not listed until Undo brings it back. */
	deleted?: boolean;
}

/** Words of two texts compared, as the core's word diff does. */
function wordDiff(a: string, b: string): LineDiffView['pieces'] {
	const x = a.split(/\s+/).filter(Boolean);
	const y = b.split(/\s+/).filter(Boolean);
	const dp: number[][] = Array.from({ length: x.length + 1 }, () =>
		new Array<number>(y.length + 1).fill(0)
	);
	for (let i = x.length - 1; i >= 0; i--)
		for (let j = y.length - 1; j >= 0; j--)
			dp[i][j] = x[i] === y[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
	const out: LineDiffView['pieces'] = [];
	const push = (side: 'same' | 'removed' | 'added', text: string) => {
		const last = out.at(-1);
		if (last?.side === side) last.text += ` ${text}`;
		else out.push({ side, text });
	};
	let i = 0;
	let j = 0;
	while (i < x.length || j < y.length) {
		if (i < x.length && j < y.length && x[i] === y[j]) {
			push('same', x[i]);
			i++;
			j++;
		} else if (j < y.length && (i >= x.length || dp[i][j + 1] >= dp[i + 1][j]))
			push('added', y[j++]);
		else push('removed', x[i++]);
	}
	return out;
}

export function transcriptMock(params: URLSearchParams) {
	// `?mockFixture=service90`: the gate's 90-minute service, 1,500 lines in its sermon.
	const lines =
		params.get('mockFixture') === FIXTURE
			? makeLines(SERVICE90.cues, SERVICE90.sermonEndMs - SERVICE90.sermonStartMs)
			: makeLines(Number(params.get('mockCues') ?? 1500));
	const original = new Map(lines.map((l) => [l.id, l.text]));
	const byId = new Map(lines.map((l) => [l.id, l]));
	const steps: Step[] = [];
	const versions: Saved[] = [
		{
			id: 'old:0',
			name: 'Checked once',
			savedAt: Date.UTC(2026, 9, 4, 18, 30),
			old: true,
			texts: original
		},
		{
			id: 'old:readable',
			name: 'Readable text shaped in version 1.1.1',
			savedAt: null,
			old: true,
			texts: original
		}
	];
	const known = new Set<string>();
	let spellingLoaded = false;

	/** Earlier versions as listed: not the deleted ones. */
	const listed = (): VersionItem[] =>
		versions
			.filter((v) => !v.deleted)
			.map(({ id, name, savedAt, old }) => ({ id, name, savedAt, old }));

	const control: TranscriptMockControl = {
		edits: [],
		lines: () => lines.map((l) => l.text),
		fail: false,
		delay: Number(params.get('mockTranscriptDelay') ?? 0),
		added: [],
		closed: 0
	};

	function misspelt(text: string): Span[] {
		return wordPlaces(text)
			.map(([from, , w]) => {
				const bare = w.replace(/^[^\p{L}]+|[^\p{L}]+$/gu, '');
				const start = from + w.indexOf(bare);
				return { from: start, to: start + bare.length, bare };
			})
			.filter(({ bare }) => bare.toLowerCase() in MISSPELT && !known.has(bare.toLowerCase()))
			.map(({ from, to }) => ({ from, to }));
	}

	function history(): History {
		const undo = steps.findLast((s) => !s.undone);
		const redo = steps.find((s) => s.undone);
		return { undo: undo?.kind ?? null, redo: redo?.kind ?? null };
	}

	function outcome(ids: number[]): EditOutcome {
		const out: LineUpdate[] = [];
		for (const id of [...new Set(ids)].sort((a, b) => a - b)) {
			const l = byId.get(id);
			if (l)
				out.push({
					id,
					text: l.text,
					words: timed(l),
					misspelt: spellingLoaded ? misspelt(l.text) : null
				});
		}
		return { lines: out, history: history() };
	}

	function record(kind: StepKind, changes: Step['changes'], merge: boolean) {
		// Steps that could be redone are dropped by a new edit.
		for (let i = steps.length - 1; i >= 0; i--) if (steps[i].undone) steps.splice(i, 1);
		const last = steps.at(-1);
		const now = performance.now();
		if (
			merge &&
			last &&
			last.kind === 'typing' &&
			now - last.at < 2000 &&
			last.changes.length === 1 &&
			changes.length === 1 &&
			last.changes[0].id === changes[0].id
		) {
			last.changes[0].after = changes[0].after;
			last.at = now;
			return;
		}
		steps.push({ kind, at: now, changes, undone: false });
	}

	function apply(changes: { id: number; text: string }[]) {
		for (const c of changes) {
			const l = byId.get(c.id);
			if (l) {
				l.text = c.text;
				l.edited = true;
			}
		}
	}

	function view(): TranscriptView {
		const out: LineView[] = lines.map((l) => ({
			id: l.id,
			start: l.start,
			end: l.end,
			text: l.text,
			words: timed(l),
			heard: l.heard,
			heardWords: heardPlaces(l),
			edited: l.edited
		}));
		return { cut: 1, cutId: 'cut_1', name: 'Sermon', offset: 0, lines: out, history: history() };
	}

	function refused(message: string): never {
		// The core rejects with the error itself, as Tauri sends it.
		// eslint-disable-next-line @typescript-eslint/only-throw-error
		throw { kind: 'unavailable', message };
	}

	async function answer(cmd: string, args: Record<string, unknown>): Promise<unknown> {
		if (!cmd.startsWith('transcript_')) return NOT_MINE;
		if (control.delay) await new Promise((r) => setTimeout(r, control.delay));
		switch (cmd) {
			case 'transcript_open':
				return view();
			case 'transcript_edit': {
				const edits = args.edits as LineEdit[];
				const sort = args.sort as EditSort;
				control.edits.push({ sort, edits: edits.map((e) => ({ ...e })) });
				if (control.fail) {
					control.fail = false;
					refused('The change could not be saved. The disk may be full.');
				}
				for (const e of edits) {
					const l = byId.get(e.id);
					if (!l) refused('That line is not in this sermon.');
					if (l.text !== e.before)
						refused('This line changed in another window. The transcript was read again.');
				}
				const changes = edits.map((e) => ({ id: e.id, before: e.before, after: e.after }));
				record(
					sort === 'typing' && edits.length === 1 ? 'typing' : 'edit',
					changes,
					sort === 'typing'
				);
				apply(edits.map((e) => ({ id: e.id, text: e.after })));
				return outcome(edits.map((e) => e.id));
			}
			case 'transcript_refresh':
				// Passages to check has its own made-up sermon in the mock: nothing to bring in.
				return outcome([]);
			case 'transcript_undo':
			case 'transcript_redo': {
				const redo = cmd === 'transcript_redo';
				const step = redo ? steps.find((s) => s.undone) : steps.findLast((s) => !s.undone);
				if (!step) return outcome([]);
				step.undone = !redo;
				if (step.restore) {
					step.restore(redo);
					return outcome([]);
				}
				apply(step.changes.map((c) => ({ id: c.id, text: redo ? c.after : c.before })));
				return outcome(step.changes.map((c) => c.id));
			}
			case 'transcript_replace_all': {
				const find = {
					text: args.find as string,
					matchCase: args.matchCase as boolean,
					wholeWord: args.wholeWord as boolean
				};
				if (!find.text) refused('Type the words to find.');
				const with_ = args.replacement as string;
				let n = 0;
				const changes: Step['changes'] = [];
				for (const l of lines) {
					const found = findIn(l.text, find);
					if (!found.length) continue;
					n += found.length;
					let out = '';
					let at = 0;
					for (const [a, b] of found) {
						out += l.text.slice(at, a) + with_;
						at = b;
					}
					out += l.text.slice(at);
					if (out !== l.text) changes.push({ id: l.id, before: l.text, after: out });
				}
				if (changes.length) {
					record('replace', changes, false);
					apply(changes.map((c) => ({ id: c.id, text: c.after })));
				}
				return { count: n, outcome: outcome(changes.map((c) => c.id)) } satisfies ReplaceOutcome;
			}
			case 'transcript_readable': {
				const out: ParagraphView[] = [];
				let text = '';
				let first: Line | null = null;
				for (const l of lines) {
					const t = l.text.trim().replace(/\s+/g, ' ');
					if (!t) continue;
					if (!first) first = l;
					text = text ? `${text} ${t}` : t;
					if (text.length >= 500) {
						out.push({ start: first.start, first: first.id, text });
						text = '';
						first = null;
					}
				}
				if (first) out.push({ start: first.start, first: first.id, text });
				return out;
			}
			case 'transcript_versions':
				return listed();
			case 'transcript_version_delete':
			case 'transcript_version_restore': {
				const deleting = cmd === 'transcript_version_delete';
				const v = versions.find((x) => x.id === args.version && !x.deleted === deleting);
				if (!v) refused('That version is not in this sermon.');
				v.deleted = deleting;
				return listed();
			}
			case 'transcript_version_save': {
				const name = (args.name as string).trim();
				if (!name || name.length > 200) refused('Give the version a name of 1 to 200 characters.');
				versions.push({
					id: `named:${versions.length + 1}`,
					name,
					savedAt: Date.now(),
					old: false,
					texts: new Map(lines.map((l) => [l.id, l.text]))
				});
				return listed();
			}
			case 'transcript_version_diff': {
				const v = versions.find((x) => x.id === args.version && !x.deleted);
				if (!v) refused('That version is not in this sermon.');
				return lines
					.filter((l) => (v.texts.get(l.id) ?? l.text) !== l.text)
					.map((l): LineDiffView => ({
						id: l.id,
						time: clockMs(l.start),
						spokenTime: spokenMs(l.start),
						pieces: wordDiff(v.texts.get(l.id) ?? '', l.text),
						timesChanged: false
					}));
			}
			case 'transcript_version_go_back': {
				const v = versions.find((x) => x.id === args.version);
				if (!v) refused('That version is not in this sermon.');
				const changes = lines
					.filter((l) => (v.texts.get(l.id) ?? l.text) !== l.text)
					.map((l) => ({ id: l.id, before: l.text, after: v.texts.get(l.id) ?? l.text }));
				if (changes.length) {
					record('goBack', changes, false);
					apply(changes.map((c) => ({ id: c.id, text: c.after })));
				}
				return outcome(changes.map((c) => c.id));
			}
			case 'transcript_spelling': {
				spellingLoaded = true;
				const out: LineSpelling[] = [];
				for (const l of lines) {
					const spans = misspelt(l.text);
					if (spans.length) out.push({ id: l.id, misspelt: spans });
				}
				return out;
			}
			case 'transcript_suggest':
				return MISSPELT[(args.word as string).toLowerCase()] ?? [];
			case 'transcript_add_word': {
				const word = (args.word as string).trim();
				control.added.push(word);
				known.add(word.toLowerCase());
				return null;
			}
			case 'transcript_close':
				control.closed += 1;
				return null;
			default:
				return NOT_MINE;
		}
	}

	/** The lines and undo history, for Names and words' corrections (`vocabulary/fake.ts`). */
	const forVocabulary = {
		lines: () => lines,
		added: control.added,
		latest: () => steps.findLast((s) => !s.undone)?.kind ?? null,
		anyCorrections: () => steps.some((s) => !s.undone && s.kind === 'corrections'),
		correct(changes: Step['changes']): EditOutcome {
			record('corrections', changes, false);
			apply(changes.map((c) => ({ id: c.id, text: c.after })));
			return outcome(changes.map((c) => c.id));
		},
		undo(): EditOutcome {
			const step = steps.findLast((s) => !s.undone);
			if (!step) return outcome([]);
			step.undone = true;
			apply(step.changes.map((c) => ({ id: c.id, text: c.before })));
			return outcome(step.changes.map((c) => c.id));
		}
	};

	/** Lines and timings (`cues/fake.ts`) works on these lines and this history. */
	const host: CuesHost<Line> = {
		lines,
		make: (id, start, end, text) => {
			const heardWords = lines
				.flatMap((l) => l.heardWords)
				.filter((w) => w.start >= start && w.start < end);
			return {
				id,
				start,
				end,
				text,
				heard: heardWords.map((w) => w.text).join(' '),
				heardWords,
				edited: true
			};
		},
		clone: (l) => ({ ...l, heardWords: [...l.heardWords] }),
		record: (kind, restore) => {
			record(kind, [], false);
			const last = steps.at(-1);
			if (last) last.restore = restore;
		},
		history,
		changed: () => {
			byId.clear();
			for (const l of lines) byId.set(l.id, l);
		}
	};

	return { control, answer, vocabulary: forVocabulary, host };
}
