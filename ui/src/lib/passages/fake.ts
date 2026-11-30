/**
 * An in-memory core for Passages to check: it answers `passages_get`,
 * `passages_act` and `passages_undo` as `src-tauri/src/passages.rs` does,
 * over a short synthetic sermon, for the unit tests, the gallery and the
 * mock core of browser tests. It is never part of the app's own path to
 * the core.
 *
 * Like the core, a corrected line's passages get a new identity (they hash
 * the line's words), a used suggestion needs the listening confirmation, a
 * suggestion that changes protected wording cannot be used, and Undo
 * reverses the latest step.
 */
import type {
	BibleReference,
	Passage_Serialize as Passage,
	PassageAction_Deserialize as PassageAction,
	PassageError,
	PassageOutcome_Serialize as PassageOutcome,
	PassagesView_Serialize as PassagesView
} from '../bindings';

type Answer<T> = Promise<{ status: 'ok'; data: T } | { status: 'error'; error: PassageError }>;

/** The commands the panel uses; the fake and the app give the same. */
export interface PassagesCommands {
	passagesGet: (id: string, cut: string) => Answer<PassagesView>;
	passagesAct: (id: string, cut: string, action: PassageAction) => Answer<PassageOutcome>;
	passagesUndo: (id: string, cut: string) => Answer<PassageOutcome>;
}

const SERVICE_PASSAGE = 'Ruth 1:16';

interface Line {
	startMs: number;
	endMs: number;
	text: string;
}

/** The sermon's lines: invented words, no real recording. */
export const SAMPLE_LINES: readonly Line[] = [
	{ startMs: 4_000, endMs: 11_000, text: 'Please turn with me to Ruth 1:16.' },
	{ startMs: 11_000, endMs: 19_500, text: 'Where you go, I will go, and [inaudible] I will stay.' },
	{ startMs: 19_500, endMs: 27_000, text: 'Faithfulness is not loud, it shows up day after day.' },
	{ startMs: 27_000, endMs: 35_000, text: 'Paul says the same in Galatians 6:9, do not give up.' },
	{ startMs: 35_000, endMs: 44_000, text: 'So we gonna keep showing up for each other.' },
	{ startMs: 44_000, endMs: 52_000, text: 'There is no shortcut to being faithful.' }
];

interface Item {
	id: string;
	kind: Passage['kind'];
	label: string;
	line: number;
	suggestion: string | null;
	blocked: string[];
	resolved: boolean;
	/** A suggestion's words before. */
	before?: string;
}

interface State {
	lines: Line[];
	items: Item[];
}

const KIND_NAMES: Record<Passage['kind'], string> = {
	hardToHear: 'Hard to hear',
	bibleReference: 'Bible reference',
	wordingSuggestion: 'Wording suggestion'
};

function initial(): State {
	return {
		lines: SAMPLE_LINES.map((l) => ({ ...l })),
		items: [
			{
				id: 'p-ref-0',
				kind: 'bibleReference',
				label: 'Ruth 1:16',
				line: 0,
				suggestion: null,
				blocked: [],
				resolved: false
			},
			{
				id: 'p-hard-1',
				kind: 'hardToHear',
				label: 'Unclear recognition marker',
				line: 1,
				suggestion: null,
				blocked: [],
				resolved: false
			},
			{
				id: 'p-ref-3',
				kind: 'bibleReference',
				label: 'Galatians 6:9',
				line: 3,
				suggestion: null,
				blocked: [],
				resolved: false
			},
			{
				id: 'w-4',
				kind: 'wordingSuggestion',
				label: 'Tidier wording',
				line: 4,
				suggestion: 'So we are going to keep showing up for each other.',
				blocked: [],
				resolved: false
			},
			{
				id: 'w-5',
				kind: 'wordingSuggestion',
				label: 'Tidier wording',
				line: 5,
				suggestion: 'There is a shortcut to being faithful.',
				blocked: ['no'],
				resolved: false
			}
		]
	};
}

const REFS: [line: number, label: string, matches: boolean][] = [
	[0, 'Ruth 1:16', true],
	[3, 'Galatians 6:9', false]
];

function why(item: Item): string {
	if (item.kind === 'hardToHear')
		return item.label === 'Listener flagged'
			? 'Hard to hear. You marked this line to check.'
			: 'Hard to hear. The words were not clear when it was written down.';
	if (item.kind === 'bibleReference')
		return REFS.some(([, l, m]) => l === item.label && m)
			? `Bible reference. The same book as the service passage, ${SERVICE_PASSAGE}.`
			: 'Bible reference. A different book from the service passage, so check it was heard correctly.';
	if (item.blocked.length)
		return `This suggestion changes protected wording (${item.blocked.join(', ')}), so it cannot be used.`;
	return 'Suggested wording. It changes how the line is written, not what was said. Listen before you use it.';
}

function summary(done: number, total: number): string {
	return total ? `${done} of ${total} checked` : 'Nothing to check';
}

/** An in-memory Passages to check. `delay` makes each answer wait. */
export function fakePassages(options: { delay?: number } = {}) {
	let state = initial();
	let history: { state: State; kind: string }[] = [];
	let counter = 0;
	const calls: { cmd: string; action?: PassageAction }[] = [];

	const clone = (s: State): State => ({
		lines: s.lines.map((l) => ({ ...l })),
		items: s.items.map((i) => ({ ...i, blocked: [...i.blocked] }))
	});

	function view(): PassagesView {
		const items = [...state.items]
			.sort((a, b) => state.lines[a.line].startMs - state.lines[b.line].startMs || a.line - b.line)
			.map((i): Passage => ({
				id: i.id,
				kind: i.kind,
				kindName: KIND_NAMES[i.kind],
				label: i.label,
				line: i.line,
				startMs: state.lines[i.line].startMs,
				endMs: state.lines[i.line].endMs,
				text: i.before ?? state.lines[i.line].text,
				suggestion: i.suggestion,
				resolved: i.resolved,
				blocked: i.blocked,
				matches: i.kind === 'bibleReference' ? REFS.some(([, l, m]) => l === i.label && m) : null,
				why: why(i)
			}));
		const done = items.filter((i) => i.resolved).length;
		const references: BibleReference[] = REFS.filter(([line, label]) =>
			state.lines[line].text.includes(label)
		).map(([line, label, matches]) => ({
			label,
			line,
			startMs: state.lines[line].startMs,
			matches
		}));
		return {
			items,
			done,
			total: items.length,
			summary: summary(done, items.length),
			servicePassage: SERVICE_PASSAGE,
			references,
			undo: history.length ? 'Undo checking' : null
		};
	}

	const wait = () =>
		options.delay ? new Promise((r) => setTimeout(r, options.delay)) : Promise.resolve();
	const ok = async <T>(data: T) => {
		await wait();
		return { status: 'ok' as const, data };
	};
	const refused = async (message: string) => {
		await wait();
		return { status: 'error' as const, error: { kind: 'refused' as const, message } };
	};

	function outcome(said: string): PassageOutcome {
		const v = view();
		return { view: v, message: `${said} ${v.summary}.` };
	}

	function act(action: PassageAction): string | { refused: string } {
		if (action.action === 'flag') {
			const line = state.lines[action.line];
			if (!line)
				return { refused: 'That line is not in this sermon. Open the sermon again and try again.' };
			state.items.push({
				id: `p-flag-${action.line}-${counter++}`,
				kind: 'hardToHear',
				label: 'Listener flagged',
				line: action.line,
				suggestion: null,
				blocked: [],
				resolved: false
			});
			return 'Marked as hard to hear.';
		}
		const item = state.items.find((i) => i.id === action.id);
		if (!item) return { refused: 'This passage changed. Review its current text and audio again.' };
		const wording = item.kind === 'wordingSuggestion';
		switch (action.action) {
			case 'keep':
				item.resolved = true;
				return wording ? 'Suggestion turned down.' : 'Kept as heard.';
			case 'reopen':
				item.resolved = false;
				return 'Marked to check again.';
			case 'change': {
				if (wording) {
					if (item.blocked.length)
						return {
							refused: `This suggestion changes protected wording (${item.blocked.join(', ')}), so it cannot be used.`
						};
					if (!action.listened)
						return {
							refused:
								'Listen to the line, then tick “I listened, and the new wording keeps the meaning”.'
						};
					item.before = state.lines[item.line].text;
					item.resolved = true;
					return 'Suggested wording used.';
				}
				const text = (action.text ?? '').trim();
				if (!text) return { refused: 'Type the corrected words for this line.' };
				const line = state.lines[item.line];
				const changed = line.text !== text;
				line.text = text;
				// The line's passages hash its words: they come back as new
				// items, checked by the correction; a marker that is gone
				// takes its item with it.
				state.items = state.items.flatMap((i) => {
					if (i.line !== item.line || i.kind === 'wordingSuggestion') return [i];
					if (i.kind === 'hardToHear' && i.label !== 'Listener flagged' && !text.includes('['))
						return [];
					if (i.label === 'Listener flagged' && changed) return [];
					return [{ ...i, id: changed ? `${i.id}~${counter++}` : i.id, resolved: true }];
				});
				return 'Changed.';
			}
		}
	}

	const commands: PassagesCommands = {
		passagesGet: async () => {
			calls.push({ cmd: 'passages_get' });
			return ok(view());
		},
		passagesAct: async (_id, _cut, action) => {
			calls.push({ cmd: 'passages_act', action });
			const before = clone(state);
			const said = act(action);
			if (typeof said !== 'string') {
				state = before;
				return refused(said.refused);
			}
			history.push({ state: before, kind: 'review' });
			return ok(outcome(said));
		},
		passagesUndo: async () => {
			calls.push({ cmd: 'passages_undo' });
			const last = history.pop();
			if (!last) return ok({ view: view(), message: 'There is nothing to undo.' });
			state = last.state;
			return ok(outcome('Undone.'));
		}
	};

	/** For the mock core: answers a command by its name, or `undefined`. */
	async function answer(cmd: string, args: Record<string, unknown>): Promise<unknown> {
		const unwrap = async <T>(
			p: Promise<{ status: 'ok'; data: T } | { status: 'error'; error: PassageError }>
		) => {
			const r = await p;
			// The core's typed errors reach the interface as thrown values.
			// eslint-disable-next-line @typescript-eslint/only-throw-error
			if (r.status === 'error') throw r.error;
			return r.data;
		};
		const id = typeof args.id === 'string' ? args.id : '';
		const cut = typeof args.cut === 'string' ? args.cut : '';
		switch (cmd) {
			case 'passages_get':
				return unwrap(commands.passagesGet(id, cut));
			case 'passages_act':
				return unwrap(commands.passagesAct(id, cut, args.action as PassageAction));
			case 'passages_undo':
				return unwrap(commands.passagesUndo(id, cut));
			default:
				return undefined;
		}
	}

	return {
		commands,
		answer,
		calls,
		/** Starts again from the sample sermon. */
		reset() {
			state = initial();
			history = [];
		}
	};
}
