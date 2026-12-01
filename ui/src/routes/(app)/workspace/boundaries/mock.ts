/**
 * The mock core's Boundaries commands, for browser tests. `shell/mock.ts`
 * installs it and passes it each command the others do not answer. Only a
 * build with `VITE_SS_MOCK=1` includes it.
 *
 * Every sermon has the made-up 90-minute service of `waveform/synthetic.ts`:
 * its parts, a line every 8 seconds with each word's times (none with
 * `&mockOldWords=1`, as a service 1.1.1 recognised), and a suggestion of
 * 26:00 to 74:00. A
 * sermon whose transcript is ready has one approved section with a
 * transcript, its first line corrected by a person.
 *
 * It keeps the core's rules for a section's lines (`ss-store` `cuts.rs`):
 * moving a boundary leaves them as they are; approving hides the lines whose
 * middle is outside the new bounds, shows those inside, and adds lines only
 * for audio the section never had. Times count from the section's start.
 *
 * Tests reach it as `window.__ssMock.boundaries`: `refuseApprove` makes the
 * next approvals refused with that reason, `transcript(id, cut)` gives a
 * section's lines (shown, with times from its start, and hidden), and
 * `approved` lists the sections approved.
 */
import type {
	Boundaries_Serialize as Boundaries,
	HeardWord,
	Part,
	Section,
	SectionChange_Serialize as SectionChange,
	ServiceLine,
	Suggestion
} from '#lib/bindings.js';
import { NOT_MINE } from '#lib/activity/mock.js';
import { SECTIONS, SERVICE_MS } from '#lib/waveform/synthetic.js';
import { fixtureCues } from '#lib/transcript/mock.js';
import { SERVICE90 } from '#lib/testing/service90.js';

export interface MockLine {
	id: number;
	/** From the start of the recording. */
	startMs: number;
	endMs: number;
	text: string;
	hidden: boolean;
}

interface MockCut {
	id: string;
	name: string;
	startMs: number;
	endMs: number;
	approved: boolean;
	edited: boolean;
	/** The bounds its text was made for, and what it holds. */
	text: [number, number] | null;
	held: [number, number] | null;
	lines: MockLine[];
}

export interface BoundariesMockControl {
	refuseApprove: string | null;
	approved: string[];
	/** After the last approval, the transcript stays "being written" until `finishWriting`. */
	holdWriting: boolean;
	finishWriting: (id: string) => Promise<void>;
	transcript: (
		id: string,
		cut: string
	) => { shown: { id: number; startMs: number; endMs: number; text: string }[]; hidden: number[] };
}

interface Needs {
	/** The sermon's status, as the Library shows it. */
	status: (id: string) => Promise<string>;
	/** The service was recognised by version 1.1.1: no word times (`&mockOldWords=1`). */
	oldWords?: boolean;
	/** The Phase 3 gate's 90-minute service with 1,500 lines in its sermon (`?mockFixture=service90`). */
	fixture?: boolean;
	/**
	 * Every section is approved: its transcript is being written, or is
	 * `ready`. The sermon's status follows, and the library is told.
	 */
	writing?: (id: string, ready: boolean) => Promise<void>;
}

const SAID = [
	'Good morning, church. It is good to see you all.',
	'Let us stand and sing together.',
	'Please turn with me to the book of Ruth.',
	'Where you go, I will go, and where you stay, I will stay.',
	'Faithfulness is not loud. It shows up, day after day.',
	'Naomi had lost almost everything she had.',
	'And still she was not alone on the road.'
];

const LINE_MS = 8_000;

/**
 * A line's words with times as recognition would give them: the first starts
 * 0.4 s into the line, each lasts longer the more letters it has, with a
 * short pause after it. Not evenly spread, so a test can tell them apart.
 */
function timedWords(startMs: number, text: string): HeardWord[] {
	let at = startMs + 400;
	return text
		.split(/\s+/)
		.filter(Boolean)
		.map((word) => {
			const w = { startMs: at, endMs: at + 150 + 60 * word.length, text: word };
			at = w.endMs + 120;
			return w;
		});
}

/**
 * The service's lines: one every 8 seconds, with or without word times.
 * With the Phase 3 gate's fixture (`?mockFixture=service90`), the sermon's
 * 1,500 lines (`lib/testing/service90.ts`) take the place of those from
 * 26:00 to 74:00, as one recognition of the whole service gives them.
 */
function serviceLines(withWords: boolean, fixture = false): ServiceLine[] {
	const every = Array.from({ length: SERVICE_MS / LINE_MS }, (_, i) => ({
		startMs: i * LINE_MS,
		endMs: i * LINE_MS + 7_000,
		text: SAID[i % SAID.length],
		words: withWords ? timedWords(i * LINE_MS, SAID[i % SAID.length]) : []
	}));
	if (!fixture) return every;
	const { sermonStartMs: from, sermonEndMs: to } = SERVICE90;
	const sermon = fixtureCues().map((c) => ({
		startMs: from + c.startMs,
		endMs: from + c.endMs,
		text: c.text,
		words: withWords
			? c.words.map((w) => ({ startMs: from + w.startMs, endMs: from + w.endMs, text: w.text }))
			: []
	}));
	return [
		...every.filter((l) => l.endMs <= from),
		...sermon,
		...every.filter((l) => l.startMs >= to)
	];
}

/** The service's lines without word times; the gate's fixture's once `boundariesMock` asks for it. */
let LINES = serviceLines(false);

const PARTS: Part[] = SECTIONS.map((s) => ({ startMs: s.startMs, endMs: s.endMs, kind: s.kind }));

const SUGGESTION: Suggestion = {
	startMs: 26 * 60_000,
	endMs: 74 * 60_000,
	sure: 'high',
	sureWords: 'High',
	reasons: [
		'A Bible passage was announced just before the start.',
		'A long stretch of one person talking follows.',
		'A closing prayer begins at the end.'
	],
	heard: [
		{
			timeMs: 26 * 60_000,
			label: 'Sermon start',
			text: 'Please turn with me to the book of Ruth.'
		},
		{ timeMs: 74 * 60_000, label: 'Closing prayer', text: 'Let us pray.' }
	],
	otherStarts: [{ timeMs: 22 * 60_000, label: 'Bible reading', text: 'Ruth chapter one.' }],
	otherEnds: [{ timeMs: 79 * 60_000, label: 'Closing song', text: 'Let us stand and sing.' }]
};

let nextLine = 1;

function linesFor(from: number, to: number): MockLine[] {
	return LINES.filter((l) => l.startMs + l.endMs >= 2 * from && l.startMs + l.endMs < 2 * to).map(
		(l) => ({ id: nextLine++, startMs: l.startMs, endMs: l.endMs, text: l.text, hidden: false })
	);
}

function section(c: MockCut): Section {
	const shown = c.lines.filter((l) => !l.hidden).length;
	const hidden = c.lines.length - shown;
	const hasText = c.lines.length > 0 || c.text !== null;
	return {
		id: c.id,
		name: c.name,
		startMs: c.startMs,
		endMs: c.endMs,
		approved: c.approved,
		edited: c.edited,
		lines: shown,
		hiddenLines: hidden,
		textToUpdate: hasText && (c.text?.[0] !== c.startMs || c.text?.[1] !== c.endMs)
	};
}

/** The core's merge: keep every line, hide those outside, add for new audio. */
function merge(c: MockCut) {
	if (!c.text || !c.held) {
		c.lines = linesFor(c.startMs, c.endMs);
		c.text = [c.startMs, c.endMs];
		c.held = [c.startMs, c.endMs];
		return;
	}
	const [h0, h1] = c.held;
	const hull: [number, number] = [Math.min(h0, c.startMs), Math.max(h1, c.endMs)];
	const added = [
		...(hull[0] < h0 ? linesFor(hull[0], h0) : []),
		...(h1 < hull[1] ? linesFor(h1, hull[1]) : [])
	];
	c.lines = [...c.lines, ...added].sort((a, b) => a.startMs - b.startMs);
	for (const l of c.lines) {
		const mid2 = l.startMs + l.endMs;
		l.hidden = mid2 < 2 * c.startMs || mid2 >= 2 * c.endMs;
	}
	c.text = [c.startMs, c.endMs];
	c.held = hull;
}

export function boundariesMock(needs: Needs) {
	const cuts = new Map<string, MockCut[]>();
	if (needs.fixture) LINES = serviceLines(false, true);
	const served = needs.oldWords ? LINES : serviceLines(true, needs.fixture);
	const control: BoundariesMockControl = {
		refuseApprove: null,
		approved: [],
		holdWriting: false,
		finishWriting: async (id) => {
			await needs.writing?.(id, true);
		},
		transcript: (id, cut) => {
			const c = cuts.get(id)?.find((x) => x.id === cut);
			const origin = c?.text?.[0] ?? 0;
			return {
				shown: (c?.lines ?? [])
					.filter((l) => !l.hidden)
					.map((l) => ({
						id: l.id,
						startMs: l.startMs - origin,
						endMs: l.endMs - origin,
						text: l.text
					})),
				hidden: (c?.lines ?? []).filter((l) => l.hidden).map((l) => l.id)
			};
		}
	};

	async function of(id: string): Promise<MockCut[]> {
		let list = cuts.get(id);
		if (!list) {
			const status = await needs.status(id);
			const done = status === 'Transcript to review' || status === 'Published';
			const first: MockCut = {
				id: 'cut_1',
				name: 'Main Sermon',
				startMs: SUGGESTION.startMs,
				endMs: SUGGESTION.endMs,
				approved: done,
				edited: done,
				text: null,
				held: null,
				lines: []
			};
			if (done) {
				merge(first);
				first.lines[0].text = 'Please turn with me, friends, to the book of Ruth.';
			}
			list = [first];
			cuts.set(id, list);
		}
		return list;
	}

	function answer(list: MockCut[], done: boolean, message: string | null = null, ask = false) {
		return { done, message, ask, sections: list.map(section) } satisfies SectionChange;
	}

	function refusal(startMs: number, endMs: number): string | null {
		if (startMs < 0) return 'The start must be at or after the start of the recording.';
		if (endMs <= startMs) return 'The end must come after the start.';
		if (endMs - startMs < 1000) return 'A section must be at least 1 second long.';
		if (endMs > SERVICE_MS) return 'The end must be before the recording ends.';
		return null;
	}

	async function respond(cmd: string, args: Record<string, unknown>): Promise<unknown> {
		const id = args.id as string;
		switch (cmd) {
			case 'boundaries_open': {
				const list = await of(id);
				const sections = list.map(section);
				return {
					durationMs: SERVICE_MS,
					suggestion: SUGGESTION,
					parts: PARTS,
					guesses: PARTS.map((p) => ({
						startMs: p.startMs,
						endMs: p.endMs,
						labels: p.kind === 'preaching' ? 'speech, preaching' : p.kind,
						evidence: ['Best guess from the words heard.'],
						couldBe: ''
					})),
					lines: served,
					sections,
					open: (sections.find((s) => !s.approved) ?? sections[0]).id
				} satisfies Boundaries;
			}
			case 'cut_set_bounds': {
				const list = await of(id);
				const c = list.find((x) => x.id === args.cut);
				if (!c)
					// eslint-disable-next-line @typescript-eslint/only-throw-error -- the core rejects with the error itself
					throw { kind: 'unavailable', message: 'That section is not in this sermon any more.' };
				const startMs = args.startMs as number;
				const endMs = args.endMs as number;
				const same = c.startMs === startMs && c.endMs === endMs;
				if (c.edited && !args.confirmed && !same)
					return answer(
						list,
						false,
						'You corrected the transcript of this section. If you move its start or end, every correction is kept. Lines outside the new times are hidden, not deleted, and come back if you move the times back. A copy of the transcript as it is now is kept as a version.',
						true
					);
				const why = refusal(startMs, endMs);
				if (why) return answer(list, false, why);
				if (!same) Object.assign(c, { startMs, endMs, approved: false });
				return answer(list, true);
			}
			case 'cut_approve': {
				const list = await of(id);
				const c = list.find((x) => x.id === args.cut);
				if (!c)
					// eslint-disable-next-line @typescript-eslint/only-throw-error -- the core rejects with the error itself
					throw { kind: 'unavailable', message: 'That section is not in this sermon any more.' };
				if (control.refuseApprove) return answer(list, false, control.refuseApprove);
				const why = refusal(c.startMs, c.endMs);
				if (why) return answer(list, false, why);
				c.approved = true;
				// The job: the text brought up to date with the bounds.
				merge(c);
				control.approved.push(`${id}/${c.id}`);
				if (list.every((x) => x.approved)) await needs.writing?.(id, !control.holdWriting);
				return answer(list, true);
			}
			case 'cut_add': {
				const list = await of(id);
				let n = list.length + 1;
				while (list.some((c) => c.id === `cut_${n}`)) n++;
				const name = (args.name as string | null)?.trim() || `Section ${list.length + 1}`;
				list.push({
					id: `cut_${n}`,
					name,
					startMs: (args.startMs as number | null) ?? 0,
					endMs: (args.endMs as number | null) ?? SERVICE_MS,
					approved: false,
					edited: false,
					text: null,
					held: null,
					lines: []
				});
				return answer(list, true);
			}
			case 'cut_rename': {
				const list = await of(id);
				const c = list.find((x) => x.id === args.cut);
				const name = (args.name as string).trim();
				if (!c || !name || name.length > 200)
					return answer(list, false, 'Use a section name between 1 and 200 characters.');
				c.name = name;
				return answer(list, true);
			}
			case 'cut_delete': {
				const list = await of(id);
				const c = list.find((x) => x.id === args.cut);
				if (!c) return answer(list, false, 'That section is not in this sermon any more.');
				if (c.lines.length && !args.confirmed)
					return answer(
						list,
						false,
						'This section has a transcript. Deleting the section deletes its transcript too, and this cannot be undone.',
						true
					);
				if (list.length <= 1)
					return answer(
						list,
						false,
						'A recording needs at least one section. Move this one instead.'
					);
				list.splice(list.indexOf(c), 1);
				return answer(list, true);
			}
			default:
				return NOT_MINE;
		}
	}

	return { control, answer: respond };
}
